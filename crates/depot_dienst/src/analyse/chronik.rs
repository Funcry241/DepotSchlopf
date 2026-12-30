//! Lesemarke und Aufgaben sind unabhängig. Der Browser speichert nur die letzte
//! ausdrücklich bestätigte Nummer. Keine Journaltexte oder Kontonummern ausgeben.
use super::{Dienst, Umwelt, instrumente::journal};
use depot_journal::{
    Art, Stand,
    bereich::{Bereich, Echt},
    ki_einstellungen::KiKontobereich,
};
use depot_kern::Zeitpunkt;
use ring::{
    hmac,
    rand::{SecureRandom as _, SystemRandom},
};
use std::{
    fmt::Write as _,
    fs,
    io::{Read as _, Write as _},
    path::Path,
};

const DATEI: &str = "chronik-lokal.key";

/// Beim Dienststart, nie beim Abruf. Der Schlüssel gehört ausschließlich zur
/// Lesemarke und bleibt außerhalb der Journale und der Assistentenexporte.
pub(crate) fn schluessel(wurzel: &Path) -> Option<hmac::Key> {
    let daten = wurzel.join("daten");
    if !fs::symlink_metadata(&daten).ok()?.is_dir() {
        return None;
    }
    let pfad = daten.join(DATEI);
    let mut bytes = [0_u8; 32];
    match fs::symlink_metadata(&pfad) {
        Ok(m) => {
            if !m.is_file() || m.len() != 32 {
                return None;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                if m.permissions().mode() & 0o077 != 0 {
                    return None;
                }
            }
            fs::File::open(&pfad).ok()?.read_exact(&mut bytes).ok()?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            SystemRandom::new().fill(&mut bytes).ok()?;
            let mut optionen = fs::OpenOptions::new();
            optionen.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                optionen.mode(0o600);
            }
            let mut ausgabe = optionen.open(&pfad).ok()?;
            ausgabe.write_all(&bytes).ok()?;
            ausgabe.sync_all().ok()?;
        }
        Err(_) => return None,
    }
    if bytes == [0; 32] {
        return None;
    }
    Some(hmac::Key::new(hmac::HMAC_SHA256, &bytes))
}

fn anker(key: &hmac::Key, echt: bool, konto: &str, zeilen: &[(Art, String)]) -> String {
    let bezug = format!("chronik-v1/{echt}/{konto}/{:?}", zeilen.first());
    depot_journal::freigaben::hex_text(hmac::sign(key, bezug.as_bytes()).as_ref())
}

fn titel(art: Art) -> Option<&'static str> {
    Some(match art {
        Art::PapierHalt => "Papierhandel angehalten",
        Art::PapierFreigabe => "Papierhandel freigegeben",
        Art::NotbremseFreigabe => "Notbremse zurückgesetzt",
        Art::Auftrag => "Auftrag vorbereitet",
        Art::Stopp => "Ausführung mit Schutz-Stopp",
        Art::Zustand => "Auftragsstand aktualisiert",
        Art::Beobachtung => "Beobachtung erfasst",
        Art::Begruendung => "Begründung hinterlegt",
        Art::Topf => "Bestand erfasst",
        Art::TopfUmbuchung => "Betrag umgebucht",
        Art::Ausstiegsabgleich => "Ausstieg abgeglichen",
        Art::IbkrVortag => "Papier-Vortagsversuch abgeschlossen, Verlauf unbelegt",
        Art::IbkrPilot => "IBKR-Probekauf abgeglichen",
        Art::EchtVersand => "Echtgeldversand begonnen",
        Art::EchtAbgleich => "Echtkonto abgeglichen",
        Art::Abschluss => "Tag abgeschlossen",
        Art::Vorbereitung => "Vorbereitung gesichert",
        Art::IbkrPapierStart => "Anfangsbestand bestätigt",
        Art::IbkrPapierGeldbewegung => "Geldbewegung gebucht",
        Art::Kapitalmassnahme => "Kapitalmaßnahme verbucht",
        Art::Jahresrahmen => "Jahresrahmen geändert",
        Art::KiAbrechnung => "KI-Kosten gebucht",
        Art::KiAufruf => "KI-Aufruf belegt",
        Art::Ki => "KI-Kosten reserviert",
        Art::NeuroErgebnis => "NeuroSchlopf-Ergebnis gespeichert",
        Art::Aufloesung => "Prognose ausgewertet",
        Art::Weltprognose => "Prognose festgehalten",
        Art::Lehre => "Lernergebnis festgehalten",
        Art::Nachricht => "Nachricht eingegangen",
        Art::Termin => "Termin erfasst",
        Art::Kurs => "Kurs abgerufen",
        Art::RssAbruf
        | Art::Format
        | Art::Abrechnungstag
        | Art::Wissensstichtag
        | Art::KiBudget
        | Art::KiGrenzen => return None,
    })
}

fn zugeordnet(s: &Stand, art: Art, text: &str, nr: &mut usize, echt: bool) -> bool {
    let buchung = match art {
        Art::Ki => {
            let n = *nr;
            *nr = nr.saturating_add(1);
            Some(n)
        }
        Art::KiAufruf | Art::KiAbrechnung => text.split(';').next().and_then(|n| n.parse().ok()),
        Art::NeuroErgebnis => {
            depot_journal::neurofrage::NeuroErgebnis::lies(text).map(|e| e.buchung)
        }
        _ => return true,
    };
    buchung.and_then(|n| s.ki().buchungsbereich(n))
        == Some(if echt {
            KiKontobereich::Echt
        } else {
            KiKontobereich::Papier
        })
}

#[derive(PartialEq, Eq)]
struct Zeile {
    titel: &'static str,
    tag: Option<depot_kern::Datum>,
    nr: usize,
    anzahl: usize,
}
fn streifen(
    stand: &Stand,
    zeilen: &[(Art, String)],
    echt: bool,
    marke: Option<&str>,
    bis: usize,
) -> String {
    let mut folge = std::collections::VecDeque::<Zeile>::new();
    let mut bezug = None;
    let mut buchung = 0;
    let mut vorher = None;
    for (i, (art, text)) in zeilen.iter().take(bis).enumerate() {
        let tag = super::journal::datum(*art, text, &mut bezug, stand);
        let Some(titel) = titel(*art) else { continue };
        if !zugeordnet(stand, *art, text, &mut buchung, echt) {
            continue;
        }
        let nr = i.saturating_add(1);
        if let Some(letzte) = folge.front_mut()
            && letzte.titel == titel
            && letzte.tag == tag
            && letzte.nr.saturating_add(1) == nr
        {
            letzte.nr = nr;
            letzte.anzahl = letzte.anzahl.saturating_add(1);
        } else {
            folge.push_front(Zeile {
                titel,
                tag,
                nr,
                anzahl: 1,
            });
            if folge.len() > 40 {
                vorher = folge.pop_back().map(|z| z.nr);
            }
        }
    }
    let Some(erste) = folge.front() else {
        return "Noch keine Einträge.".into();
    };
    let ende = erste.nr;
    let mut html = marke.map_or_else(
        || String::from("<div><ol>"),
        |a| format!(r#"<div data-streifen="{a}" data-bis="{ende}"><ol>"#),
    );
    for z in folge {
        let tag = z
            .tag
            .map_or_else(String::new, |t| format!("{} · ", depot_lage::datum_text(t)));
        let n = if z.anzahl > 1 {
            format!(" × {}", z.anzahl)
        } else {
            String::new()
        };
        let _ = write!(
            html,
            r#"<li data-nr="{}"><span>#{}</span><span>{tag}{}{n}</span></li>"#,
            z.nr, z.nr, z.titel
        );
    }
    html.push_str("</ol>");
    if marke.is_none() {
        html.push_str("<p>Nur die neuesten Einträge. Lesemarke und ältere Seiten sind derzeit nicht verfügbar.</p></div>");
        return html;
    }
    if let Some(n) = vorher {
        let _ = write!(
            html,
            r#"<button type="button" data-frueher="{n}">Ältere Einträge</button>"#
        );
    }
    let _ = write!(
        html,
        r#"<button id="gelesen" type="button" data-gelesen="{ende}">Bis #{ende} gelesen</button><output aria-live="polite"></output></div>"#
    );
    html
}

pub(crate) fn html(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, abfrage: &str) -> String {
    let (profil, bis) = abfrage
        .split_once("&bis=")
        .map_or((abfrage, None), |(p, b)| (p, b.parse::<usize>().ok()));
    let (name, echt, konto) = match profil {
        "profil=echt" => (
            "Echtgeld",
            true,
            Bereich::<Echt>::laden(&d.wurzel.join("daten"))
                .ok()
                .flatten()
                .map(|b| b.konto().to_owned()),
        ),
        "profil=papier" => ("Papiergeld", false, crate::ibkr_papier::konto(d)),
        _ => return "Bereich ungeklärt".into(),
    };
    let lesen = || {
        journal(d, echt, |s, z| {
            let marke = d
                .chronik_schluessel
                .as_ref()
                .map(|key| anker(key, echt, konto.as_deref().unwrap_or(""), z));
            streifen(s, z, echt, marke.as_deref(), bis.unwrap_or(z.len()))
        })
    };
    let inhalt = if bis.is_some() {
        lesen()
    } else {
        crate::anzeige::lesbarer_baustein(
            d,
            jetzt,
            if echt {
                crate::anzeige::Baustein::ChronikEcht
            } else {
                crate::anzeige::Baustein::ChronikPapier
            },
            if echt {
                |s| &mut s.echt.chronik
            } else {
                |s| &mut s.papier.chronik
            },
            true,
            lesen,
        )
    }
    .unwrap_or_else(|| "OFFEN · Kein bestätigtes Journal verfügbar.".into());
    let aufgaben = crate::aufgaben::fuer_chronik(d, u, jetzt, name);
    format!(
        r#"{}<div class="streifen"><b>{name} · Neueste zuerst</b>{aufgaben}{inhalt}</div>"#,
        crate::seiten::marke(&d.start)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abgrenzung_auf_angezeigte_nummer() {
        let s = Stand::default();
        let z = vec![
            (Art::Beobachtung, "2026-03-26;geheim".into()),
            (Art::Beobachtung, "2026-03-26;neu".into()),
        ];
        let key = hmac::Key::new(hmac::HMAC_SHA256, &[7; 32]);
        let id = anker(&key, false, "DU123456", &z);
        let vor = streifen(&s, &z, false, Some(&id), 1);
        let nach = streifen(&s, &z, false, Some(&id), 2);
        assert!(vor.contains("Bis #1 gelesen") && !vor.contains("#2"));
        assert!(nach.contains("Bis #2 gelesen") && nach.contains("× 2"));
        assert!(!vor.contains("geheim") && !vor.contains("DU123456"));
        assert_ne!(id, anker(&key, true, "DU123456", &z));
        assert_ne!(id, anker(&key, false, "DU234567", &z));
        assert_ne!(id, anker(&key, false, "DU123456", &[]));
        assert_eq!(
            id,
            anker(&key, false, "DU123456", z.get(..1).unwrap_or_default())
        );
        let ohne = streifen(&s, &z, false, None, 2);
        assert!(ohne.contains("Beobachtung erfasst") && ohne.contains("nicht verfügbar"));
        assert!(!ohne.contains("data-streifen") && !ohne.contains("data-gelesen"));
    }

    #[test]
    fn lokaler_anker_bleibt_beim_neustart_und_trennt_installationen() -> std::io::Result<()> {
        let wurzel = std::env::temp_dir().join(format!("chronik-{}", crate::neues_token()));
        let daten = wurzel.join("daten");
        fs::create_dir_all(&daten)?;
        let pfad = daten.join(DATEI);
        let id = || schluessel(&wurzel).map(|key| anker(&key, false, "DU123456", &[]));
        let erste = id();
        assert!(erste.as_ref().is_some_and(|s| s.len() == 64));
        assert_eq!(erste, id());
        fs::remove_file(&pfad)?;
        let andere = id();
        assert!(andere.is_some() && erste != andere);
        fs::write(&pfad, b"defekt")?;
        assert!(id().is_none());
        assert_eq!(fs::read(&pfad)?, b"defekt");
        fs::remove_dir_all(&wurzel)?;
        Ok(())
    }
}
