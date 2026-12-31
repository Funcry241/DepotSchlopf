//! Ein vorab festes Fenster einschließlich der Einstiegskosten. Keine rollende
//! Neuwahl des Starttags. Der vorläufige Befund ist vom Haupturteil getrennt.
//! Blockprobe ohne Depotdaten, Saat 6762026, 125 Tage je Pfad. In 66 von
//! 10 000 Pfaden (0,66 %) lagen beide e-Werte früh gleichzeitig bei ≥ 40,
//! vor dem Risikostopp, ohne die zusätzlichen Gewinnbedingungen.
//! Fünferblöcke mit gemeinsamer Schwankungsstärke, siehe frueh::tests.
//! Die bedingte Nullhypothese betrifft den relativen Wachstumsfaktor,
//! nicht den mittleren Log-Ertrag und nicht die Summe aller Prüfungen.
//!
//! Newey und West (1987), Bartlett-Gewichte, Lag 5, doi:10.2307/1913610.
//! Das nominale Niveau ist keine Garantie für beliebige abhängige Renditen.
//! Kalibrierung ohne Depotdaten: NumPy 2.3.5, default_rng(1366), 100 Blöcke
//! standard_normal((10000, 125)), je Zeile t mit untenstehender Formel.
//! Das empirische 95-%-Quantil 1,737624 wird auf das nächste 0,05 aufgerundet.
//! Die Tests verwenden davon unabhängige Reihen.
use depot_kern::{Cent, Datum};
use depot_lage::papiervergleich::{Messung, START};

mod frueh;

const N: usize = 125;
const LAG: usize = 5;
const GRENZE_MIKRO: i128 = 1_750_000;
use crate::bewaehrungstor::{Prozess, SKALA, STOPP};

// ln(w) = k ln(2) + 2 atanh((w - 2^k)/(w + 2^k)). Das Argument liegt
// zwischen 0 und 1/3. Erst nach der Reihe von Piko- auf Nanoeinheiten runden.
fn logarithmus(wert: Cent) -> Option<i128> {
    const PIKO: i128 = 1_000_000_000_000;
    let w = i128::from(wert.0);
    let k = w.checked_ilog2()?;
    let potenz = 1_i128.checked_shl(k)?;
    let x = w
        .checked_sub(potenz)?
        .checked_mul(PIKO)?
        .checked_div(w.checked_add(potenz)?)?;
    let quadrat = x.checked_mul(x)?.checked_div(PIKO)?;
    let mut term = x;
    let mut summe = 0_i128;
    for nenner in (1..=25).step_by(2) {
        summe = summe.checked_add(term.checked_div(nenner)?)?;
        term = term.checked_mul(quadrat)?.checked_div(PIKO)?;
    }
    i128::from(k)
        .checked_mul(693_147_180_560)?
        .checked_add(summe.checked_mul(2)?)?
        .checked_add(500)?
        .checked_div(1_000)
}

// t = Summe(d) / sqrt(S), S ist die gewichtete Summe der zentrierten
// Kreuzprodukte. Die Faktoren n in z und 6 in der Gewichtung werden erst
// nach dem Summieren aufgehoben. Ohne positive Varianz kein Beleg.
fn newey_west(d: &[i128]) -> Option<i128> {
    if d.len() != N {
        return None;
    }
    let n = i128::try_from(N).ok()?;
    let summe = d.iter().copied().try_fold(0_i128, i128::checked_add)?;
    let z = d
        .iter()
        .map(|x| x.checked_mul(n)?.checked_sub(summe))
        .collect::<Option<Vec<_>>>()?;
    let mut s = 0_i128;
    for lag in 0..=LAG {
        let produkt = z
            .iter()
            .zip(z.iter().skip(lag))
            .try_fold(0_i128, |v, (x, y)| v.checked_add(x.checked_mul(*y)?))?;
        let gewicht = if lag == 0 {
            6
        } else {
            6_i128
                .checked_sub(i128::try_from(lag).ok()?)?
                .checked_mul(2)?
        };
        s = s.checked_add(produkt.checked_mul(gewicht)?)?;
    }
    let radikand = s.checked_mul(6)?;
    let unten = radikand.checked_isqrt()?;
    // Den Standardfehler nach oben runden. Abschneiden würde den Test erleichtern.
    let wurzel = if unten.checked_mul(unten)? == radikand {
        unten
    } else {
        unten.checked_add(1)?
    };
    summe
        .checked_mul(n)?
        .checked_mul(6_000_000)?
        .checked_div(wurzel)
}

#[derive(Debug, Default)]
struct Paar {
    vorteil: Prozess,
    nachteil: Prozess,
    differenzen: Vec<i128>,
}

impl Paar {
    fn buche(&mut self, alt: (Cent, Cent), neu: (Cent, Cent)) -> Option<()> {
        let (s0, m0) = alt;
        let (s1, m1) = neu;
        let a = i128::from(s1.0).checked_mul(i128::from(m0.0))?;
        let b = i128::from(m1.0).checked_mul(i128::from(s0.0))?;
        self.vorteil.fortsetzen(a, b)?;
        self.nachteil.fortsetzen(b, a)?;
        let strategie = logarithmus(s1)?.checked_sub(logarithmus(s0)?)?;
        let massstab = logarithmus(m1)?.checked_sub(logarithmus(m0)?)?;
        self.differenzen.push(strategie.checked_sub(massstab)?);
        Some(())
    }

    fn beurteile(&self, vollstaendig: bool, abbruch: bool) -> Befund {
        if !vollstaendig {
            return Befund::Luecke;
        }
        if self.nachteil.e >= STOPP {
            return Befund::Nachteil;
        }
        if abbruch || self.differenzen.len() < N {
            return Befund::Offen;
        }
        match newey_west(&self.differenzen) {
            Some(t) if t > GRENZE_MIKRO => Befund::Mehrwert,
            Some(_) => Befund::NichtBelegt,
            None => Befund::KeineStreuung,
        }
    }

    fn beschreibung(&self, name: &str, befund: Befund) -> String {
        if befund == Befund::Luecke {
            return format!("{name} · Rangbelege fehlen");
        }
        let text = match befund {
            Befund::Nachteil => "Risikoschwelle erreicht",
            Befund::Mehrwert => "Mehrwert belegt",
            Befund::NichtBelegt => "Mehrwert nicht belegt",
            Befund::KeineStreuung => "nicht belegt, Streuung nicht bestimmbar",
            Befund::Offen | Befund::Luecke => "offen",
        };
        let statistik = if matches!(befund, Befund::Mehrwert | Befund::NichtBelegt) {
            newey_west(&self.differenzen).map_or_else(String::new, |t| {
                let vorzeichen = if t < 0 { "−" } else { "" };
                let betrag = t.unsigned_abs();
                format!(
                    " · t = {vorzeichen}{},{:06}",
                    betrag.div_euclid(1_000_000),
                    betrag.rem_euclid(1_000_000)
                )
            })
        } else {
            String::new()
        };
        format!(
            "{name} · {text}{statistik} · e Vorteil {} / Nachteil {} · {}",
            dezimal(self.vorteil.e),
            dezimal(self.nachteil.e),
            reichweite(&self.vorteil, &self.nachteil, self.differenzen.len())
        )
    }
}

// Die Marke 20 ist nur in Richtung Nachteil ein Risikostopp.
fn reichweite(vorteil: &Prozess, nachteil: &Prozess, n: usize) -> String {
    let tage = i128::try_from(n).unwrap_or(i128::MAX);
    if nachteil.e >= STOPP {
        return "Nachteil · e = 20 erreicht".into();
    }
    if vorteil.e >= STOPP {
        return "Vorteil · e = 20 erreicht".into();
    }
    if tage < 2 {
        return "e = 20 · zu wenige Tage".into();
    }
    [("Vorteil", vorteil), ("Nachteil", nachteil)]
        .into_iter()
        .filter_map(|(name, p)| Some((p.schritte_bis_stopp(tage)?, name)))
        .filter(|(t, _)| *t > tage && *t <= 9999)
        .min()
        .map_or_else(
            || "e = 20 bei gleichem Verlauf nicht in Sicht".into(),
            |(t, name)| format!("{name} · e = 20 bei gleichem Verlauf etwa an Tag {t}"),
        )
}

fn dezimal(e: i128) -> String {
    format!(
        "{},{:03}",
        e.div_euclid(SKALA),
        e.rem_euclid(SKALA).div_euclid(1_000_000)
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Befund {
    Offen,
    Luecke,
    Mehrwert,
    NichtBelegt,
    Nachteil,
    KeineStreuung,
}

#[derive(Debug)]
struct Probe {
    frueh: frueh::Verlauf,
    etf: Paar,
    rang: Paar,
    vollstaendig: bool,
    letzte: Datum,
    netto: Cent,
}

impl Probe {
    fn aus(m: &Messung) -> Option<Self> {
        let mut p = Self {
            frueh: frueh::Verlauf::default(),
            etf: Paar::default(),
            rang: Paar::default(),
            vollstaendig: true,
            letzte: m.start,
            netto: START,
        };
        let (mut etf, mut rang) = (START, START);
        for t in m.tage.iter().take(N) {
            let neu = t.forschung.netto;
            p.etf.buche((p.netto, etf), (neu, t.halten.netto))?;
            p.vollstaendig &= t.rang_vollstaendig;
            if p.vollstaendig {
                p.rang.buche((p.netto, rang), (neu, t.mechanisch.netto))?;
            }
            p.letzte = t.tag;
            p.netto = neu;
            etf = t.halten.netto;
            rang = t.mechanisch.netto;
            p.frueh.beobachte(
                t,
                p.etf.differenzen.len(),
                p.etf.vorteil.e,
                p.rang.vorteil.e,
                p.vollstaendig && !p.abbruch(),
            );
            if p.abbruch() {
                break;
            }
        }
        Some(p)
    }

    // Die Wette prüft den Wachstumsfaktor des Maßstabs relativ zu R2.
    // Schon ein Treffer stoppt den Versuch. Die Marke 20 gilt je Vergleich,
    // ohne gemeinsame 5-%-Zusage oder Aussage zum mittleren Log-Ertrag.
    fn abbruch(&self) -> bool {
        self.etf.nachteil.e >= STOPP || (self.vollstaendig && self.rang.nachteil.e >= STOPP)
    }

    fn text(&self) -> String {
        let n = self.etf.differenzen.len();
        if n == 0 {
            return "Noch kein vollständiger Vergleichstag.".into();
        }
        let a = self.etf.beurteile(true, self.abbruch());
        let b = self.rang.beurteile(self.vollstaendig, self.abbruch());
        let gesamt = if self.abbruch() {
            "Versuch an der Risikoschwelle beendet · kein Urteil aus der Hauptprüfung"
        } else if n < N {
            "Hauptprüfung offen"
        } else if a == Befund::Mehrwert && b == Befund::Mehrwert {
            "Mehrwert gegenüber beiden Maßstäben belegt"
        } else {
            "Gemeinsamer Mehrwert nicht belegt"
        };
        let absolut = match self.netto.cmp(&START) {
            std::cmp::Ordering::Greater => "Gewinn",
            std::cmp::Ordering::Less => "Verlust",
            std::cmp::Ordering::Equal => "unverändert",
        };
        format!(
            "{gesamt} · {n}/{N} Handelstage bis {} · R2 {absolut} zum Schlusskurs ({} seit Start). {}. {}.",
            depot_lage::datum_text(self.letzte),
            super::differenz(self.netto, START),
            self.etf.beschreibung("Gegen R0", a),
            self.rang.beschreibung("Gegen R3", b)
        )
    }
}

#[cfg(test)]
fn kurz(m: &Messung) -> Option<(String, String)> {
    mit_verlauf(m).map(|k| k.kurz)
}

pub(super) fn mit_verlauf(m: &Messung) -> Option<super::Anzeige> {
    let p = Probe::aus(m)?;
    let n = p.etf.differenzen.len();
    let t = m.tage.get(n.checked_sub(1)?)?;
    let differenz = p.netto.checked_sub(t.halten.netto)?;
    let e_wert = dezimal(p.etf.vorteil.e);
    let verlauf = m
        .tage
        .iter()
        .take(n)
        .map(|t| t.forschung.netto.checked_sub(t.halten.netto).map(|d| d.0))
        .collect::<Option<Vec<_>>>()?;
    Some(super::Anzeige {
        kurz: (
            differenz.to_string(),
            format!("Tag {n} von {N} · e = {e_wert}"),
        ),
        verlauf,
    })
}

pub(super) fn auswertung(m: &Messung) -> (String, Option<String>) {
    let Some(p) = Probe::aus(m) else {
        return ("Urteil offen · Nettowerte nicht auswertbar.".into(), None);
    };
    // Für den Kostenvergleich gilt derselbe Endtag wie für die Statistik,
    // auch nach einem frühen Abbruch oder weiteren laufenden Papiertagen.
    let tag = m.tage.iter().find(|t| t.tag == p.letzte);
    let kosten = tag
        .filter(|_| p.vollstaendig)
        .and_then(super::kostenvergleich);
    let text = tag.map_or_else(
        || p.text(),
        |t| format!("{} {}", super::verkaufsprobe(t), p.text()),
    );
    let zusatz = p.frueh.hinweis(&p, m.offen.is_some());
    (format!("{text}{zusatz}"), kosten)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_lage::papiervergleich::{Tag, Wert};

    fn urteil(m: &Messung) -> String {
        auswertung(m).0
    }

    fn wert(netto: Cent) -> Wert {
        Wert {
            steuerbelege: Vec::new(),
            nach_verkauf: Some(netto),
            netto,
            bar: Cent::NULL,
            gebuehren: Cent::NULL,
        }
    }

    // Zwölf unabhängige gleichverteilte Ziehungen, zentriert und in
    // Nanologpunkten skaliert. Expliziter modularer Überlauf nur im Testgenerator.
    fn rauschen(saat: &mut u64) -> i128 {
        let mut summe = 0_i128;
        for _ in 0..12 {
            *saat = saat
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            summe = summe.saturating_add(i128::from(*saat >> 48));
        }
        summe
            .saturating_sub(393_210)
            .saturating_mul(10_000_000)
            .div_euclid(65_536)
    }

    fn probe(drift: i128, anzahl: usize) -> Option<Messung> {
        let start = Datum::neu(2026, 12, 21)?;
        let mut m = Messung {
            start,
            tage: Vec::new(),
            offen: None,
        };
        let mut saat = 546;
        let mut tag = start;
        let mut geld = START;
        for _ in 0..anzahl {
            while !depot_kern::Boerse::Xetra.handelstag(tag) {
                tag = tag.plus_tage(1)?;
            }
            let faktor = SKALA.checked_add(drift)?.checked_add(rauschen(&mut saat))?;
            geld = Cent(
                i64::try_from(i128::from(geld.0).checked_mul(faktor)?.checked_div(SKALA)?).ok()?,
            );
            m.tage.push(Tag {
                tag,
                halten: wert(START),
                regel: wert(START),
                forschung: wert(geld),
                mechanisch: wert(START),
                ki: Cent::NULL,
                gruende: Vec::new(),
                rang_vollstaendig: true,
            });
            tag = tag.plus_tage(1)?;
        }
        Some(m)
    }

    // Der Test des mittleren Log-Ertrags und die Verhältnis-Wette haben
    // verschiedene Nullhypothesen. Extreme synthetische Faktoren dienen
    // ausschließlich zur Prüfung der Grenze, nicht zur Kursmodellierung.
    #[test]
    fn lage_nur_mit_festen_tagen_und_demselben_e_wert() -> Result<(), String> {
        let mut m = probe(0, 2).ok_or("Probe")?;
        let p = Probe::aus(&m).ok_or("Paar")?;
        let (v, t) = kurz(&m).ok_or("Kurzansicht")?;
        let tag = m.tage.last().ok_or("Tag")?;
        assert_eq!(
            v,
            tag.forschung
                .netto
                .checked_sub(tag.halten.netto)
                .ok_or("Abstand")?
                .to_string()
        );
        assert_eq!(
            t,
            format!("Tag 2 von 125 · e = {}", dezimal(p.etf.vorteil.e))
        );
        m.tage.clear();
        assert_eq!(kurz(&m), None);
        Ok(())
    }

    #[test]
    fn gleiche_logerwartung_kann_die_risikoschwelle_ausloesen() -> Result<(), String> {
        let mut stopps = 0_u32;
        // Beide Faktoren sind gleich wahrscheinlich. Das erwartete Log-Verhältnis
        // ist null. Genau einer von 16 Pfaden erreicht e >= 20.
        for pfad in 0_u8..16 {
            let mut m = probe(0, 4).ok_or("Probe")?;
            let mut geld = START.0;
            for (tag, maske) in m.tage.iter_mut().zip([1, 2, 4, 8]) {
                geld = if pfad & maske == 0 {
                    geld.checked_mul(5)
                } else {
                    geld.checked_div(5)
                }
                .ok_or("Faktor")?;
                tag.forschung = wert(START);
                tag.halten = wert(Cent(geld));
                tag.mechanisch = wert(START);
            }
            let p = Probe::aus(&m).ok_or("Paar")?;
            if p.abbruch() {
                assert_eq!(p.etf.nachteil.e, 24 * SKALA);
                assert_eq!(p.etf.differenzen.len(), 4);
                stopps = stopps.checked_add(1).ok_or("Zähler")?;
                let text = urteil(&m);
                assert!(
                    text.contains("Risikoschwelle erreicht")
                        && text.contains("kein Urteil aus der Hauptprüfung")
                        && !text.contains("Nachteil belegt"),
                    "{text}"
                );
                let fest = auswertung(&m);
                let mut spaeter = m.tage.last().ok_or("Stopptag fehlt")?.clone();
                let datum = depot_lage::datum_text(spaeter.tag);
                assert!(
                    fest.0
                        .contains(&format!("Seit Start bei Modellverkauf am {datum}"))
                );
                assert!(
                    fest.1
                        .as_ref()
                        .is_some_and(|s| s.contains(&format!("R2 gegenüber R3 bis {datum}")))
                );
                spaeter.tag = spaeter.tag.plus_tage(1).ok_or("Folgetag fehlt")?;
                spaeter.ki = Cent(123);
                spaeter.forschung.nach_verkauf = Some(Cent(1_003_000));
                m.tage.push(spaeter);
                assert_eq!(fest, auswertung(&m));
            }
        }
        assert_eq!(stopps, 1);
        Ok(())
    }

    // Beide Maßstäbe haben in jedem Schritt einen bedingten mittleren
    // Wachstumsfaktor von 1. R2 bleibt unverändert. Die hohen Ausschläge
    // der Maßstäbe treffen an Tag 2 auf voneinander getrennte Pfade.
    #[test]
    fn schwelle_je_vergleich_ist_keine_gemeinsame_fuenfprozentgrenze() -> Result<(), String> {
        let mut zaehler = [0_u32; 3];
        // 1/125 oder 124/125, danach im zweiten Fall 1/25, 1/25 und 23/25.
        for (gewicht, tag1, etf, rang) in [
            (25, 8_000, 8_000, 8_000),
            (124, 1_008_000, 20_160_000, 210_000),
            (124, 1_008_000, 210_000, 20_160_000),
            (2852, 1_008_000, 210_000, 210_000),
        ] {
            let mut m = probe(0, 2).ok_or("Probe")?;
            for (t, (a, b)) in m.tage.iter_mut().zip([(tag1, tag1), (etf, rang)]) {
                t.forschung = wert(START);
                t.halten = wert(Cent(a));
                t.mechanisch = wert(Cent(b));
            }
            let p = Probe::aus(&m).ok_or("Paar")?;
            let a = p.etf.nachteil.e >= STOPP;
            let b = p.rang.nachteil.e >= STOPP;
            for (n, ja) in zaehler.iter_mut().zip([a, b, p.abbruch()]) {
                if ja {
                    *n = n.checked_add(gewicht).ok_or("Zähler")?;
                }
            }
        }
        // Von 3125 gleich gewichteten Fällen treffen 124 je Maßstab,
        // insgesamt 248 (7,936 %) die Schwelle.
        assert_eq!(zaehler, [124, 124, 248]);
        Ok(())
    }

    #[test]
    fn logarithmus_und_bartlett_gegen_unabhaengige_rechnung() {
        assert_eq!(logarithmus(Cent(0)), None);
        assert_eq!(logarithmus(Cent(1)), Some(0));
        assert_eq!(logarithmus(Cent(2)), Some(693_147_181));
        assert_eq!(logarithmus(Cent(100_000)), Some(11_512_925_465));
        let d: Vec<_> = (0_i128..125)
            .map(|i| i.rem_euclid(11).saturating_sub(4).saturating_mul(1_000_000))
            .collect();
        assert_eq!(newey_west(&d), Some(2_636_749));
        assert_eq!(newey_west(&[0; N]), None);
        assert_eq!(newey_west(&[1; 124]), None);
    }

    #[test]
    fn ablesung_nur_am_festen_tag_und_nur_gegen_beide() -> Result<(), String> {
        let mut m = probe(3_000_000, 126).ok_or("Probe")?;
        let vorher = auswertung(&m);
        assert!(
            vorher
                .0
                .contains("Mehrwert gegenüber beiden Maßstäben belegt"),
            "{vorher:?}"
        );
        m.tage.pop();
        assert_eq!(vorher, auswertung(&m));
        if let Some(t) = m.tage.last_mut() {
            t.rang_vollstaendig = false;
        }
        assert!(urteil(&m).contains("Rangbelege fehlen"));
        assert_eq!(auswertung(&m).1, None);
        for t in &mut m.tage {
            t.rang_vollstaendig = true;
            t.mechanisch = t.forschung.clone();
        }
        assert!(urteil(&m).contains("Gemeinsamer Mehrwert nicht belegt"));
        m.tage.pop();
        assert!(urteil(&m).contains("Hauptprüfung offen"));
        Ok(())
    }

    #[test]
    fn kein_zwangsabbruch_bei_kleinem_nachteil_und_keine_fruehe_freigabe() -> Result<(), String> {
        let m = probe(-3_000_000, 125).ok_or("Probe")?;
        let text = urteil(&m);
        assert!(
            text.contains("Gemeinsamer Mehrwert nicht belegt") && text.contains("Verlust"),
            "{text}"
        );
        let mut stark = probe(-60_000_000, 125).ok_or("Probe")?;
        let p = Probe::aus(&stark).ok_or("Probe")?;
        assert!(p.abbruch() && p.etf.differenzen.len() < N);
        let ende = auswertung(&stark);
        stark.tage.truncate(p.etf.differenzen.len());
        assert_eq!(ende, auswertung(&stark));
        let positiv = probe(60_000_000, 100).ok_or("Probe")?;
        assert!(Probe::aus(&positiv).is_some_and(|p| p.etf.vorteil.e >= STOPP));
        assert!(urteil(&positiv).contains("Hauptprüfung offen"));
        Ok(())
    }

    #[test]
    fn fruehbefund_bleibt_vorlaeufig_und_kann_entfallen() -> Result<(), String> {
        let mut m = probe(110_000_000, 41).ok_or("Probe")?;
        let mut folge = m.tage.pop().ok_or("Folgetag")?;
        let positiv = urteil(&m);
        assert!(
            positiv.contains("Mehrwert früh belegt (vorläufig)"),
            "{positiv}"
        );
        assert!(positiv.contains("Hauptprüfung offen") && positiv.contains("nach 40 Tagen"));
        assert!(positiv.contains("Keine Echtgeldfreigabe"));
        m.offen = Some((folge.tag, "Beleg fehlt".into()));
        assert!(urteil(&m).contains("Frühbefund ausgesetzt"));
        m.offen = None;
        folge.forschung = wert(Cent(50_000));
        m.tage.push(folge);
        let text = urteil(&m);
        assert!(text.contains("Frühbefund zurückgenommen"), "{text}");
        assert!(text.contains("e-Vorteil unter 1"), "{text}");
        assert!(!text.contains("Mehrwert früh belegt"));
        m.tage.pop();
        assert_eq!(urteil(&m), positiv);
        let mut p = Probe::aus(&m).ok_or("Stand")?;
        p.etf.nachteil.e = STOPP;
        assert!(p.frueh.hinweis(&p, false).contains("Risikostopp"));
        let ende = probe(60_000_000, N).ok_or("Ende")?;
        assert!(urteil(&ende).contains("Frühprüfung beendet"));
        assert!(!urteil(&ende).contains("Mehrwert früh belegt"));
        Ok(())
    }

    #[test]
    fn ein_cent_bei_tausend_euro_bleibt_im_einsatz_erhalten() -> Result<(), String> {
        for (wert, erwartet) in [(99_999, 0), (100_001, SKALA)] {
            let mut prozess = Prozess::default();
            prozess.fortsetzen(wert, 100_000).ok_or("Erster Tag")?;
            assert_eq!(prozess.einsatz(), Some(erwartet));
        }
        Ok(())
    }

    #[test]
    fn reichweite_trennt_beide_richtungen() -> Result<(), String> {
        let mut plus = Prozess::default();
        let mut minus = Prozess::default();
        assert!(reichweite(&plus, &minus, 0).contains("zu wenige Tage"));
        for _ in 0..10 {
            plus.fortsetzen(101, 100).ok_or("Plus")?;
            minus.fortsetzen(100, 101).ok_or("Minus")?;
        }
        let text = reichweite(&plus, &minus, 10);
        assert!(text.starts_with("Vorteil") && text.ends_with("Tag 302"));
        assert!(reichweite(&minus, &plus, 10).starts_with("Nachteil"));
        assert!(reichweite(&minus, &minus, 10).contains("nicht in Sicht"));
        minus.e = STOPP;
        assert_eq!(reichweite(&plus, &minus, 10), "Nachteil · e = 20 erreicht");
        Ok(())
    }

    #[test]
    fn einsatz_vor_dem_tag_und_keine_kappung_der_verluste() -> Result<(), String> {
        // Zwei identische Vergangenheiten, danach +1 % mit 90 % und −9 % mit 10 %.
        let mut plus = Prozess::default();
        let mut minus = Prozess::default();
        for p in [&mut plus, &mut minus] {
            p.fortsetzen(101, 100).ok_or("Faktor")?;
            assert_eq!(p.einsatz(), Some(SKALA));
        }
        let vorher = plus.e;
        plus.fortsetzen(101, 100).ok_or("Plus")?;
        minus.fortsetzen(91, 100).ok_or("Minus")?;
        assert_eq!(
            plus.e.checked_mul(9).and_then(|v| v.checked_add(minus.e)),
            vorher.checked_mul(10)
        );
        assert_eq!(minus.einsatz(), Some(0));
        Ok(())
    }

    #[test]
    fn verkaufsprobe_verwendet_denselben_stichtag_wie_das_urteil() -> Result<(), String> {
        let mut m = probe(3_000_000, N).ok_or("Probe")?;
        let t = m.tage.last_mut().ok_or("Prüftag fehlt")?;
        t.forschung.nach_verkauf = Some(Cent(999_912));
        t.regel.nach_verkauf = None;
        let mut spaeter = t.clone();
        spaeter.tag = spaeter.tag.plus_tage(1).ok_or("Folgetag fehlt")?;
        spaeter.forschung.nach_verkauf = Some(Cent(1_005_000));
        let vorher = urteil(&m);
        assert!(vorher.starts_with("Seit Start bei Modellverkauf"));
        assert!(
            vorher.contains("R1 EUNL-Regel offen · R2 KI -0,88 €"),
            "{vorher}"
        );
        m.tage.push(spaeter);
        assert_eq!(vorher, urteil(&m));
        Ok(())
    }

    #[test]
    fn relativer_vorteil_darf_absoluten_verlust_nicht_verdecken() -> Result<(), String> {
        let mut m = probe(3_000_000, N).ok_or("Probe")?;
        let mut markt = START;
        for t in &mut m.tage {
            markt = markt.anteil_bp_ab(9_940).ok_or("Markt")?;
            t.forschung.netto = Cent(
                t.forschung
                    .netto
                    .0
                    .checked_mul(markt.0)
                    .and_then(|v| v.checked_div(START.0))
                    .ok_or("Vergleich")?,
            );
            t.halten.netto = markt;
            t.mechanisch.netto = markt;
        }
        let text = urteil(&m);
        assert!(
            text.contains("gegenüber beiden Maßstäben belegt") && text.contains("R2 Verlust"),
            "{text}"
        );
        assert!(text.contains("t = "));
        if let Some(t) = m.tage.first_mut() {
            t.forschung.netto = Cent::NULL;
        }
        assert!(urteil(&m).contains("Urteil offen"));
        Ok(())
    }

    #[test]
    fn tausend_unabhaengige_nullreihen() {
        let treffer = (0_u64..1_000)
            .filter(|&start| {
                let mut saat = start;
                let d: Vec<_> = (0..N).map(|_| rauschen(&mut saat)).collect();
                newey_west(&d).is_some_and(|t| t > GRENZE_MIKRO)
            })
            .count();
        assert!(treffer <= 50, "{treffer} von 1.000");
    }
}
