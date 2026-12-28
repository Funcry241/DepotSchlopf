//! Einmaliger Kauf ab Papierstart, unabhängig vom linken Rand des Exports.
use super::ausstiegsvergleich::{Historie, handelstage_ab, kaufbetrag, stuecke};
use super::*;
use depot_journal::{Art, KiZweck, ki_einstellungen::KiKontobereich};
use depot_kern::{
    Grenzen, Kurs, Kurse, TopfId,
    liste::{als_universum, beobachtungsliste},
};

const VERGLEICH_ETF: &str = depot_kern::messlatte::ibkr::LANGFRIST.etf_isin;

/// Das Papierdepot wird morgens regelmäßig mit dem vorigen Schluss bewertet.
/// Derselbe Beleg muss auch den Endwert der Vergleichsanlage bestimmen.
fn bewertung(stand: &Stand, tag: Datum, jetzt: Zeitpunkt) -> Option<Kurse> {
    let zeit = stand.wissensstichtag(tag)?;
    if zeit > jetzt {
        return None;
    }
    let heute = kursgrundlage(stand, tag, zeit)?;
    // Die Handelsgrundlage kann gesperrte Werte auslassen oder bei
    // vollständiger Sperre noch die ungeprüften Originalkurse enthalten.
    let gesperrt: std::collections::BTreeSet<_> = stand
        .begruendungen()
        .iter()
        .filter(|(d, wer, _)| *d == tag && wer == crate::AUSWAHL)
        .filter_map(|(_, _, text)| {
            let (isin, _) = text.strip_prefix(crate::ERSATZKURS)?.split_once(" · ")?;
            Isin::neu(isin).ok()
        })
        .collect();
    if gesperrt.is_empty() {
        return Some(heute);
    }
    let liste = beobachtungsliste().ok()?;
    let kurse = crate::tageskurse_am(stand, &als_universum(&liste), tag).ok()?;
    let split = depot_journal::splitverdacht::aktiv(stand, Some(zeit));
    let vortag =
        depot_journal::splitverdacht::ersetze_kurse(stand, &kurse.vortag, &split, &gesperrt)
            .ok()?;
    crate::bewertungskurse(&heute, &vortag, &gesperrt).ok()
}

fn kursgrundlage(stand: &Stand, tag: Datum, zeit: Zeitpunkt) -> Option<Kurse> {
    if let Some(belege) = stand.kursgrundlage(tag) {
        let werte = belege
            .into_iter()
            .filter(|b| crate::handelsvergleich::ist_quellen_schlusskurs(b))
            .map(|b| (b.isin().clone(), b.kurs().clone(), b.abruf()))
            .collect();
        return Kurse::mit_abrufen(zeit, werte).ok();
    }
    // Ältere Journale ohne protokollierte Kursauswahl.
    let liste = beobachtungsliste().ok()?;
    Some(
        crate::tageskurse_am(stand, &als_universum(&liste), tag)
            .ok()?
            .heute,
    )
}

fn halten(historie: &Historie, von: Datum, schluss: &Kurs, start: Cent) -> Option<Cent> {
    let isin = Isin::neu(VERGLEICH_ETF).ok()?;
    let boerse = Boerse::Xetra;
    let bis = schluss.handelstag();
    if schluss.herkunft() != Herkunft::Quelle
        || !boerse.handelstag(bis)
        || boerse.schluss(bis) != Some(schluss.zeitpunkt())
    {
        return None;
    }
    let tage: Vec<_> = std::iter::once(von)
        .chain(handelstage_ab(boerse, von))
        .take_while(|d| *d <= bis)
        .filter(|d| boerse.handelstag(*d))
        .collect();
    let preise = historie.fenster(&isin, &tage)?;
    // Am einzigen Handelstag müssen Einstieg und Endwert dieselbe Kursfassung
    // verwenden. Eine Korrektur des Schlusskurses ist kein Kursgewinn.
    let kauf = if preise.len() == 1 {
        schluss.preis()
    } else {
        if preissprung(preise.iter().nth_back(1)?.preis, schluss.preis()) {
            return None;
        }
        preise.first()?.preis
    };
    let grenzen = Grenzen::standard();
    let ein = grenzen.papierkurs(boerse, kauf, Rundung::Auf)?;
    let n = stuecke(start, ein, &grenzen)?;
    if n == 0 {
        return None;
    }
    let bar = start.checked_sub(kaufbetrag(ein, n, &grenzen)?)?;
    bar.checked_add(schluss.preis().mal_stueck(n, Rundung::Ab)?)
}

#[derive(Default)]
struct Kosten {
    gebucht: Cent,
    reserviert: Cent,
}

fn kosten(stand: &Stand, id: TopfId, von: Datum, bis: Datum) -> Option<Kosten> {
    let ki = stand.ki();
    let mut summe = Kosten::default();
    for (nr, b) in ki.buchungen().iter().enumerate() {
        if !(von..=bis).contains(&b.datum)
            || b.berater != id.berater()
            || ki.buchungsbereich(nr)? != KiKontobereich::Papier
        {
            continue;
        }
        let (zweck, abgerechnet) = ki.buchungsbeleg(nr)?;
        if zweck == KiZweck::Simulation {
            continue;
        }
        let betrag = if abgerechnet {
            &mut summe.gebucht
        } else {
            &mut summe.reserviert
        };
        *betrag = betrag.checked_add(b.reserviert)?;
    }
    Some(summe)
}

fn bereinigt(wert: Cent, start: Cent, umbuchung: Cent, id: TopfId) -> Option<Cent> {
    match id {
        TopfId::A => wert.checked_sub(umbuchung),
        TopfId::B => wert.checked_add(umbuchung),
    }?
    .checked_sub(start)
}

fn spanne(oben: Option<Cent>, kosten: Option<&Kosten>) -> String {
    let Some((oben, preis)) = oben.zip(kosten) else {
        return "offen".into();
    };
    if preis.reserviert == Cent::NULL {
        return oben.to_string();
    }
    oben.checked_sub(preis.reserviert)
        .map_or_else(|| "offen".into(), |unten| format!("{unten} bis {oben}"))
}

// Das Kostenfenster beginnt erst nach dem ersten Abschluss. Auch davor
// darf kein Topf zweimal eingerichtet oder extern nachgefüllt worden sein.
fn eindeutiger_start(eintraege: &[(Art, String)], toepfe: usize) -> bool {
    let mut anzahl = 0_usize;
    for (art, _) in eintraege {
        match art {
            Art::Abschluss => return anzahl == toepfe,
            Art::Topf | Art::IbkrPapierStart => anzahl = anzahl.saturating_add(1),
            Art::IbkrPapierGeldbewegung => return false,
            _ => {}
        }
    }
    false
}

pub(super) fn bericht(
    s: &Stand,
    eintraege: &[(Art, String)],
    h: &Historie,
    bis: Datum,
    jetzt: Zeitpunkt,
    text: &mut String,
) {
    text.push_str("\n### Seit Papierstart · EUNL und KI-Kosten\n\n");
    let Some((von, starttoepfe)) = s.tagesschluesse().first() else {
        text.push_str("Papierstart offen.\n");
        return;
    };
    let von = *von;
    let Some((tag, toepfe)) = s.tagesschluesse().iter().rev().find(|(d, _)| {
        *d <= bis
            && jetzt.frankfurt_tag().is_some_and(|t| *d <= t)
            && s.wissensstichtag(*d).is_none_or(|t| t <= jetzt)
    }) else {
        text.push_str("Kein Abschluss bis zum Stichtag.\n");
        return;
    };
    if !eindeutiger_start(eintraege, starttoepfe.len())
        || (von < *tag
            && s.ki()
                .kosten_im_bereich(eintraege, von, *tag, Some(KiKontobereich::Papier))
                .is_none_or(|fenster| fenster.kapitalwechsel))
    {
        let _ = writeln!(
            text,
            "Vergleich {von} bis {tag} offen. Das Kapital hat sich geändert oder das Journalfenster ist unvollständig."
        );
        return;
    }
    let kurse = bewertung(s, *tag, jetzt);
    let schluss = kurse
        .as_ref()
        .and_then(|k| k.eintrag(&Isin::neu(VERGLEICH_ETF).ok()?));
    let datum = schluss.map_or_else(|| "offen".into(), |k| k.handelstag().to_string());
    let transfer = s
        .topf_umbuchungen()
        .iter()
        .filter(|(d, _)| **d <= *tag)
        .try_fold(Cent::NULL, |summe, (_, v)| summe.checked_add(*v));
    let _ = writeln!(
        text,
        "Papierabschlüsse {von} bis {tag}. EUNL-Kursdatum {datum}. Das Modell kauft je Topf einmal am ersten Xetra-Schluss mit Kaufkosten und Restgeld und bewertet ohne Verkauf. Ohne belegbaren Kauf bleibt der EUNL-Vergleich offen. Die historische Kursreihe darf nachgeladene Schlusskurse enthalten. Für die Schlussbewertung gilt derselbe Wissensstand wie im Papierdepot.\n\nErgebnisse gegenüber Startgeld ohne interne Umbuchungen. KI-Kosten des Papierbetriebs je Berater nach Buchungsdatum, ohne manuelle Simulationen. Bei offenen Abrechnungen zeigt die Spanne beide Fälle zum Exportzeitpunkt. Links fallen die reservierten Kosten vollständig an, rechts zählen nur die gebuchten Kosten. Die gemeinsame Prüfung beeinflusst beide Töpfe.\n\n| Verantwortung | Start | EUNL Gewinn | Topf vor KI | KI gebucht | KI reserviert | Netto | Netto minus EUNL |\n|---|---:|---:|---:|---:|---:|---:|---:|"
    );
    let geld = |v: Option<Cent>| v.map_or_else(|| "offen".into(), |x| x.to_string());
    for id in [TopfId::A, TopfId::B] {
        if !toepfe.contains_key(&id) {
            continue;
        }
        let start = s.startgeld_je_topf(id);
        let etf = start.and_then(|bar| halten(h, von, schluss?, bar)?.checked_sub(bar));
        let brutto = kurse
            .as_ref()
            .and_then(|k| bereinigt(toepfe.get(&id)?.wert(k)?, start?, transfer?, id));
        let preis = kosten(s, id, von, *tag);
        let netto = brutto.and_then(|v| v.checked_sub(preis.as_ref()?.gebucht));
        let delta = netto.and_then(|v| v.checked_sub(etf?));
        let _ = writeln!(
            text,
            "| {:?} | {} | {} | {} | {} | {} | {} | {} |",
            id.berater(),
            geld(start),
            geld(etf),
            geld(brutto),
            geld(preis.as_ref().map(|p| p.gebucht)),
            geld(preis.as_ref().map(|p| p.reserviert)),
            spanne(netto, preis.as_ref()),
            spanne(delta, preis.as_ref())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{Journal, KursBeleg};
    use depot_kern::{BeraterId, Topf};

    #[test]
    fn mehrfacher_topf_vor_erstem_abschluss_bleibt_offen() -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-dauerstart-{}", std::process::id()));
        std::fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let pfad = ort.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let tag = Datum::lies("2026-12-22").ok_or("Tag")?;
        let jetzt = Zeitpunkt::frankfurt(tag, 20, 0, 0).ok_or("Abend")?;
        for cent in [500_000, 600_000] {
            let topf = Topf::neu(TopfId::A, Cent(cent)).map_err(|e| format!("{e:?}"))?;
            j.setze_topf(&topf).map_err(fehler)?;
        }
        j.schliesse_ab(tag, Cent(600_000), &"a".repeat(64))
            .map_err(fehler)?;
        let text = crate::rueckschau::schattenkonten_mit_dauervergleich(
            j.stand(),
            j.eintraege(),
            jetzt,
            tag,
            tag,
        );
        assert!(text.contains("Kapital hat sich geändert"));
        assert!(!text.contains("Netto minus EUNL"));
        let start = (Art::IbkrPapierStart, String::new());
        let ende = (Art::Abschluss, String::new());
        assert!(eindeutiger_start(&[start.clone(), ende.clone()], 1));
        assert!(!eindeutiger_start(
            &[start, (Art::IbkrPapierGeldbewegung, String::new()), ende],
            1
        ));
        drop(j);
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn transfer_ist_kein_gewinn() {
        assert_eq!(
            bereinigt(Cent(1200), Cent(1000), Cent(200), TopfId::A),
            Some(Cent::NULL)
        );
        assert_eq!(
            bereinigt(Cent(800), Cent(1000), Cent(200), TopfId::B),
            Some(Cent::NULL)
        );
    }

    fn kurs(j: &mut Journal, tag: Datum, cent: i64) -> Result<Kurs, String> {
        let zeit = Boerse::Xetra.schluss(tag).ok_or("Schluss")?;
        let isin = Isin::neu(VERGLEICH_ETF).map_err(|e| format!("{e:?}"))?;
        let k = Kurs::neu(Cent(cent), "EUR", tag, zeit, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        let beleg = KursBeleg::neu("probe", zeit, b"Kurs", isin, k.clone())?;
        j.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))?;
        Ok(k)
    }

    #[test]
    fn bei_vollsperre_zaehlt_der_ersatzkurs() -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-vollsperre-{}", std::process::id()));
        std::fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let pfad = ort.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let gestern = Datum::lies("2026-12-22").ok_or("Start")?;
        let heute = Datum::lies("2026-12-23").ok_or("Kurs")?;
        let tag = Datum::lies("2026-12-28").ok_or("Tag")?;
        let zeit = Zeitpunkt::frankfurt(tag, 8, 0, 0).ok_or("Morgen")?;
        kurs(&mut j, gestern, 10_000)?;
        let k = kurs(&mut j, heute, 12_000)?;
        j.belege_wissensstichtag(tag, zeit).map_err(fehler)?;
        let isin = Isin::neu(VERGLEICH_ETF).map_err(|e| format!("{e:?}"))?;
        j.begruende(
            tag,
            crate::AUSWAHL,
            &format!("{}{isin} · Kurssprung", crate::ERSATZKURS),
        )
        .map_err(fehler)?;
        let grundlage = Kurse::mit_abrufen(zeit, vec![(isin.clone(), k.clone(), k.zeitpunkt())])
            .map_err(|e| format!("{e:?}"))?;
        j.belege_kursgrundlage(tag, &grundlage).map_err(fehler)?;
        let wert = bewertung(j.stand(), tag, zeit).ok_or("Bewertung")?;
        assert_eq!(wert.eintrag(&isin).map(Kurs::handelstag), Some(gestern));
        drop(j);
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn morgenbewertung_trennt_offene_kosten_simulation_und_kapitalwechsel() -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-dauervergleich-{}", std::process::id()));
        std::fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let pfad = ort.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let erster = Datum::lies("2026-12-22").ok_or("Start")?;
        let ende = Datum::lies("2026-12-23").ok_or("Kurs")?;
        let tag = Datum::lies("2026-12-28").ok_or("Tag")?;
        let stichtag = Zeitpunkt::frankfurt(tag, 8, 0, 0).ok_or("Morgen")?;
        let jetzt = Zeitpunkt::frankfurt(tag, 20, 0, 0).ok_or("Abend")?;
        let start = Cent(500_000);
        for id in [TopfId::A, TopfId::B] {
            let topf = Topf::neu(id, start).map_err(|e| format!("{e:?}"))?;
            j.setze_topf(&topf).map_err(fehler)?;
        }
        let offen = j
            .reserviere_fuer(BeraterId::Maus, erster, 1, KiZweck::Erstmeinung)
            .map_err(|e| format!("{e:?}"))?;
        let reserviert = offen.buchung().reserviert;
        j.schliesse_ab(erster, Cent(1_000_000), &"a".repeat(64))
            .map_err(fehler)?;
        kurs(&mut j, erster, 10_000)?;
        let k = kurs(&mut j, ende, 10_100)?;
        j.belege_wissensstichtag(tag, stichtag).map_err(fehler)?;
        let isin = Isin::neu(VERGLEICH_ETF).map_err(|e| format!("{e:?}"))?;
        let grundlage = Kurse::mit_abrufen(stichtag, vec![(isin, k.clone(), k.zeitpunkt())])
            .map_err(|e| format!("{e:?}"))?;
        j.belege_kursgrundlage(tag, &grundlage).map_err(fehler)?;
        let aufruf = j
            .reserviere_fuer(BeraterId::Maus, tag, 2, KiZweck::Erstmeinung)
            .map_err(|e| format!("{e:?}"))?;
        let ist = aufruf.abrechnung(2000, 40).ok_or("Abrechnung")?;
        j.rechne_ki_ab(&ist).map_err(fehler)?;
        let probe = j
            .reserviere_fuer(BeraterId::Maus, tag, 2, KiZweck::Simulation)
            .map_err(|e| format!("{e:?}"))?
            .abrechnung(110, 40)
            .ok_or("Simulation")?;
        assert!(probe.kosten() > Cent::NULL);
        j.rechne_ki_ab(&probe).map_err(fehler)?;
        j.schliesse_ab(tag, Cent(1_000_000), &"a".repeat(64))
            .map_err(fehler)?;
        let export = |j: &Journal, ende, zeit| {
            crate::rueckschau::schattenkonten_mit_dauervergleich(
                j.stand(),
                j.eintraege(),
                zeit,
                ende,
                ende,
            )
        };
        let vorher = export(&j, tag, stichtag);
        kurs(&mut j, tag, 11_000)?;
        let nachher = export(&j, tag, jetzt);
        let abschnitt = |t: &str| t.split("### Seit Papierstart").nth(1).map(str::to_owned);
        assert_eq!(abschnitt(&vorher), abschnitt(&nachher));
        assert!(nachher.contains("EUNL-Kursdatum 2026-12-23"));
        let kosten = kosten(j.stand(), TopfId::B, erster, tag).ok_or("Kosten")?;
        assert_eq!(kosten.reserviert, reserviert);
        assert_eq!(kosten.gebucht, ist.kosten());
        assert!(kosten.gebucht > Cent::NULL);
        let netto = Cent::NULL.checked_sub(kosten.gebucht).ok_or("Netto")?;
        // 49 Anteile zu 100,05 plus 2,71 Gebühren. Bewertung mit 101,00.
        let gewinn = Cent(4384);
        let abstand = netto.checked_sub(gewinn).ok_or("Vergleich")?;
        let untergrenze = netto.checked_sub(reserviert).ok_or("Untergrenze")?;
        let minimum = abstand.checked_sub(reserviert).ok_or("Mindestabstand")?;
        assert!(
            nachher.contains(&format!(
                "| Maus | {start} | {gewinn} | {} | {} | {reserviert} | {untergrenze} bis {netto} | {minimum} bis {abstand} |",
                Cent::NULL,
                kosten.gebucht
            )),
            "{nachher}"
        );
        let h = Historie::laden(j.stand(), jetzt);
        assert_eq!(halten(&h, erster, &k, Cent(5_000)), None);
        assert_eq!(halten(&h, tag, &k, start), None);
        let korrektur = Kurs::neu(Cent(10_500), "EUR", ende, k.zeitpunkt(), Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        assert!(halten(&h, ende, &korrektur, start).is_some_and(|wert| wert < start));
        let folge = tag.plus_tage(1).ok_or("Folgetag")?;
        let eingezahlt = Topf::neu(TopfId::B, Cent(600_000)).map_err(|e| format!("{e:?}"))?;
        j.setze_topf(&eingezahlt).map_err(fehler)?;
        j.schliesse_ab(folge, Cent(1_100_000), &"a".repeat(64))
            .map_err(fehler)?;
        let spaeter = Zeitpunkt::frankfurt(folge, 20, 0, 0).ok_or("Abend")?;
        let neu = export(&j, folge, spaeter);
        assert!(neu.contains("Kapital hat sich geändert"), "{neu}");
        assert!(!neu.contains("Netto minus EUNL"));
        drop(j);
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        Ok(())
    }
}
