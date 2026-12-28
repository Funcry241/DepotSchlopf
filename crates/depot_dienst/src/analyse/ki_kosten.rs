//! Kosten aus dem bestätigten Journal. Gesprächsprotokolle ergänzen belegte Token und Fragen.
pub(super) mod netto;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use depot_journal::{Art, Stand, gespraeche::CacheToken};
use depot_kern::{BeraterId, Cent, Datum};
use depot_lage::gespraeche::Gespraech;

use super::{Zeitraum, geld, prozent};

#[derive(Default)]
pub(super) struct Gespraechsbelege {
    buchungen: BTreeMap<usize, Option<Aufruf>>,
    gemini: BTreeMap<Datum, Tokenbelege>,
    pub(super) gemini_netzfehler: BTreeSet<depot_kern::Zeitpunkt>,
    fragen: usize,
    doppelte_urls: usize,
    fehlende_tage: usize,
    unlesbare_zeilen: usize,
}

#[derive(Default)]
struct Tokenbelege {
    anzahl: usize,
    vollstaendig: usize,
    ein: Option<u64>,
    aus: Option<u64>,
    cache_geschrieben: Option<u64>,
    cache_gelesen: Option<u64>,
}

impl Tokenbelege {
    fn erfasse(&mut self, ein: Option<u64>, aus: Option<u64>, cache: Option<CacheToken>) {
        self.anzahl = self.anzahl.saturating_add(1);
        self.vollstaendig = self
            .vollstaendig
            .saturating_add(usize::from(ein.is_some() && aus.is_some()));
        addiere_token(&mut self.ein, ein);
        addiere_token(&mut self.aus, aus);
        addiere_token(&mut self.cache_geschrieben, cache.map(|c| c.geschrieben));
        addiere_token(&mut self.cache_gelesen, cache.map(|c| c.gelesen));
    }
}

struct Aufruf {
    sortiert: Option<bool>,
    zusatz: Option<usize>,
    tag: Datum,
    wer: BeraterId,
    zweck: String,
    ein: Option<u64>,
    aus: Option<u64>,
    cache: Option<CacheToken>,
}

impl Gespraechsbelege {
    pub(super) fn sortierung(&self, stand: &Stand) -> BTreeMap<usize, bool> {
        self.buchungen
            .iter()
            .filter_map(|(&nr, beleg)| {
                let aufruf = beleg.as_ref()?;
                let ki = stand.ki();
                let b = ki.buchungen().get(nr)?;
                (aufruf.wer == b.berater
                    && aufruf.tag == b.datum
                    && aufruf.zweck == "erstmeinung"
                    && ki.buchungsbereich(nr)
                        == Some(depot_journal::ki_einstellungen::KiKontobereich::Papier)
                    && ki.buchungsbeleg(nr) == Some((depot_journal::KiZweck::Erstmeinung, true)))
                .then_some((nr, aufruf.sortiert?))
            })
            .collect()
    }
    pub(super) fn fehlender_tag(&mut self) {
        self.fehlende_tage = self.fehlende_tage.saturating_add(1);
    }

    pub(super) fn erfasse(&mut self, eintraege: &[Gespraech], fehler: usize) {
        self.unlesbare_zeilen = self.unlesbare_zeilen.saturating_add(fehler);
        for e in eintraege {
            let Some(tag) = e.zeit.frankfurt_tag() else {
                continue;
            };
            if let Some(frage) = e.frage.as_deref() {
                self.fragen = self.fragen.saturating_add(1);
                self.doppelte_urls = self.doppelte_urls.saturating_add(doppelte_urls(frage));
            }
            if e.wer == "gemini" && e.ergebnis != "uebersprungen" {
                if e.ergebnis == "netz" && e.http.is_none() {
                    self.gemini_netzfehler.insert(e.zeit);
                }
                self.gemini
                    .entry(tag)
                    .or_default()
                    .erfasse(e.token_ein, e.token_aus, e.cache);
            }
            let (Some(nr), Some(wer)) = (e.buchung, berater(&e.wer)) else {
                continue;
            };
            // Echte Transportwiederholungen erfolgen innerhalb von fragen() und erzeugen
            // gemeinsam einen Gesprächseintrag. Zwei Zeilen derselben Buchung sind mehrdeutig.
            self.buchungen
                .entry(nr)
                .and_modify(|beleg| *beleg = None)
                .or_insert_with(|| {
                    Some(Aufruf {
                        sortiert: if e.rolle == "haupt" && e.ergebnis == "ok" {
                            e.frage.as_deref().and_then(super::nachrichten::nutzung)
                        } else {
                            None
                        },
                        zusatz: e.frage.as_deref().and_then(zusatzlaenge),
                        tag,
                        wer,
                        zweck: e.zweck.clone(),
                        ein: e.token_ein,
                        aus: e.token_aus,
                        cache: e.cache,
                    })
                });
        }
    }
}

// Der Anbieter weist nur die gesamte Eingabe aus. Für den Zusatz
// deshalb denselben konservativen Byte-Deckel wie beim Versand angeben.
fn zusatzlaenge(frage: &str) -> Option<usize> {
    let (tag, _) = frage.split_once("\nTopflage:\n")?;
    let (_, rest) = tag.rsplit_once("\nKI-Kosten ")?;
    let zusatz = format!("\nKI-Kosten {rest}");
    Some(depot_kern::json::zitiere(&zusatz).len().saturating_sub(2))
}

fn berater(wer: &str) -> Option<BeraterId> {
    match wer {
        "dachs" => Some(BeraterId::Dachs),
        "maus" => Some(BeraterId::Maus),
        _ => None,
    }
}

fn doppelte_urls(frage: &str) -> usize {
    let mut urls = BTreeSet::new();
    frage
        .lines()
        .filter_map(|zeile| {
            let (nummer, nachricht) = zeile.strip_prefix("- Ereignis ")?.split_once(": ")?;
            if nummer.parse::<usize>().is_err() || !nachricht.starts_with("Nachricht ") {
                return None;
            }
            let (_, link) = nachricht.rsplit_once(" | https://")?;
            link.split_whitespace().next()
        })
        .filter(|url| !urls.insert(*url))
        .count()
}

fn addiere_token(summe: &mut Option<u64>, wert: Option<u64>) {
    if let Some(wert) = wert {
        *summe = Some(summe.unwrap_or(0).saturating_add(wert));
    }
}

fn token(wert: Option<u64>) -> String {
    wert.map_or_else(|| "–".into(), |wert| wert.to_string())
}

struct Tagessumme {
    kosten: Option<Cent>,
    reserviert: Option<Cent>,
    offen: usize,
    token: Tokenbelege,
}

impl Default for Tagessumme {
    fn default() -> Self {
        Self {
            kosten: Some(Cent::NULL),
            reserviert: Some(Cent::NULL),
            offen: 0,
            token: Tokenbelege::default(),
        }
    }
}

impl Tagessumme {
    fn buche(&mut self, betrag: Cent, abgerechnet: bool) {
        let summe = if abgerechnet {
            &mut self.kosten
        } else {
            self.offen = self.offen.saturating_add(1);
            &mut self.reserviert
        };
        *summe = summe.and_then(|wert| wert.checked_add(betrag));
    }
}

pub(super) fn bericht(
    stand: &Stand,
    eintraege: &[(Art, String)],
    zeitraum: Zeitraum,
    depotwerte: &BTreeMap<Datum, Cent>,
    belege: &Gespraechsbelege,
) -> String {
    let mut text = String::from(
        "\n## KI-Kosten\n\nBeträge stammen aus dem Journal. Offene Reservierungen stehen mit ihrer Höchstsumme separat. Die Tokenzahlen summieren nur eindeutig zugeordnete Belege. Ein Strich bei Cache-Token bedeutet, dass keine Zahlen belegt sind.\n\n",
    );
    let mut je_tag = BTreeMap::<(Datum, &str), Tagessumme>::new();
    let mut aufrufe = String::new();
    let mut zusatz = String::new();
    let mut gesamt = Tagessumme::default();
    for (nr, b) in stand
        .ki()
        .buchungen()
        .iter()
        .enumerate()
        .filter(|(_, b)| (zeitraum.von..=zeitraum.bis).contains(&b.datum))
    {
        let Some((zweck, abgerechnet)) = stand.ki().buchungsbeleg(nr) else {
            continue;
        };
        let wer = match b.berater {
            BeraterId::Dachs => "Dachs",
            BeraterId::Maus => "Maus",
        };
        let aufruf = belege
            .buchungen
            .get(&nr)
            .and_then(Option::as_ref)
            .filter(|a| a.tag == b.datum && a.wer == b.berater && a.zweck == zweck.text());
        if zweck == depot_journal::KiZweck::Erstmeinung
            && let Some(n) = aufruf.and_then(|a| a.zusatz)
        {
            let _ = writeln!(
                zusatz,
                "- {} · {wer} · Buchung {nr} · höchstens {n} zusätzliche Eingabe-Token",
                b.datum
            );
        }
        let ein = aufruf.and_then(|a| a.ein);
        let aus = aufruf.and_then(|a| a.aus);
        let cache = aufruf.and_then(|a| a.cache);
        let summe = je_tag.entry((b.datum, wer)).or_default();
        summe.buche(b.reserviert, abgerechnet);
        gesamt.buche(b.reserviert, abgerechnet);
        summe.token.erfasse(ein, aus, cache);
        let status = if abgerechnet { "abgerechnet" } else { "offen" };
        let _ = writeln!(
            aufrufe,
            "| {} | {wer} | {} | {} | {nr} | {} | {status} | {} | {} | {} | {} |",
            b.datum,
            b.zyklus,
            super::gespraeche::zweck_text(zweck.text()),
            b.reserviert,
            token(ein),
            token(aus),
            token(cache.map(|c| c.geschrieben)),
            token(cache.map(|c| c.gelesen))
        );
    }
    let _ = writeln!(
        text,
        "**Nach Buchungstag im Exportzeitraum abgerechnet: {}. Offene Reservierungen zum Export: {} ({} Buchungen).**\n",
        geld(gesamt.kosten),
        geld(gesamt.reserviert),
        gesamt.offen
    );
    tagessummen(&mut text, je_tag, &belege.gemini);
    if !zusatz.is_empty() {
        text.push_str("\n### Rückblick je Erstfrage\n\nObergrenze aus der Länge des Zusatzes in der Anfrage. Der Anbieter zählt nur die gesamte Eingabe.\n\n");
        text.push_str(&zusatz);
    }
    if !aufrufe.is_empty() {
        text.push_str("\n### Buchungen je Entscheidung\n\n| Tag | KI | Zyklus | Entscheidungsphase | Buchung | Betrag | Status | Token ein | Token aus | Cache geschrieben | Cache gelesen |\n|---|---|---:|---|---:|---:|---|---:|---:|---:|---:|\n");
        text.push_str(&aufrufe);
    }
    let _ = writeln!(
        text,
        "\nDoppelte Nachrichten-URLs in {} belegten Fragen: {} Wiederholungen innerhalb derselben Frage. Nicht gespeicherte Fragen bleiben offen.",
        belege.fragen, belege.doppelte_urls
    );
    if belege.fehlende_tage != 0 || belege.unlesbare_zeilen != 0 {
        let _ = writeln!(
            text,
            "Gesprächsbelege fehlen an {} Tagen, {} Zeilen sind unlesbar.",
            belege.fehlende_tage, belege.unlesbare_zeilen
        );
    }
    verhaeltnis(&mut text, stand, eintraege, zeitraum, depotwerte);
    text
}

fn tagessummen(
    text: &mut String,
    je_tag: BTreeMap<(Datum, &str), Tagessumme>,
    gemini: &BTreeMap<Datum, Tokenbelege>,
) {
    if !je_tag.is_empty() || !gemini.is_empty() {
        text.push_str("| Tag | KI | Abgerechnet | Offen reserviert | Aufrufe mit vollständigem Tokenbeleg | Token ein | Token aus | Cache geschrieben | Cache gelesen |\n|---|---|---:|---:|---|---:|---:|---:|---:|\n");
        for ((tag, wer), s) in je_tag {
            let _ = writeln!(
                text,
                "| {tag} | {wer} | {} | {} ({}) | {} von {} | {} | {} | {} | {} |",
                geld(s.kosten),
                geld(s.reserviert),
                s.offen,
                s.token.vollstaendig,
                s.token.anzahl,
                token(s.token.ein),
                token(s.token.aus),
                token(s.token.cache_geschrieben),
                token(s.token.cache_gelesen)
            );
        }
        for (tag, s) in gemini {
            let _ = writeln!(
                text,
                "| {tag} | Gemini | nicht im Journal gebucht | – | {} von {} | {} | {} | {} | {} |",
                s.vollstaendig,
                s.anzahl,
                token(s.ein),
                token(s.aus),
                token(s.cache_geschrieben),
                token(s.cache_gelesen)
            );
        }
    }
}

fn verhaeltnis(
    text: &mut String,
    stand: &Stand,
    eintraege: &[(Art, String)],
    zeitraum: Zeitraum,
    depotwerte: &BTreeMap<Datum, Cent>,
) {
    let Some(((anfang, start), (ende, schluss))) = depotwerte
        .first_key_value()
        .zip(depotwerte.last_key_value())
        .filter(|((anfang, _), (ende, _))| anfang < ende)
    else {
        text.push_str("\nKI-Kosten im Verhältnis zum Ertrag: nicht belegbar. Zwei belegte Tageswerte fehlen.\n");
        return;
    };
    let Some(kosten) = stand.ki().kosten_im_bereich(
        eintraege,
        *anfang,
        *ende,
        Some(depot_journal::ki_einstellungen::KiKontobereich::Papier),
    ) else {
        text.push_str("\nKI-Kosten im Verhältnis zum Ertrag: nicht belegbar. Kostenfenster im Journal fehlt.\n");
        return;
    };
    if kosten.kapitalwechsel {
        text.push_str("\nNettovorsprung offen. Geldbewegung oder Kapitalneustart zwischen den Abschlüssen. Keine Ertragsquote.\n");
        return;
    }
    netto::bericht(
        text,
        stand,
        [(*anfang, *start), (*ende, *schluss)],
        kosten.abgerechnet,
        kosten.offen_reserviert,
    );
    let ertrag = schluss.checked_sub(*start);
    let anteil = ertrag.and_then(|e| anteil_bp(kosten.abgerechnet, e, false));
    let quote = anteil.map_or_else(|| "–".into(), |bp| prozent(Some(bp)));
    let obergrenze = kosten
        .abgerechnet
        .checked_add(kosten.offen_reserviert)
        .zip(ertrag)
        .and_then(|(kosten, ertrag)| anteil_bp(kosten, ertrag, true));
    let zusatz = match obergrenze {
        Some(bp) if kosten.offen_reserviert > Cent::NULL => format!(
            " (höchstens {} einschließlich offener Reservierungen)",
            prozent(Some(bp))
        ),
        _ => String::new(),
    };
    let _ = writeln!(
        text,
        "\nKI-Kosten im Verhältnis zum Ertrag: {quote}{zusatz}. Von Abschluss {anfang} bis Abschluss {ende}: {} abgerechnete KI-Kosten und {} Depotwertänderung vor KI-Kosten. Maßgeblich sind die Buchungen zwischen den Abschlusszeilen im Journal. Eine Quote gibt es bei positiver Depotwertänderung.",
        geld(Some(kosten.abgerechnet)),
        geld(ertrag)
    );
    if !zeitraum
        .tage()
        .filter(|t| *t >= *anfang && *t <= *ende && depot_kern::liste::handelstag(*t))
        .all(|t| depotwerte.contains_key(&t))
    {
        text.push_str("Tageswerte innerhalb dieses Abschnitts fehlen.\n");
    }
}

fn anteil_bp(kosten: Cent, ertrag: Cent, aufrunden: bool) -> Option<i64> {
    if ertrag <= Cent::NULL {
        return None;
    }
    let zaehler = i128::from(kosten.0).checked_mul(i128::from(depot_kern::BP_GANZ))?;
    let nenner = i128::from(ertrag.0);
    let anteil = zaehler.checked_div(nenner)?;
    let rest = zaehler.checked_rem(nenner)?;
    i64::try_from(anteil.checked_add(i128::from(aufrunden && rest > 0))?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{Journal, KiZweck};
    use depot_kern::Zeitpunkt;

    fn gespraech(zeit: Zeitpunkt, buchung: usize) -> Gespraech {
        Gespraech {
            zeit,
            lauf: "beispiel".into(),
            wer: "maus".into(),
            rolle: "haupt".into(),
            modell: "testmodell".into(),
            zweck: "erstmeinung".into(),
            ergebnis: "ok".into(),
            http: Some(200),
            token_ein: Some(12),
            token_aus: Some(3),
            cache: Some(CacheToken {
                geschrieben: 0,
                gelesen: 10,
            }),
            buchung: Some(buchung),
            schlopfmodell: None,
            kosten_cent: Some(999),
            system: None,
            frage: None,
            antwort: None,
            fehler: None,
        }
    }

    fn abschlussfenster_buchen(
        journal: &mut Journal,
        von: Datum,
        bis: Datum,
    ) -> Result<(depot_journal::AufrufErlaubnis, Cent, Cent), String> {
        let fehler = |e| format!("{e:?}");
        let erste = journal
            .reserviere(BeraterId::Dachs, von, 1)
            .map_err(|e| format!("{e:?}"))?;
        let abdruck = journal.bestaetigt().1;
        journal
            .schliesse_ab(von, Cent(100_000), &abdruck)
            .map_err(fehler)?;
        let erste_abrechnung = erste.abrechnung(12, 3).ok_or("Abrechnung")?;
        let kosten = erste_abrechnung.kosten();
        assert!(kosten > Cent::NULL);
        journal.rechne_ki_ab(&erste_abrechnung).map_err(fehler)?;
        let zweite = journal
            .reserviere_fuer(BeraterId::Maus, bis, 2, KiZweck::Erstmeinung)
            .map_err(|e| format!("{e:?}"))?;
        let abdruck = journal.bestaetigt().1;
        journal
            .schliesse_ab(bis, Cent(100_100), &abdruck)
            .map_err(fehler)?;
        let spaet = journal
            .reserviere(BeraterId::Dachs, bis, 2)
            .map_err(|e| format!("{e:?}"))?;
        let spaet_abrechnung = spaet.abrechnung(12, 3).ok_or("Späte Abrechnung")?;
        let kalenderkosten = kosten
            .checked_add(spaet_abrechnung.kosten())
            .ok_or("Summe")?;
        journal.rechne_ki_ab(&spaet_abrechnung).map_err(fehler)?;
        Ok((zweite, kosten, kalenderkosten))
    }

    fn pruefe_kapitalwechsel(journal: &Journal, von: Datum, bis: Datum) -> Result<(), String> {
        let mut eintraege = journal.eintraege().to_vec();
        let pos = eintraege
            .iter()
            .rposition(|(art, _)| *art == Art::Abschluss)
            .ok_or("Schluss")?;
        for art in [Art::IbkrPapierGeldbewegung, Art::IbkrPapierStart, Art::Topf] {
            eintraege.insert(pos, (art, "50000".into()));
            assert!(
                journal
                    .stand()
                    .ki()
                    .kosten_zwischen_abschluessen(&eintraege, von, bis)
                    .is_some_and(|k| k.kapitalwechsel)
            );
            eintraege.remove(pos);
        }
        Ok(())
    }

    #[test]
    fn kosten_und_token_bleiben_an_ihrer_journalbuchung() -> Result<(), String> {
        let ordner = std::env::temp_dir().join(format!("depot-kosten-{}", crate::neues_token()));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let pfad = ordner.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut journal = Journal::oeffnen(&pfad).map_err(fehler)?;
        let von = Datum::neu(2030, 1, 7).ok_or("Erster Tag")?;
        let bis = von.plus_tage(1).ok_or("Zweiter Tag")?;
        let (zweite, kosten, kalenderkosten) = abschlussfenster_buchen(&mut journal, von, bis)?;
        pruefe_kapitalwechsel(&journal, von, bis)?;
        let betrag = zweite.buchung().reserviert;
        let danach = bis.plus_tage(1).ok_or("Tag außerhalb")?;
        let ausserhalb = journal
            .reserviere(BeraterId::Dachs, danach, 3)
            .map_err(|e| format!("{e:?}"))?;
        assert!(ausserhalb.buchung().reserviert > Cent::NULL);
        let zeit = Zeitpunkt::neu(bis, 12, 0, 0).ok_or("Zeit")?;
        let mut gespr = gespraech(zeit, zweite.buchungsnummer());
        gespr.frage = Some(
            "Datum: heute\nKI-Kosten im Papierbereich · noch zu wenige Tage\nTopflage:\nTest"
                .into(),
        );
        let werte = [(von, Cent(100_000)), (bis, Cent(100_100))].into();
        let zeitraum = Zeitraum { von, bis };
        let mut belege = Gespraechsbelege::default();
        let gemini = Gespraech {
            wer: "gemini".into(),
            buchung: None,
            token_ein: Some(7),
            token_aus: Some(2),
            cache: None,
            ..gespr.clone()
        };
        let uebersprungen = Gespraech {
            ergebnis: "uebersprungen".into(),
            token_ein: Some(100),
            ..gemini.clone()
        };
        belege.erfasse(&[gespr.clone(), gemini, uebersprungen], 0);
        let bericht_mit = |werte: &BTreeMap<Datum, Cent>, belege: &Gespraechsbelege| {
            bericht(
                journal.stand(),
                journal.eintraege(),
                zeitraum,
                werte,
                belege,
            )
        };
        let text = bericht_mit(&werte, &belege);
        assert!(text.contains("zusätzliche Eingabe-Token"));
        assert!(text.contains("Nettovorsprung offen. Noch reservierte KI-Kosten"));
        assert!(text.contains(&format!(
            "| Dachs | {kosten} | 0,00 € (0) | 0 von 1 | – | – | – | – |"
        )));
        assert!(text.contains(&format!(
            "| Maus | 0,00 € | {betrag} (1) | 1 von 1 | 12 | 3 | 0 | 10 |"
        )));
        assert!(text.contains(&format!("| 0 | {kosten} | abgerechnet |")));
        assert!(text.contains(&format!("| 1 | {betrag} | offen | 12 | 3 | 0 | 10 |")));
        assert!(text.contains(&format!(
            "{} (höchstens {} einschließlich offener Reservierungen)",
            prozent(kosten.0.checked_mul(100)),
            prozent(betrag.checked_add(kosten).and_then(|c| c.0.checked_mul(100)))
        )));
        assert!(text.contains(&format!(
            "{kosten} abgerechnete KI-Kosten und 1,00 € Depotwertänderung"
        )));
        assert!(!text.contains("9,99 €"));
        assert!(text.contains(&format!(
            "Nach Buchungstag im Exportzeitraum abgerechnet: {kalenderkosten}. Offene Reservierungen zum Export: {betrag} (1 Buchungen)."
        )));
        assert!(!text.contains(&format!("| {danach} |")));
        assert!(
            text.contains("| Gemini | nicht im Journal gebucht | – | 1 von 1 | 7 | 2 | – | – |")
        );
        for endwert in [Cent(100_000), Cent(99_999)] {
            let werte = [(von, Cent(100_000)), (bis, endwert)].into();
            assert!(
                bericht_mit(&werte, &belege).contains("KI-Kosten im Verhältnis zum Ertrag: –.")
            );
        }
        let werte_ein_tag = [(von, Cent(100_000))].into();
        assert!(
            bericht_mit(&werte_ein_tag, &belege)
                .contains("nicht belegbar. Zwei belegte Tageswerte fehlen.")
        );
        assert_eq!(anteil_bp(Cent(50), Cent(100), false), Some(5_000));
        assert_eq!(anteil_bp(Cent(1), Cent(3), true), Some(3_334));
        belege.erfasse(&[gespr], 0);
        let text = bericht_mit(&werte, &belege);
        assert!(!text.contains("zusätzliche Eingabe-Token"));
        assert!(text.contains("Nettovorsprung offen. Noch reservierte KI-Kosten"));
        assert!(text.contains(&format!(
            "| Maus | 0,00 € | {betrag} (1) | 0 von 1 | – | – | – | – |"
        )));
        drop(journal);
        std::fs::remove_dir_all(ordner).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn sortierung_nur_bei_bezahlter_eindeutiger_erstfrage() -> Result<(), String> {
        let ordner =
            std::env::temp_dir().join(format!("depot-sortierung-{}", crate::neues_token()));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let pfad = ordner.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let zeit = Zeitpunkt::lies("2026-12-01T10:00:00Z").ok_or("Zeit")?;
        let tag = zeit.frankfurt_tag().ok_or("Tag")?;
        let e = j
            .reserviere_fuer(BeraterId::Maus, tag, 1, KiZweck::Erstmeinung)
            .map_err(|x| format!("{x:?}"))?;
        let nr = e.buchungsnummer();
        let mut g = gespraech(zeit, nr);
        g.frage = Some("Vorsortierung von Gemini (optionale Zusatz-KI, ungeprüft).".into());
        let mut b = Gespraechsbelege::default();
        b.erfasse(std::slice::from_ref(&g), 0);
        assert!(b.sortierung(j.stand()).is_empty());
        j.rechne_ki_ab(&e.abrechnung(12, 3).ok_or("Abrechnung")?)
            .map_err(fehler)?;
        assert_eq!(b.sortierung(j.stand()).get(&nr), Some(&true));
        b.erfasse(&[g], 0);
        assert!(b.sortierung(j.stand()).is_empty());
        drop(j);
        std::fs::remove_dir_all(ordner).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn zaehlt_nur_doppelte_links_innerhalb_nummerierter_nachrichten() {
        let frage = "- Ereignis 1: Nachricht Beispiel | https://example.test/eins [Makro]\n\
                     - Ereignis 2: Nachricht Korrektur | https://example.test/eins\n\
                     - Ereignis 3: Nachricht Zweiter Text | https://example.test/zwei\n\
                     - Ereignis 4: Termin | https://example.test/eins\n\
                     Beispiel | https://example.test/eins";
        assert_eq!(doppelte_urls(frage), 1);
        assert_eq!(
            doppelte_urls("- Ereignis 1: Nachricht Beispiel | https://example.test/eins"),
            0
        );
    }
}
