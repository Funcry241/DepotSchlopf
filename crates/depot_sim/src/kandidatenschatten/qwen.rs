//! Papierforschung. Die Blindfrage wird getrennt von jedem späteren Befund gebaut.
use super::{
    BTreeMap, BTreeSet, Boerse, Cent, Datum, Isin, Markt, Phase, Preis, Rundung, Stand, Zeitpunkt,
    beratungslaeufe, boerse_von, entscheidungen, erloes, kaufpreis, kaufthesen, markt,
    modell_stueck, papierorder_schluss, phasenbelege, positionen, verkauf,
};
use crate::ausfuehrung::Richtung;
use crate::schattenkandidaten::kandidaten;
use depot_journal::{AuftragsLage, aufloesung::zieltag};
use depot_kern::{TopfId, abdruck::sha256_hex};
use std::fmt::Write as _;

/// Stammt aus der belegten Phase, unabhängig von der Beschriftung und vom Modelltext.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Herkunft {
    Erstmeinung(TopfId),
    Abstimmung,
}

impl Herkunft {
    pub fn name(self) -> &'static str {
        match self {
            Self::Erstmeinung(topf) => wer(topf),
            Self::Abstimmung => "Abstimmung",
        }
    }
}

/// Nur für die Auswertung. Kein Teil der Anfrage und auch kein Teil ihres Schlüssels.
#[derive(Debug)]
pub struct Kaufprobe {
    pub herkunft: Herkunft,
    pub bereit_ab: Option<Zeitpunkt>,
    /// Erwartete und erzielte Nettodifferenz zum EUNL-Kurs in Basispunkten.
    pub nach_5: Option<(i64, i64)>,
    pub nach_60: Option<(i64, i64)>,
}

#[derive(Debug)]
pub struct Fall {
    pub id: String,
    pub tag: Datum,
    pub art: &'static str,
    pub quelle: String,
    pub blind: String,
    pub vergleich: String,
    pub schluss: Option<Zeitpunkt>,
    pub vorteil: Option<i64>,
    pub kauf: Option<Kaufprobe>,
}

fn wer(t: TopfId) -> &'static str {
    match t {
        TopfId::A => "Dachs",
        TopfId::B => "Maus",
    }
}

impl Fall {
    fn neu(tag: Datum, art: &'static str, quelle: String, blind: String) -> Self {
        let id = sha256_hex(format!("Q1v1|{tag}|{art}|{quelle}|{blind}").as_bytes());
        Self {
            id,
            tag,
            art,
            quelle,
            blind,
            vergleich: String::new(),
            schluss: None,
            vorteil: None,
            kauf: None,
        }
    }
}

// Alle Varianten verwenden dasselbe Enddatum und dasselbe anfängliche Budget.
fn gewinn(
    m: &Markt<'_>,
    i: &Isin,
    von: Datum,
    bis: Datum,
    budget: Cent,
    order: Option<(u64, Cent)>,
) -> Option<i64> {
    let b = Boerse::Xetra;
    if boerse_von(i) != Some(b)
        || von >= bis
        || b.schluss(bis)? > m.jetzt
        || m.kapitalwechsel(i, von, bis).is_some()
    {
        return None;
    }
    let kauf = m.g.papierkurs(b, m.kurs(i, von)?, Rundung::Auf)?;
    let n = if let Some((n, limit)) = order {
        if kauf > limit {
            return None;
        }
        n
    } else {
        modell_stueck(&m.g, Preis::aus_cent(budget)?, budget, kauf)?
    };
    let bezahlt = kaufpreis(&m.g, kauf, n)?;
    if n == 0 || bezahlt > budget {
        return None;
    }
    let ende = m.g.papierkurs(b, m.kurs(i, bis)?, Rundung::Ab)?;
    erloes(&m.g, ende, n)?
        .checked_sub(bezahlt)?
        .in_bp_von(budget)
}

fn zahl(v: Option<i64>) -> String {
    v.map_or_else(|| "offen".into(), |x| format!("{x:+}"))
}
fn etf() -> Option<Isin> {
    Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).ok()
}

fn einstieg(
    m: &Markt<'_>,
    f: &mut Fall,
    i: &Isin,
    start: Zeitpunkt,
    n: u64,
    limit: Cent,
) -> Option<()> {
    let von = start.frankfurt_tag()?;
    if boerse_von(i) != Some(Boerse::Xetra) || von < f.tag || n == 0 {
        return None;
    }
    let bis = zieltag(i, von, 20)?;
    let budget = kaufpreis(&m.g, limit, n)?;
    let referenz = gewinn(m, &etf()?, von, bis, budget, None);
    let _ = write!(
        f.vergleich,
        " · bis {bis} in bp gegen Bar, EUNL {}",
        zahl(referenz)
    );
    for d in [0, 1, 3, 5] {
        let ab = zieltag(i, von, d)?;
        let wert = if m.kapitalwechsel(i, f.tag, ab).is_none() {
            gewinn(m, i, ab, bis, budget, Some((n, limit)))
        } else {
            None
        };
        let verfehlt = Boerse::Xetra.schluss(ab)? <= m.jetzt
            && m.kapitalwechsel(i, f.tag, ab).is_none()
            && m.kurs(i, ab)
                .and_then(|p| m.g.papierkurs(Boerse::Xetra, p, Rundung::Auf))
                .is_some_and(|p| p > limit);
        let _ = write!(
            f.vergleich,
            " · +{d} {}",
            if verfehlt {
                "Limit verfehlt".into()
            } else {
                zahl(wert)
            }
        );
        if let Some(delta) = wert.zip(referenz).and_then(|(w, r)| w.checked_sub(r)) {
            let _ = write!(f.vergleich, " ({delta:+} gegen EUNL)");
        }
        if d == 0 {
            f.schluss = Some(start);
            f.vorteil = wert;
        }
    }
    Some(())
}

fn korb(m: &Markt<'_>, tag: Datum) -> Option<String> {
    let i = etf()?;
    let ab = zieltag(&i, tag, 1)?;
    let bis = zieltag(&i, ab, 20)?;
    let budget = Cent(100_000);
    let mut s = format!(
        " · Modell je 1.000 EUR · {ab} bis {bis} · EUNL {} bp",
        zahl(gewinn(m, &i, ab, bis, budget, None))
    );
    let mut werte = Vec::new();
    for id in m
        .korb
        .iter()
        .filter(|id| boerse_von(id) == Some(Boerse::Xetra))
    {
        let w = gewinn(m, id, ab, bis, budget, None);
        let _ = write!(s, " · {id} {}", zahl(w));
        werte.push(w);
    }
    let alle = werte.into_iter().collect::<Option<Vec<_>>>();
    if let Some(v) = alle
        && let Some(mittel) = entscheidungen::mittel(&v)
    {
        let _ = write!(
            s,
            " · Mittel {mittel:+} bp · entgangene Gewinne {} · vermiedene Verluste {}",
            v.iter().filter(|x| **x > 0).count(),
            v.iter().filter(|x| **x < 0).count()
        );
    } else {
        s.push_str(" · Korb unvollständig");
    }
    Some(s)
}

// Keine revidierten oder erst später eingetroffenen Kurse an die Blindprüfung geben.
fn vorgeschichte(m: &Markt<'_>, isin: &Isin, tag: Datum) -> String {
    let preise: Vec<_> = m
        .kurse
        .range((isin, Datum::neu(1900, 1, 1).unwrap_or(tag))..(isin, tag))
        .rev()
        .filter(|(_, (abruf, _))| abruf.frankfurt_tag().is_some_and(|d| d < tag))
        .take(5)
        .map(|(_, (_, preis))| preis.cent_text())
        .collect();
    format!("Frühere Schlusskurse in Cent, jüngster zuerst {preise:?}.")
}

fn kaufprobe(
    m: &Markt<'_>,
    k: &crate::schattenkandidaten::Kandidat,
    herkunft: Herkunft,
    these: Option<&crate::schattenkandidaten::Kaufthese>,
) -> Kaufprobe {
    let prognose = |tage, erwartung: Option<i64>| {
        let soll = erwartung?;
        if k.phase != Phase::Erstmeinung {
            return None;
        }
        let super::Thesenstand::Bewertet {
            netto_gegen_eunl_bp,
            ..
        } = m.gegenrechnung(k, tage)?
        else {
            return None;
        };
        Some((soll, netto_gegen_eunl_bp))
    };
    Kaufprobe {
        herkunft,
        bereit_ab: k.bereit_ab,
        nach_5: prognose(5, these.and_then(|t| t.netto_eunl_5_bp)),
        nach_60: prognose(60, these.and_then(|t| t.netto_eunl_60_bp)),
    }
}

pub(super) fn ideen(
    s: &Stand,
    m: &Markt<'_>,
    faelle: &mut Vec<Fall>,
    mut pruefe: impl FnMut(&crate::schattenkandidaten::Kandidat, &Fall),
    nur_kauf: bool,
) {
    let laeufe = BTreeSet::from_iter(beratungslaeufe(s).into_iter().map(|l| (l.tag, l.lauf)));
    let phasen = BTreeSet::from_iter(
        phasenbelege(s)
            .into_iter()
            .filter(|p| laeufe.contains(&(p.tag, p.lauf)) && p.tag <= m.bis)
            .map(|p| (p.tag, p.lauf, p.topf, p.phase)),
    );
    let thesen = kaufthesen(s);
    let gefragt = (!nur_kauf).then(|| crate::schattenkandidaten::kaufthesen_gefragt(s));
    let quellen = crate::schattenkandidaten::kaufquellen(s);
    // Eine Bereitstellung vor dem Beratungstag darf auch den Vergleich
    // über 5 und 60 Handelstage nicht in die Vergangenheit verschieben.
    let mut alle = kandidaten(s);
    alle.retain(|k| {
        k.bereit_ab
            .is_none_or(|ab| ab <= m.jetzt && ab.frankfurt_tag().is_some_and(|tag| tag >= k.tag))
    });
    let index = BTreeSet::from_iter(
        alle.iter()
            .map(|k| (k.tag, k.lauf, k.topf, k.phase, &k.isin)),
    );
    for k in &alle {
        let Some(nr) = k.lauf else { continue };
        let t = k.tag;
        let belegt = |phase| phasen.contains(&(t, nr, k.topf, phase));
        if !belegt(k.phase) {
            continue;
        }
        let herkunft = match k.phase {
            Phase::Erstmeinung => Herkunft::Erstmeinung(k.topf),
            Phase::Gemeinsam if belegt(Phase::Runde(1)) => Herkunft::Abstimmung,
            _ => continue,
        };
        let autor = herkunft.name();
        let key = (t, nr, k.topf, k.isin.clone());
        let these = thesen.get(&key);
        let quelle = quellen.get(&key);
        let blind = format!(
            "Kaufidee. Zielgewicht {} bp. Stopp {:?} bp. Plan {:?}. Kalkulation {:?}. Ursprüngliche These {these:?}. Quelle {quelle:?}. {}",
            k.ziel_bp,
            k.stopp_bp,
            k.plan,
            k.kaufkalkulation,
            vorgeschichte(m, &k.isin, t)
        );
        let mut f = Fall::neu(
            t,
            "Kaufidee",
            format!(
                "{autor} {} Lauf {nr} Topf {:?} bereit {:?} Stück {:?} Limit {:?}",
                k.isin, k.topf, k.bereit_ab, k.stueck, k.limit
            ),
            blind,
        );
        if let (Some(start), Some(n), Some(limit)) = (
            k.bereit_ab.and_then(|a| papierorder_schluss(&k.isin, a)),
            k.stueck,
            k.limit,
        ) {
            let _ = einstieg(m, &mut f, &k.isin, start, n, limit);
        }
        let angefragt = gefragt
            .as_ref()
            .is_some_and(|g| g.contains(&(t, nr, k.topf)));
        f.kauf = Some(kaufprobe(m, k, herkunft, these.filter(|_| angefragt)));
        if k.phase == Phase::Erstmeinung {
            for (phase, art) in [
                (Phase::Zweitmeinung, "Veto"),
                (Phase::Gemeinsam, "nicht übernommen"),
            ] {
                if (phase != Phase::Gemeinsam || belegt(Phase::Runde(1)))
                    && belegt(phase)
                    && !index.contains(&(t, k.lauf, k.topf, phase, &k.isin))
                {
                    let _ = write!(f.vergleich, " · {art} · {}", chance(f.vorteil));
                }
            }
        }
        pruefe(k, &f);
        if !nur_kauf {
            faelle.push(f);
        }
    }
    if nur_kauf {
        return;
    }
    ohne_kaufziel(s, m, faelle, phasen);
}

fn ohne_kaufziel(
    s: &Stand,
    m: &Markt<'_>,
    faelle: &mut Vec<Fall>,
    phasen: BTreeSet<(Datum, usize, TopfId, Phase)>,
) {
    let mit_ziel: BTreeSet<_> = crate::schattenkandidaten::vergleichsziele(s)
        .into_iter()
        .filter(|k| k.phase == Phase::Erstmeinung)
        .filter_map(|k| Some((k.tag, k.lauf?, k.topf)))
        .collect();
    let mut koerbe = BTreeMap::new();
    for (tag, nr, topf, phase) in phasen {
        if phase == Phase::Erstmeinung && !mit_ziel.contains(&(tag, nr, topf)) {
            let mut f = Fall::neu(
                tag,
                "Ohne Kaufziel",
                format!("{} Lauf {nr}", wer(topf)),
                String::new(),
            );
            f.vergleich.clone_from(
                koerbe
                    .entry(tag)
                    .or_insert_with(|| korb(m, tag).unwrap_or_default()),
            );
            faelle.push(f);
        }
    }
}

fn chance(bp: Option<i64>) -> &'static str {
    match bp {
        Some(x) if x > 0 => "Gewinn entgangen",
        Some(x) if x < 0 => "Verlust vermieden",
        Some(_) => "neutral",
        None => "offen",
    }
}

fn ausgefuehrt(a: &AuftragsLage, m: &Markt<'_>) -> Option<String> {
    let b = &a.beleg;
    let tag = a.ausfuehrungen.first()?.kurszeit?.frankfurt_tag()?;
    let (n, netto) = a
        .ausfuehrungen
        .iter()
        .try_fold((0u64, Cent::NULL), |(n, summe), x| {
            let zeit = x.kurszeit?;
            if zeit > m.jetzt || zeit.frankfurt_tag()? != tag {
                return None;
            }
            let betrag = x.kurs.mal_stueck(x.stueck)?;
            let bar = match b.richtung {
                Richtung::Kauf => betrag.checked_add(x.gebuehr)?,
                Richtung::Verkauf => betrag.checked_sub(x.gebuehr)?,
            };
            Some((n.checked_add(x.stueck)?, summe.checked_add(bar)?))
        })?;
    let verkauft = verkauf::Verkauf {
        tag,
        isin: b.isin.clone(),
        stueck: n,
        netto,
    };
    let mut bericht = format!(" · {tag} {n} Stück · netto {} Cent", netto.0);
    for h in verkauf::TAGE {
        let _ = write!(bericht, " · {h}T ");
        match b.richtung {
            Richtung::Verkauf => match verkauf::fenster(m, &verkauft, h) {
                Some(verkauf::Fenster::Fertig { bar, eunl, .. }) => {
                    let _ = write!(
                        bericht,
                        "Bar {:+} / EUNL {} Cent gegen Halten",
                        bar.0,
                        zahl(eunl.map(|x| x.0))
                    );
                }
                _ => bericht.push_str("offen"),
            },
            Richtung::Kauf => {
                let bis = zieltag(&b.isin, tag, h)?;
                let platz = boerse_von(&b.isin)?;
                let wert = (|| {
                    if platz.schluss(bis)? > m.jetzt
                        || m.kapitalwechsel(&b.isin, tag, bis).is_some()
                    {
                        return None;
                    }
                    let kurs = m.g.papierkurs(platz, m.kurs(&b.isin, bis)?, Rundung::Ab)?;
                    erloes(&m.g, kurs, n)?.checked_sub(netto)?.in_bp_von(netto)
                })();
                let _ = write!(bericht, "{} bp gegen Bar", zahl(wert));
            }
        }
    }
    Some(bericht)
}

fn order(a: &AuftragsLage, m: &Markt<'_>) -> Option<Fall> {
    let b = &a.beleg;
    let zeit = a.versand.or_else(|| a.ausfuehrungen.first()?.kurszeit)?;
    if zeit > m.jetzt {
        return None;
    }
    let tag = zeit.frankfurt_tag()?;
    let mut f = Fall::neu(
        tag,
        "Papierorder",
        format!("#{} {:?} {} {}", b.nr, b.richtung, b.isin, wer(b.topf)),
        String::new(),
    );
    f.vergleich = format!(
        " · {:?} · {:?} · {} von {} Stück · Limit {} Cent",
        b.anlass,
        a.zustand,
        a.gefuellt(),
        b.stueck,
        b.limit.0
    );
    if let Some(text) = ausgefuehrt(a, m) {
        f.vergleich.push_str(&text);
    }
    if b.richtung == Richtung::Kauf
        && let Some(start) = papierorder_schluss(&b.isin, zeit)
    {
        let _ = einstieg(m, &mut f, &b.isin, start, b.stueck, b.limit);
        if a.zustand == depot_journal::AuftragsZustand::Verfallen
            && a.ausfuehrungen.is_empty()
            && let Some(von) = start.frankfurt_tag()
            && let Some(bis) = zieltag(&b.isin, von, 20)
        {
            let wert = gewinn(m, &b.isin, von, bis, Cent(100_000), None);
            let _ = write!(
                f.vergleich,
                " · verfallen, hypothetisch ohne Limit bei 1.000 EUR {} bp · {}",
                zahl(wert),
                chance(wert)
            );
        }
    }
    Some(f)
}

pub fn faelle(s: &Stand, jetzt: Zeitpunkt) -> Vec<Fall> {
    let Some(bis) = jetzt.frankfurt_tag() else {
        return vec![];
    };
    let m = markt(s, bis, jetzt);
    let mut faelle = Vec::new();
    ideen(s, &m, &mut faelle, |_, _| {}, false);
    if let Some(von) = s.begruendungen().iter().map(|b| b.0).min() {
        for z in positionen::auswertung(s, von, bis, jetzt) {
            let t = z.these;
            let art = match t.richtung {
                positionen::Richtung::Verkaufen => "Verkaufen",
                positionen::Richtung::Halten => "Halten",
            };
            let mut f = Fall::neu(
                t.tag,
                art,
                format!("{} {} Lauf {}", wer(t.topf), t.isin, t.lauf),
                format!(
                    "{art} einer Position von {} Stück. Keine Kaufthese in diesem Positionsbeleg. {}",
                    t.stueck,
                    vorgeschichte(&m, &t.isin, t.tag)
                ),
            );
            f.schluss = t
                .vergleichstag()
                .and_then(|d| boerse_von(&t.isin)?.schluss(d));
            if let positionen::Positionsstand::Bewertet { vorteil_bp, .. } = z.mittel {
                f.vorteil = Some(vorteil_bp);
            }
            for (h, p) in [5, 20, 60].into_iter().zip([z.kurz, z.mittel, z.lang]) {
                let wert = if let positionen::Positionsstand::Bewertet { vorteil_bp, .. } = p {
                    Some(vorteil_bp)
                } else {
                    None
                };
                let _ = write!(
                    f.vergleich,
                    " · {h}T {} bp gegen Gegenentscheidung",
                    zahl(wert)
                );
            }
            faelle.push(f);
        }
    }
    faelle.extend(s.auftraege().iter().filter_map(|a| order(a, &m)));
    faelle.sort_by_key(|f| std::cmp::Reverse(f.tag));
    faelle
}

pub fn kosten(s: &Stand, bis: Datum) -> String {
    use depot_journal::ki_einstellungen::KiKontobereich;
    let mut gruppen = BTreeMap::new();
    for (nr, b) in s.ki().buchungen().iter().enumerate() {
        if b.datum > bis || s.ki().buchungsbereich(nr) != Some(KiKontobereich::Papier) {
            continue;
        }
        let status = if matches!(s.ki().buchungsbeleg(nr), Some((_, true))) {
            "abgerechnet"
        } else {
            "reserviert"
        };
        let summe = gruppen
            .entry((format!("{:?}", b.berater), status))
            .or_insert(0i128);
        *summe = summe.saturating_add(i128::from(b.reserviert.0));
    }
    let mut text = String::from("KI-Kosten im gesamten Papierjournal, separat je Buchung gezählt");
    if gruppen.is_empty() {
        text.push_str(" · keine zugeordnet");
    }
    for ((wer, art), cent) in gruppen {
        let _ = write!(text, " · {wer} {art} {cent} Cent");
    }
    text
}

pub fn intervall(werte: &[i64]) -> Option<(i64, i64)> {
    entscheidungen::intervall(werte, 20)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gemeinsames_ende_limit_und_kompletter_korb() -> Result<(), String> {
        let aktie = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let fonds = etf().ok_or("Fonds")?;
        let tag = Datum::neu(2026, 10, 19).ok_or("Tag")?;
        let von = zieltag(&aktie, tag, 1).ok_or("Start")?;
        let bis = zieltag(&aktie, von, 20).ok_or("Ende")?;
        let jetzt = Boerse::Xetra.schluss(bis).ok_or("Zeit")?;
        let start = Boerse::Xetra.schluss(von).ok_or("Startzeit")?;
        let mut markt = Markt {
            g: super::super::Grenzen::standard(),
            kurse: BTreeMap::new(),
            kapitaltage: BTreeMap::new(),
            korb: vec![aktie.clone()],
            signale: BTreeMap::new(),
            bis,
            jetzt,
        };
        for (id, ab, kurs) in [
            (&aktie, 0, 10000),
            (&aktie, 1, 11000),
            (&aktie, 3, 9000),
            (&aktie, 20, 12000),
            (&fonds, 0, 10000),
            (&fonds, 20, 11500),
        ] {
            let datum = zieltag(id, von, ab).ok_or("Termin")?;
            markt.kurse.insert(
                (id, datum),
                (jetzt, Preis::aus_cent(Cent(kurs)).ok_or("Preis")?),
            );
        }
        let mut fall = Fall::neu(tag, "Kaufidee", "Test".into(), String::new());
        einstieg(&markt, &mut fall, &aktie, start, 8, Cent(10500)).ok_or("Einstieg")?;
        assert!(fall.vorteil.is_some_and(|x| x > 0));
        assert!(fall.vergleich.contains("+1 Limit verfehlt"));
        assert!(fall.vergleich.contains("+3 +"));
        assert!(fall.vergleich.contains("+5 offen"));
        assert!(korb(&markt, tag).is_some_and(|s| s.contains("entgangene Gewinne 1")));
        markt
            .kapitaltage
            .insert(aktie.clone(), BTreeSet::from([bis]));
        assert!(korb(&markt, tag).is_some_and(|s| s.contains("unvollständig")));
        assert_eq!(chance(Some(-1)), "Verlust vermieden");
        assert_eq!(chance(None), "offen");
        Ok(())
    }
}
