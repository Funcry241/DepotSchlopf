//! Ein reiner Lesekanal zwischen Papiertag und Starter. Nur die Starter dürfen
//! den Sammler öffnen. Zurück kommt genau ein kanonischer Beleg, nie ein Auftrag.
use crate::kursbeleg::{KursBeleg, kursbeleg_text, lies_kursbeleg};
use depot_kern::{Datum, Herkunft, Isin, Zeitpunkt};
use ring::rand::{SecureRandom, SystemRandom};
use std::io::{self, BufRead, Read, Write};
use std::time::{Duration, Instant};

pub const KANAL: &str = "DEPOTSCHLOPF_SCHUTZKURS";
const MAX: u64 = 512;
const KENNUNG: &str = "schutzkurs-v1 ";

const OFFEN: &str = "Schutzkurs erneut lesen ";
const ERFOLG: &str = "Neuer Kurs verfügbar. Kein Versand. Papiergeld bleibt angehalten.";
const FEHLER: &str = "Wiederholte Kursabfrage ohne aktuellen Beleg. Papiergeld bleibt angehalten.";

pub fn vormerken(
    j: &mut crate::Journal,
    tag: Datum,
    isin: &Isin,
    zeit: Zeitpunkt,
) -> Result<(), crate::JournalFehler> {
    j.beobachte(tag, &format!("{OFFEN}{isin} {zeit}"))
}

/// Ausschließlich die letzte offene Leseanfrage eines abgeschlossenen Papiertags.
/// Sie enthält weder Auftrag noch Limit und kann keinen Versand wiederherstellen.
pub fn ausstehend(stand: &crate::Stand) -> Option<(Datum, Isin, Zeitpunkt)> {
    let (tag, text) = stand.beobachtungen().last()?;
    let (isin, zeit) = text.strip_prefix(OFFEN)?.split_once(' ')?;
    let (halt_tag, wer, _) = stand.begruendungen().last()?;
    if *tag != *halt_tag
        || wer != "Schutzkurs"
        || stand.seit_abschluss() != 0
        || stand.abschluss()?.datum != *tag
    {
        return None;
    }
    Some((*tag, Isin::neu(isin).ok()?, Zeitpunkt::lies(zeit)?))
}

pub fn ergebnis_belegen(
    j: &mut crate::Journal,
    tag: Datum,
    erholt: bool,
) -> Result<(), crate::JournalFehler> {
    j.beobachte(tag, if erholt { ERFOLG } else { FEHLER })
}

pub(crate) fn ist_nachtrag(stand: &crate::Stand, eintrag: &(Datum, String)) -> bool {
    matches!(eintrag.1.as_str(), ERFOLG | FEHLER)
        && ausstehend(stand).is_some_and(|(tag, _, _)| tag == eintrag.0)
}

pub fn kanal() -> io::Result<String> {
    let mut zufall = [0; 16];
    SystemRandom::new()
        .fill(&mut zufall)
        .map_err(|_| io::Error::other("Kurskanal fehlt"))?;
    Ok(crate::datei::hex(&zufall))
}

pub fn antwort(beleg: &KursBeleg) -> String {
    kursbeleg_text(beleg)
}

fn lesen(text: &str, isin: &Isin) -> Option<KursBeleg> {
    let beleg = lies_kursbeleg(text).ok()?;
    (beleg.isin() == isin
        && beleg.kurs().herkunft() == Herkunft::Broker
        && beleg.quelle() == "ibkr-verzoegert"
        && antwort(&beleg) == text)
        .then_some(beleg)
}

/// Die Sitzungskennung trennt die Anfrage von gewöhnlicher Programmausgabe.
/// Fehlende Starter, abgebrochene Pipes und alte oder fremde Antworten sperren den Versand.
pub fn anfordern(isin: &Isin) -> Option<KursBeleg> {
    let schluessel = std::env::var(KANAL).ok()?;
    if schluessel.len() != 32 || !schluessel.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut aus = io::stdout().lock();
    writeln!(aus, "\n{KENNUNG}{schluessel} {isin}").ok()?;
    aus.flush().ok()?;
    drop(aus);
    let zeile = warte_auf_antwort(Duration::from_secs(50), || {
        let mut zeile = String::new();
        io::stdin().lock().take(MAX).read_line(&mut zeile).ok()?;
        Some(zeile)
    })?;
    lesen(zeile.strip_suffix('\n')?.trim_end_matches('\r'), isin)
}

// Der Starter kann auch zwischen zwei Ausgaben stehen bleiben. In diesem Fall
// muss der Papiertag den Halt selbst noch dauerhaft schreiben können.
fn warte_auf_antwort(
    frist: Duration,
    lies: impl FnOnce() -> Option<String> + Send + 'static,
) -> Option<String> {
    let (sender, empfang) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .spawn(move || {
            let _ = sender.send(lies());
        })
        .ok()?;
    empfang.recv_timeout(frist).ok()?
}

/// Eine fremde Ausgabe kann weder ein Programm wählen noch Argumente einschleusen.
pub fn beantworte(
    zeile: &str,
    schluessel: &str,
    eingabe: &mut impl Write,
    hole: impl FnOnce(&str) -> Option<Vec<u8>>,
) -> io::Result<bool> {
    let Some(wert) = zeile
        .strip_prefix(KENNUNG)
        .and_then(|s| s.strip_prefix(schluessel))
        .and_then(|s| s.strip_prefix(' '))
    else {
        return Ok(false);
    };
    let beleg = Isin::neu(wert)
        .ok()
        .filter(|i| i.als_str() == wert)
        .and_then(|i| {
            let bytes = hole(i.als_str())?;
            let roh = std::str::from_utf8(&bytes).ok()?.strip_suffix('\n')?;
            lesen(roh.trim_end_matches('\r'), &i)
        });
    writeln!(
        eingabe,
        "{}",
        beleg.as_ref().map(antwort).unwrap_or_default()
    )?;
    eingabe.flush()?;
    Ok(true)
}

/// Der Sammler schreibt genau eine kurze Zeile. Weder ein hängendes Gateway
/// noch ein volles Ausgaberohr darf den Papiertag unbegrenzt festhalten.
pub fn ergebnis(mut kind: std::process::Child) -> Option<Vec<u8>> {
    let start = Instant::now();
    loop {
        match kind.try_wait() {
            Ok(Some(s)) if s.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(45) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = kind.kill();
                let _ = kind.wait();
                return None;
            }
        }
    }
    let mut bytes = Vec::new();
    kind.stdout.take()?.take(MAX).read_to_end(&mut bytes).ok()?;
    (u64::try_from(bytes.len()).ok()? < MAX).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::{Kurs, Preis};

    fn testbeleg() -> io::Result<KursBeleg> {
        let fehlt = || io::Error::other("Testkurs fehlt");
        let isin = Isin::neu("DE0007164600").map_err(|_| fehlt())?;
        let zeit = Zeitpunkt::lies("2026-11-18T07:30:01Z").ok_or_else(fehlt)?;
        let abruf = Zeitpunkt::lies("2026-11-18T07:50:01Z").ok_or_else(fehlt)?;
        let kurs = Kurs::exakt(
            Preis::aus_fein(93_005_000),
            "EUR",
            zeit.frankfurt_tag().ok_or_else(fehlt)?,
            zeit,
            Herkunft::Broker,
        )
        .map_err(|_| fehlt())?;
        KursBeleg::neu("ibkr-verzoegert", abruf, b"Test", isin, kurs).map_err(io::Error::other)
    }

    #[test]
    fn schutzkurs_nur_kanonische_passende_antwort() -> io::Result<()> {
        let beleg = testbeleg()?;
        let token = kanal()?;
        let zeile = format!("{KENNUNG}{token} {}", beleg.isin());
        let roh = format!("{}\n", antwort(&beleg));
        let mut ziel = Vec::new();
        assert!(!beantworte(&zeile, &kanal()?, &mut ziel, |_| None)?);
        assert!(ziel.is_empty());
        assert!(beantworte(&zeile, &token, &mut ziel, |isin| {
            assert_eq!(isin, beleg.isin().als_str());
            Some(roh.as_bytes().to_vec())
        })?);
        assert_eq!(ziel, roh.as_bytes());
        for falsch in [
            None,
            Some("kaputt\n".to_string()),
            Some(roh.repeat(2)),
            Some(roh.replace("DE0007164600", "DE0008404005")),
            Some(roh.replace("ibkr-verzoegert", "schlusskurs")),
        ] {
            ziel.clear();
            assert!(beantworte(&zeile, &token, &mut ziel, |_| falsch
                .map(String::into_bytes))?);
            assert_eq!(ziel, b"\n");
        }
        let mut aufgerufen = false;
        assert!(beantworte(
            &format!("{zeile} --weiter"),
            &token,
            &mut ziel,
            |_| {
                aufgerufen = true;
                None
            }
        )?);
        assert!(!aufgerufen);
        Ok(())
    }

    #[test]
    fn schutzkurs_ueber_prozessgrenze() -> io::Result<()> {
        use std::process::{Command, Stdio};
        let beleg = testbeleg()?;
        if std::env::var_os("DEPOTSCHLOPF_TEST_KURSKIND").is_some() {
            assert_eq!(anfordern(beleg.isin()).as_ref(), Some(&beleg));
            assert!(anfordern(beleg.isin()).is_none());
            return Ok(());
        }
        let token = kanal()?;
        let mut kind = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "schutzkurs::tests::schutzkurs_ueber_prozessgrenze",
                "--nocapture",
            ])
            .env("DEPOTSCHLOPF_TEST_KURSKIND", "1")
            .env(KANAL, &token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let fehlt = || io::Error::other("Testkanal fehlt");
        let mut eingabe = kind.stdin.take().ok_or_else(fehlt)?;
        let ausgabe = kind.stdout.take().ok_or_else(fehlt)?;
        let mut erstes = Some(format!("{}\n", antwort(&beleg)).into_bytes());
        let mut abrufe = 0_usize;
        for zeile in io::BufReader::new(ausgabe).lines() {
            if beantworte(&zeile?, &token, &mut eingabe, |_| erstes.take())? {
                abrufe = abrufe.saturating_add(1);
            }
        }
        drop(eingabe);
        assert!(kind.wait()?.success());
        assert_eq!(abrufe, 2);
        Ok(())
    }

    #[test]
    fn schutzkurs_ausbleibende_antwort_hat_frist() {
        let (ende, blockiert) = std::sync::mpsc::channel::<()>();
        assert!(
            warte_auf_antwort(Duration::from_millis(20), move || {
                let _ = blockiert.recv_timeout(Duration::from_secs(3));
                Some("zu spät".into())
            })
            .is_none()
        );
        drop(ende);
    }
}
