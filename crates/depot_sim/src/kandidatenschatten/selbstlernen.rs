//! Prospektiver Kaufvergleich im lokalen Papierdepot. Das Votum steht vor dem
//! Versand im Journal. Frühere Voten werden bei neuem Wissen nie umgeschrieben.

mod bilanz;
mod nachweis;

pub use bilanz::{Lernbilanz, Vergleichsbilanz, lernbilanz};

use std::collections::{BTreeMap, BTreeSet};

use depot_journal::{AuftragsLage, AuftragsZustand, Journal, Stand};
use depot_kern::liste::{ETF_ISIN, boerse_von, papierorder_schluss};
use depot_kern::{BP_GANZ, Cent, Datum, Grenzen, Isin, Preis, Rundung, Vorschlag, Zeitpunkt};
use depot_regelwerk::{Anlass, Richtung};

use super::{
    MODELLTAGE, Schlusskurse, ausstieg, erloes, kapitaltage, kaufpreis, schlusskurse, zielkurs,
};
use crate::lauf::{LaufFehler, Zyklus, begruende};
use crate::{Ausstiegsplan, Tag, kaufanlass};
use nachweis::{Paar, Reihe, Votum};

pub const BELEG: &str = "Papierlernen";

/// Bei mehreren Zitaten müssen alle auf dieselbe belegte Nachrichtenquelle zeigen.
/// Ohne Zitat bleiben ausschließlich die kontrollierten Anlassmarken.
fn gruppe(stand: &Stand, tag: &Tag, v: &Vorschlag, isin: &Isin) -> Option<String> {
    let nummern = v.belege.get(isin).map_or(&[][..], Vec::as_slice);
    if let Some((erste, rest)) = nummern.split_first() {
        let stichtag = stand.wissensstichtag(tag.datum)?;
        let nachrichten = stand.nachrichten_bis_stichtag(tag.datum)?;
        let quelle = |n: &usize| {
            crate::schattenkandidaten::belegquelle(stand, tag, *n, stichtag, nachrichten)
        };
        let q = quelle(erste)?;
        return rest
            .iter()
            .all(|n| quelle(n) == Some(q))
            .then(|| format!("Quelle/{q}"));
    }
    let art = kaufanlass(v.begruendung.get(isin)?)?;
    matches!(art, "Kursbewegung" | "Zahlen" | "Notenbank").then(|| format!("Anlass/{art}"))
}

fn geeignet(lage: &AuftragsLage) -> bool {
    let b = &lage.beleg;
    b.richtung == Richtung::Kauf
        && b.anlass == Anlass::Umschichtung
        && b.nach.is_empty()
        && !ETF_ISIN.contains(&b.isin.als_str())
        && boerse_von(&b.isin).is_some()
}

/// Nach Regelwerk und erfolgreicher Reservierung, nur vor dem ersten Versand.
/// Einzig mögliche Änderung ist der Verzicht auf genau diesen Kauf.
pub(crate) fn auslassen(
    j: &mut Journal,
    z: &Zyklus<'_>,
    nr: u64,
    v: &Vorschlag,
    zeit: Zeitpunkt,
) -> Result<bool, LaufFehler> {
    let stand = j.stand();
    let Some(lage) = stand.auftrag(nr).filter(|l| geeignet(l)) else {
        return Ok(false);
    };
    let b = &lage.beleg;
    let heute = z.tag.datum;
    if lage.zustand != AuftragsZustand::Reserviert
        || zeit.frankfurt_tag() != Some(heute)
        || stand
            .toepfe()
            .get(&b.topf)
            .is_none_or(|t| t.stueck(&b.isin) != 0)
        || v.berater != b.topf.berater()
        || v.zielgewichte_bp.get(&b.isin).is_none_or(|bp| *bp <= 0)
        || v.park.as_ref().is_some_and(|park| park.isin == b.isin)
        || z.universum.ist_etf(&b.isin)
    {
        return Ok(false);
    }
    let Some(gruppe) = gruppe(stand, z.tag, v, &b.isin) else {
        return Ok(false);
    };
    let abdruck = z.grenzen.fingerabdruck();
    let Some(reihe) = reihe(stand, heute, &gruppe, &abdruck, z.grenzen) else {
        // Nur eine Abweichung zulassen, die selbst in die nächste Auswertung
        // eingehen kann. Das gilt auch bei zwei Aufträgen am selben Tag.
        begruende(
            j,
            z.tag,
            crate::lauf::REGELWERK,
            &format!(
                "{} · {gruppe} · Kein unabhängiger Kaufvergleich möglich. Bisherige Strategie.",
                b.isin
            ),
        )?;
        return Ok(false);
    };
    let (votum, grund) = reihe.entscheidung(heute).unwrap_or_else(|| {
        (
            Votum::Kaufen,
            "Vergleich unvollständig. Bisherige Strategie.".into(),
        )
    });
    let aktion = match votum {
        Votum::Kaufen => "Bisherige Strategie",
        Votum::Beobachten => "Nur im Vergleich auslassen",
        Votum::Auslassen => "Papierkauf auslassen",
    };
    let plan = crate::schattenkandidaten::plan_text(
        v.begruendung
            .get(&b.isin)
            .and_then(|text| Ausstiegsplan::lies(text)),
    );
    let text = format!(
        "v1 {nr} {gruppe} {} {} {abdruck} {plan} · {} · {} · {gruppe} · {aktion}. {grund}",
        votum.kennung(),
        zeit.sekunden(),
        crate::lauf::topf_name(b.topf),
        b.isin,
    );
    begruende(j, z.tag, BELEG, &text)?;
    Ok(votum == Votum::Auslassen)
}

struct Marktstand<'a> {
    stand: &'a Stand,
    grenzen: &'a Grenzen,
    kurse: Schlusskurse<'a>,
    wechsel: BTreeMap<Isin, BTreeSet<Datum>>,
    bis: Zeitpunkt,
}

impl<'a> Marktstand<'a> {
    fn neu(stand: &'a Stand, heute: Datum, grenzen: &'a Grenzen) -> Option<Self> {
        let bis = stand.wissensstichtag(heute)?;
        Some(Self {
            stand,
            grenzen,
            kurse: schlusskurse(stand.kurse_bis_stichtag(heute)?, heute, bis),
            wechsel: kapitaltage(stand, bis),
            bis,
        })
    }
}

/// Gruppen- und Versionsfilter vor der Auswertung der übrigen Felder.
fn kopf(text: &str) -> Option<[&str; 7]> {
    let (kopf, _) = text.split_once(" · ")?;
    let felder: Vec<_> = kopf.split_whitespace().collect();
    let ["v1", nr, gruppe, art, sekunden, grenzen, ziel, tage] = felder.as_slice() else {
        return None;
    };
    Some([nr, gruppe, art, sekunden, grenzen, ziel, tage])
}

struct Beleg<'a> {
    lage: &'a AuftragsLage,
    zeit: Zeitpunkt,
    votum: Votum,
    plan: Option<Ausstiegsplan>,
}

fn lies_beleg<'a>(
    stand: &'a Stand,
    tag: Datum,
    felder: [&str; 7],
    gesehen: &mut BTreeSet<u64>,
) -> Option<Beleg<'a>> {
    let [nr, _, art, sekunden, _, ziel, tage] = felder;
    let nr = nr.parse().ok()?;
    let zeit = Zeitpunkt::aus_sekunden(sekunden.parse().ok()?)?;
    let lage = stand.auftrag(nr)?;
    if !gesehen.insert(nr)
        || !geeignet(lage)
        || zeit.frankfurt_tag() != Some(tag)
        || zeit < stand.wissensstichtag(tag)?
        || stand.schlussbeleg(tag).is_none()
    {
        return None;
    }
    Some(Beleg {
        lage,
        zeit,
        votum: Votum::lies(art)?,
        plan: crate::schattenkandidaten::lies_plan(ziel, tage).ok()?,
    })
}

fn reihe(
    stand: &Stand,
    heute: Datum,
    gruppe: &str,
    abdruck: &str,
    grenzen: &Grenzen,
) -> Option<Reihe> {
    let vorher = stand.begruendungen_bis_stichtag(heute)?;
    // Nur für die Belegung des Fensters zählt auch die laufende Beratung.
    // Ergebnisse und Marktdaten bleiben auf den Wissensstichtag begrenzt.
    if stand
        .begruendungen()
        .get(vorher.len()..)?
        .iter()
        .any(|(tag, wer, text)| {
            *tag == heute && wer == BELEG && text.split_ascii_whitespace().nth(2) == Some(gruppe)
        })
    {
        return None;
    }
    let markt = Marktstand::neu(stand, heute, grenzen)?;
    let mut reihe = Reihe::default();
    let mut gesehen = BTreeSet::new();
    for (tag, _, text) in vorher.iter().filter(|(_, wer, _)| wer == BELEG) {
        let felder = kopf(text)?;
        let [_, g, _, _, grenzen, _, _] = felder;
        if g != gruppe || grenzen != abdruck {
            continue;
        }
        if *tag >= heute {
            return None;
        }
        let Beleg {
            lage,
            zeit,
            votum,
            plan,
        } = lies_beleg(stand, *tag, felder, &mut gesehen)?;
        if !reihe.freies_fenster(*tag) {
            continue;
        }
        match markt.paar(lage, zeit, votum, plan) {
            Some(Vergleich::Bewertet(paar)) => reihe.belege(*tag, paar),
            Some(Vergleich::KeinEinstieg) => {}
            Some(Vergleich::Offen) => return None,
            // Ein fälliger, aber nicht belegbarer Vergleich darf die Bilanz nicht schönen.
            None => reihe = Reihe::default(),
        }
    }
    reihe.freies_fenster(heute).then_some(reihe)
}

#[derive(Clone, Copy, Debug)]
enum Vergleich {
    KeinEinstieg,
    Offen,
    Bewertet(Paar),
}

/// Bei einem tatsächlich getätigten Kauf muss auch der vollständige Verkauf
/// gebucht sein. Teilverkäufe werden addiert. Ein weiterer Kauf vor dem
/// Ausstieg verhindert die eindeutige Zuordnung des Erlöses.
enum Verkauf {
    Offen,
    Abgeschlossen(Datum, Cent),
}

fn realisiert(stand: &Stand, lage: &AuftragsLage, bis: Zeitpunkt) -> Option<Verkauf> {
    let b = &lage.beleg;
    let mut position = crate::einstand::Einstand::default();
    let mut netto = Cent::NULL;
    let mut buchungen = stand
        .ausfuehrungsfolge()
        .filter(|(order, _)| order.topf == b.topf && order.isin == b.isin)
        .skip_while(|(order, _)| order.nr != b.nr);
    let (_, kauf) = buchungen.next()?;
    position.buche(Richtung::Kauf, kauf)?;
    for (order, fill) in buchungen {
        let zeit = fill.kurszeit?;
        if zeit > bis {
            break;
        }
        if order.richtung != Richtung::Verkauf || zeit < kauf.kurszeit? {
            return None;
        }
        netto = netto.checked_add(position.buche(order.richtung, fill)?)?;
        if position.stueck == 0 {
            return Some(Verkauf::Abgeschlossen(zeit.frankfurt_tag()?, netto));
        }
    }
    Some(Verkauf::Offen)
}

impl Marktstand<'_> {
    /// Noch offene Fenster und verfehlte Limits liefern kein Vergleichspaar.
    /// Bei tatsächlich versandten Käufen muss der modellierte Einstieg zur Füllung passen.
    fn paar(
        &self,
        lage: &AuftragsLage,
        zeit: Zeitpunkt,
        votum: Votum,
        plan: Option<Ausstiegsplan>,
    ) -> Option<Vergleich> {
        let b = &lage.beleg;
        let isin = &b.isin;
        let boerse = boerse_von(isin)?;
        let versand = match (votum, lage.zustand) {
            (Votum::Auslassen, AuftragsZustand::Verworfen) if lage.versand.is_none() => zeit,
            (Votum::Auslassen, _) => return None,
            (_, AuftragsZustand::Gefuellt | AuftragsZustand::Verfallen) => lage.versand?,
            (
                _,
                AuftragsZustand::Verworfen
                | AuftragsZustand::Abgelehnt
                | AuftragsZustand::Storniert,
            ) if lage.gefuellt() == 0 => return Some(Vergleich::KeinEinstieg),
            (_, zustand) if zustand.offen() => return Some(Vergleich::Offen),
            _ => return None,
        };
        if versand < zeit {
            return None;
        }
        let einstieg = papierorder_schluss(isin, versand)?;
        let von = einstieg.frankfurt_tag()?;
        if einstieg > self.bis {
            return Some(Vergleich::Offen);
        }
        let kurs = |tag| self.kurse.get(&(isin, tag)).map(|(_, p)| *p);
        let g = self.grenzen;
        let kauf = g.papierkurs(boerse, kurs(von)?, Rundung::Auf)?;
        if kauf > b.limit {
            return (lage.gefuellt() == 0).then_some(Vergleich::KeinEinstieg);
        }
        let basis = kaufpreis(g, kauf, b.stueck)?;
        if votum != Votum::Auslassen {
            let [fill] = lage.ausfuehrungen.as_slice() else {
                return None;
            };
            if fill.kurszeit != Some(einstieg)
                || fill.kurs != kauf
                || fill.stueck != b.stueck
                || kauf.mal_stueck(b.stueck)?.checked_add(fill.gebuehr)? != basis
            {
                return None;
            }
        }
        let tage = usize::from(plan.map_or(MODELLTAGE, |p| p.handelstage));
        let stichtag = self.bis.frankfurt_tag()?;
        let schluesse: Vec<_> = std::iter::successors(von.plus_tage(1), |d| d.plus_tage(1))
            .take_while(|d| *d <= stichtag)
            .filter(|&d| boerse.handelstag(d) && boerse.schluss(d).is_some_and(|s| s <= self.bis))
            .take(tage)
            .collect();
        if schluesse.len() < tage {
            return Some(Vergleich::Offen);
        }
        let mut bis = *schluesse.last()?;
        let gebucht = if votum == Votum::Auslassen {
            None
        } else {
            match realisiert(self.stand, lage, self.bis)? {
                Verkauf::Offen => return Some(Vergleich::Offen),
                Verkauf::Abgeschlossen(ende, netto) => {
                    bis = bis.max(ende);
                    Some(netto)
                }
            }
        };
        let tag = zeit.frankfurt_tag()?;
        if self
            .wechsel
            .get(isin)
            .is_some_and(|tage| tage.range(tag..=bis).next().is_some())
        {
            return None;
        }
        let preise = schluesse
            .into_iter()
            .map(|d| Some((d, kurs(d)?)))
            .collect::<Option<Vec<_>>>()?;
        let stopp = match b.stopp_bp {
            Some(bp) => Some(Preis::aus_cent(
                kauf.anteil_bp_auf(BP_GANZ.checked_sub(bp)?)?,
            )?),
            None => None,
        };
        let ziel = match plan {
            Some(p) => Some(zielkurs(p.kursziel, kauf)?),
            None => None,
        };
        let ((_, schluss), _) = ausstieg(&preise, stopp, ziel)?;
        let verkauf = g.papierkurs(boerse, schluss, Rundung::Ab)?;
        let modell = erloes(g, verkauf, b.stueck)?.checked_sub(basis)?;
        let vorteil = vorteil_auslassen(modell, gebucht)?;
        Some(Vergleich::Bewertet(Paar {
            bis,
            cent: vorteil.0,
            bp: vorteil.in_bp_von(basis)?,
            votum,
        }))
    }
}

/// Der kleinere Vorteil des Nichtkaufs gegenüber den beiden Kaufverläufen zählt.
fn vorteil_auslassen(modell: Cent, gebucht: Option<Cent>) -> Option<Cent> {
    Cent::NULL.checked_sub(gebucht.map_or(modell, |n| n.max(modell)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ein_gewinn_beim_verkauf_schlaegt_den_modellverlust() {
        let verlust = Cent(-70);
        let gewinn = Cent(125);
        assert_eq!(vorteil_auslassen(verlust, Some(gewinn)), Some(Cent(-125)));
        assert_eq!(vorteil_auslassen(gewinn, Some(verlust)), Some(Cent(-125)));
        assert_eq!(vorteil_auslassen(verlust, Some(Cent(-40))), Some(Cent(40)));
        assert_eq!(vorteil_auslassen(verlust, None), Some(Cent(70)));
        assert_eq!(vorteil_auslassen(Cent(i64::MIN), None), None);
    }

    fn auftrag() -> Result<AuftragsLage, &'static str> {
        Ok(AuftragsLage {
            beleg: depot_journal::AuftragsBeleg {
                nr: 1,
                topf: depot_kern::TopfId::A,
                isin: Isin::neu("DE0007164600").map_err(|_| "ISIN")?,
                richtung: Richtung::Kauf,
                stueck: 5,
                limit: Cent(10_300),
                anlass: Anlass::Umschichtung,
                stopp_bp: None,
                nach: Vec::new(),
            },
            zustand: AuftragsZustand::Verworfen,
            ausfuehrungen: Vec::new(),
            versand: None,
            frist: None,
        })
    }

    #[test]
    fn kein_eingriff_in_verkauf_stopp_tausch_oder_etf() -> Result<(), &'static str> {
        let mut lage = auftrag()?;
        assert!(geeignet(&lage));
        lage.beleg.richtung = Richtung::Verkauf;
        assert!(!geeignet(&lage));
        lage.beleg.anlass = Anlass::Stopp;
        assert!(!geeignet(&lage));
        let mut lage = auftrag()?;
        lage.beleg.nach.push(2);
        assert!(!geeignet(&lage));
        lage.beleg.nach.clear();
        for etf in ETF_ISIN {
            lage.beleg.isin = Isin::neu(etf).map_err(|_| "ETF")?;
            assert!(!geeignet(&lage));
        }
        Ok(())
    }

    #[test]
    fn kein_treffer_bei_limitfehler_kursluecke_split_oder_offenem_versand()
    -> Result<(), &'static str> {
        let mut lage = auftrag()?;
        let isin = lage.beleg.isin.clone();
        let anfang = Datum::neu(2026, 6, 1).ok_or("Montag")?;
        let ende = anfang.plus_tage(1).ok_or("Dienstag")?;
        let zeit = Zeitpunkt::frankfurt(anfang, 8, 0, 0).ok_or("Versand")?;
        let bis = Zeitpunkt::frankfurt(ende, 20, 0, 0).ok_or("Stand")?;
        let preis = Preis::aus_cent(Cent(10_000)).ok_or("Kurs")?;
        let plan = crate::schattenkandidaten::lies_plan("+500", "1").map_err(|()| "Plan")?;
        let mut markt = Marktstand {
            stand: &Stand::default(),
            grenzen: &Grenzen::standard(),
            kurse: BTreeMap::from([((&isin, anfang), (bis, preis))]),
            wechsel: BTreeMap::new(),
            bis,
        };
        let pruefe = |m: &Marktstand<'_>, l: &AuftragsLage| m.paar(l, zeit, Votum::Auslassen, plan);
        assert!(pruefe(&markt, &lage).is_none());
        markt.kurse.insert((&isin, ende), (bis, preis));
        assert!(matches!(pruefe(&markt, &lage), Some(Vergleich::Bewertet(p)) if p.cent > 0));
        lage.beleg.limit = Cent(9_000);
        assert!(matches!(
            pruefe(&markt, &lage),
            Some(Vergleich::KeinEinstieg)
        ));
        lage.beleg.limit = Cent(10_300);
        markt.wechsel.insert(isin.clone(), BTreeSet::from([ende]));
        assert!(pruefe(&markt, &lage).is_none());
        lage.zustand = AuftragsZustand::Unbekannt;
        assert!(matches!(
            markt.paar(&lage, zeit, Votum::Beobachten, plan),
            Some(Vergleich::Offen)
        ));
        Ok(())
    }
}
