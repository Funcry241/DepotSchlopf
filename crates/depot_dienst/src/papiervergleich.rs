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

mod urteil;

const PRUEFUNG: &str = "Nach 125 Handelstagen prüfen wir den mittleren Unterschied der logarithmischen Tagesrenditen einmalig gegen beide Maßstäbe. Einseitiger Test mit Newey-West-Standardfehler (Lag 5). Die Schwelle t > 1,75 wurde für unabhängige normalverteilte Tageswerte bei nominal 5 % kalibriert. Bei zeitlich abhängigen Renditen können Fehlalarme häufiger sein. Frühabbruch bei e ≥ 20 für einen Nachteil je Vergleich. Keine Freigabe für Echtgeld.";

const DATEI: &str = "papier/vergleich-v1.tsv";
const KOPF: &str = "DepotSchlopf-Papiervergleich-v1";
const FEHLER: &str = "Papiervergleich nicht lesbar";
const BRUCH: &str = "Die gespeicherten Tage stimmen nicht mit den Belegen überein";
const MODELL: &str = "Modell mit ganzen Stücken, Spread und Tiered-Gebühren. Schlusswerte vor Steuern, ohne fiktiven Verkauf. R2 nutzt die gemeinsamen Kaufideen und Limits, R3 die drei stärksten Werte über 20 Tage. Je bis zu drei gleich gewichtete Positionen für fünf Börsentage mit demselben Schutzstopp. Gebuchte Papier-KI-Kosten belasten nur R2.";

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
    let neu = text(&messen(stand, start, jetzt))?;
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

pub(super) fn lesen(
    daten: &Path,
    stand: &Stand,
    jetzt: Zeitpunkt,
) -> Result<Messung, &'static str> {
    let protokoll = File::open(daten.join(DATEI)).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Erster Dienstlauf steht aus"
        } else {
            FEHLER
        }
    })?;
    let alt = lies(&protokoll)?;
    let m = messen(stand, anfang(&alt)?, jetzt);
    if text(&m)? != alt {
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

// Zerlegung des beobachteten Abstands bei denselben Stückzahlen und
// Ausführungspreisen. Keine fiktive Neuanlage ersparter Gebühren.
fn kostenvergleich(t: &Tag) -> Option<String> {
    let netto = t.forschung.netto.checked_sub(t.mechanisch.netto)?;
    let vorteil = t.mechanisch.gebuehren.checked_sub(t.forschung.gebuehren)?;
    let vorher = netto.checked_sub(vorteil)?.checked_add(t.ki)?;
    let gebuehren = match vorteil.cmp(&Cent::NULL) {
        std::cmp::Ordering::Greater => format!("R2 zahlte {vorteil} weniger Ordergebühren"),
        std::cmp::Ordering::Equal => "Beide zahlten gleich hohe Ordergebühren".into(),
        std::cmp::Ordering::Less => {
            let mehr = Cent::NULL.checked_sub(vorteil)?;
            format!("R2 zahlte {mehr} mehr Ordergebühren")
        }
    };
    Some(format!(
        "R2 gegenüber R3 bis {} · Vor Ordergebühren und KI-Kosten {vorher}, einschließlich Spread. {gebuehren}. KI-Kosten für R2 {}. Nettoabstand {netto}.",
        depot_lage::datum_text(t.tag),
        t.ki
    ))
}

fn standtext(m: &Messung) -> String {
    let letzte = m.tage.last().map_or_else(
        || "Noch kein vollständiger Tag".to_owned(),
        |t| {
            format!(
                "{} {} bis {}",
                m.tage.len(),
                if m.tage.len() == 1 {
                    "Handelstag"
                } else {
                    "Handelstage"
                },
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

pub(super) fn html(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> String {
    let m = match lesen(daten, stand, jetzt) {
        Ok(m) => m,
        Err(e) => return format!("<p>Papiervergleich offen · {e}</p>"),
    };
    let status = depot_lage::html::maskiere(&standtext(&m));
    let mut s = format!(
        "<h4>Papiervergleich ab {} · {START}</h4><p>{status}</p>",
        depot_lage::datum_text(m.start)
    );
    if let Some(t) = m.tage.last() {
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
    let (urteil, kosten) = urteil::auswertung(&m);
    let _ = write!(
        s,
        "<h4>KI-Mehrwert</h4><p>{}</p>",
        depot_lage::html::maskiere(&urteil)
    );
    if let Some(text) = kosten {
        let _ = write!(
            s,
            "<details><summary>Wie viel erklären die Kosten?</summary><p>{}</p></details>",
            depot_lage::html::maskiere(&text)
        );
    }
    let _ = write!(
        s,
        "<details><summary>Berechnung und Prüfverfahren</summary><p>{PRUEFUNG}</p><p>{MODELL}</p></details>"
    );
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
    let m = match lesen(daten, stand, jetzt) {
        Ok(m) => m,
        Err(e) => return format!("{s}OFFEN · {e}\n"),
    };
    let _ = writeln!(s, "Start {} · {}\n\n{MODELL}\n", m.start, standtext(&m));
    let (urteil, kosten) = urteil::auswertung(&m);
    let _ = writeln!(s, "{urteil}\n");
    if let Some(text) = kosten {
        let _ = writeln!(s, "{text}\n");
    }
    let _ = writeln!(s, "{PRUEFUNG}\n");
    s.push_str("| Tag | Reihe | Netto | Seit Start | Bargeld | Gebühren |\n|---|---|---:|---:|---:|---:|\n");
    for t in m.tage.iter().filter(|t| (von..=bis).contains(&t.tag)) {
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
    for t in m.tage.iter().filter(|t| (von..=bis).contains(&t.tag)) {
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
    fn beleg(j: &mut Journal, d: u8, cent: i64) -> Result<(), String> {
        let datum = tag(d)?;
        let schluss = Boerse::Xetra.schluss(datum).ok_or("Schluss")?;
        let etf = Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?;
        let k = Kurs::neu(Cent(cent), "EUR", datum, schluss, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        let b = KursBeleg::neu("alphavantage", schluss, b"Kurs", etf, k)?;
        j.belege_kurs(&b).map_err(|e| format!("{e:?}"))?;
        j.schliesse_ab(datum, START, &"a".repeat(64))
            .map_err(|e| format!("{e:?}"))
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
            assert!(lesen(&ort, j.stand(), zeit(18, 18)?)?.offen.is_some());
            assert_eq!(inhalt()?, kopf(tag(18)?));
            beleg(&mut j, 18, 12_000)?;
            ergaenze(&ort, j.stand(), zeit(18, 19)?)?;
            let erster = inhalt()?;
            assert_eq!(erster.lines().count(), 3);
            drop(j);
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            ergaenze(&ort, j.stand(), zeit(18, 20)?)?;
            ergaenze(&ort, j.stand(), zeit(20, 21)?)?;
            assert_eq!(inhalt()?, erster);
            beleg(&mut j, 21, 12_100)?;
            // Das Journal hält eine exklusive Dateisperre. Vor dem unabhängigen
            // Bytevergleich den Stand übernehmen und den Journalzugriff beenden.
            let stand = j.stand().clone();
            drop(j);
            let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
            let jetzt = zeit(21, 19)?;
            ergaenze(&ort, &stand, jetzt)?;
            let folge = inhalt()?;
            assert!(folge.starts_with(&erster));
            assert_eq!(folge.lines().count(), 4);
            let anzeige = html(&ort, &stand, jetzt);
            let export = bericht(&ort, &stand, jetzt, tag(18)?, tag(21)?);
            for text in [
                "R0",
                "R1",
                "R2",
                "R3",
                "1.006,02 €",
                "Tiered",
                "Hauptprüfung offen",
                "2/125 Handelstage",
                "Newey-West",
            ] {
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

    #[test]
    fn weniger_gebuehren_koennen_einen_rueckstand_umkehren() -> Result<(), String> {
        let wert = |netto, kosten| Wert {
            netto: Cent(netto),
            bar: Cent::NULL,
            gebuehren: Cent(kosten),
        };
        let mut t = Tag {
            tag: tag(18)?,
            halten: wert(100_000, 150),
            regel: wert(100_000, 150),
            forschung: wert(94_489, 5_250),
            mechanisch: wert(84_119, 15_750),
            ki: Cent(18),
            gruende: Vec::new(),
            rang_vollstaendig: true,
        };
        let text = kostenvergleich(&t).ok_or("Vergleich")?;
        assert!(text.contains("KI-Kosten -1,12 €") && text.contains("105,00 € weniger"));
        assert!(text.contains("Nettoabstand 103,70 €"));
        std::mem::swap(&mut t.forschung, &mut t.mechanisch);
        t.ki = Cent::NULL;
        let text = kostenvergleich(&t).ok_or("Gegenrichtung")?;
        assert!(text.contains("105,00 € mehr") && text.contains("Nettoabstand -103,70 €"));
        Ok(())
    }

    #[test]
    fn erst_abgerechnete_papierkosten_in_r2_ohne_getrennte_simulation() -> Result<(), String> {
        use depot_journal::KiZweck;
        use depot_kern::BeraterId;

        let ort = std::env::temp_dir().join(format!("depot-m2-kosten-{}", std::process::id()));
        fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let probe = (|| -> Result<(), String> {
            let pfad = ort.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
            let tag = tag(18)?;
            let jetzt = zeit(18, 19)?;
            ergaenze(&ort, j.stand(), zeit(18, 9)?)?;
            let beratung = j
                .reserviere_fuer(BeraterId::Maus, tag, 1, KiZweck::Erstmeinung)
                .map_err(|e| format!("{e:?}"))?;
            let aufwand = beratung.abrechnung(110, 40).ok_or("Beratung")?;
            let simulation = j
                .reserviere_fuer(BeraterId::Dachs, tag, 1, KiZweck::Simulation)
                .map_err(|e| format!("{e:?}"))?
                .abrechnung(110, 40)
                .ok_or("Simulation")?;
            assert!(aufwand.kosten() > Cent::NULL && simulation.kosten() > Cent::NULL);
            j.rechne_ki_ab(&simulation).map_err(fehler)?;
            beleg(&mut j, 18, 12_000)?;
            ergaenze(&ort, j.stand(), jetzt)?;
            let offen = lesen(&ort, j.stand(), jetzt)?;
            assert!(offen.tage.is_empty());
            assert_eq!(offen.offen, Some((tag, "KI-Abrechnung offen".into())));
            j.rechne_ki_ab(&aufwand).map_err(fehler)?;
            ergaenze(&ort, j.stand(), jetzt)?;
            let messung = lesen(&ort, j.stand(), jetzt)?;
            let erster = messung.tage.first().ok_or("Abrechnung fehlt")?;
            assert_eq!(erster.ki, aufwand.kosten());
            assert_eq!(erster.forschung.netto.checked_add(erster.ki), Some(START));
            assert_eq!(erster.mechanisch.netto, START);
            let (text, kosten) = urteil::auswertung(&messung);
            assert!(text.contains("R2 Verlust") && text.contains("Hauptprüfung offen"));
            let kosten = kosten.ok_or("Kostenvergleich fehlt")?;
            assert!(kosten.contains("KI-Kosten 0,00 €") && kosten.contains("gleich hohe"));
            for zeile in [text, kosten] {
                assert!(html(&ort, j.stand(), jetzt).contains(&zeile));
                assert!(bericht(&ort, j.stand(), jetzt, tag, tag).contains(&zeile));
            }
            Ok(())
        })();
        fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        probe
    }
}
