//! Nur für die Anzeige. Eine Gegenprobe ist kein tatsächlicher Verzicht.
//! Laufende und unvollständige Fälle dürfen den Erfolg nicht aufwerten.

use super::{BELEG, Beleg, Marktstand, Vergleich, Votum, kopf, lies_beleg};
use depot_journal::Stand;
use depot_kern::{Cent, Datum, Grenzen};
use std::collections::BTreeSet;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Vergleichsbilanz {
    pub bewertet: usize,
    pub offen: usize,
    pub ohne_einstieg: usize,
    pub luecken: usize,
    pub vermieden: Cent,
    pub entgangen: Cent,
    pub zeitfenster: usize,
    bestes: Option<Cent>,
    laufend: Option<(Datum, Cent)>,
}

impl Vergleichsbilanz {
    fn buche(&mut self, tag: Datum, vergleich: Option<Vergleich>) -> Option<()> {
        match vergleich {
            None => self.luecken = self.luecken.checked_add(1)?,
            Some(Vergleich::Offen) => self.offen = self.offen.checked_add(1)?,
            Some(Vergleich::KeinEinstieg) => {
                self.ohne_einstieg = self.ohne_einstieg.checked_add(1)?;
            }
            Some(Vergleich::Bewertet(paar)) => {
                self.bewertet = self.bewertet.checked_add(1)?;
                let wert = Cent(paar.cent);
                if wert >= Cent::NULL {
                    self.vermieden = self.vermieden.checked_add(wert)?;
                } else {
                    self.entgangen = self.entgangen.checked_sub(wert)?;
                }
                // Auch über Gruppen hinweg zusammenhängende Zeiträume bündeln.
                // Das beste Fenster erst nach seinem Ende festlegen.
                match self.laufend {
                    Some((ende, summe)) if tag <= ende => {
                        self.laufend = Some((ende.max(paar.bis), summe.checked_add(wert)?));
                    }
                    vorher => {
                        if let Some((_, summe)) = vorher {
                            self.bestes = Some(self.bestes.map_or(summe, |s| s.max(summe)));
                        }
                        self.zeitfenster = self.zeitfenster.checked_add(1)?;
                        self.laufend = Some((paar.bis, wert));
                    }
                }
            }
        }
        Some(())
    }

    /// Nettodifferenz der bereits bewerteten Fälle. Keine Hochrechnung bei Lücken.
    pub fn netto(&self) -> Option<Cent> {
        if self.luecken != 0 || self.bewertet == 0 {
            return None;
        }
        self.vermieden.checked_sub(self.entgangen)
    }

    /// Belastungsprobe für Einzeltreffer, kein statistisches Vertrauensintervall.
    pub fn ohne_bestes_fenster(&self) -> Option<Cent> {
        let (_, letztes) = self.laufend?;
        self.netto()?.checked_sub(self.bestes?.max(letztes))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Lernbilanz {
    pub stichtag: Datum,
    pub ausgelassen: Vergleichsbilanz,
    pub gegenprobe: Vergleichsbilanz,
}

/// Das Intervall bezieht sich auf den Tag der Entscheidung. Auswertung mit
/// dem Wissensstand des letzten abgeschlossenen Papiertags im Intervall.
pub fn lernbilanz(stand: &Stand, von: Datum, bis: Datum) -> Option<Lernbilanz> {
    let &(heute, _) = stand
        .tagesschluesse()
        .iter()
        .rev()
        .find(|(t, _)| (von..=bis).contains(t))?;
    let grenzen = Grenzen::standard();
    let abdruck = grenzen.fingerabdruck();
    let markt = Marktstand::neu(stand, heute, &grenzen)?;
    let vorher = stand.begruendungen_bis_stichtag(heute)?.len();
    let mut bilanz = Lernbilanz {
        stichtag: heute,
        ausgelassen: Vergleichsbilanz::default(),
        gegenprobe: Vergleichsbilanz::default(),
    };
    let mut gesehen = BTreeSet::new();
    let mut letzter = von;
    for (index, (tag, _, text)) in stand
        .begruendungen()
        .iter()
        .enumerate()
        .filter(|(_, (t, wer, _))| wer == BELEG && (von..=heute).contains(t))
    {
        let felder = kopf(text)?;
        let [_, _, _, _, regel, _, _] = felder;
        if regel != abdruck || *tag < letzter || (*tag < heute && index >= vorher) {
            return None;
        }
        letzter = *tag;
        let Beleg {
            lage,
            zeit,
            votum,
            plan,
        } = lies_beleg(stand, *tag, felder, &mut gesehen)?;
        let teil = match votum {
            Votum::Kaufen => continue,
            Votum::Beobachten => &mut bilanz.gegenprobe,
            Votum::Auslassen => &mut bilanz.ausgelassen,
        };
        let ergebnis = if *tag == heute {
            Some(Vergleich::Offen)
        } else {
            markt.paar(lage, zeit, votum, plan)
        };
        teil.buche(*tag, ergebnis)?;
    }
    Some(bilanz)
}

#[cfg(test)]
mod tests {
    use super::super::nachweis::Paar;
    use super::*;

    fn bewertung(bis: Datum, cent: i64) -> Vergleich {
        Vergleich::Bewertet(Paar {
            bis,
            cent,
            bp: 0,
            votum: Votum::Auslassen,
        })
    }

    #[test]
    fn papierlernen_ueberlappende_fenster_und_fehlende_belege() -> Result<(), &'static str> {
        let tag = Datum::neu(2026, 11, 2).ok_or("Tag")?;
        let folge = tag.plus_tage(1).ok_or("Folge")?;
        let ende = folge.plus_tage(1).ok_or("Ende")?;
        let danach = ende.plus_tage(1).ok_or("Danach")?;
        let mut b = Vergleichsbilanz::default();
        for (start, wert) in [
            (tag, bewertung(folge, 1000)),
            (folge, bewertung(ende, -800)),
            (ende, bewertung(ende, 100)),
        ] {
            b.buche(start, Some(wert)).ok_or("Fenster")?;
        }
        assert_eq!(b.ohne_bestes_fenster(), None);
        b.buche(danach, Some(bewertung(danach, -50)))
            .ok_or("Danach")?;
        b.buche(danach, Some(Vergleich::Offen)).ok_or("Offen")?;
        b.buche(danach, Some(Vergleich::KeinEinstieg))
            .ok_or("Limit")?;
        assert_eq!(
            (b.bewertet, b.zeitfenster, b.offen, b.ohne_einstieg),
            (4, 2, 1, 1)
        );
        assert_eq!((b.vermieden, b.entgangen), (Cent(1100), Cent(850)));
        assert_eq!(b.netto(), Some(Cent(250)));
        assert_eq!(b.ohne_bestes_fenster(), Some(Cent(-50)));
        b.buche(danach, None).ok_or("Lücke")?;
        assert_eq!(b.luecken, 1);
        assert_eq!(b.netto(), None);
        assert_eq!(b.ohne_bestes_fenster(), None);
        assert!(b.buche(danach, Some(bewertung(danach, i64::MIN))).is_none());
        Ok(())
    }
}
