use depot_journal::ibkr_auftrag::{Haltgrund, Praxisprobe};

use crate::ibkr_abgleich::{Probenstand, proben_details_fuer_test};

const NACHWEISE: &str = "echtgeld-nachweise";
const STORNO: &str = "papier-stornoprobe-halt";
const FUELLUNG: &str = "papier-fuellprobe-halt";

/// Prüft am erzeugten HTML, dass der Link das sichtbare Ziel genau einmal trifft.
fn vergleiche(
    stand: Probenstand,
    licht: &str,
    wert: &str,
    grund: &str,
    ziel: &str,
) -> Result<(), String> {
    let mut kachel = String::new();
    super::papier_freigabe(stand).schreibe(&mut kachel);
    let detail = proben_details_fuer_test(stand);
    assert!(
        kachel.contains(&format!("statuslampe--{licht}\"")),
        "{kachel}"
    );
    assert!(
        kachel.contains(&format!("class=\"statuslampe-wert\">{wert}</span>")),
        "{kachel}"
    );
    assert!(kachel.contains(&format!("<p>{grund}</p>")), "{kachel}");
    assert!(
        kachel.contains(&format!("href=\"/papier/einrichtung#{ziel}\"")),
        "{kachel}"
    );

    let (sichtbar, eingeklappt) = detail.split_once("<details ").ok_or("Detailklappe fehlt")?;
    let id = format!("id=\"{ziel}\"");
    assert_eq!(detail.matches(&id).count(), 1, "{detail}");
    assert!(sichtbar.contains(&id), "{sichtbar}");
    if licht == "halt" {
        let absatz = sichtbar
            .split_once(&id)
            .and_then(|(_, rest)| rest.split_once("</p>"))
            .map(|(zeile, _)| zeile)
            .ok_or("Sichtbare Haltzeile fehlt")?;
        assert!(absatz.contains(wert), "{absatz}");
        assert!(absatz.contains(grund), "{absatz}");
        assert!(!eingeklappt.contains(wert), "{eingeklappt}");
    } else {
        assert!(detail.contains(grund), "{detail}");
        if wert == "Journal belegt" {
            for name in ["Stornoprobe", "Füllprobe"] {
                assert!(
                    eingeklappt.contains(&format!(
                        "<dt>{name}</dt><dd>Journalbeleg vorhanden · {grund}</dd>"
                    )),
                    "{eingeklappt}"
                );
            }
        } else {
            assert!(sichtbar.contains(grund), "{sichtbar}");
        }
        assert!(sichtbar.contains(wert), "{sichtbar}");
        assert!(!detail.contains("class=\"halt\""), "{detail}");
    }
    Ok(())
}

#[test]
fn voraussetzungen_und_probenpaare_stimmen_in_beiden_ansichten_ueberein() -> Result<(), String> {
    use Praxisprobe::{FuellungNichtGefuellt, Journalbeleg, Offen, StornoAusgefuehrt};
    use Probenstand::{Gelesen, NichtPruefbar};
    for (grund, licht) in [
        ("Papierkonto fehlt.", "neutral"),
        ("Papierjournal fehlt.", "neutral"),
        ("Papierjournal nicht lesbar.", "fehler"),
        ("Papierjournal ist in Arbeit.", "blau"),
    ] {
        vergleiche(
            NichtPruefbar(grund),
            licht,
            "Nicht prüfbar",
            grund,
            NACHWEISE,
        )?;
    }
    for (stand, licht, wert, grund, ziel) in [
        (
            Gelesen(Offen, Offen),
            "wartet",
            "Ausstehend",
            "Storno- und Füllprobe stehen aus.",
            NACHWEISE,
        ),
        (
            Gelesen(Journalbeleg, Offen),
            "wartet",
            "Ausstehend",
            "Die Füllprobe steht aus.",
            NACHWEISE,
        ),
        (
            Gelesen(Offen, Journalbeleg),
            "wartet",
            "Ausstehend",
            "Die Stornoprobe steht aus.",
            NACHWEISE,
        ),
        (
            Gelesen(Journalbeleg, Journalbeleg),
            "wartet",
            "Journal belegt",
            "Gateway-Praxis unbestätigt",
            NACHWEISE,
        ),
        (
            Gelesen(Journalbeleg, FuellungNichtGefuellt),
            "wartet",
            "Nicht gefüllt",
            "Storno belegt. Prüfe den Probenbeleg.",
            NACHWEISE,
        ),
        (
            Gelesen(StornoAusgefuehrt, Offen),
            "halt",
            "Stornoprobe wurde ausgeführt",
            "Prüfe die Ausführung im Papierkonto.",
            STORNO,
        ),
    ] {
        vergleiche(stand, licht, wert, grund, ziel)?;
    }
    Ok(())
}

#[test]
fn jeder_fuellprobenhalt_verweist_auf_seine_sichtbare_ursache() -> Result<(), String> {
    use Haltgrund::{
        FuellprobeStornoUnbestaetigt, FuellprobeTeilfuellung, GebuehrAusstehend,
        KeinEindeutigerAuftrag, KeineAntwort, Korrektur, StornoprobeAusgefuehrt, Unvollstaendig,
        Widerspruch,
    };
    use Praxisprobe::{
        FuellungAngehalten, FuellungStornoLesendBelegt, FuellungVollstaendigLesendBelegt,
        Journalbeleg,
    };
    for (probe, ursache) in [
        (
            FuellungAngehalten(KeineAntwort),
            "Der Broker hat nicht geantwortet.",
        ),
        (
            FuellungAngehalten(Unvollstaendig),
            "Die Brokerantwort ist unvollständig.",
        ),
        (
            FuellungAngehalten(KeinEindeutigerAuftrag),
            "Der Auftrag lässt sich beim Broker nicht eindeutig zuordnen.",
        ),
        (
            FuellungAngehalten(GebuehrAusstehend),
            "Die Gebühr der Ausführung steht aus.",
        ),
        (
            FuellungAngehalten(Korrektur),
            "Die Ausführungsdaten wurden korrigiert.",
        ),
        (
            FuellungAngehalten(Widerspruch),
            "Die Auftragsdaten widersprechen sich.",
        ),
        (
            FuellungAngehalten(StornoprobeAusgefuehrt),
            "Die Stornoprobe wurde ausgeführt.",
        ),
        (
            FuellungAngehalten(FuellprobeTeilfuellung),
            "Eine Teilfüllung wurde gemeldet.",
        ),
        (
            FuellungAngehalten(FuellprobeStornoUnbestaetigt),
            "Die Stornobestätigung fehlt.",
        ),
        (
            FuellungStornoLesendBelegt,
            "Lesend geklärt. Storno ohne Sitzungsbestätigung, später lesend als storniert belegt.",
        ),
        (
            FuellungVollstaendigLesendBelegt,
            "Lesend geklärt. Vollfüllung und Gebühren im lesenden Wiederanlauf belegt.",
        ),
    ] {
        vergleiche(
            Probenstand::Gelesen(Journalbeleg, probe),
            "halt",
            "Füllprobe angehalten",
            ursache,
            FUELLUNG,
        )?;
    }
    Ok(())
}

#[test]
fn beide_haltzeilen_bleiben_sichtbar_und_die_kachel_springt_zur_ersten() -> Result<(), String> {
    let stand = Probenstand::Gelesen(
        Praxisprobe::StornoAusgefuehrt,
        Praxisprobe::FuellungAngehalten(Haltgrund::FuellprobeTeilfuellung),
    );
    vergleiche(
        stand,
        "halt",
        "Stornoprobe wurde ausgeführt",
        "Prüfe die Ausführung im Papierkonto.",
        STORNO,
    )?;
    let detail = proben_details_fuer_test(stand);
    let id = format!("id=\"{FUELLUNG}\"");
    assert_eq!(detail.matches(&id).count(), 1);
    let (sichtbar, _) = detail.split_once("<details ").ok_or("Detailklappe fehlt")?;
    let (_, fuellung) = sichtbar.split_once(&id).ok_or("Zweite Haltzeile fehlt")?;
    let (absatz, _) = fuellung.split_once("</p>").ok_or("Absatz fehlt")?;
    assert!(absatz.contains("Füllprobe angehalten"));
    assert!(absatz.contains("Eine Teilfüllung wurde gemeldet."));
    assert!(absatz.contains("Starte den lesenden Wiederanlauf."));
    Ok(())
}
