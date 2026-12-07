//! Wiedergabe synthetischer Papierbroker-Snapshots für D2. Die Eingaben sind Testaufzeichnungen
//! im Format `Abfrage|Merkmal|Wert`. Sie enthalten keine Mitschnitte eines IBKR-Gateways.
//! Der Testbroker hat keinen Netz-, Journal- oder Auftragszugang.

use depot_journal::KursBeleg;
use depot_kern::{Herkunft, Isin, Zeitpunkt};
use depot_sammler::ibkr_kursbeleg::{
    Aufnahme, Kontrakt, Meldung, Nachricht, Unbrauchbar, auswerten,
};
use ibapi::{contracts::tick_types::TickType, market_data::MarketDataType};
use sha2::{Digest, Sha256};

// Nur der Test übersetzt sein Textformat. Die Bibliothek bekommt typisierte Nachrichten
// und die unveränderten Marktdaten-Zeilen der Aufnahme.
fn lies_aufnahme(roh: &str) -> Result<Vec<Nachricht<'_>>, Unbrauchbar> {
    roh.lines()
        .map(|zeile| {
            let teile: Vec<&str> = zeile.split('|').collect();
            let [kennung, merkmal, wert] = teile.as_slice() else {
                return Err(Unbrauchbar::Format);
            };
            let zahl = |text: &str| text.parse::<i32>().map_err(|_| Unbrauchbar::Format);
            let inhalt = match *merkmal {
                "typ" => Meldung::Marktdatenart(MarketDataType::from(zahl(wert)?)),
                "hinweis" => Meldung::Hinweis(zahl(wert)?),
                "fehler" => Meldung::Fehler(zahl(wert)?),
                "ende" if wert.is_empty() => Meldung::Ende,
                _ => match TickType::from(zahl(merkmal)?) {
                    tick @ TickType::DelayedLastTimestamp => Meldung::Text { tick, wert },
                    tick @ TickType::DelayedBidSize => Meldung::WeitererTick(tick),
                    tick => Meldung::Preis { tick, euro: wert },
                },
            };
            Ok(Nachricht {
                anfrage: zahl(kennung)?,
                inhalt,
            })
        })
        .collect()
}

const GUELTIG: &str =
    "37|typ|3\n37|hinweis|10167\n37|66|129.90\n37|68|130.125\n37|88|1794817800\n37|ende|\n";
const AN_DER_GRENZE: &str = "2026-11-16T08:50:00Z";

fn abruf(zeit: &str) -> Result<Zeitpunkt, Unbrauchbar> {
    Zeitpunkt::lies(zeit).ok_or(Unbrauchbar::Handelszeit)
}

fn kursrohdaten(roh: &str) -> String {
    roh.split_inclusive('\n')
        .filter(|zeile| !matches!(zeile.split('|').nth(1), Some("hinweis" | "fehler")))
        .collect()
}

fn replay(
    angefragt: &Kontrakt<'_>,
    bestaetigt: &Kontrakt<'_>,
    roh: &str,
    zeit: &str,
) -> Result<KursBeleg, Unbrauchbar> {
    auswerten(
        angefragt,
        bestaetigt,
        &Aufnahme {
            anfrage: 37,
            abruf: abruf(zeit)?,
            herkunft: Herkunft::Simulation,
            nachrichten: &lies_aufnahme(roh)?,
            roh: kursrohdaten(roh).as_bytes(),
        },
        &depot_kern::Grenzen::standard(),
    )
}

fn probe(roh: &str, zeit: &str) -> Result<KursBeleg, Unbrauchbar> {
    let isin = Isin::neu("DE0007164600").map_err(|_| Unbrauchbar::Kontrakt)?;
    let vertrag = Kontrakt {
        id: 123,
        isin: &isin,
        waehrung: "EUR",
    };
    replay(&vertrag, &vertrag, roh, zeit)
}

#[test]
fn last_und_handelszeit_des_gleichen_snapshots_nach_hinweis() -> Result<(), Unbrauchbar> {
    let beleg = probe(GUELTIG, AN_DER_GRENZE)?;
    assert_eq!(beleg.quelle(), "ibkr-verzoegert");
    assert_eq!(beleg.isin().als_str(), "DE0007164600");
    assert_eq!(beleg.kurs().herkunft(), Herkunft::Simulation);
    assert_eq!(beleg.kurs().preis().cent_text(), "13012.5");
    assert_eq!(beleg.kurs().zeitpunkt(), abruf("2026-11-16T08:30:00Z")?);
    assert_eq!(beleg.abruf(), abruf(AN_DER_GRENZE)?);
    let erwartet_roh = GUELTIG.replace("37|hinweis|10167\n", "");
    assert_eq!(beleg.roh(), format!("{:x}", Sha256::digest(erwartet_roh)));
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
    let isin = Isin::neu("DE0007164600").map_err(|_| Unbrauchbar::Kontrakt)?;
    let andere_isin = Isin::neu("DE0008404005").map_err(|_| Unbrauchbar::Kontrakt)?;
    let soll = Kontrakt {
        id: 123,
        isin: &isin,
        waehrung: "EUR",
    };
    let usd = Kontrakt {
        waehrung: "USD",
        ..soll
    };
    for antwort in [
        Kontrakt { id: 124, ..soll },
        Kontrakt {
            isin: &andere_isin,
            ..soll
        },
    ] {
        assert_eq!(
            replay(&soll, &antwort, GUELTIG, AN_DER_GRENZE),
            Err(Unbrauchbar::Kontrakt)
        );
    }
    assert_eq!(
        replay(&soll, &usd, GUELTIG, AN_DER_GRENZE),
        Err(Unbrauchbar::Kontrakt)
    );
    assert_eq!(
        replay(&usd, &usd, GUELTIG, AN_DER_GRENZE),
        Err(Unbrauchbar::Kontrakt)
    );
    Ok(())
}

#[test]
fn zusaetzliche_regulaere_ticks_bleiben_im_rohbeleg() -> Result<(), Unbrauchbar> {
    let vorher = probe(GUELTIG, AN_DER_GRENZE)?;
    let roh = GUELTIG.replace("37|ende|", "37|69|120\n37|75|129.75\n37|ende|");
    let danach = probe(&roh, AN_DER_GRENZE)?;
    assert_eq!(danach.kurs(), vorher.kurs());
    assert_eq!(danach.abruf(), vorher.abruf());
    assert_eq!(
        danach.roh(),
        format!("{:x}", Sha256::digest(kursrohdaten(&roh)))
    );
    assert_ne!(danach.roh(), vorher.roh());
    Ok(())
}
