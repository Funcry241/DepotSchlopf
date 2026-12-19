//! Rein lesende Gegenproben. Kein Eingang in das Bewährungstor.
use super::{OrderZeile, Richtung, Stand, Zeitpunkt, prozent};
use depot_kern::{Boerse, Datum, Isin, TopfId};
use depot_lage::kandidatenschatten::{
    Auswahl, KaufthesenZeile, Thesenstand,
    marktphase::{self, Marktphase},
    positionen::{Positionsstand, Positionszeile, Richtung as These},
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Idee {
    Kauf,
    Verkauf,
}

#[derive(Default)]
struct Mittel {
    summe: i128,
    n: u64,
}

impl Mittel {
    fn buche(&mut self, bp: i64) -> Option<()> {
        self.summe = self.summe.checked_add(i128::from(bp))?;
        self.n = self.n.checked_add(1)?;
        Some(())
    }
    fn text(&self) -> String {
        let bp = self
            .summe
            .checked_div(i128::from(self.n))
            .and_then(|v| i64::try_from(v).ok());
        format!("{} · n={}", prozent(bp), self.n)
    }
}

#[derive(Default)]
struct Bilanz {
    neu: Mittel,
    alt: Mittel,
    verfallen: u64,
    offen: u64,
    ohne_einstieg: u64,
}

#[derive(Clone, Copy)]
enum Ergebnis {
    Wert(Datum, i64),
    Offen,
    KeinEinstieg,
}

impl From<Thesenstand> for Ergebnis {
    fn from(s: Thesenstand) -> Self {
        match s {
            Thesenstand::Bewertet {
                bis,
                netto_gegen_nichtkauf_bp,
                ..
            } => Self::Wert(bis, netto_gegen_nichtkauf_bp),
            Thesenstand::LimitVerfehlt => Self::KeinEinstieg,
            _ => Self::Offen,
        }
    }
}

fn verkauf(r: These, s: Positionsstand) -> Ergebnis {
    if let Positionsstand::Bewertet { bis, vorteil_bp } = s {
        let wert = match r {
            These::Halten => vorteil_bp.checked_neg(),
            These::Verkaufen => Some(vorteil_bp),
        };
        if let Some(bp) = wert {
            return Ergebnis::Wert(bis, bp);
        }
    }
    Ergebnis::Offen
}

fn anfang(mut tag: Datum, tage: u32) -> Option<Datum> {
    for _ in 1..tage {
        tag = Boerse::Xetra.bezugstag(tag)?;
    }
    Some(tag)
}

struct Fenster {
    neu: Datum,
    alt: Datum,
    bis: Datum,
}

impl Fenster {
    fn am(jetzt: Zeitpunkt) -> Option<Self> {
        let tag = jetzt.frankfurt_tag()?;
        let bis = if Boerse::Xetra.handelstag(tag) && Boerse::Xetra.schluss(tag)? <= jetzt {
            tag
        } else {
            Boerse::Xetra.bezugstag(tag)?
        };
        Some(Self {
            neu: anfang(bis, 20)?,
            alt: anfang(bis, 120)?,
            bis,
        })
    }
}

impl Bilanz {
    fn signal(&self) -> &'static str {
        if self.alt.n < 10 || self.neu.n < 10 {
            return "offen";
        }
        match (self.alt.summe.signum(), self.neu.summe.signum()) {
            (1, -1) => "zuletzt nachteilig",
            (-1, 1) => "zuletzt vorteilhaft",
            _ => "kein Vorzeichenwechsel",
        }
    }

    fn buche(&mut self, wert: Ergebnis, f: &Fenster) -> Option<()> {
        match wert {
            Ergebnis::Wert(tag, bp) if (f.neu..=f.bis).contains(&tag) => self.neu.buche(bp)?,
            Ergebnis::Wert(tag, bp) if (f.alt..f.neu).contains(&tag) => self.alt.buche(bp)?,
            Ergebnis::Wert(tag, _) if tag < f.alt => {
                self.verfallen = self.verfallen.checked_add(1)?;
            }
            Ergebnis::KeinEinstieg => self.ohne_einstieg = self.ohne_einstieg.checked_add(1)?,
            _ => self.offen = self.offen.checked_add(1)?,
        }
        Some(())
    }
}

type Schluessel = (Datum, TopfId, Isin, Idee);

fn versand(buch: &[OrderZeile], jetzt: Zeitpunkt) -> BTreeSet<Schluessel> {
    buch.iter()
        .filter_map(|o| {
            let zeit = o.versand.filter(|zeit| *zeit <= jetzt)?;
            let idee = match o.richtung {
                Richtung::Kauf => Idee::Kauf,
                Richtung::Verkauf => Idee::Verkauf,
            };
            Some((zeit.frankfurt_tag()?, o.topf, o.isin.clone(), idee))
        })
        .collect()
}

fn ideen(
    kaeufe: &[KaufthesenZeile],
    positionen: &[Positionszeile],
) -> impl Iterator<Item = (Schluessel, [Ergebnis; 2])> {
    let kauf = kaeufe
        .iter()
        .filter(|z| z.auswahl == Auswahl::NichtUebernommen)
        .map(|z| {
            let k = &z.kandidat;
            let [kurz, _, lang] = z.rueckblick;
            (
                (k.tag, k.topf, k.isin.clone(), Idee::Kauf),
                [kurz.into(), lang.into()],
            )
        });
    let verkauf = positionen.iter().map(|z| {
        let t = &z.these;
        (
            (t.tag, t.topf, t.isin.clone(), Idee::Verkauf),
            [verkauf(t.richtung, z.kurz), verkauf(t.richtung, z.lang)],
        )
    });
    kauf.chain(verkauf)
}

pub(super) fn bericht(
    text: &mut String,
    stand: &Stand,
    buch: &[OrderZeile],
    jetzt: Zeitpunkt,
    kaeufe: &[KaufthesenZeile],
    positionen: &[Positionszeile],
) {
    let Some(f) = Fenster::am(jetzt) else { return };
    let gesendet = versand(buch, jetzt);
    let mut phasen = BTreeMap::new();
    let verlauf = std::cell::OnceCell::new();
    let mut gruppen = BTreeMap::<_, Bilanz>::new();
    for (key, werte) in ideen(kaeufe, positionen) {
        let (tag, topf, _, idee) = key;
        if gesendet.contains(&key) || stand.schlussbeleg(tag).is_none() || tag > f.bis {
            continue;
        }
        let phase = *phasen.entry(tag).or_insert_with(|| {
            verlauf
                .get_or_init(|| marktphase::Verlauf::neu(stand, jetzt))
                .as_ref()
                .and_then(|v| v.am(tag))
                .unwrap_or(Marktphase::Unbekannt)
        });
        for (tage, wert) in [5, 60].into_iter().zip(werte) {
            if gruppen
                .entry((idee, topf, phase, tage))
                .or_default()
                .buche(wert, &f)
                .is_none()
            {
                text.push_str("\nChancenvergleich wegen Rechengrenze offen.\n");
                return;
            }
        }
    }
    if gruppen.is_empty() {
        return;
    }
    let _ = writeln!(
        text,
        "\n#### Ausgelassene Chancen nach Marktphase\n\nErstmeinungen an abgeschlossenen Papiertagen ohne Versand derselben Richtung für Topf und Wert am Beratungstag. Kauf umfasst nicht übernommene Xetra-Ideen. Verkauf vergleicht den sofortigen Komplettverkauf mit weiterem Halten, auch bei einer Halteempfehlung. Spätere Orders bleiben unberücksichtigt. Positive Werte sprechen für den unterlassenen Handel. Modell nach Spread und Gebühren, KI-Aufwand separat. Wiederholte Ideen können sich überlappen.\n\nEUNL vor der Beratung über 20 Xetra-Tage, seitwärts von −1 bis +1 %. Mittelwerte nach Ergebnisdatum bis {}, jüngste 20 Xetra-Tage ab {}, vorherige 100 ab {}. Ältere Fälle zählen nur als Anzahl. Der Vergleich bleibt unter zehn bewerteten Fällen je Fenster offen. Die Untergruppen dienen nur der Beschreibung und dürfen keine Strategieauswahl auslösen. Keine Handelsfreigabe.\n",
        f.bis, f.neu, f.alt
    );
    text.push_str("| Idee | Topf | Phase | Haltedauer | Jüngste 20 | Vorige 100 | Vergleich | Älter | Offen / Lücken | Limit verfehlt |\n|---|---|---|---:|---:|---:|---|---:|---:|---:|\n");
    for ((idee, topf, phase, tage), b) in gruppen {
        let phase = match phase {
            Marktphase::Steigend => "steigend",
            Marktphase::Fallend => "fallend",
            Marktphase::Seitwaerts => "seitwärts",
            Marktphase::Unbekannt => "unbekannt",
        };
        let _ = writeln!(
            text,
            "| {idee:?} | {topf:?} | {phase} | {tage} Tage | {} | {} | {} | {} | {} | {} |",
            b.neu.text(),
            b.alt.text(),
            b.signal(),
            b.verfallen,
            b.offen,
            b.ohne_einstieg
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::AuftragsZustand;
    use depot_kern::Cent;
    use depot_lage::ausfuehrung::Anlass;

    #[test]
    fn ablauf_und_luecken_bleiben_getrennt() -> Result<(), &'static str> {
        let tag = Datum::neu(2026, 11, 16).ok_or("Tag")?;
        let f = Fenster::am(Zeitpunkt::frankfurt(tag, 10, 0, 0).ok_or("Zeit")?).ok_or("Fenster")?;
        assert_eq!(Some(f.bis), Boerse::Xetra.bezugstag(tag));
        let mut b = Bilanz::default();
        for e in [
            Ergebnis::Wert(f.alt, 120),
            Ergebnis::Wert(Boerse::Xetra.bezugstag(f.alt).ok_or("Alt")?, 10_000),
            Ergebnis::Wert(f.neu, -50),
            Ergebnis::Wert(f.bis, -100),
            Ergebnis::Wert(tag, 300),
            Thesenstand::LimitVerfehlt.into(),
            Thesenstand::NichtBewertbar.into(),
        ] {
            b.buche(e, &f).ok_or("Bilanz")?;
        }
        assert_eq!(
            (b.neu.n, b.alt.n, b.verfallen, b.ohne_einstieg, b.offen),
            (2, 1, 1, 1, 2)
        );
        assert_eq!(b.neu.text(), "-0,75 % · n=2");
        assert_eq!(b.alt.summe, 120);
        assert_eq!(b.signal(), "offen");
        Ok(())
    }

    #[test]
    fn zehn_bewertete_faelle_in_beiden_fenstern() -> Result<(), &'static str> {
        let mut b = Bilanz {
            offen: 100,
            ohne_einstieg: 100,
            verfallen: 100,
            ..Bilanz::default()
        };
        for _ in 0..9 {
            b.alt.buche(20).ok_or("Alt")?;
            b.neu.buche(-20).ok_or("Neu")?;
        }
        assert_eq!(b.signal(), "offen");
        b.alt.buche(20).ok_or("Alt")?;
        assert_eq!(b.signal(), "offen");
        std::mem::swap(&mut b.alt, &mut b.neu);
        assert_eq!(b.signal(), "offen");
        b.alt.buche(-20).ok_or("Alt")?;
        assert_eq!(b.signal(), "zuletzt vorteilhaft");
        std::mem::swap(&mut b.alt, &mut b.neu);
        assert_eq!(b.signal(), "zuletzt nachteilig");
        b.neu.buche(200).ok_or("Ausgleich")?;
        assert_eq!(b.signal(), "kein Vorzeichenwechsel");
        Ok(())
    }

    #[test]
    fn verkauf_immer_gegen_halten() -> Result<(), &'static str> {
        let bis = Datum::neu(2026, 11, 16).ok_or("Tag")?;
        let stand = |vorteil_bp| Positionsstand::Bewertet { bis, vorteil_bp };
        assert!(matches!(
            verkauf(These::Halten, stand(-50)),
            Ergebnis::Wert(_, 50)
        ));
        assert!(matches!(
            verkauf(These::Verkaufen, stand(50)),
            Ergebnis::Wert(_, 50)
        ));
        assert!(matches!(
            verkauf(These::Halten, stand(i64::MIN)),
            Ergebnis::Offen
        ));
        assert!(matches!(
            verkauf(These::Halten, Positionsstand::Offen(bis)),
            Ergebnis::Offen
        ));
        Ok(())
    }

    #[test]
    fn versand_nur_am_selben_tag_im_selben_topf_und_in_selber_richtung() -> Result<(), &'static str>
    {
        let tag = Datum::neu(2026, 11, 16).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|_| "ISIN")?;
        let o = OrderZeile {
            nr: 1,
            topf: TopfId::A,
            isin: isin.clone(),
            richtung: Richtung::Verkauf,
            stueck: 1,
            versand: Zeitpunkt::frankfurt(tag, 9, 0, 0),
            frist: None,
            zustand: AuftragsZustand::Gesendet,
            bezug: None,
            limit: Cent(100),
            limit_bp: None,
            fuellpreis: None,
            fuellpreis_bp: None,
            modellspread_bp: None,
            schluss: None,
            schluss_bp: None,
            anlass: Anlass::Umschichtung,
            ausgefuehrt_am: None,
        };
        let buch = [o];
        assert!(versand(&buch, Zeitpunkt::frankfurt(tag, 8, 0, 0).ok_or("Zeit")?).is_empty());
        let keys = versand(&buch, Zeitpunkt::frankfurt(tag, 10, 0, 0).ok_or("Zeit")?);
        assert_eq!(
            keys,
            BTreeSet::from([(tag, TopfId::A, isin, Idee::Verkauf)])
        );
        Ok(())
    }
}
