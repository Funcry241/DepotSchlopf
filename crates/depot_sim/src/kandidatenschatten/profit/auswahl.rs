//! P1, P4, P5, P6, P7 und P9. Nur Wissen vor dem gemeinsamen Einstieg.
use super::*;
use crate::schattenkandidaten::{Beratungslauf, vergleichsziele};
use depot_journal::{KiZweck, ki_einstellungen::KiKontobereich};
use depot_kern::liste::beobachtungsliste;

struct Rang {
    ziel: Ziel,
    trend: i64,
    bewegung: i64,
}

pub(super) struct Auswahl {
    pub varianten: BTreeMap<&'static str, Plan>,
    pub notiz: String,
}
pub(super) struct Plan {
    pub ziele: Vec<Ziel>,
    pub kosten: Option<Cent>,
    pub verzug: u8,
}

impl Auswahl {
    fn neu(&mut self, name: &'static str, ziele: &[Ziel], kosten: Option<Cent>, verzug: u8) {
        self.varianten.insert(
            name,
            Plan {
                ziele: ziele.to_vec(),
                kosten,
                verzug,
            },
        );
    }
    fn einfach(&mut self, name: &'static str, ziele: &[Ziel]) {
        self.neu(name, ziele, Some(Cent::NULL), 0);
    }
}

fn rang(
    isin: &Isin,
    tag: Datum,
    kurse: &BTreeMap<(&Isin, Datum), Preis>,
    marktstand: &Markt<'_>,
) -> Option<Rang> {
    let mut datum = Boerse::Xetra.bezugstag(tag)?;
    let neu = *kurse.get(&(isin, datum))?;
    let mut letzter = neu;
    let mut bewegung = 0i64;
    for _ in 0..20 {
        datum = Boerse::Xetra.bezugstag(datum)?;
        let alt = *kurse.get(&(isin, datum))?;
        bewegung = bewegung.checked_add(letzter.checked_sub(alt)?.abs()?.in_bp_von(alt)?)?;
        letzter = alt;
    }
    if marktstand.kapitalwechsel(isin, datum, tag).is_some() {
        return None;
    }
    Some(Rang {
        ziel: Ziel {
            isin: isin.clone(),
            limit: neu.mal_bp(10_100, Rundung::Ab)?,
            anteil: 10_000,
        },
        trend: neu.checked_sub(letzter)?.in_bp_von(letzter)?,
        bewegung,
    })
}

fn korb(werte: &[Rang], risiko: bool) -> Option<Vec<Ziel>> {
    let gewicht = |reihe: &Rang| {
        if risiko {
            100_000_000_i64.checked_div(reihe.bewegung.max(1))
        } else {
            Some(1)
        }
    };
    let summe = werte
        .iter()
        .try_fold(0i64, |auswahl, reihe| auswahl.checked_add(gewicht(reihe)?))?;
    werte
        .iter()
        .map(|reihe| {
            let mut ziel = reihe.ziel.clone();
            ziel.anteil = gewicht(reihe)?
                .checked_mul(10_000)?
                .checked_div(summe)?
                .min(4_000);
            Some(ziel)
        })
        .collect()
}

fn nachrichten(stand: &Stand, tag: Datum, bis: Zeitpunkt) -> Option<BTreeSet<Isin>> {
    let liste = beobachtungsliste().ok()?;
    let seit = Boerse::Xetra.schluss(Boerse::Xetra.bezugstag(tag)?)?;
    let mut vorhanden = false;
    let mut werte = BTreeSet::new();
    let mut gesehen = BTreeSet::new();
    for meldung in stand.nachrichten_bis_stichtag(tag)? {
        if meldung.zeit() <= seit
            || meldung.zeit() > bis
            || meldung.abruf() > bis
            || !gesehen.insert((meldung.quelle(), meldung.text()))
        {
            continue;
        }
        vorhanden = true;
        werte.extend(
            super::super::firmenbezug::zuordnung(meldung.quelle(), meldung.text(), &liste)
                .bestaetigt
                .into_keys(),
        );
    }
    vorhanden.then_some(werte)
}

pub(in crate::kandidatenschatten) fn kosten(
    stand: &Stand,
    lauf: &Beratungslauf,
    solo: Option<TopfId>,
) -> Option<Cent> {
    let ki = stand.ki();
    let mut summe = Cent::NULL;
    let mut erst = BTreeSet::new();
    for nr in lauf.buchungen.clone() {
        if ki.buchungsbereich(nr)? != KiKontobereich::Papier {
            continue;
        }
        let beleg = ki.buchungen().get(nr)?;
        let (zweck, bezahlt) = ki.buchungsbeleg(nr)?;
        if !matches!(
            zweck,
            KiZweck::Erstmeinung | KiZweck::Zweitmeinung | KiZweck::Abstimmung
        ) || solo
            .is_some_and(|datum| datum.berater() != beleg.berater || zweck != KiZweck::Erstmeinung)
        {
            continue;
        }
        if !bezahlt || beleg.datum != lauf.tag {
            return None;
        }
        if zweck == KiZweck::Erstmeinung {
            erst.insert(beleg.berater);
        }
        summe = summe.checked_add(beleg.reserviert)?;
    }
    [TopfId::A, TopfId::B]
        .iter()
        .filter(|&&id| solo.is_none_or(|t| t == id))
        .all(|id| erst.contains(&id.berater()))
        .then_some(summe)
}

#[derive(Default)]
pub(super) struct Urteile {
    pub sortierung: BTreeMap<usize, bool>,
    pub qwen: BTreeMap<(Datum, usize, TopfId, Isin), bool>,
    pub neuro: super::Rangprobe,
}

fn neuro(auswahl: &mut Auswahl, tag: Datum, urteile: &Urteile) {
    let Some(plan) = auswahl.varianten.get("Gemeinsam") else {
        return;
    };
    let kosten = plan.kosten;
    if plan.ziele.is_empty() {
        return;
    }
    let mut basis = Vec::new();
    let mut modell = Vec::new();
    for ziel in &plan.ziele {
        let Some(&(alt, neu)) = urteile.neuro.get(&(tag, ziel.isin.clone())) else {
            auswahl
                .notiz
                .push_str(" · Neuro2026 ohne vollständige Ranggruppe");
            return;
        };
        if alt {
            basis.push(ziel.clone());
        }
        if neu {
            modell.push(ziel.clone());
        }
    }
    auswahl.neu("Grundrang rückblickend", &basis, kosten, 0);
    auswahl.neu("Neuro rückblickend", &modell, kosten, 0);
}

fn beratung(
    auswahl: &mut Auswahl,
    stand: &Stand,
    lauf: &Beratungslauf,
    start: Zeitpunkt,
    urteile: &Urteile,
) {
    let belege: BTreeSet<_> = phasenbelege(stand)
        .into_iter()
        .filter(|p| p.tag == lauf.tag && p.lauf == lauf.lauf)
        .map(|p| (p.topf, p.phase))
        .collect();
    let alle = vergleichsziele(stand);
    for (name, solo) in [
        ("Dachs", Some(TopfId::A)),
        ("Maus", Some(TopfId::B)),
        ("Gemeinsam", None),
    ] {
        let phase = if solo.is_some() {
            Phase::Erstmeinung
        } else {
            Phase::Gemeinsam
        };
        let benoetigt = |topf| solo.is_none_or(|id| id == topf);
        if [TopfId::A, TopfId::B]
            .iter()
            .any(|&datum| benoetigt(datum) && !belege.contains(&(datum, phase)))
        {
            let _ = write!(auswahl.notiz, " · {name} Phase fehlt");
            continue;
        }
        let mut ziele = BTreeMap::new();
        let mut qwen = BTreeMap::new();
        let mut veto = BTreeSet::new();
        let mut komplett = true;
        let mut unklar = false;
        let mut fremd = 0usize;
        for kandidat in alle.iter().filter(|kandidat| {
            kandidat.tag == lauf.tag
                && kandidat.lauf == Some(lauf.lauf)
                && benoetigt(kandidat.topf)
                && kandidat.phase == phase
                && kandidat.ziel_bp > 0
        }) {
            if boerse_von(&kandidat.isin) != Some(Boerse::Xetra)
                || !VERGLEICH_ISIN.contains(&kandidat.isin.als_str())
            {
                fremd = fremd.saturating_add(1);
                continue;
            }
            let Some(limit) = kandidat.limit.filter(|_| {
                kandidat
                    .bereit_ab
                    .is_some_and(|ziel| ziel < start && ziel.frankfurt_tag() == Some(lauf.tag))
            }) else {
                unklar = true;
                continue;
            };
            let ziel = Ziel {
                isin: kandidat.isin.clone(),
                limit,
                anteil: 3333,
            };
            if ziele
                .insert(kandidat.isin.clone(), ziel.clone())
                .is_some_and(|alt: Ziel| alt.limit != limit)
            {
                unklar = true;
            }
            match urteile
                .qwen
                .get(&(lauf.tag, lauf.lauf, kandidat.topf, kandidat.isin.clone()))
            {
                Some(false) => {
                    qwen.insert(kandidat.isin.clone(), ziel);
                }
                Some(true) => {
                    veto.insert(kandidat.isin.clone());
                }
                None => komplett = false,
            }
        }
        if unklar || ziele.len() > 3 {
            let _ = write!(
                auswahl.notiz,
                " · {name} Zeitpunkt, Limit oder Plätze unklar"
            );
            continue;
        }
        let ziele: Vec<_> = ziele.into_values().collect();
        let _ = write!(
            auswahl.notiz,
            " · {name} {} Ziele im Profil, {fremd} außerhalb",
            ziele.len()
        );
        let preis = kosten(stand, lauf, solo);
        auswahl.neu(name, &ziele, preis, 0);
        if solo.is_none() {
            qwen.retain(|i, _| !veto.contains(i));
            varianten(auswahl, &ziele, preis, komplett, qwen);
        }
    }
}
fn varianten(
    auswahl: &mut Auswahl,
    ziele: &[Ziel],
    preis: Option<Cent>,
    komplett: bool,
    qwen: BTreeMap<Isin, Ziel>,
) {
    for (abstand, variante) in [
        (1, "Gemeinsam +1"),
        (3, "Gemeinsam +3"),
        (5, "Gemeinsam +5"),
    ] {
        auswahl.neu(variante, ziele, preis, abstand);
    }
    if komplett && !ziele.is_empty() {
        auswahl.neu(
            "Mit Qwen",
            &qwen.into_values().collect::<Vec<_>>(),
            preis,
            0,
        );
    } else {
        auswahl
            .notiz
            .push_str(" · Qwen ohne vollständige rechtzeitige Gegenprobe");
    }
}
pub(super) fn plane(
    stand: &Stand,
    marktstand: &Markt<'_>,
    lauf: &Beratungslauf,
    etf: &Isin,
    urteile: &Urteile,
) -> Option<Auswahl> {
    let tag = lauf.tag;
    let zeit = stand.wissensstichtag(tag)?;
    let start = Boerse::Xetra.schluss(zieltag(etf, tag, 1)?)?;
    if zeit > marktstand.jetzt
        || zeit.frankfurt_tag() != Some(tag)
        || zeit >= start
        || !Boerse::Xetra.handelstag(tag)
    {
        return None;
    }
    let mut auswahl = Auswahl {
        varianten: BTreeMap::new(),
        notiz: String::new(),
    };
    let mut kurse = BTreeMap::new();
    let mut grenze = tag;
    for _ in 0..21 {
        grenze = Boerse::Xetra.bezugstag(grenze)?;
    }
    for beleg in stand.kurse_bis_stichtag(tag)? {
        let kurs = beleg.kurs();
        let datum = kurs.handelstag();
        if datum >= grenze
            && datum < tag
            && beleg.abruf() <= zeit
            && kurs.zeitpunkt() <= zeit
            && kurs.herkunft() == Herkunft::Quelle
            && Boerse::Xetra.schluss(datum) == Some(kurs.zeitpunkt())
        {
            kurse.entry((beleg.isin(), datum)).or_insert(kurs.preis());
        }
    }
    let vor = Boerse::Xetra.bezugstag(tag)?;
    if let Some(p) = kurse.get(&(etf, vor)) {
        auswahl.einfach(
            "EUNL",
            &[Ziel {
                isin: etf.clone(),
                limit: p.mal_bp(10_100, Rundung::Ab)?,
                anteil: 10_000,
            }],
        );
    }
    beratung(&mut auswahl, stand, lauf, start, urteile);
    neuro(&mut auswahl, tag, urteile);
    let reihe: Option<Vec<_>> = marktstand
        .korb
        .iter()
        .filter(|isin| boerse_von(isin) == Some(Boerse::Xetra))
        .map(|isin| rang(isin, tag, &kurse, marktstand))
        .collect();
    if let Some(mut reihe) = reihe.filter(|reihe| reihe.len() == 10) {
        reihe.sort_by_key(|x| (std::cmp::Reverse(x.trend), x.ziel.isin.clone()));
        auswahl.einfach("Gleichgewicht", &korb(&reihe, false)?);
        auswahl.einfach("Stärke", &korb(reihe.get(..3)?, false)?);
        auswahl.einfach("Risikogewicht", &korb(reihe.get(..3)?, true)?);
        auswahl.einfach("Gegenbewegung", &korb(reihe.get(7..)?, false)?);
        let mut spitze = reihe.first()?.ziel.clone();
        spitze.anteil = 3333;
        auswahl.einfach("Ein Platz", std::slice::from_ref(&spitze));
        if let Some(treffer) = nachrichten(stand, tag, zeit) {
            let liste: Vec<_> = korb(reihe.get(..3)?, false)?
                .into_iter()
                .filter(|ziel| treffer.contains(&ziel.isin))
                .collect();
            let _ = write!(auswahl.notiz, " · Firmenbezug bei {} von drei", liste.len());
            auswahl.einfach("Mit Meldung", &liste);
        } else {
            auswahl.notiz.push_str(" · Nachrichtenlage offen");
        }
    } else {
        auswahl
            .notiz
            .push_str(" · Rang mangels vollständiger Vorgeschichte offen");
    }
    Some(auswahl)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bewegung_begrenzt_gewicht_und_rest_bleibt_bar() -> Result<(), String> {
        let (isin, ..) = super::super::tests::basis()?;
        let werte = [1, 10, 10].map(|bewegung| Rang {
            bewegung,
            trend: 0,
            ziel: Ziel {
                isin: isin.clone(),
                anteil: 0,
                limit: Cent(10_000),
            },
        });
        let anteile = |risiko| {
            korb(&werte, risiko)
                .map(|liste| liste.into_iter().map(|z| z.anteil).collect::<Vec<_>>())
        };
        assert_eq!(anteile(false), Some(vec![3333, 3333, 3333]));
        assert_eq!(anteile(true), Some(vec![4000, 833, 833]));
        Ok(())
    }
    #[test]
    fn rang_nur_aus_lueckenlosen_vortagen() -> Result<(), String> {
        let (isin, tag, _, ende, jetzt) = super::super::tests::basis()?;
        let stand = Stand::default();
        let m = markt(&stand, ende, jetzt);
        let mut preise = BTreeMap::new();
        let mut vorher = tag;
        for _ in 0..21 {
            vorher = Boerse::Xetra.bezugstag(vorher).ok_or("Tag")?;
            preise.insert(
                (&isin, vorher),
                Preis::aus_cent(Cent(10_000)).ok_or("Preis")?,
            );
        }
        preise.insert((&isin, tag), Preis::aus_cent(Cent(20_000)).ok_or("Preis")?);
        assert_eq!(rang(&isin, tag, &preise, &m).map(|r| r.trend), Some(0));
        preise.remove(&(&isin, vorher));
        assert!(rang(&isin, tag, &preise, &m).is_none());
        Ok(())
    }
}
