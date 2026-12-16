//! W4. Nur vor der Reservierung darf das Regelwerk ein neues Limit genehmigen.
//! Nach der Reservierung gibt es für diese Kennung keine zweite Versandchance.
use super::{
    Broker, GenehmigterAuftrag, Journal, LaufFehler, Zeitpunkt, Zyklus, begruende, journal,
    versandzeit,
};
use depot_journal::{KursBeleg, postausgang::Meldebereich};
use depot_kern::{Boerse, Datum, Grenzen, Herkunft, Isin, liste::boerse_von};

pub(super) struct Erneuert {
    pub auftrag: GenehmigterAuftrag,
    kurs: KursBeleg,
    genehmigt: Zeitpunkt,
}

impl Erneuert {
    pub fn frisch(&self, z: &Zyklus<'_>, zeit: Zeitpunkt) -> bool {
        zeit >= self.genehmigt
            && zeit.frankfurt_tag() == Some(z.tag.datum)
            && zeit
                .sekunden_seit(self.kurs.kurs().zeitpunkt())
                .is_some_and(|alter| alter <= z.grenzen.kurs_hoechstalter_s())
    }
}

fn hole_beleg(
    j: &mut Journal,
    tag: Datum,
    isin: &Isin,
    konto: &mut dyn Broker,
    beginn: Zeitpunkt,
    uhr: &dyn Fn() -> Option<Zeitpunkt>,
) -> Option<(KursBeleg, Zeitpunkt)> {
    let kurs = konto.schutzkurs(isin)?;
    let jetzt = uhr()?;
    if kurs.isin() != isin
        || boerse_von(kurs.isin()) != Some(Boerse::Xetra)
        || kurs.quelle() != "ibkr-verzoegert"
        || kurs.kurs().herkunft() != Herkunft::Broker
        || kurs.abruf() < beginn
        || kurs.abruf() > jetzt
        || kurs.kurs().zeitpunkt().frankfurt_tag() != Some(tag)
        || jetzt.frankfurt_tag() != Some(tag)
        || jetzt
            .sekunden_seit(kurs.kurs().zeitpunkt())
            .is_none_or(|alter| alter > Grenzen::standard().kurs_hoechstalter_s())
    {
        return None;
    }
    // Der Abruf verändert weder die Schlusskurse noch die bereits fixierte Datenbasis.
    if j.belege_kurs(&kurs).is_err() {
        // Ein nicht speicherbarer Kurs ist kein verwendbarer Beleg. Auch bei einer
        // Journalstörung muss der Bereichshalt noch versucht werden.
        return None;
    }
    Some((kurs, jetzt))
}

pub(super) fn erneuere(
    j: &mut Journal,
    z: &Zyklus<'_>,
    alt: &GenehmigterAuftrag,
    konto: &mut dyn Broker,
    beginn: Zeitpunkt,
) -> Result<Option<Erneuert>, LaufFehler> {
    let a = alt.auftrag();
    let Some((kurs, jetzt)) = hole_beleg(j, z.tag.datum, &a.isin, konto, beginn, &|| {
        versandzeit(z).ok().flatten()
    }) else {
        return Ok(None);
    };
    let Some(auftrag) = alt.mit_schutzkurs(
        kurs.isin(),
        kurs.kurs().preis(),
        kurs.kurs().zeitpunkt(),
        jetzt,
    ) else {
        return Ok(None);
    };
    begruende(
        j,
        z.tag,
        "Schutzkurs",
        &format!(
            "Auftrag {} ({}), neuer Kursbeleg {}. Regelwerk {} hat das Verkaufslimit {} Cent um {jetzt} erneut genehmigt.",
            a.kennung.nr(),
            a.isin,
            kurs.roh(),
            auftrag.beleg().grenzen_abdruck,
            auftrag.auftrag().limit.0
        ),
    )?;
    Ok(Some(Erneuert {
        auftrag,
        kurs,
        genehmigt: jetzt,
    }))
}

pub(super) fn ungewiss(
    j: &mut Journal,
    z: &Zyklus<'_>,
    alt: &GenehmigterAuftrag,
) -> Result<(), LaufFehler> {
    let text = j
        .schutz_ungewiss(Meldebereich::Papier, z.tag.datum, alt)
        .map_err(journal)?;
    if alt.beleg().schutzgrenzen_passen()
        && let Ok(Some(zeit)) = versandzeit(z)
    {
        depot_journal::schutzkurs::vormerken(j, z.tag.datum, &alt.auftrag().isin, zeit)
            .map_err(journal)?;
    }
    Err(LaufFehler::SchutzUngewiss(text))
}

/// Der Tag ist vor dem Warten dauerhaft abgeschlossen. Ein Prozessabbruch
/// hinterlässt höchstens eine offene Leseanfrage, niemals eine Sendeerlaubnis.
pub(crate) fn wiederhole(
    j: &mut Journal,
    konto: &mut dyn Broker,
    uhr: &dyn Fn() -> Option<Zeitpunkt>,
) -> Result<(), LaufFehler> {
    use depot_journal::schutzkurs::{ausstehend, ergebnis_belegen};
    let Some((tag, isin, seit)) = ausstehend(j.stand()) else {
        return Ok(());
    };
    let Some(vergangen) = uhr().and_then(|jetzt| jetzt.sekunden_seit(seit)) else {
        return Ok(());
    };
    let rest = 30_u64.saturating_sub(vergangen.unsigned_abs());
    if !konto.warte_auf_schutzkurs(rest) {
        return Ok(());
    }
    let erholt = uhr()
        .filter(|zeit| *zeit >= seit && zeit.frankfurt_tag() == Some(tag))
        .and_then(|zeit| hole_beleg(j, tag, &isin, konto, zeit, uhr))
        .is_some();
    ergebnis_belegen(j, tag, erholt).map_err(journal)
}
