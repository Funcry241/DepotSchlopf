//! Die Erstmeinung ist vorhanden, aber der Fristverkauf hat den ganzen Topf gesperrt.
//! Keine Rückgabe an die Handelsentscheidung, kein Broker und keine weitere KI.
use super::{
    BTreeSet, Eingabe, Isin, Journal, Lage, LaufFehler, Vorschlag, Zyklus, begruende, topf_name,
};
use depot_kern::liste::boerse_von;
use depot_regelwerk::Befund;
use depot_regelwerk::entscheidung::fristschatten::{Kaufidee, vergleiche};

fn grund(b: &Befund) -> Option<String> {
    Some(match b {
        Befund::PositionsgrenzeErreicht(i) => format!("{i} gesperrt · Positionsgrenze"),
        Befund::BargeldReichtNicht(i) => format!("{i} gesperrt · freies Bargeld reicht nicht"),
        Befund::OrderLimitErreicht(i) => format!("{i} gesperrt · Orderzahl"),
        Befund::UmschlagGekuerzt { .. } => "Umschlag gekürzt".into(),
        Befund::KaufgrenzeGekuerzt(i) => format!("{i} · Anteil am Mindestwert begrenzt"),
        Befund::UnterMindestorder(i) => format!("{i} unter Mindestorder"),
        Befund::UnterSchwelle(i) => format!("{i} unter Änderungsschwelle"),
        Befund::VorschlagVerworfen(_) => "Ziele nicht regelkonform".into(),
        _ => return None,
    })
}

fn idee(k: &Kaufidee, v: &Vorschlag, gebuehren: &mut i128) -> Option<String> {
    let bedarf = i128::from(k.gebuehr.0).checked_mul(2)?;
    let volumen = k.limit.mal_stueck(k.stueck)?;
    let kosten = crate::kostenhuerde::gesamt_bp(volumen, k.gebuehr, boerse_von(&k.isin))?;
    let status = if bedarf > *gebuehren {
        "gesperrt · Gebührenbudget"
    } else {
        *gebuehren = gebuehren.checked_sub(bedarf)?;
        match v.erwartung_bp.get(&k.isin).copied().flatten() {
            Some(bp) if bp <= kosten => "Kostenhürde nicht erreicht",
            None => "Ertragserwartung fehlt",
            _ => "rechnerisch gedeckt",
        }
    };
    Some(format!(
        "{} · {} Stück · Limit {} Cent · Kaufgebühr samt Ausstiegsreserve {bedarf} Cent · Hürde {kosten} bp · {status}",
        k.isin, k.stueck, k.limit.0
    ))
}

fn pruefe(
    j: &Journal,
    z: &Zyklus<'_>,
    lage: &Lage<'_>,
    fristen: &BTreeSet<Isin>,
    v: &Vorschlag,
) -> Option<String> {
    let id = lage.topf.id();
    let handelbar = |i: &Isin| {
        !z.gesperrt.contains(i) && boerse_von(i).is_some_and(|b| b.handelstag(lage.datum))
    };
    if j.stand().offene_auftraege().any(|a| a.beleg.topf == id) || !fristen.iter().all(handelbar) {
        return None;
    }
    let mut v = v.clone();
    v.zielgewichte_bp.retain(|i, bp| {
        !fristen.contains(i)
            && handelbar(i)
            && *bp > 0
            && crate::ist_gewicht_bp(lage.topf, lage.kurse, i).is_some_and(|ist| *bp > ist)
    });
    if v.zielgewichte_bp.is_empty() {
        return Some("kein unabhängiges Kaufziel".into());
    }
    let e = Eingabe {
        grenzen: z.grenzen,
        universum: z.universum,
        topf: lage.topf,
        kurse: lage.kurse,
        vorschlag: Some(&v),
        halt: false,
        vor_valuta: &[],
    };
    let vergleich = vergleiche(&e, lage.kaufbar, fristen)?;
    let mut zeilen: Vec<_> = vergleich.befunde.iter().filter_map(grund).collect();
    let mut rest = j.stand().handelsbudget_rest(id, lage.datum);
    for kauf in &vergleich.ideen {
        zeilen.push(idee(kauf, &v, &mut rest)?);
    }
    if vergleich.ideen.is_empty() {
        zeilen.push("kein gemeinsamer Kauf möglich".into());
    } else {
        zeilen.push("Kaufentscheidung offen · Zweitmeinung fehlt".into());
    }
    Some(zeilen.join(" / "))
}

pub(super) fn belege(
    j: &mut Journal,
    z: &Zyklus<'_>,
    lage: &Lage<'_>,
    fristen: &BTreeSet<Isin>,
    v: Option<&Vorschlag>,
) -> Result<(), LaufFehler> {
    let befund = v.map_or_else(
        || "kein Kaufvorschlag".to_owned(),
        |v| {
            pruefe(j, z, lage, fristen, v)
                .unwrap_or_else(|| "offen · gemeinsame Rechnung nicht vollständig belegt".into())
        },
    );
    let faellig = fristen
        .iter()
        .map(Isin::als_str)
        .collect::<Vec<_>>()
        .join(", ");
    begruende(
        j,
        z.tag,
        "Fristschatten",
        &format!(
            "{} · Frist {faellig} · frei {} Cent · {befund}",
            topf_name(lage.topf.id()),
            lage.kaufbar.0
        ),
    )
}
