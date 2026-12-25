//! B1 ist eine nachgelagerte Diagnose. Ein gemeinsamer Verkauf ist kein zusätzlicher R2-Fall.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use depot_journal::{Art, AuftragsLage, Stand};
use depot_kern::{Cent, Datum, Isin, Zeitpunkt};
use depot_lage::{
    ausfuehrung::Richtung,
    kandidatenschatten::verkauf::{Fenster, TAGE, Verkauf, auswertung},
    papiervergleich::{Messung, Steuerbeleg, messpaket::Tafel},
};

use super::{Zeitraum, datum, grund, topf, zuordnung};
use crate::analyse::{geld, prozent};

mod folgekauf;

#[derive(Default)]
struct Faelle {
    daten: Vec<Verkauf>,
    quelle: Vec<(&'static str, &'static str)>,
    unklar: usize,
}

impl Faelle {
    fn erfasse(&mut self, quelle: &'static str, art: &'static str, v: Option<Verkauf>) {
        if let Some(v) = v {
            self.daten.push(v);
            self.quelle.push((quelle, art));
        } else {
            self.unklar = self.unklar.saturating_add(1);
        }
    }
}

fn ausgefuehrt(a: &AuftragsLage, tag: Datum) -> Option<Verkauf> {
    let (stueck, netto) = a
        .ausfuehrungen
        .iter()
        .try_fold((0_u64, Cent::NULL), |(n, bar), f| {
            let betrag = f.kurs.mal_stueck(f.stueck)?.checked_sub(f.gebuehr)?;
            Some((n.checked_add(f.stueck)?, bar.checked_add(betrag)?))
        })?;
    Some(Verkauf {
        tag,
        isin: a.beleg.isin.clone(),
        stueck,
        netto,
    })
}

fn papier(stand: &Stand, fristen: &BTreeMap<u64, &'static str>, zeit: Zeitraum) -> Faelle {
    let mut faelle = Faelle::default();
    for a in stand.auftraege() {
        let b = &a.beleg;
        if b.richtung != Richtung::Verkauf || a.zustand.offen() || a.ausfuehrungen.is_empty() {
            continue;
        }
        let Some((tag, eindeutig)) = datum(a) else {
            continue;
        };
        if (zeit.von..=zeit.bis).contains(&tag) {
            faelle.erfasse(
                topf(b.topf),
                grund(b.anlass, fristen.get(&b.nr).copied()),
                if eindeutig { ausgefuehrt(a, tag) } else { None },
            );
        }
    }
    faelle
}

fn r2(m: &Messung) -> Faelle {
    let mut bestand = BTreeMap::<&Isin, Option<u64>>::new();
    let mut faelle = Faelle::default();
    for t in &m.tage {
        let mut gruende = t
            .gruende
            .iter()
            .filter(|s| s.starts_with("R2 ") && (s.contains(" Frist −") || s.contains(" Stopp −")));
        for beleg in &t.forschung.steuerbelege {
            match beleg {
                Steuerbeleg::Fondsschluss(..) => {}
                Steuerbeleg::Kauf(_, id, n, ..) => {
                    let menge = bestand.entry(id).or_insert(Some(0));
                    *menge = menge.and_then(|alt| alt.checked_add(*n));
                }
                Steuerbeleg::Verkauf(tag, id, netto) => {
                    let n = bestand.remove(id).flatten();
                    let grund = gruende.next();
                    let art = match (grund, n) {
                        (Some(s), Some(n)) if s.starts_with(&format!("R2 {id} Frist −{n} zu ")) => {
                            "Frist"
                        }
                        (Some(s), Some(n)) if s.starts_with(&format!("R2 {id} Stopp −{n} zu ")) => {
                            "Stopp"
                        }
                        _ => {
                            faelle.unklar = faelle.unklar.saturating_add(1);
                            continue;
                        }
                    };
                    faelle.erfasse(
                        "R2",
                        art,
                        n.map(|stueck| Verkauf {
                            tag: *tag,
                            isin: id.clone(),
                            stueck,
                            netto: *netto,
                        }),
                    );
                }
            }
        }
    }
    faelle
}

fn mittel(werte: &[i64]) -> Option<i64> {
    let summe = werte
        .iter()
        .try_fold(0_i128, |s, x| s.checked_add(i128::from(*x)))?;
    i64::try_from(summe.checked_div(i128::try_from(werte.len()).ok()?)?).ok()
}

fn lage(werte: &mut [i64]) -> Option<(i64, i64)> {
    werte.sort_unstable();
    let n = werte.len();
    let rand = n / 20;
    let mitte = werte.get(n.checked_sub(1)?.checked_div(2)?..=n / 2)?;
    Some((
        mittel(mitte)?,
        mittel(werte.get(rand..n.checked_sub(rand)?)?)?,
    ))
}

#[derive(Default)]
struct Bilanz {
    bar: Vec<i64>,
    etf: Vec<i64>,
    offen: usize,
    bar_luecken: usize,
    etf_luecken: usize,
    tage: BTreeSet<Datum>,
    bloecke: BTreeMap<Datum, Datum>,
}

impl Bilanz {
    fn zaehle(&mut self, v: &Verkauf, f: Fenster) {
        match f {
            Fenster::Offen => self.offen = self.offen.saturating_add(1),
            Fenster::Fertig { bis, bar, eunl, .. } => {
                if let Some(bp) = bar.in_bp_von(v.netto) {
                    self.bar.push(bp);
                } else {
                    self.bar_luecken = self.bar_luecken.saturating_add(1);
                }
                if let Some(bp) = eunl.and_then(|c| c.in_bp_von(v.netto)) {
                    self.etf.push(bp);
                    self.tage.insert(v.tag);
                    self.bloecke
                        .entry(bis)
                        .and_modify(|start| *start = (*start).max(v.tag))
                        .or_insert(v.tag);
                } else {
                    self.etf_luecken = self.etf_luecken.saturating_add(1);
                }
            }
            Fenster::Luecke => {
                self.bar_luecken = self.bar_luecken.saturating_add(1);
                self.etf_luecken = self.etf_luecken.saturating_add(1);
            }
        }
    }

    fn zeile(&mut self, h: u8) -> String {
        let mut ende = None;
        let bloecke = self
            .bloecke
            .iter()
            .filter(|(bis, von)| {
                if ende.is_some_and(|tag| tag >= **von) {
                    return false;
                }
                ende = Some(**bis);
                true
            })
            .count();
        let paar = |werte: &mut [i64]| {
            lage(werte).map_or_else(
                || "–".to_owned(),
                |(median, m)| format!("{} / {}", prozent(Some(median)), prozent(Some(m))),
            )
        };
        format!(
            "+{h} · EUNL {} (n={}, {} Tage, {bloecke} getrennte Fenster) · Bar {} (n={}) · offen {} · Lücken EUNL {} / Bar {}",
            paar(&mut self.etf),
            self.etf.len(),
            self.tage.len(),
            paar(&mut self.bar),
            self.bar.len(),
            self.offen,
            self.etf_luecken,
            self.bar_luecken
        )
    }
}

const METHODE: &str = "Verkaufswert = Verkauf mit EUNL oder Bargeld minus Weiterhalten. Positiv spricht für den Verkauf. Median / um je 5 % getrimmtes Mittel in % des Erlöses nach Gebühren. Hauptfenster 20 Handelstage. Nur beschreibend, überlappende Fälle sind abhängig.";
const DETAILS: &str = "EUNL zum Xetra-Schluss am Papier-Valutatag, ganze Stücke plus Restgeld. Beide Anlagen zum Zielschluss liquidiert, mit Modellspread und Gebühren, vor Steuern. Bereits angefallene KI-Kosten sind beiden Alternativen gemeinsam. Kein Ersatzkurs. Lücken zählen je Vergleich getrennt. Nicht finanzierbare EUNL-Käufe betreffen nur EUNL. Getrennte Fenster überschneiden sich zeitlich nicht.";

fn detail(f: Fenster, schutz: bool) -> String {
    match f {
        Fenster::Offen => "offen".into(),
        Fenster::Luecke => "Lücke".into(),
        Fenster::Fertig {
            bar,
            eunl,
            vermiedener_verlust,
            ..
        } => {
            let mut s = format!("{} / {bar}", geld(eunl));
            if schutz {
                let _ = write!(s, " · Schutz {}", geld(vermiedener_verlust));
            }
            s
        }
    }
}

fn zeilen(
    stand: &Stand,
    jetzt: Zeitpunkt,
    faelle: &Faelle,
    ab: Option<Datum>,
    mut tafel: Option<(&mut Tafel, Datum)>,
) -> (String, String) {
    let mut gesamt = TAGE.map(|_| Bilanz::default());
    let mut gruppen = BTreeMap::<_, Bilanz>::new();
    let mut tabelle = String::new();
    let fenster = auswertung(stand, jetzt, &faelle.daten);
    for ((v, &(quelle, art)), werte) in faelle.daten.iter().zip(&faelle.quelle).zip(fenster) {
        let lang = ab.is_some_and(|von| v.tag >= von);
        let schutz = matches!(art, "Stopp" | "Notbremse");
        if lang {
            let _ = write!(
                tabelle,
                "| {} | {quelle} | {} | {art} | {} |",
                v.tag, v.isin, v.netto
            );
        }
        for ((h, bilanz), wert) in TAGE.into_iter().zip(&mut gesamt).zip(werte) {
            bilanz.zaehle(v, wert);
            if h == 20 {
                if let Some((t, grenze)) = tafel.as_mut()
                    && let Fenster::Fertig {
                        bis,
                        eunl: Some(delta),
                        ..
                    } = wert
                    && bis <= *grenze
                    && let Some(bp) = delta.in_bp_von(v.netto)
                {
                    t.verkauf(v.tag, bis, bp);
                }
                gruppen.entry(art).or_default().zaehle(v, wert);
            }
            if lang {
                let _ = write!(tabelle, " {} |", detail(wert, schutz));
            }
        }
        if lang {
            tabelle.push('\n');
        }
    }
    let mut kurz = format!(
        "Eindeutige Verkäufe {} · nicht zuordenbar {}.\n",
        faelle.daten.len(),
        faelle.unklar
    );
    if !faelle.daten.is_empty() {
        if gesamt.get(1).is_some_and(|b| b.etf.len() < 60) {
            kurz.push_str(
                "Unter 60 abgeschlossenen EUNL-Vergleichen über 20 Tage. Früher Zwischenstand.\n",
            );
        }
        for (h, b) in TAGE.into_iter().zip(&mut gesamt) {
            let _ = writeln!(kurz, "{}", b.zeile(h));
        }
        for (art, mut b) in gruppen {
            let _ = writeln!(kurz, "{art} · {}", b.zeile(20));
        }
    }
    (kurz, tabelle)
}

fn export(
    stand: &Stand,
    jetzt: Zeitpunkt,
    faelle: &Faelle,
    von: Datum,
    name: &str,
    tafel: Option<(&mut Tafel, Datum)>,
) -> String {
    let (kurz, tabelle) = zeilen(stand, jetzt, faelle, Some(von), tafel);
    let mut s = format!(
        "\n## B1 · {name}\n\n{METHODE}\n\n{DETAILS}\n\n{}\n",
        kurz.replace('\n', "\n\n")
    );
    if !tabelle.is_empty() {
        s.push_str("Je Fenster in Euro, EUNL / Bar jeweils gegen Halten. Schutz zeigt den durch Bargeld vermiedenen größten Verlust zum Tagesschluss ab Verkauf.\n\n| Tag | Reihe | ISIN | Grund | Erlös nach Gebühren | +5 | +20 | +60 |\n|---|---|---|---|---|---|---|---|\n");
        s.push_str(&tabelle);
    }
    s
}

pub(super) fn papierbericht(
    stand: &Stand,
    eintraege: &[(Art, String)],
    fristen: &BTreeMap<u64, &'static str>,
    zeit: Zeitraum,
    jetzt: Zeitpunkt,
) -> String {
    export(
        stand,
        jetzt,
        &papier(stand, fristen, zeit),
        zeit.von,
        "Papierverkäufe im Zeitraum, Kursstand beim Export",
        None,
    ) + &folgekauf::bericht(stand, eintraege, zeit)
}

pub(crate) fn forschung(
    stand: &Stand,
    m: &Messung,
    von: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
    tafel: &mut Tafel,
) -> String {
    let Some(ende) = Zeitpunkt::frankfurt(bis, 23, 59, 59) else {
        return String::new();
    };
    export(
        stand,
        jetzt.min(ende),
        &r2(m),
        von,
        "R2 seit v3 bis Berichtsende · Einzelverkäufe im Zeitraum",
        m.tage.last().map(|t| (tafel, t.tag)),
    )
}

pub(crate) fn html(
    stand: &Stand,
    eintraege: &[(Art, String)],
    jetzt: Zeitpunkt,
    m: Option<(&Messung, &mut Tafel)>,
) -> String {
    let Some(bis) = jetzt.frankfurt_tag() else {
        return String::new();
    };
    let von = stand
        .auftraege()
        .iter()
        .filter_map(|a| datum(a).map(|d| d.0))
        .min()
        .unwrap_or(bis);
    let faelle = papier(stand, &zuordnung(stand, eintraege), Zeitraum { von, bis });
    let mut s =
        format!("<details><summary>Verkauf oder Weiterhalten? · B1</summary><p>{METHODE}</p>");
    let mut abschnitt = |name: &str, f: &Faelle, tafel: Option<(&mut Tafel, Datum)>| {
        let (kurz, _) = zeilen(stand, jetzt, f, None, tafel);
        let _ = write!(s, "<h5>{name}</h5>");
        for t in kurz.lines() {
            let _ = write!(s, "<p>{}</p>", depot_lage::html::maskiere(t));
        }
    };
    abschnitt("Papierdepot seit Beginn", &faelle, None);
    if let Some((m, t)) = m {
        abschnitt(
            "R2 seit Beginn von v3",
            &r2(m),
            m.tage.last().map(|tag| (t, tag.tag)),
        );
    }
    let _ = write!(s, "<p>{DETAILS}</p></details>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_lage::papiervergleich::{Tag, Wert};

    #[test]
    fn teilausfuehrungen_zaehlen_mit_gebuehr_je_fuellung() -> Result<(), String> {
        use depot_journal::{AuftragsBeleg, AuftragsZustand, Ausfuehrung};
        use depot_kern::TopfId;
        use depot_lage::ausfuehrung::Anlass;
        let tag = Datum::neu(2030, 1, 11).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let kurszeit = depot_kern::Boerse::Xetra.schluss(tag);
        let a = AuftragsLage {
            beleg: AuftragsBeleg {
                nr: 1,
                topf: TopfId::A,
                isin,
                richtung: Richtung::Verkauf,
                stueck: 5,
                limit: Cent(9_000),
                anlass: Anlass::Stopp,
                stopp_bp: None,
                nach: vec![],
            },
            zustand: AuftragsZustand::Storniert,
            versand: None,
            frist: kurszeit,
            ausfuehrungen: vec![
                Ausfuehrung {
                    stueck: 2,
                    kurs: Cent(10_000),
                    gebuehr: Cent(150),
                    kurszeit,
                },
                Ausfuehrung {
                    stueck: 1,
                    kurs: Cent(10_001),
                    gebuehr: Cent(20),
                    kurszeit,
                },
            ],
        };
        assert_eq!(datum(&a), Some((tag, true)));
        let v = ausgefuehrt(&a, tag).ok_or("Verkauf")?;
        assert_eq!((v.stueck, v.netto), (3, Cent(29_831)));
        Ok(())
    }

    #[test]
    fn ausreisser_und_gleiche_tage() -> Result<(), String> {
        assert_eq!(lage(&mut []), None);
        assert_eq!(lage(&mut [-40, 10, 30, 40]), Some((20, 10)));
        let mut werte = vec![50; 18];
        werte.extend([-5_000, 20_000]);
        assert_eq!(lage(&mut werte), Some((50, 50)));
        let tag = Datum::neu(2030, 1, 11).ok_or("Tag")?;
        let bis = tag.plus_tage(28).ok_or("Ziel")?;
        let v = Verkauf {
            tag,
            isin: Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?,
            stueck: 10,
            netto: Cent(50_000),
        };
        let mut b = Bilanz::default();
        for _ in 0..2 {
            b.zaehle(
                &v,
                Fenster::Fertig {
                    bis,
                    bar: Cent(-50),
                    eunl: Some(Cent(100)),
                    vermiedener_verlust: None,
                },
            );
        }
        b.zaehle(&v, Fenster::Offen);
        b.zaehle(&v, Fenster::Luecke);
        assert_eq!(
            (b.etf.len(), b.tage.len(), b.offen, b.etf_luecken),
            (2, 1, 1, 1)
        );
        assert_eq!(b.bloecke.len(), 1);
        assert_eq!(b.bar_luecken, 1);
        b.zaehle(
            &v,
            Fenster::Fertig {
                bis,
                bar: Cent(i64::MAX),
                eunl: Some(Cent(100)),
                vermiedener_verlust: None,
            },
        );
        assert_eq!(
            (b.bar.len(), b.etf.len(), b.bar_luecken, b.etf_luecken),
            (2, 3, 2, 1)
        );
        assert!(b.zeile(20).contains("Lücken EUNL 1 / Bar 2"));
        b.zaehle(
            &v,
            Fenster::Fertig {
                bis,
                bar: Cent(50),
                eunl: None,
                vermiedener_verlust: None,
            },
        );
        assert_eq!(
            (b.bar.len(), b.etf.len(), b.bar_luecken, b.etf_luecken),
            (3, 3, 2, 2)
        );
        Ok(())
    }

    #[test]
    fn r2_liest_belege_ohne_die_messung_zu_aendern() -> Result<(), String> {
        let start = Datum::neu(2030, 1, 11).ok_or("Start")?;
        let tag = start.plus_tage(7).ok_or("Verkauf")?;
        let id = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let leer = Wert {
            steuerbelege: vec![],
            netto: Cent::NULL,
            nach_verkauf: None,
            bar: Cent::NULL,
            gebuehren: Cent::NULL,
        };
        let mut t = Tag {
            tag: start,
            halten: leer.clone(),
            regel: leer.clone(),
            forschung: leer.clone(),
            mechanisch: leer,
            ki: Cent::NULL,
            gruende: vec![],
            rang_vollstaendig: true,
        };
        t.forschung.steuerbelege.push(Steuerbeleg::Kauf(
            start,
            id.clone(),
            4,
            Cent(40_000),
            Cent(150),
        ));
        let mut ende = t.clone();
        ende.tag = tag;
        ende.forschung.steuerbelege = vec![Steuerbeleg::Verkauf(tag, id.clone(), Cent(39_850))];
        ende.gruende.push(format!("R2 {id} Frist −4 zu 100,00 €"));
        let m = Messung {
            start,
            tage: vec![t, ende],
            offen: None,
        };
        let vorher = m.tage.clone();
        let f = r2(&m);
        assert_eq!(f.quelle, vec![("R2", "Frist")]);
        let v = f.daten.first().ok_or("Fall")?;
        assert_eq!((v.tag, v.stueck, v.netto), (tag, 4, Cent(39_850)));
        let jetzt = Zeitpunkt::frankfurt(tag, 20, 0, 0).ok_or("Uhr")?;
        let stand = Stand::default();
        assert!(
            html(&stand, &[], jetzt, Some((&m, &mut Tafel::default())))
                .contains("R2 seit Beginn von v3")
        );
        assert!(
            forschung(&stand, &m, tag, tag, jetzt, &mut Tafel::default())
                .contains("| R2 | DE0007164600 | Frist |")
        );
        assert_eq!(m.tage, vorher);
        let mut m = m;
        let kauf = |n| Steuerbeleg::Kauf(start, id.clone(), n, Cent(20_000), Cent(150));
        let belege = &mut m.tage.first_mut().ok_or("Tag")?.forschung.steuerbelege;
        *belege = vec![kauf(1), kauf(3)];
        assert_eq!(r2(&m).daten.first().ok_or("Zukauf")?.stueck, 4);
        for n in [2, u64::MAX] {
            m.tage.first_mut().ok_or("Tag")?.forschung.steuerbelege =
                vec![kauf(n), kauf(3), kauf(4)];
            let f = r2(&m);
            assert!(f.daten.is_empty() && f.unklar == 1);
        }
        Ok(())
    }
}
