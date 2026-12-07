//! Wiedergabe synthetischer Papierbroker-Snapshots für D2. Die Eingaben sind Testaufzeichnungen
//! im Format `Abfrage|Merkmal|Wert`. Sie enthalten keine Mitschnitte eines IBKR-Gateways.
//! Der Testbroker hat keinen Netz-, Journal- oder Auftragszugang.

use depot_journal::KursBeleg;
use depot_kern::{Boerse, Grenzen, Herkunft, Isin, Kurs, Preis, Zeitpunkt, liste::boerse_von};
use sha2::{Digest, Sha256};

const QUELLE: &str = "ibkr-verzoegert";
const VERZOEGERTE_MARKTDATEN: &str = "3";

#[derive(Debug, PartialEq, Eq)]
struct Kontrakt {
    id: u32,
    isin: Isin,
    waehrung: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
enum Unbrauchbar {
    Kontrakt,
    AndereAbfrage,
    Format,
    Antworttyp,
    Preis,
    Handelszeit,
    Widerspruch,
    Brokerfehler(u32),
    EndeFehlt,
    ZuAlt,
}

fn eindeutiger_wert<T: Eq>(ziel: &mut Option<T>, wert: T) -> Result<(), Unbrauchbar> {
    if ziel.as_ref().is_some_and(|bisher| *bisher != wert) {
        return Err(Unbrauchbar::Widerspruch);
    }
    *ziel = Some(wert);
    Ok(())
}

fn snapshot(
    angefragt: &Kontrakt,
    bestaetigt: &Kontrakt,
    abfrage: u32,
    abruf: Zeitpunkt,
    roh: &str,
) -> Result<KursBeleg, Unbrauchbar> {
    if angefragt != bestaetigt
        || bestaetigt.id == 0
        || bestaetigt.waehrung != "EUR"
        || boerse_von(&bestaetigt.isin) != Some(Boerse::Xetra)
    {
        return Err(Unbrauchbar::Kontrakt);
    }

    let mut bestaetigter_typ = false;
    let mut preis = None;
    let mut handelszeit = None;
    let mut ende = false;
    for zeile in roh.lines() {
        if ende {
            return Err(Unbrauchbar::Format);
        }
        let mut spalten = zeile.split('|');
        let (Some(kennung), Some(merkmal), Some(wert), None) = (
            spalten.next(),
            spalten.next(),
            spalten.next(),
            spalten.next(),
        ) else {
            return Err(Unbrauchbar::Format);
        };
        if kennung.parse::<u32>().ok() != Some(abfrage) {
            return Err(Unbrauchbar::AndereAbfrage);
        }
        match (merkmal, wert) {
            ("typ", VERZOEGERTE_MARKTDATEN) => bestaetigter_typ = true,
            ("typ", _) => return Err(Unbrauchbar::Antworttyp),
            ("68", text) => {
                let last = Preis::lies_euro(text)
                    .filter(|last| last.fein() > 0)
                    .ok_or(Unbrauchbar::Preis)?;
                eindeutiger_wert(&mut preis, last)?;
            }
            ("88", text) => {
                let zeit = text
                    .parse::<i64>()
                    .ok()
                    .and_then(Zeitpunkt::aus_sekunden)
                    .ok_or(Unbrauchbar::Handelszeit)?;
                eindeutiger_wert(&mut handelszeit, zeit)?;
            }
            ("66" | "67", _) | ("hinweis", "10167") => {}
            ("fehler", code) => {
                return Err(Unbrauchbar::Brokerfehler(
                    code.parse().map_err(|_| Unbrauchbar::Format)?,
                ));
            }
            ("ende", "") => ende = true,
            _ => return Err(Unbrauchbar::Format),
        }
    }
    if !ende {
        return Err(Unbrauchbar::EndeFehlt);
    }
    if !bestaetigter_typ {
        return Err(Unbrauchbar::Antworttyp);
    }
    let preis = preis.ok_or(Unbrauchbar::Preis)?;
    let zeit = handelszeit.ok_or(Unbrauchbar::Handelszeit)?;
    let alter = abruf.sekunden_seit(zeit).ok_or(Unbrauchbar::Handelszeit)?;
    if alter > Grenzen::standard().kurs_hoechstalter_s() {
        return Err(Unbrauchbar::ZuAlt);
    }
    let tag = zeit.datum().ok_or(Unbrauchbar::Handelszeit)?;
    let kurs = Kurs::exakt(preis, bestaetigt.waehrung, tag, zeit, Herkunft::Simulation)
        .map_err(|_| Unbrauchbar::Preis)?;
    KursBeleg::neu(QUELLE, abruf, roh.as_bytes(), bestaetigt.isin.clone(), kurs)
        .map_err(|_| Unbrauchbar::Handelszeit)
}

const GUELTIG: &str =
    "37|typ|3\n37|hinweis|10167\n37|66|129.90\n37|68|130.125\n37|88|1794817800\n37|ende|\n";
const AN_DER_GRENZE: &str = "2026-11-16T08:50:00Z";

fn kontrakt(id: u32, waehrung: &'static str) -> Result<Kontrakt, Unbrauchbar> {
    Ok(Kontrakt {
        id,
        waehrung,
        isin: Isin::neu("DE0007164600").map_err(|_| Unbrauchbar::Kontrakt)?,
    })
}

fn abruf(zeit: &str) -> Result<Zeitpunkt, Unbrauchbar> {
    Zeitpunkt::lies(zeit).ok_or(Unbrauchbar::Handelszeit)
}

fn probe(roh: &str, zeit: &str) -> Result<KursBeleg, Unbrauchbar> {
    let vertrag = kontrakt(123, "EUR")?;
    snapshot(&vertrag, &vertrag, 37, abruf(zeit)?, roh)
}

#[test]
fn last_und_handelszeit_des_gleichen_snapshots_nach_hinweis() -> Result<(), Unbrauchbar> {
    let beleg = probe(GUELTIG, AN_DER_GRENZE)?;
    assert_eq!(beleg.quelle(), QUELLE);
    assert_eq!(beleg.isin().als_str(), "DE0007164600");
    assert_eq!(beleg.kurs().herkunft(), Herkunft::Simulation);
    assert_eq!(beleg.kurs().preis().cent_text(), "13012.5");
    assert_eq!(beleg.kurs().zeitpunkt(), abruf("2026-11-16T08:30:00Z")?);
    assert_eq!(beleg.abruf(), abruf(AN_DER_GRENZE)?);
    assert_eq!(beleg.roh(), format!("{:x}", Sha256::digest(GUELTIG)));
    Ok(())
}

#[test]
fn nur_gemeldetes_delayed_akzeptieren() {
    for ersatz in ["37|typ|1\n", "37|typ|2\n", "37|typ|4\n", ""] {
        let roh = GUELTIG.replace("37|typ|3\n", ersatz);
        assert_eq!(probe(&roh, AN_DER_GRENZE), Err(Unbrauchbar::Antworttyp));
    }
}

#[test]
fn ende_ohne_handelszeit_und_berechtigungsfehler_bleiben_unbrauchbar() {
    let ohne_zeit = GUELTIG.replace("37|88|1794817800\n", "");
    assert_eq!(
        probe(&ohne_zeit, AN_DER_GRENZE),
        Err(Unbrauchbar::Handelszeit)
    );

    let ohne_ende = GUELTIG.replace("37|ende|\n", "");
    assert_eq!(
        probe(&ohne_ende, AN_DER_GRENZE),
        Err(Unbrauchbar::EndeFehlt)
    );

    let ohne_rechte = GUELTIG.replace("37|hinweis|10167", "37|fehler|354");
    assert_eq!(
        probe(&ohne_rechte, AN_DER_GRENZE),
        Err(Unbrauchbar::Brokerfehler(354))
    );

    let ohne_last = GUELTIG.replace("37|68|130.125\n", "");
    assert_eq!(probe(&ohne_last, AN_DER_GRENZE), Err(Unbrauchbar::Preis));
}

#[test]
fn abrufzeit_ersetzt_keine_fehlerhafte_oder_abgelaufene_handelszeit() {
    assert_eq!(
        probe(GUELTIG, "2026-11-16T08:50:01Z"),
        Err(Unbrauchbar::ZuAlt)
    );
    assert_eq!(
        probe(GUELTIG, "2026-11-16T08:29:59Z"),
        Err(Unbrauchbar::Handelszeit)
    );

    let zeitlos = GUELTIG.replace("37|88|1794817800", "37|88|unbekannt");
    assert_eq!(
        probe(&zeitlos, AN_DER_GRENZE),
        Err(Unbrauchbar::Handelszeit)
    );
}

#[test]
fn identischer_preis_kann_eine_neue_handelszeit_belegen() -> Result<(), Unbrauchbar> {
    let vorher = probe(GUELTIG, AN_DER_GRENZE)?;
    let neuer_umsatz = GUELTIG.replace("37|88|1794817800", "37|88|1794817801");
    let danach = probe(&neuer_umsatz, "2026-11-16T08:50:01Z")?;
    assert_eq!(vorher.kurs().preis(), danach.kurs().preis());
    assert!(danach.kurs().zeitpunkt() > vorher.kurs().zeitpunkt());
    assert_ne!(vorher.roh(), danach.roh());
    Ok(())
}

#[test]
fn preis_und_zeit_muessen_zum_selben_eindeutigen_abruf_gehoeren() {
    let andere_abfrage = GUELTIG.replace("37|88|", "38|88|");
    assert_eq!(
        probe(&andere_abfrage, AN_DER_GRENZE),
        Err(Unbrauchbar::AndereAbfrage)
    );

    let widerspruch = GUELTIG.replace("37|ende|", "37|88|1794817801\n37|ende|");
    assert_eq!(
        probe(&widerspruch, AN_DER_GRENZE),
        Err(Unbrauchbar::Widerspruch)
    );
}

#[test]
fn richtiger_kontrakt_und_euro_muessen_bestaetigt_sein() -> Result<(), Unbrauchbar> {
    let soll = kontrakt(123, "EUR")?;
    let zeit = abruf(AN_DER_GRENZE)?;
    let mut andere_isin = kontrakt(123, "EUR")?;
    andere_isin.isin = Isin::neu("DE0008404005").map_err(|_| Unbrauchbar::Kontrakt)?;
    for antwort in [kontrakt(124, "EUR")?, kontrakt(123, "USD")?, andere_isin] {
        assert_eq!(
            snapshot(&soll, &antwort, 37, zeit, GUELTIG),
            Err(Unbrauchbar::Kontrakt)
        );
    }
    let usd = kontrakt(123, "USD")?;
    assert_eq!(
        snapshot(&usd, &usd, 37, zeit, GUELTIG),
        Err(Unbrauchbar::Kontrakt)
    );
    Ok(())
}
