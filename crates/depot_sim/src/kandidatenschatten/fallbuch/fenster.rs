use super::super::{Markt, Phase, erloes, kaufpreis};
use super::{AuftragsLage, Cent, Fall, Richtung, Zeitpunkt, ausgefuehrt, datum, verkauf};
use depot_journal::aufloesung::zieltag;
use depot_kern::{
    Boerse, Isin, Rundung,
    liste::{boerse_von, papierorder_schluss},
};
use verkauf::Verkauf;

fn kauf(m: &Markt<'_>, v: &Verkauf, h: u8, verzicht: bool) -> Option<String> {
    let bis = zieltag(&v.isin, v.tag, h)?;
    let platz = boerse_von(&v.isin)?;
    if platz.schluss(bis)? > m.jetzt {
        return Some("Frist läuft".into());
    }
    let etf = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).ok()?;
    let x = Boerse::Xetra;
    let bar = if verzicht {
        Cent::NULL
    } else {
        if m.kapitalwechsel(&v.isin, v.tag, bis).is_some() {
            return Some("Kapitalmaßnahme".into());
        }
        let geld = m.g.papierkurs(platz, m.kurs(&v.isin, bis)?, Rundung::Ab)?;
        erloes(&m.g, geld, v.stueck)?.checked_sub(v.netto)?
    };
    let gegen = || {
        if platz != x || m.kapitalwechsel(&etf, v.tag, bis).is_some() {
            return None;
        }
        let brief = m.g.papierkurs(x, m.kurs(&etf, v.tag)?, Rundung::Auf)?;
        let geld = m.g.papierkurs(x, m.kurs(&etf, bis)?, Rundung::Ab)?;
        bar.checked_add(v.netto)?
            .checked_sub(verkauf::wiederanlage(&m.g, v.netto, brief, geld)?)
    };
    Some(paar(gegen(), bar))
}

fn paar(etf: Option<Cent>, bar: Cent) -> String {
    let e = etf.map_or_else(|| "EUNL offen".to_owned(), |c| c.0.to_string());
    format!("{e} / {}", bar.0)
}

fn bestand(m: &Markt<'_>, v: &Verkauf, h: u8, halten: bool) -> Option<String> {
    match verkauf::fenster(m, v, h)? {
        verkauf::Fenster::Fertig { bar, eunl, .. } => {
            let diff = if halten { Cent::NULL } else { bar };
            Some(paar(eunl.and_then(|e| diff.checked_sub(e)), diff))
        }
        verkauf::Fenster::Offen => Some("Frist läuft".into()),
        verkauf::Fenster::Luecke => None,
    }
}

fn probe(m: &Markt<'_>, f: &Fall, zeit: Option<Zeitpunkt>, h: u8) -> Option<String> {
    if f.art() == "Widerspruch" {
        return Some("Widerspruch".into());
    }
    if let Some(p) = &f.bestand
        && f.art() != "Kauf"
    {
        let tag = p.vergleichstag()?;
        if m.kapitalwechsel(&p.isin, p.tag, tag).is_some() {
            return None;
        }
        let kurs =
            m.g.papierkurs(boerse_von(&p.isin)?, m.kurs(&p.isin, tag)?, Rundung::Ab)?;
        let v = Verkauf {
            tag,
            isin: p.isin.clone(),
            stueck: p.stueck,
            netto: erloes(&m.g, kurs, p.stueck)?,
        };
        return bestand(m, &v, h, f.art() == "Halten");
    }
    if f.ideen.is_empty() {
        return Some("Budget offen / 0".into());
    }
    let verzicht = f.art() == "Verzicht";
    let k = if verzicht {
        f.ideen.values().next()?
    } else {
        f.ideen.get(&Phase::Gemeinsam)?
    };
    let Some(wahlzeit) = zeit else {
        return Some("Wahlzeit offen".into());
    };
    let tag = papierorder_schluss(&k.isin, wahlzeit)?.frankfurt_tag()?;
    if m.kapitalwechsel(&k.isin, k.tag, tag).is_some() {
        return None;
    }
    let stueck = k.stueck.filter(|n| *n > 0)?;
    let kurs =
        m.g.papierkurs(boerse_von(&k.isin)?, m.kurs(&k.isin, tag)?, Rundung::Auf)?;
    if !verzicht && kurs > k.limit? {
        return Some("Limit verfehlt".into());
    }
    let netto = kaufpreis(&m.g, if verzicht { k.limit? } else { kurs }, stueck)?;
    kauf(
        m,
        &Verkauf {
            tag,
            isin: k.isin.clone(),
            stueck,
            netto,
        },
        h,
        verzicht,
    )
}

pub(super) fn werte(
    m: &Markt<'_>,
    a: Option<&AuftragsLage>,
    f: Option<&Fall>,
    zeit: Option<Zeitpunkt>,
) -> String {
    let fenster = |h| {
        let Some(a) = a else {
            return probe(m, f?, zeit, h);
        };
        if a.zustand.offen() || a.ausfuehrungen.is_empty() {
            return Some("keine Endfüllung".into());
        }
        let Some((tag, true)) = datum(a) else {
            return Some("Fülltag unklar".into());
        };
        let v = ausgefuehrt(a, tag)?;
        match a.beleg.richtung {
            Richtung::Kauf => kauf(m, &v, h, false),
            Richtung::Verkauf => bestand(m, &v, h, false),
        }
    };
    verkauf::TAGE
        .map(|h| fenster(h).unwrap_or_else(|| "Datenlücke / Kapitalmaßnahme".into()))
        .join(" | ")
}
