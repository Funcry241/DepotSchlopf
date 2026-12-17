//! Verknüpft C2, Abschlussabgleich, unabhängige Prüfung und den aktiven Programmstand.
//! Der wechselnde Abrufzeitpunkt gehört nicht zum dauerhaften Signaturgegenstand.
use super::{beleg, erstfreigabe};
use crate::{
    Art, Journal,
    bereich::{Bereich, Echt, Papier},
    bereichshalt,
    datei::schreibe_atomar,
    ibkr_auftrag::Praxisprobe,
    papierabgleich, programmbeleg,
};
use depot_kern::{Zeitpunkt, abdruck::sha256_hex, messlatte::ibkr::LANGFRIST};
use std::path::Path;

const PRAXIS: &str = "Storno, vollständige Füllung und anschließender Papierabgleich sind noch nicht gemeinsam belegt.";
const TECHNIK: &str = "Grüne Linux- und Windows-Prüfung oder Bestätigung der unabhängigen Prüfung für diesen Stand fehlt.";
const CASH: &str =
    "Echtgeld-Automatik, bestätigtes Cash-Konto oder erfolgreicher Echtabgleich fehlt.";
const PROGRAMM: &str = "Der aktive Programmstand ist noch nicht nachgewiesen.";
const DATEI: &str = "echt-abnahme-v1.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ziel {
    pub commit: String,
    pub build: String,
    pub festschreibung: String,
    pub abnahme: String,
    pub geldabdruck: String,
    pub voraussetzungen: String,
    pub lauf: u64,
    pub pruefvermerk: u64,
}
impl Ziel {
    pub fn stand(&self) -> erstfreigabe::Stand<'_> {
        erstfreigabe::Stand {
            commit: &self.commit,
            build: &self.build,
            abnahme: &self.abnahme,
            festschreibung: &self.festschreibung,
            betrag: LANGFRIST.startkapital,
            geld: Some(erstfreigabe::Geld {
                abdruck: &self.geldabdruck,
                voraussetzungen: &self.voraussetzungen,
            }),
        }
    }
}

fn papierkonto(daten: &Path) -> Result<Bereich<Papier>, &'static str> {
    let papier = Bereich::<Papier>::laden(daten).map_err(|_| PRAXIS)?;
    bereichshalt::pruefe(daten, daten).map_err(|_| PRAXIS)?;
    crate::ibkr_kontobestaetigung::lesen(&papier)
        .ok()
        .flatten()
        .ok_or(PRAXIS)?;
    Ok(papier)
}

fn papierpfad(daten: &Path, papier: &Bereich<Papier>) -> std::path::PathBuf {
    daten
        .join("ibkr-papier")
        .join(papier.konto())
        .join("journal.txt")
}

fn praxisbeleg(
    papier: &Bereich<Papier>,
    stand: &crate::Stand,
    zeilen: &[(Art, String)],
) -> Option<String> {
    use Praxisprobe::{FuellungVollstaendigLesendBelegt, Journalbeleg};
    papierabgleich::aktueller_abschluss(papier, stand)?;
    if stand.papier_halt().is_some()
        || stand.offene_auftraege().next().is_some()
        || !matches!(
            stand.ibkr_praxisproben(papier.konto()),
            (
                Journalbeleg,
                Journalbeleg | FuellungVollstaendigLesendBelegt
            )
        )
    {
        return None;
    }
    let ende = zeilen.iter().rposition(|(art, _)| *art == Art::IbkrPilot)?;
    let danach = zeilen.get(ende.checked_add(1)?..)?;
    let erfolgreich = danach.windows(2).any(|paar| {
        matches!(paar,
            [(Art::Beobachtung,a),(Art::Beobachtung,b)]
            if a.split_once(';').and_then(|(_,t)|papierabgleich::ergebnis(t))==Some(true) &&
                b.split_once(';').is_some_and(|(_,t)|t.starts_with("papierabgleich-v1;")))
    });
    let letzter = stand
        .beobachtungen()
        .iter()
        .rev()
        .find_map(|(_, t)| papierabgleich::ergebnis(t));
    if !erfolgreich || letzter != Some(true) {
        return None;
    }
    let mut bindung = papier.konto().to_owned();
    for (art, inhalt) in zeilen {
        if *art == Art::IbkrPilot {
            bindung.push('\n');
            bindung.push_str(inhalt);
        }
    }
    Some(sha256_hex(bindung.as_bytes()))
}

/// Nur für die Anzeige. Enthält weder einen signierbaren Prüfgegenstand
/// noch eine Berechtigung für einen Versand.
#[derive(Debug)]
pub struct Papieranzeige(String);

impl Papieranzeige {
    /// Dieselbe Bindung wie im Dialog, ohne dessen Sperren auf den Journalen.
    /// Bei einem abweichenden Dienststand bleibt die Anzeige offen.
    pub fn signatur(
        &self,
        wurzel: &Path,
        jetzt: Zeitpunkt,
        commit: &str,
        build: &str,
    ) -> Option<bool> {
        let z = pruefgegenstand(wurzel, jetzt, |_| Ok(self.0.clone())).ok()?;
        if z.commit != commit || z.build != build {
            return None;
        }
        Some(erstfreigabe::pruefe_gespeichert(
            &wurzel.join("daten"),
            z.stand(),
            jetzt,
        ))
    }
}

/// Keine Lesesperre gegen einen schreibenden Papierlauf.
pub fn papieranzeige(daten: &Path) -> Option<Papieranzeige> {
    let papier = papierkonto(daten).ok()?;
    Journal::pruefe_im_hintergrund(
        &papierpfad(daten, &papier),
        48 * 1024 * 1024,
        &mut || Ok(()),
        |stand, zeilen, _, _, _| praxisbeleg(&papier, stand, zeilen),
    )
    .ok()?
    .map(Papieranzeige)
}

fn praxis(daten: &Path) -> Result<String, &'static str> {
    let papier = papierkonto(daten)?;
    let pfad = papierpfad(daten, &papier);
    Journal::pruefe_lesend_mit_eintraegen(&pfad, 48 * 1024 * 1024, |stand, zeilen, _| {
        praxisbeleg(&papier, stand, zeilen)
    })
    .ok()
    .flatten()
    .ok_or(PRAXIS)
}

/// Eine spätere Wiederaufnahme des Leseplans darf keine alte Handelsfreigabe reaktivieren.
pub(crate) fn neuer_schalter(b: &Bereich<Echt>) -> Result<(), String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut zufall = [0; 32];
    SystemRandom::new()
        .fill(&mut zufall)
        .map_err(|_| "Zufall fehlt.")?;
    schreibe_atomar(
        &b.daten().join("echt-schalter.txt"),
        sha256_hex(&zufall).as_bytes(),
    )
}

pub(crate) fn schalter(b: &Bereich<Echt>) -> Option<String> {
    let bytes = beleg::datei(&b.daten().join("echt-schalter.txt"), 64).ok()??;
    (bytes.len() == 64).then(|| sha256_hex(&bytes))
}

/// Nur nach erfolgreichem vollständigem Vergleich neu belegen. Ein fehlender
/// externer Beleg entwertet den vorherigen auch bei gleichbleibendem Build.
pub fn vermerke(
    b: &Bereich<Echt>,
    zeit: Zeitpunkt,
    pruefung: Option<(&str, &str, u64, u64)>,
) -> Result<(), String> {
    if pruefung.is_some() && schalter(b).is_none() {
        neuer_schalter(b)?;
    }
    let text = match pruefung {
        Some((commit, baum, lauf, kommentar))
            if programmbeleg::ist_baum(commit)
                && programmbeleg::ist_baum(baum)
                && lauf > 0
                && kommentar > 0 =>
        {
            format!(
                "v1;{zeit};{};{commit};{baum};{lauf};{kommentar}\n",
                sha256_hex(b.konto().as_bytes())
            )
        }
        _ => "offen\n".into(),
    };
    schreibe_atomar(&b.daten().join(DATEI), text.as_bytes())
}

fn nachweis(b: &Bereich<Echt>, jetzt: Zeitpunkt, baum: &str) -> Option<(String, u64, u64)> {
    abruf(b, jetzt, baum).map(|(beleg, _)| beleg)
}

const ABNAHMESEKUNDEN: i64 = 129_600;

/// Nur der lokale Abrufbeleg für dieses Konto und den angezeigten Stand.
/// Weder dieser Zeitpunkt noch der Anzeigespeicher erteilen eine Freigabe.
pub fn technik_bis(b: &Bereich<Echt>, jetzt: Zeitpunkt, commit: &str) -> Option<Zeitpunkt> {
    let aktiv = programmbeleg::aktiver_stand(b.basis()).ok()?;
    let ((geprueft, _, _), zeit) = abruf(b, jetzt, &aktiv.baum)?;
    if geprueft != commit {
        return None;
    }
    Zeitpunkt::aus_sekunden(zeit.sekunden().checked_add(ABNAHMESEKUNDEN)?)
}

fn abruf(
    b: &Bereich<Echt>,
    jetzt: Zeitpunkt,
    baum: &str,
) -> Option<((String, u64, u64), Zeitpunkt)> {
    let bytes = beleg::datei(&b.daten().join(DATEI), 512).ok()??;
    let text = std::str::from_utf8(&bytes).ok()?.strip_suffix('\n')?;
    let felder = text.split(';').collect::<Vec<_>>();
    let ["v1", zeit, konto, commit, baum_alt, lauf, kommentar] = felder.as_slice() else {
        return None;
    };
    let zeit = Zeitpunkt::lies(zeit)?;
    let lauf = lauf.parse().ok()?;
    let kommentar = kommentar.parse().ok()?;
    if *baum_alt != baum
        || !programmbeleg::ist_baum(commit)
        || *konto != sha256_hex(b.konto().as_bytes())
        || lauf == 0
        || kommentar == 0
        || !(0..=ABNAHMESEKUNDEN).contains(&jetzt.sekunden_seit(zeit)?)
    {
        return None;
    }
    Some((((*commit).to_owned(), lauf, kommentar), zeit))
}

/// Kann auch während einer Reservierung aufgerufen werden. Der Echtjournalstand
/// wird dort unter der schon gehaltenen exklusiven Sperre separat geprüft.
pub fn ziel(wurzel: &Path, jetzt: Zeitpunkt) -> Result<Ziel, &'static str> {
    pruefgegenstand(wurzel, jetzt, praxis)
}

fn pruefgegenstand(
    wurzel: &Path,
    jetzt: Zeitpunkt,
    papier: impl FnOnce(&Path) -> Result<String, &'static str>,
) -> Result<Ziel, &'static str> {
    let daten = wurzel.join("daten");
    let b = Bereich::<Echt>::laden(&daten).ok().flatten().ok_or(CASH)?;
    b.pruefe_kontosperre()
        .map_err(|_| "Echtgeld ist angehalten.")?;
    if b.leseautomatik() != Ok(true)
        || !b
            .letzte_gatewaykontoart()
            .ok()
            .flatten()
            .is_some_and(|k| k.ist_cash() && k.zeit <= jetzt)
    {
        return Err(CASH);
    }
    let praxis = papier(&daten)?;
    let aktiv = programmbeleg::aktiver_stand(&daten).map_err(|_| PROGRAMM)?;
    programmbeleg::aktives_auftragsprogramm(&daten).map_err(|_| PROGRAMM)?;
    let (commit, lauf, pruefvermerk) = nachweis(&b, jetzt, &aktiv.baum).ok_or(TECHNIK)?;
    let text =
        std::fs::read_to_string(wurzel.join("kodex/festschreibung.txt")).map_err(|_| PROGRAMM)?;
    if text.trim().is_empty() {
        return Err(PROGRAMM);
    }
    let schalter = schalter(&b).ok_or(CASH)?;
    let geldabdruck = aktiv.geldabdruck(&commit).ok_or("Der Nachweis zum geprüften Programm fehlt oder ist beschädigt. Installiere die geprüfte Version erneut.")?;
    // Konto und Betrag stehen separat in der signierten Aufgabe. Praxis und
    // Leseplangeneration bleiben auch bei einem reinen Anzeigeupdate gebunden.
    let voraussetzungen = sha256_hex(format!("abnahme-v2\n{schalter}\n{praxis}\n").as_bytes());
    // Unverändert für die Prüfung alter Belege und den kurzlebigen Dialog.
    let abnahme = sha256_hex(
        format!(
            "abnahme-v1\n{schalter}\n{commit}\n{}\n{lauf}\n{pruefvermerk}\n{praxis}\n",
            aktiv.baum
        )
        .as_bytes(),
    );
    Ok(Ziel {
        commit,
        build: sha256_hex(aktiv.als_text().as_bytes()),
        abnahme,
        geldabdruck,
        voraussetzungen,
        festschreibung: sha256_hex(text.replace("\r\n", "\n").as_bytes()),
        lauf,
        pruefvermerk,
    })
}

pub fn journal_bereit(b: &Bereich<Echt>) -> bool {
    Journal::pruefe_lesend_begrenzt(&b.daten().join("journal.txt"), 48 * 1024 * 1024, |stand| {
        stand.echte_reserve(b.konto()).ok().flatten().is_some()
            && stand.offene_auftraege().next().is_none()
    })
    .is_ok_and(|bereit| bereit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abnahme_verfaellt_und_bindet_baum_und_konto() -> Result<(), String> {
        let daten = std::env::temp_dir().join(format!("abnahme-test-{}", std::process::id()));
        std::fs::create_dir(&daten).map_err(|e| e.to_string())?;
        let b = Bereich::<Echt>::einrichten(&daten, "U12345").map_err(|e| e.to_string())?;
        let zeit = Zeitpunkt::lies("2026-12-07T10:00:00Z").ok_or("Zeit")?;
        let spaeter = Zeitpunkt::lies("2026-12-09T10:00:00Z").ok_or("Zeit")?;
        let baum = "2".repeat(40);
        let commit = "a".repeat(40);
        vermerke(&b, zeit, Some((&commit, &baum, 12, 17)))?;
        assert_eq!(nachweis(&b, zeit, &baum), Some((commit.clone(), 12, 17)));
        assert!(nachweis(&b, zeit, &commit).is_none());
        assert!(nachweis(&b, spaeter, &baum).is_none());
        let grenze = Zeitpunkt::lies("2026-12-08T22:00:00Z").ok_or("36 h")?;
        let abgelaufen = Zeitpunkt::lies("2026-12-08T22:00:01Z").ok_or("36 h und 1 s")?;
        assert!(nachweis(&b, grenze, &baum).is_some());
        assert!(nachweis(&b, abgelaufen, &baum).is_none());
        assert!(!journal_bereit(&b));
        b.setze_leseautomatik(true).map_err(|e| e.to_string())?;
        let alt = schalter(&b).ok_or("Schalter")?;
        b.setze_leseautomatik(false).map_err(|e| e.to_string())?;
        b.setze_leseautomatik(true).map_err(|e| e.to_string())?;
        assert_ne!(schalter(&b).as_ref(), Some(&alt));
        vermerke(&b, zeit, None)?;
        assert!(nachweis(&b, zeit, &baum).is_none());
        std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }
}
