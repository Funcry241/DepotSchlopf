//! Aus zwei getrennten Bewertungen eine Tageszeile bilden. Keine Ableitung
//! eines Arms aus dem anderen und keine Übernahme fertiger Differenzen.
use super::{
    BRUCH, Boerse, Cent, Datum, Ergebnis, Path, Zeitpunkt, binde_mit, lies, rechnung, sha256_hex,
};
use std::collections::BTreeSet;

pub(super) struct Tag<'a> {
    pub stand: &'a depot_journal::Stand,
    pub pfad: &'a Path,
    pub datum: Datum,
    pub kopf: &'a str,
    pub versionen: (u32, u32),
    pub kapital: (Cent, Cent),
}

struct Bewertung<'a> {
    quelle: &'a str,
    rang: &'a str,
    daten: String,
}

fn bewerte<'a>(
    zeile: &'a str,
    plan: &str,
    vorher: Cent,
    stand: &depot_journal::Stand,
    bis: Zeitpunkt,
) -> Ergebnis<Bewertung<'a>> {
    let teile: Vec<_> = zeile.split_ascii_whitespace().collect();
    let [bezug, quelle, bar, bestand, kosten, rang] = teile.as_slice() else {
        return Err(BRUCH);
    };
    if *bezug != plan
        || !rechnung::hash(quelle)
        || quelle == bezug
        || kosten.split(':').count() != 6
    {
        return Err(BRUCH);
    }
    let betrag = |s: &str| {
        s.parse::<i64>()
            .ok()
            .filter(|x| *x >= 0)
            .map(Cent)
            .ok_or(BRUCH)
    };
    // Marktwert einschließlich Forderungen und freie Mittel vor Tageskosten.
    // Verpasste Füllungen ändern den Bestand nicht.
    let brutto = betrag(bar)?
        .checked_add(marktwert(stand, bis, bestand)?)
        .and_then(|b| b.checked_sub(vorher))
        .ok_or(BRUCH)?;
    Ok(Bewertung {
        quelle,
        rang,
        daten: format!("{}:0:{kosten}", brutto.0),
    })
}

impl Tag<'_> {
    pub(super) fn bindung(
        &self,
        jetzt: Option<Zeitpunkt>,
        wahl: Option<&super::abend::Plan>,
    ) -> Ergebnis<String> {
        let tag = self.datum;
        let grenze = Zeitpunkt::frankfurt(tag, 9, 0, 0).ok_or(BRUCH)?;
        let fix = self.pfad.join(format!("{tag}.fix"));
        let praefix = format!("{}{} {} ", self.kopf, self.versionen.0, self.versionen.1);
        let erlaubt = |t: Zeitpunkt, plan: &str| {
            t.frankfurt_tag() == Some(tag)
                && plan.starts_with(&praefix)
                && (t < grenze
                    || (matches!(wahl,Some(super::abend::Plan::Ausfall(beleg)) if beleg.ends_with("|grund=unvollendet"))
                        && plan
                            .strip_prefix(&praefix)
                            .is_some_and(|s| s.starts_with("Ausfall-unvollendet "))
                        && Boerse::Xetra.schluss(tag).is_some_and(|s| t < s)))
        };
        if let Some(t) = jetzt.filter(|t| t.frankfurt_tag() == Some(tag))
            && !fix.try_exists().map_err(|_| BRUCH)?
        {
            let plan = lies(&self.pfad.join(format!("{tag}.plan")))?;
            if !erlaubt(t, &plan) {
                return Err(BRUCH);
            }
            binde_mit(
                &fix,
                &format!("{t} {plan}"),
                true,
                &[(format!("{tag}.plan"), tag, plan)],
            )?;
        }
        let text = lies(&fix)?;
        let (zeit, plan) = text.split_once(' ').ok_or(BRUCH)?;
        let t = Zeitpunkt::lies(zeit).ok_or(BRUCH)?;
        if !erlaubt(t, plan) {
            return Err(BRUCH);
        }
        Ok(text)
    }

    pub fn liefere(
        &self,
        jetzt: Option<Zeitpunkt>,
        quellen: &mut BTreeSet<String>,
    ) -> Ergebnis<String> {
        let tag = self.datum;
        let fix = self.bindung(jetzt, None)?;
        let felder: Vec<_> = fix.split_ascii_whitespace().skip(6).collect();
        let [alt, neu, ids] = felder.as_slice() else {
            return Err(BRUCH);
        };
        let alttext = lies(&self.pfad.join(format!("{tag}.alt")))?;
        let neutext = lies(&self.pfad.join(format!("{tag}.neu")))?;
        let roh = self.pfad.join(format!("{tag}.roh"));
        let bis = if roh.try_exists().map_err(|_| BRUCH)? {
            lies(&roh)?
                .split_ascii_whitespace()
                .next()
                .and_then(Zeitpunkt::lies)
                .ok_or(BRUCH)?
        } else {
            jetzt.ok_or(BRUCH)?
        };
        if bis.frankfurt_tag() != Some(tag) || bis < Boerse::Xetra.schluss(tag).ok_or(BRUCH)? {
            return Err(BRUCH);
        }
        let a = bewerte(&alttext, alt, self.kapital.0, self.stand, bis)?;
        let b = bewerte(&neutext, neu, self.kapital.1, self.stand, bis)?;
        for hash in [*alt, *neu, a.quelle, b.quelle] {
            if !rechnung::hash(hash) || !quellen.insert(hash.to_owned()) {
                return Err("Doppelter Quellbeleg");
            }
        }
        let rang = match (a.rang, b.rang) {
            ("-", "-") => "-".to_owned(),
            (x, y) => format!("{x}:{y}"),
        };
        let quelle = sha256_hex(format!("{fix}\n{alttext}\n{neutext}").as_bytes());
        if !quellen.insert(quelle.clone()) {
            return Err("Doppelter Quellbeleg");
        }
        let zeile = format!("{}{quelle} {ids} {rang} {} {}", self.kopf, a.daten, b.daten);
        let ende = Boerse::Xetra.schluss(tag).ok_or(BRUCH)?;
        let aktiv = jetzt.is_some_and(|t| t.frankfurt_tag() == Some(tag) && t >= ende);
        binde_mit(
            &self.pfad.join(format!("{tag}.in")),
            &zeile,
            aktiv,
            &[
                (format!("{tag}.alt"), tag, alttext),
                (format!("{tag}.neu"), tag, neutext),
            ],
        )?;
        Ok(zeile)
    }
}

pub(in crate::analyse::beobachtung) fn marktwert(
    stand: &depot_journal::Stand,
    bis: Zeitpunkt,
    positionen: &str,
) -> Ergebnis<Cent> {
    if positionen == "-" {
        return Ok(Cent::NULL);
    }
    let tag = bis.frankfurt_tag().ok_or(BRUCH)?;
    let mut gesehen = BTreeSet::new();
    let mut fein = 0_i64;
    for position in positionen.split(',') {
        let (isin, anzahl) = position.split_once('=').ok_or(BRUCH)?;
        let stueck = anzahl.parse::<i64>().map_err(|_| BRUCH)?;
        if stueck <= 0 || !gesehen.insert(isin) {
            return Err(BRUCH);
        }
        let mut preis = None;
        for b in stand
            .kurse()
            .iter()
            .take_while(|b| b.abruf() <= bis)
            .filter(|b| {
                b.isin().als_str() == isin
                    && b.kurs().handelstag() == tag
                    && depot_lage::handelsvergleich::ist_quellen_schlusskurs(b)
            })
        {
            let p = b.kurs().preis().fein();
            if preis.is_some_and(|alt| alt != p) {
                return Err("Schlusskurs widersprüchlich");
            }
            preis = Some(p);
        }
        fein = fein
            .checked_add(
                preis
                    .ok_or("Zeitgerechter Schlusskurs fehlt")?
                    .checked_mul(stueck)
                    .ok_or(BRUCH)?,
            )
            .ok_or(BRUCH)?;
    }
    depot_kern::Preis::aus_fein(fein)
        .als_cent()
        .ok_or("Bestand nicht centgenau")
}
