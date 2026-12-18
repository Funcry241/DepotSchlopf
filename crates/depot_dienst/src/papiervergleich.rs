//! Der einzelne Dienst-Arbeiter schreibt den Papiervergleich. Anzeige und Export
//! akzeptieren nur eine vollständige, aus dem Papierjournal reproduzierbare Folge.
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

use depot_journal::Stand;
use depot_kern::{Boerse, Cent, Datum, Zeitpunkt};
use depot_lage::papiervergleich::{Messung, START, Tag, Wert, messen};

const DATEI: &str = "papier/vergleich-v1.tsv";
const KOPF: &str = "DepotSchlopf-Papiervergleich-v1";
const FEHLER: &str = "Papiervergleich nicht lesbar";
const BRUCH: &str = "Die gespeicherten Tage stimmen nicht mit den Belegen überein";
const MODELL: &str = "Modell mit ganzen Stücken, Spread und Tiered-Gebühren. Schlusswerte vor Steuern, ohne fiktiven Verkauf. R2 nutzt die gemeinsamen Kaufideen mit ihren Limits ab dem Zeitpunkt des Vorschlags. R3 wählt zum Wissensstichtag die drei stärksten Werte über 20 Tage mit Standardlimit. Der Vergleich erfasst Titelauswahl, Limit und Zeitpunkt gemeinsam. Je bis zu drei gleich gewichtete Positionen für fünf Börsentage mit demselben Schutzstopp. Gebuchte Papier-KI-Kosten belasten nur R2.";

fn starttag(jetzt: Zeitpunkt) -> Option<Datum> {
    let mut tag = jetzt.frankfurt_tag()?;
    while !Boerse::Xetra.handelstag(tag) || Boerse::Xetra.schluss(tag)? <= jetzt {
        tag = tag.plus_tage(1)?;
    }
    Some(tag)
}

fn kopf(start: Datum) -> String {
    format!(
        "{KOPF}\t{start}\t{}\tCent\tModell Tiered und Spread\nTag\tR0\tBar0\tGeb0\tR1\tBar1\tGeb1\tR2\tBar2\tGeb2\tR3\tBar3\tGeb3\tKI\tR2-Start\tR2-R0\tR2-R3\tBelege\n",
        START.0
    )
}

fn text(m: &Messung) -> Result<String, &'static str> {
    let mut s = kopf(m.start);
    for t in &m.tage {
        let _ = write!(s, "{}", t.tag);
        for w in [&t.halten, &t.regel, &t.forschung, &t.mechanisch] {
            let _ = write!(s, "\t{}\t{}\t{}", w.netto.0, w.bar.0, w.gebuehren.0);
        }
        let _ = write!(s, "\t{}", t.ki.0);
        for basis in [START, t.halten.netto, t.mechanisch.netto] {
            let _ = write!(
                s,
                "\t{}",
                t.forschung.netto.checked_sub(basis).ok_or(BRUCH)?.0
            );
        }
        let _ = writeln!(s, "\t{}", t.gruende.join(" · "));
    }
    Ok(s)
}

fn lies(protokoll: &File) -> Result<String, &'static str> {
    if protokoll.metadata().map_err(|_| FEHLER)?.len() > 16 * 1024 * 1024 {
        return Err(FEHLER);
    }
    let mut s = String::new();
    protokoll
        .take(16 * 1024 * 1024 + 1)
        .read_to_string(&mut s)
        .map_err(|_| FEHLER)?;
    Ok(s)
}

fn anfang(alt: &str) -> Result<Datum, &'static str> {
    let tag = alt
        .lines()
        .next()
        .and_then(|zeile| zeile.split('\t').nth(1))
        .and_then(Datum::lies)
        .filter(|tag| Boerse::Xetra.handelstag(*tag))
        .ok_or(BRUCH)?;
    if !alt.starts_with(&kopf(tag)) || !alt.ends_with('\n') {
        return Err(BRUCH);
    }
    Ok(tag)
}

// Nach dem Papierabschluss können bis zum Frankfurter Tageswechsel weitere
// KI-Kosten anfallen. Nur frühere Tage gehören ins Protokoll und in die Auswertung.
struct Tagesstand {
    fest: Messung,
    vorlaeufig: Option<Tag>,
}

fn tagesstand(stand: &Stand, start: Datum, jetzt: Zeitpunkt) -> Result<Tagesstand, &'static str> {
    let heute = jetzt.frankfurt_tag().ok_or(FEHLER)?;
    let mut fest = messen(stand, start, jetzt);
    let vorlaeufig = if fest.tage.last().is_some_and(|t| t.tag == heute) {
        fest.tage.pop()
    } else {
        None
    };
    Ok(Tagesstand { fest, vorlaeufig })
}

fn ergaenze(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> Result<(), &'static str> {
    fs::create_dir_all(daten.join("papier")).map_err(|_| FEHLER)?;
    let mut protokoll = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(daten.join(DATEI))
        .map_err(|_| FEHLER)?;
    protokoll.try_lock().map_err(|_| FEHLER)?;
    let alt = lies(&protokoll)?;
    let start = if alt.is_empty() {
        starttag(jetzt).ok_or(FEHLER)?
    } else {
        anfang(&alt)?
    };
    let neu = text(&tagesstand(stand, start, jetzt)?.fest)?;
    let rest = neu.strip_prefix(&alt).ok_or(BRUCH)?;
    if !rest.is_empty() {
        protokoll
            .write_all(rest.as_bytes())
            .and_then(|()| protokoll.sync_data())
            .map_err(|_| FEHLER)?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Schreiber {
    zuletzt: Option<(Datum, usize, bool, bool)>,
}

impl Schreiber {
    pub fn aktualisiere(&mut self, daten: &Path, stand: &Stand, zeilen: usize, jetzt: Zeitpunkt) {
        let Some(tag) = jetzt.frankfurt_tag() else {
            return;
        };
        let vorbei = |b: Boerse| b.schluss(tag).is_some_and(|s| s <= jetzt);
        let standort = (tag, zeilen, vorbei(Boerse::Xetra), vorbei(Boerse::Nyse));
        if self.zuletzt == Some(standort) || stand.toepfe().is_empty() {
            return;
        }
        // Bei Schreibproblemen bleibt das Urteil offen. Der nächste Durchlauf versucht es erneut.
        if ergaenze(daten, stand, jetzt).is_ok() {
            self.zuletzt = Some(standort);
        }
    }
}

fn lesen(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> Result<Tagesstand, &'static str> {
    let protokoll = File::open(daten.join(DATEI)).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Erster Dienstlauf steht aus"
        } else {
            FEHLER
        }
    })?;
    let alt = lies(&protokoll)?;
    let m = tagesstand(stand, anfang(&alt)?, jetzt)?;
    if text(&m.fest)? != alt {
        return Err(BRUCH);
    }
    Ok(m)
}

fn reihen(t: &Tag) -> [(&'static str, &Wert); 4] {
    [
        ("R0 · EUNL halten", &t.halten),
        ("R1 · EUNL nach Regel", &t.regel),
        ("R2 · KI-Auswahl", &t.forschung),
        ("R3 · Kursstärke ohne KI", &t.mechanisch),
    ]
}

fn differenz(wert: Cent, basis: Cent) -> String {
    wert.checked_sub(basis)
        .map_or_else(|| "offen".into(), |w| w.to_string())
}

fn standtext(m: &Messung) -> String {
    let letzte = m.tage.last().map_or_else(
        || "Noch kein vollständiger Tag".to_owned(),
        |t| {
            format!(
                "{} Handelstage bis {}",
                m.tage.len(),
                depot_lage::datum_text(t.tag)
            )
        },
    );
    if let Some((tag, grund)) = &m.offen {
        format!("{letzte} · OFFEN am {tag} · {grund}")
    } else if m.tage.last().is_some_and(|t| !t.rang_vollstaendig) {
        format!("{letzte} · R3 offen wegen fehlender Rangbelege")
    } else {
        letzte
    }
}

fn hinweis(t: &Tag) -> String {
    let rang = if t.rang_vollstaendig {
        ""
    } else {
        " R3 fehlen Rangbelege."
    };
    format!(
        "Vorläufig am {} · Bis zum Tageswechsel können KI-Kosten hinzukommen.{rang}",
        depot_lage::datum_text(t.tag)
    )
}

pub(super) fn html(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> String {
    let Tagesstand {
        fest: m,
        vorlaeufig,
    } = match lesen(daten, stand, jetzt) {
        Ok(m) => m,
        Err(e) => return format!("<p>Papiervergleich offen · {e}</p>"),
    };
    let status = depot_lage::html::maskiere(&standtext(&m));
    let mut s = format!(
        "<h4>Papiervergleich ab {} · {START}</h4><p>{status}</p>",
        depot_lage::datum_text(m.start)
    );
    if let Some(t) = &vorlaeufig {
        let _ = write!(s, "<p>{}</p>", hinweis(t));
    }
    if let Some(t) = vorlaeufig.as_ref().or_else(|| m.tage.last()) {
        s.push_str(
            r#"<table><thead><tr><th>Reihe</th><th class="z">Seit Start</th></tr></thead><tbody>"#,
        );
        for (name, w) in reihen(t) {
            let _ = write!(
                s,
                r#"<tr><th scope="row">{name}</th><td class="z">{}</td></tr>"#,
                differenz(w.netto, START)
            );
        }
        let _ = write!(
            s,
            "</tbody></table><p>R2 gegenüber R0 {}<br>R2 gegenüber R3 {}<br>KI-Kosten {}</p>",
            differenz(t.forschung.netto, t.halten.netto),
            differenz(t.forschung.netto, t.mechanisch.netto),
            t.ki
        );
        s.push_str("<details><summary>Netto, Bargeld und Gebühren</summary>");
        for (name, w) in reihen(t) {
            let _ = write!(
                s,
                "<p><strong>{name}</strong><br>Netto {}<br>Bargeld {}<br>Gebühren {}</p>",
                w.netto, w.bar, w.gebuehren
            );
        }
        s.push_str("</details>");
    }
    let _ = write!(s, "<p>{MODELL}</p>");
    s
}

pub(super) fn bericht(
    daten: &Path,
    stand: &Stand,
    jetzt: Zeitpunkt,
    von: Datum,
    bis: Datum,
) -> String {
    let mut s = String::from("\n## Papiervergleich mit 1.000 €\n\n");
    let Tagesstand {
        fest: m,
        vorlaeufig,
    } = match lesen(daten, stand, jetzt) {
        Ok(m) => m,
        Err(e) => return format!("{s}OFFEN · {e}\n"),
    };
    let im_zeitraum = |t: &&Tag| (von..=bis).contains(&t.tag);
    let heute = vorlaeufig.as_ref().filter(im_zeitraum);
    if let Some(t) = heute {
        let _ = writeln!(s, "{}\n", hinweis(t));
    }
    let tage = m.tage.iter().filter(im_zeitraum).chain(heute);
    let _ = writeln!(s, "Start {} · {}\n\n{MODELL}\n", m.start, standtext(&m));
    s.push_str("| Tag | Reihe | Netto | Seit Start | Bargeld | Gebühren |\n|---|---|---:|---:|---:|---:|\n");
    for t in tage.clone() {
        for (name, w) in reihen(t) {
            let _ = writeln!(
                s,
                "| {} | {name} | {} | {} | {} | {} |",
                t.tag,
                w.netto,
                differenz(w.netto, START),
                w.bar,
                w.gebuehren
            );
        }
    }
    s.push('\n');
    for t in tage {
        let _ = writeln!(
            s,
            "- {} · KI seit Start {} · R2 gegenüber R0 {} · gegenüber R3 {} · {}",
            t.tag,
            t.ki,
            differenz(t.forschung.netto, t.halten.netto),
            differenz(t.forschung.netto, t.mechanisch.netto),
            t.gruende.join(" · ")
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{Journal, KursBeleg};
    use depot_kern::{Herkunft, Isin, Kurs, messlatte::ibkr::LANGFRIST};

    fn tag(t: u8) -> Result<Datum, String> {
        Datum::neu(2026, 12, t).ok_or_else(|| "Datum".into())
    }
    fn zeit(t: u8, h: u8) -> Result<Zeitpunkt, String> {
        Zeitpunkt::frankfurt(tag(t)?, h, 0, 0).ok_or_else(|| "Zeit".into())
    }
    fn kurs(j: &mut Journal, d: u8, cent: i64) -> Result<(), String> {
        let datum = tag(d)?;
        let schluss = Boerse::Xetra.schluss(datum).ok_or("Schluss")?;
        let etf = Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?;
        let k = Kurs::neu(Cent(cent), "EUR", datum, schluss, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        let b = KursBeleg::neu("alphavantage", schluss, b"Kurs", etf, k)?;
        j.belege_kurs(&b).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    fn beleg(j: &mut Journal, d: u8, cent: i64) -> Result<(), String> {
        kurs(j, d, cent)?;
        j.schliesse_ab(tag(d)?, START, &"a".repeat(64))
            .map_err(|e| format!("{e:?}"))
    }

    fn mit_journal(
        lauf: &str,
        probe: impl FnOnce(&Path, &mut Journal) -> Result<(), String>,
    ) -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("m1-{lauf}-{}", std::process::id()));
        fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let pfad = ort.join("journal.txt");
        let pruefung = (|| {
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            probe(&ort, &mut j)
        })();
        fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        pruefung
    }

    #[test]
    fn ein_kurs_ersetzt_auch_nach_mitternacht_keinen_abschluss() -> Result<(), String> {
        mit_journal("mitternacht", |ort, j| {
            ergaenze(ort, j.stand(), zeit(18, 9)?)?;
            let datum = tag(18)?;
            kurs(j, 18, 12_000)?;
            for jetzt in [zeit(18, 19)?, zeit(19, 9)?] {
                ergaenze(ort, j.stand(), jetzt)?;
                let Tagesstand {
                    fest: m,
                    vorlaeufig,
                } = lesen(ort, j.stand(), jetzt)?;
                assert!(vorlaeufig.is_none());
                assert!(
                    m.tage.is_empty(),
                    "{jetzt}: {} Tage ohne Papierabschluss",
                    m.tage.len()
                );
                assert_eq!(m.offen.map(|(d, _)| d), Some(datum));
            }
            Ok(())
        })
    }

    #[test]
    fn spaete_neurokosten_veraendern_keine_feste_zeile() -> Result<(), String> {
        use depot_journal::neurofrage::{NeuroAuftragId, NeuroErgebnis, NeuroRunde};
        use depot_kern::{BeraterId, modelle::BeraterEinstellung};
        mit_journal("neuro", |ort, j| {
            ergaenze(ort, j.stand(), zeit(18, 9)?)?;
            beleg(j, 18, 12_000)?;
            ergaenze(ort, j.stand(), zeit(18, 19)?)?;
            let vorher = fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string())?;
            assert_eq!(vorher, kopf(tag(18)?));
            let wer = BeraterId::Maus;
            let id =
                NeuroAuftragId::neu(&"a".repeat(64), NeuroRunde::Erstfrage).ok_or("Kennung")?;
            let e = j
                .reserviere_neurofrage(&id, wer, tag(18)?, 1, BeraterEinstellung::standard(wer), 1)
                .map_err(|e| format!("{e:?}"))?;
            // Auch nach Mitternacht darf eine bloße Reservierung nicht als Preis zählen.
            let offen = lesen(ort, j.stand(), zeit(19, 0)?)?;
            assert!(offen.fest.tage.is_empty() && offen.vorlaeufig.is_none());
            assert_eq!(
                offen.fest.offen,
                Some((tag(18)?, "KI-Abrechnung offen".into()))
            );
            let nr = e.buchung();
            let rechnung = e.aufruf().abrechnung(12, 3).ok_or("Abrechnung")?;
            assert_eq!(rechnung.kosten(), Cent(1));
            j.belege_neuroergebnis(&NeuroErgebnis::neu(
                id,
                wer,
                nr,
                Err("Testantwort".into()),
                None,
                Some(rechnung),
            ))
            .map_err(|e| format!("{e:?}"))?;
            let abend = zeit(18, 21)?;
            ergaenze(ort, j.stand(), abend)?;
            let m = lesen(ort, j.stand(), abend)?;
            assert!(m.fest.tage.is_empty());
            assert_eq!(m.vorlaeufig.map(|t| t.ki), Some(Cent(1)));
            assert_eq!(
                fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string())?,
                vorher
            );
            for s in [
                html(ort, j.stand(), abend),
                bericht(ort, j.stand(), abend, tag(18)?, tag(18)?),
            ] {
                assert!(s.contains("Vorläufig") && s.contains("999,99 €") && s.contains("0,01 €"));
            }
            for jetzt in [zeit(19, 0)?, zeit(19, 10)?] {
                ergaenze(ort, j.stand(), jetzt)?;
                let m = lesen(ort, j.stand(), jetzt)?;
                assert!(m.vorlaeufig.is_none());
                let [t] = m.fest.tage.as_slice() else {
                    return Err("Ein Tag erwartet".into());
                };
                assert_eq!((t.ki, t.forschung.netto), (Cent(1), Cent(99_999)));
            }
            let nachher = fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string())?;
            assert!(nachher.starts_with(&vorher));
            assert_eq!(nachher.lines().count(), 3);
            Ok(())
        })
    }

    #[test]
    fn feiertag_und_spaeter_start() -> Result<(), String> {
        assert_eq!(starttag(zeit(18, 18)?), Some(tag(21)?));
        assert_eq!(starttag(zeit(25, 10)?), Some(tag(28)?));
        assert_eq!(starttag(zeit(30, 15)?), Datum::neu(2027, 1, 4));
        Ok(())
    }

    #[test]
    fn neustart_luecke_wiederholung_und_abweichender_beleg() -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-m1-{}", std::process::id()));
        fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let probe = (|| -> Result<(), String> {
            let pfad = ort.join("journal.txt");
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            ergaenze(&ort, j.stand(), zeit(18, 9)?)?;
            let aus = ort.join(DATEI);
            let inhalt = || fs::read_to_string(&aus).map_err(|e| e.to_string());
            assert_eq!(inhalt()?, kopf(tag(18)?));
            ergaenze(&ort, j.stand(), zeit(18, 18)?)?;
            assert!(lesen(&ort, j.stand(), zeit(18, 18)?)?.fest.offen.is_some());
            assert_eq!(inhalt()?, kopf(tag(18)?));
            beleg(&mut j, 18, 12_000)?;
            ergaenze(&ort, j.stand(), zeit(18, 19)?)?;
            assert_eq!(inhalt()?, kopf(tag(18)?));
            drop(j);
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            ergaenze(&ort, j.stand(), zeit(18, 20)?)?;
            assert_eq!(inhalt()?, kopf(tag(18)?));
            ergaenze(&ort, j.stand(), zeit(19, 0)?)?;
            let erster = inhalt()?;
            assert_eq!(erster.lines().count(), 3);
            ergaenze(&ort, j.stand(), zeit(20, 21)?)?;
            assert_eq!(inhalt()?, erster);
            beleg(&mut j, 21, 12_100)?;
            // Das Journal hält eine exklusive Dateisperre. Vor dem unabhängigen
            // Bytevergleich den Stand übernehmen und den Journalzugriff beenden.
            let stand = j.stand().clone();
            drop(j);
            let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
            let abend = zeit(21, 19)?;
            ergaenze(&ort, &stand, abend)?;
            assert_eq!(inhalt()?, erster);
            let zwischenstand = lesen(&ort, &stand, abend)?;
            assert_eq!(zwischenstand.fest.tage.len(), 1);
            assert_eq!(zwischenstand.vorlaeufig.map(|t| t.tag), Some(tag(21)?));
            let alt = bericht(&ort, &stand, abend, tag(18)?, tag(18)?);
            assert!(!alt.contains("Vorläufig") && !alt.contains("1.006,02 €"));
            let jetzt = zeit(22, 9)?;
            ergaenze(&ort, &stand, jetzt)?;
            let folge = inhalt()?;
            assert!(folge.starts_with(&erster));
            assert_eq!(folge.lines().count(), 4);
            let anzeige = html(&ort, &stand, jetzt);
            let export = bericht(&ort, &stand, jetzt, tag(18)?, tag(21)?);
            for text in ["R0", "R1", "R2", "R3", "1.006,02 €", "Tiered"] {
                assert!(anzeige.contains(text) && export.contains(text), "{text}");
            }
            assert_eq!(vorher, fs::read(&pfad).map_err(|e| e.to_string())?);
            fs::write(&aus, folge.trim_end()).map_err(|e| e.to_string())?;
            assert_eq!(ergaenze(&ort, &stand, jetzt), Err(BRUCH));
            assert!(lesen(&ort, &stand, jetzt).is_err());
            assert_eq!(inhalt()?, folge.trim_end());
            Ok(())
        })();
        fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        probe
    }
}
