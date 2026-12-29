//! Beschluss und spätere Ausführung getrennt halten. Keine rückwirkende Neubewertung.
use super::{
    Dienst, Zeitraum,
    instrumente::journal,
    prozent,
    pruefbericht::{Entscheidung, entscheidungsbelege, grund_ohne_vorschlag},
};
use crate::protokoll::Schutz;
use depot_journal::{Art, Ausfuehrung, NachrichtBeleg, Stand, aufloesung::zieltag};
use depot_kern::{
    Boerse, Cent, Datum, Isin, Preis, Rundung, TopfId, Zeitpunkt,
    liste::{boerse_von, papierorder_schluss},
};
use depot_lage::{
    ausfuehrung::Richtung,
    datum_text,
    html::maskiere,
    kandidatenschatten::{
        self, Auswahl, Thesenstand,
        positionen::{self, Positionsstand},
    },
    zeit_text,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

const TAGE: [u8; 3] = [5, 20, 60];

fn ursache(e: &Entscheidung<'_>, peer: &Entscheidung<'_>) -> String {
    if !e.versendet.is_empty() {
        return "Auftragsversand belegt".into();
    }
    if e.regelwerk.contains(&"Halt") {
        return "Gesperrt · Handel angehalten".into();
    }
    if e.zweitmeinung_ausgefallen {
        return "OFFEN · Zweitmeinung ausgefallen".into();
    }
    if e.regelwerk.contains(&"KeinVorschlag") {
        return grund_ohne_vorschlag(e, peer);
    }
    for (kennung, grund) in [
        ("KursUnplausibel", "OFFEN · Kein verlässlicher Kurs"),
        ("BargeldReichtNicht", "Gesperrt · Bargeld reicht nicht"),
        ("OrderLimitErreicht", "Gesperrt · Auftragsgrenze erreicht"),
        ("UnterMindestorder", "Auftrag zu klein"),
        ("UnterSchwelle", "Änderung unter der Mindestschwelle"),
        (
            "VorschlagVerworfen",
            "Vorschlag durch das Regelwerk abgelehnt",
        ),
    ] {
        if e.regelwerk.iter().any(|r| r.starts_with(kennung)) {
            return grund.into();
        }
    }
    "OFFEN · Kein eindeutiger Beschluss belegt".into()
}

fn belege(s: &mut String, schutz: &Schutz, e: &Entscheidung<'_>) {
    s.push_str("<dl>");
    for (name, liste) in [
        ("Vorschlag", &e.vorschlag),
        ("Zweitmeinung", &e.zweitmeinung),
        ("Runde 1", &e.runde_eins),
        ("Runde 2", &e.runde_zwei),
        ("Regelwerk", &e.regelwerk),
    ] {
        let _ = write!(s, "<dt>{name}</dt>");
        if liste.is_empty() {
            s.push_str("<dd>Kein Beleg</dd>");
        }
        for beleg in liste.iter().take(6) {
            let text = schutz.bereinige_zeilen(beleg);
            let auszug: String = text.chars().take(600).collect();
            let ende = if auszug.len() < text.len() {
                " …"
            } else {
                ""
            };
            let _ = write!(s, "<dd>{}{ende}</dd>", maskiere(&auszug));
        }
        if liste.len() > 6 {
            s.push_str("<dd>Weitere Einträge im Journal</dd>");
        }
    }
    s.push_str("</dl>");
}

fn warum(
    s: &mut String,
    stand: &Stand,
    zeilen: &[(Art, String)],
    zeit: Zeitraum,
    stress: Option<&super::ciss::Archiv>,
) {
    let tage = entscheidungsbelege(stand, zeit);
    let mut schutz = Schutz::laden();
    for (_, text) in zeilen.iter().filter(|(a, _)| *a == Art::IbkrPapierStart) {
        if let Some(konto) = text.split(';').next() {
            schutz.merken(konto);
        }
    }
    let mut anzahl = 0_usize;
    for (art, text) in zeilen
        .iter()
        .rev()
        .filter(|(a, _)| *a == Art::PapierHalt)
        .take(4)
    {
        if let Some(tag) = super::journal::datum(*art, text, &mut None, stand)
            && (zeit.von..=zeit.bis).contains(&tag)
        {
            let _ = write!(
                s,
                "<p>{} · Halt im Papierjournal dokumentiert.</p>",
                datum_text(tag)
            );
            anzahl = anzahl.saturating_add(1);
        }
    }
    for (&(tag, topf), e) in tage.iter().rev().take(30) {
        let peer = if topf == TopfId::A {
            TopfId::B
        } else {
            TopfId::A
        };
        let leer = Entscheidung::default();
        let fremd = tage.get(&(tag, peer)).unwrap_or(&leer);
        let datum = datum_text(tag);
        let beschluss = ursache(e, fremd);
        let _ = write!(
            s,
            r#"<details id="beschluss-{tag}-{topf:?}"><summary id="wahl-{tag}-{topf:?}">{datum} · Topf {topf:?} · {beschluss}</summary>"#
        );
        if let Some(stichtag) = stand.wissensstichtag(tag) {
            let _ = write!(
                s,
                "<p>Damals verfügbar bis {} · Zusammenfassung je Tag und Topf</p>",
                zeit_text(stichtag)
            );
        } else {
            s.push_str("<p>Wissensstand OFFEN · Der genaue Zeitpunkt fehlt. Nur protokollierte Angaben.</p>");
        }
        if let Some(archiv) = stress {
            let _ = write!(s, "<p>{}</p>", maskiere(&archiv.zum_tag(stand, tag)));
        }
        belege(s, &schutz, e);
        let _ = write!(s, "<p><b>Beschluss</b> · {beschluss}</p>");
        for &nr in &e.versendet {
            if let Some(a) = stand.auftrag(nr) {
                let b = &a.beleg;
                let _ = write!(
                    s,
                    "<p>#{nr} · {:?} · {} · {} von {} Stück ausgeführt · {}</p>",
                    b.richtung,
                    b.isin,
                    a.gefuellt(),
                    b.stueck,
                    depot_lage::zustand_text(a.zustand)
                );
            }
        }
        s.push_str("</details>");
        anzahl = anzahl.saturating_add(1);
    }
    if anzahl == 0 {
        s.push_str("<p>OFFEN · Kein datierter Beschluss belegt.</p>");
    }
}

fn fenster(s: &mut String, werte: [String; 3]) {
    s.push_str(r#"<dl class="horizonte">"#);
    for (tage, wert) in TAGE.into_iter().zip(werte) {
        let _ = write!(s, "<div><dt>{tage} Handelstage</dt><dd>{wert}</dd></div>");
    }
    s.push_str("</dl>");
}

const DIVIDENDE: &str =
    r#"<span data-grund="dividende_unbelegt">OFFEN · Dividende nicht belegt</span>"#;

/// Einmal je Abruf. Die Auswertung nutzt nur die bis dahin bekannten Ex-Tage.
#[derive(Default)]
struct ExTage(BTreeMap<String, BTreeSet<Datum>>);

impl ExTage {
    fn aus(belege: &[NachrichtBeleg], jetzt: Zeitpunkt) -> Self {
        let mut tage = Self::default();
        for (isin, tag) in belege
            .iter()
            .filter(|b| b.abruf() <= jetzt)
            .filter_map(depot_lage::ereignisfolge::ex_tag)
        {
            tage.0.entry(isin.to_string()).or_default().insert(tag);
        }
        tage
    }

    fn betroffen(&self, isin: &str, von: Datum, bis: Datum) -> bool {
        // Der erste Schlusskurs enthält den Abschlag vom Starttag bereits.
        use std::ops::Bound::{Excluded, Included};
        von < bis
            && self
                .0
                .get(isin)
                .is_some_and(|tage| tage.range((Excluded(von), Included(bis))).next().is_some())
    }

    fn modell(
        &self,
        isin: &Isin,
        von: Option<Datum>,
        bis: Datum,
        mit_eunl: bool,
    ) -> Option<&'static str> {
        let Some(von) = von else { return Some("OFFEN") };
        if self.betroffen(isin.als_str(), von, bis)
            || (mit_eunl
                && self.betroffen(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin, von, bis))
        {
            Some(DIVIDENDE)
        } else {
            None
        }
    }
}

fn schlusswert(preis: Preis, stueck: u64, richtung: Richtung) -> Option<Cent> {
    // Beim Verkauf wird der Vergleichswert abgezogen, beim Kauf addiert.
    let rundung = match richtung {
        Richtung::Kauf => Rundung::Ab,
        Richtung::Verkauf => Rundung::Auf,
    };
    preis.mal_stueck(stueck, rundung)
}

fn vorteil(a: &Ausfuehrung, richtung: Richtung, wert: Cent) -> Option<Cent> {
    let betrag = a.kurs.mal_stueck(a.stueck)?;
    match richtung {
        Richtung::Kauf => wert.checked_sub(betrag.checked_add(a.gebuehr)?),
        Richtung::Verkauf => betrag.checked_sub(a.gebuehr)?.checked_sub(wert),
    }
}

fn ist(
    stand: &Stand,
    ex: &ExTage,
    isin: &Isin,
    richtung: Richtung,
    a: &Ausfuehrung,
    n: u8,
    jetzt: Zeitpunkt,
) -> Option<String> {
    let tag = a.kurszeit?.frankfurt_tag()?;
    let ziel = zieltag(isin, tag, n)?;
    let boerse = boerse_von(isin)?;
    let schluss = boerse.schluss(ziel)?;
    let datum = datum_text(ziel);
    if schluss > jetzt {
        return Some(format!("Fällig am {datum}"));
    }
    if ex.betroffen(isin.als_str(), tag, ziel) {
        return Some(DIVIDENDE.into());
    }
    if boerse != Boerse::Xetra
        || stand
            .kapitalmassnahmen()
            .iter()
            .any(|m| &m.massnahme.isin == isin && (tag..=ziel).contains(&m.massnahme.wirksam))
        || depot_journal::splitverdacht::aktiv(stand, Some(jetzt)).contains_key(isin)
    {
        return None;
    }
    let beleg = stand
        .kurse()
        .iter()
        .filter(|k| {
            k.isin() == isin
                && k.kurs().handelstag() == ziel
                && depot_lage::handelsvergleich::ist_quellen_schlusskurs(k)
                && (schluss..=jetzt).contains(&k.abruf())
        })
        .min_by_key(|k| k.abruf())?;
    let wert = schlusswert(beleg.kurs().preis(), a.stueck, richtung)?;
    Some(format!("{datum} · {}", vorteil(a, richtung, wert)?))
}

fn ausgefuehrt(s: &mut String, stand: &Stand, ex: &ExTage, jetzt: Zeitpunkt) {
    s.push_str("<h3>Ausgeführt</h3><p>Je Ausführung mit gebuchter Gebühr. Referenz ist der Schlusswert derselben Stückzahl. Kein angenommener Wiederverkauf.</p>");
    let mut vorhanden = false;
    for (b, a) in stand
        .auftraege()
        .iter()
        .rev()
        .flat_map(|o| o.ausfuehrungen.iter().rev().map(|a| (&o.beleg, a)))
        .filter(|(_, a)| a.kurszeit.is_none_or(|t| t <= jetzt))
        .take(20)
    {
        let zeit = a
            .kurszeit
            .map_or_else(|| "Zeitpunkt OFFEN".into(), zeit_text);
        let name = match b.richtung {
            Richtung::Kauf => "Kauf gegen Nichtkauf",
            Richtung::Verkauf => "Verkauf gegen Halten",
        };
        let _ = write!(
            s,
            "<p><b>#{nr} · {name}</b> · {zeit}<br>{} · {} Stück zu {} · Gebühr {}</p>",
            b.isin,
            a.stueck,
            a.kurs,
            a.gebuehr,
            nr = b.nr
        );
        fenster(
            s,
            TAGE.map(|n| {
                ist(stand, ex, &b.isin, b.richtung, a, n, jetzt).unwrap_or_else(|| "OFFEN".into())
            }),
        );
        vorhanden = true;
    }
    if !vorhanden {
        s.push_str("<p>Noch keine Ausführung belegt.</p>");
    }
}

fn kauf(status: Thesenstand) -> String {
    match status {
        Thesenstand::Bewertet {
            bis,
            netto_gegen_nichtkauf_bp,
            netto_gegen_eunl_bp,
        } => format!(
            "{} · {} gegenüber Nichtkauf · {} gegenüber EUNL",
            datum_text(bis),
            prozent(Some(netto_gegen_nichtkauf_bp)),
            prozent(Some(netto_gegen_eunl_bp))
        ),
        Thesenstand::Offen(bis) => format!("Fällig am {}", datum_text(bis)),
        Thesenstand::LimitVerfehlt => "Limit verfehlt · kein Kauf".into(),
        Thesenstand::NichtBewertbar | Thesenstand::PrognoseFehlt => "OFFEN".into(),
    }
}
fn position(status: Positionsstand) -> String {
    match status {
        Positionsstand::Bewertet { bis, vorteil_bp } => {
            format!("{} · {}", datum_text(bis), prozent(Some(vorteil_bp)))
        }
        Positionsstand::Offen(bis) => format!("Fällig am {}", datum_text(bis)),
        Positionsstand::NichtBewertbar => "OFFEN".into(),
    }
}

/// Auswertung zum Auswertungszeitpunkt, keine Rekonstruktion einer früheren Entscheidung.
fn chancen(
    s: &mut String,
    zeilen: &[kandidatenschatten::KaufthesenZeile],
    ex: &ExTage,
    heute: Datum,
) {
    use kandidatenschatten::kalibrierung::{Frist, Gruppe, Stimme, These, Zweck, lerne};
    let Some(morgen) = heute.plus_tage(1) else {
        return;
    };
    let mut titel = false;
    for topf in [TopfId::A, TopfId::B] {
        for (frist, tage) in [(Frist::Fuenf, 5), (Frist::Sechzig, 60)] {
            let gruppe = Gruppe {
                stimme: Stimme::Bezahlt(topf.berater()),
                zweck: Zweck::Kauf,
                frist,
            };
            let proben: Vec<_> = zeilen
                .iter()
                .enumerate()
                .filter_map(|(nr, z)| {
                    let k = &z.kandidat;
                    if k.topf != topf {
                        return None;
                    }
                    let these = z.these.as_ref()?;
                    let (chance, stand) = match frist {
                        Frist::Fuenf => (these.chance_5_bp?, z.kurz),
                        Frist::Sechzig => (these.chance_60_bp?, z.lang),
                    };
                    let Thesenstand::Bewertet {
                        bis,
                        netto_gegen_eunl_bp,
                        ..
                    } = stand
                    else {
                        return None;
                    };
                    let von = papierorder_schluss(&k.isin, k.bereit_ab?)?.frankfurt_tag()?;
                    if bis >= heute || ex.modell(&k.isin, Some(von), bis, true).is_some() {
                        return None;
                    }
                    // Nur diese Auswertung ist als Kenntniszeitpunkt gesichert.
                    Some(These {
                        gruppe,
                        nummer: u64::try_from(nr).ok()?,
                        gestellt: von,
                        boerse: Boerse::Xetra,
                        aufgeloest: bis,
                        bekannt: heute,
                        zuversicht_bp: chance,
                        netto_gegen_eunl_bp,
                    })
                })
                .collect();
            let Some(kurve) = lerne(gruppe, morgen, &proben) else {
                continue;
            };
            if !titel {
                s.push_str("<h4>S2 · Zuversicht bei Xetra-Kaufideen</h4><p>Erstmeinungen mit expliziter Chance und modelliertem Kauf, auch bei nicht übernommenen Ideen. Netto nach Spread und Handelsgebühren gegen EUNL, ohne KI-Kosten. Nur Fenster vor dem Auswertungstag ohne bekannte Dividendenlücke. Beim Brier-Wert ist 0 ideal und 1 der größte Fehler. Keine Änderung der Ordergröße.</p>");
                titel = true;
            }
            let wert = kurve.brier_millionstel();
            let _ = write!(
                s,
                "<p>{:?} · {tage} Handelstage · {} {} · Brier-Wert {},{:06}</p>",
                topf.berater(),
                kurve.faelle(),
                if kurve.faelle() == 1 {
                    "Fall"
                } else {
                    "Fälle"
                },
                wert / 1_000_000,
                wert % 1_000_000
            );
        }
    }
}

fn gegenrechnung(s: &mut String, stand: &Stand, ex: &ExTage, zeit: Zeitraum, jetzt: Zeitpunkt) {
    s.push_str("<h3>Gegenrechnung im Papiermodell</h3><p>Vorschläge mit Modellgebühren und Kursabschlag. Positive Werte begünstigen die genannte Variante. Tag 20 zeigt nur das Ergebnis.</p>");
    let mut vorhanden = false;
    for z in positionen::auswertung(stand, zeit.von, zeit.bis, jetzt)
        .iter()
        .rev()
        .take(15)
    {
        let t = &z.these;
        let name = match t.richtung {
            positionen::Richtung::Halten => "Halten gegen Verkauf",
            positionen::Richtung::Verkaufen => "Verkauf gegen Halten",
        };
        let _ = write!(
            s,
            "<p><b>{name}</b> · {} · Topf {:?} · {}</p>",
            datum_text(t.tag),
            t.topf,
            t.isin
        );
        let von = t.vergleichstag();
        fenster(
            s,
            [z.kurz, z.mittel, z.lang].map(|status| {
                if let Positionsstand::Bewertet { bis, .. } = status
                    && let Some(hinweis) = ex.modell(&t.isin, von, bis, false)
                {
                    return hinweis.to_owned();
                }
                position(status)
            }),
        );
        vorhanden = true;
    }
    let mut kaeufe = kandidatenschatten::kaufthesen_auswertung(stand, zeit.von, zeit.bis, jetzt);
    kaeufe.sort_by_key(|z| z.kandidat.tag);
    if let Some(heute) = jetzt.frankfurt_tag() {
        chancen(s, &kaeufe, ex, heute);
    }
    for z in kaeufe
        .iter()
        .rev()
        .filter(|z| z.auswahl == Auswahl::NichtUebernommen)
        .take(15)
    {
        let k = &z.kandidat;
        let _ = write!(
            s,
            "<p><b>Nicht übernommene Kaufidee</b> · {} · Topf {:?} · {}</p>",
            datum_text(k.tag),
            k.topf,
            k.isin
        );
        let auftrag = stand.auftraege().iter().any(|o| {
            o.beleg.topf == k.topf
                && o.beleg.isin == k.isin
                && o.beleg.richtung == Richtung::Kauf
                && o.versand.is_none_or(|t| t.frankfurt_tag() == Some(k.tag))
        });
        if auftrag {
            s.push_str(
                "<p>OFFEN · Es gibt auch einen Kaufauftrag. Die Zuordnung ist ungeklärt.</p>",
            );
        } else {
            let von = k
                .bereit_ab
                .and_then(|t| papierorder_schluss(&k.isin, t)?.frankfurt_tag());
            fenster(
                s,
                z.rueckblick.map(|status| {
                    if let Thesenstand::Bewertet { bis, .. } = status
                        && let Some(hinweis) = ex.modell(&k.isin, von, bis, true)
                    {
                        return hinweis.to_owned();
                    }
                    kauf(status)
                }),
            );
        }
        vorhanden = true;
    }
    if !vorhanden {
        s.push_str("<p>OFFEN · Noch kein passender Vorschlag belegt.</p>");
    }
}

fn anzeigen(
    stand: &Stand,
    zeilen: &[(Art, String)],
    jetzt: Zeitpunkt,
    echt: bool,
    daten: &std::path::Path,
) -> String {
    let Some(bis) = jetzt.frankfurt_tag() else {
        return "Datum OFFEN".into();
    };
    let zeit = Zeitraum {
        von: bis.plus_tage(-365).unwrap_or(bis),
        bis,
    };
    let mut s = String::from(
        r#"<div class="entscheidung"><div><h2>Warum?</h2><p>Letzte 30 Tagesentscheidungen aus einem Jahr</p>"#,
    );
    let stress = (!echt).then(|| super::ciss::Archiv::laden(daten, jetzt));
    if let Some(archiv) = &stress {
        let _ = write!(s, "<p>{}</p>", maskiere(&archiv.heute(bis)));
    }
    warum(&mut s, stand, zeilen, zeit, stress.as_ref());
    let pfad = if echt {
        "/echt/gespraeche"
    } else {
        "/papier/gespraeche"
    };
    let _ = write!(
        s,
        r#"<a href="{pfad}">Gespräche nachlesen</a></div><div><h2>Rückblick</h2>"#
    );
    let ex = ExTage::aus(stand.nachrichten(), jetzt);
    ausgefuehrt(&mut s, stand, &ex, jetzt);
    if !echt {
        gegenrechnung(&mut s, stand, &ex, zeit, jetzt);
    }
    s.push_str("<small>OFFEN bei fehlendem Kurs, ungeklärter Währung, Kapitalmaßnahme oder fehlendem Beleg. Bei einem bekannten Ex-Tag im Vergleichszeitraum bleibt das Ergebnis ohne Dividendenbeleg offen.</small></div></div>");
    s
}
pub(crate) fn html(d: &Dienst, jetzt: Zeitpunkt, abfrage: &str) -> String {
    let echt = match abfrage {
        "profil=papier" => false,
        "profil=echt" => true,
        _ => return "Bereich ungeklärt".into(),
    };
    let s = crate::anzeige::baustein(
        d,
        jetzt,
        if echt {
            crate::anzeige::Baustein::AuswertungEcht
        } else {
            crate::anzeige::Baustein::AuswertungPapier
        },
        if echt {
            |s| &mut s.echt.auswertung
        } else {
            |s| &mut s.papier.auswertung
        },
        true,
        || {
            journal(d, echt, |s, z| {
                anzeigen(s, z, jetzt, echt, &d.wurzel.join("daten"))
            })
            .unwrap_or_else(|| "OFFEN · Kein bestätigtes Journal verfügbar.".into())
        },
    );
    format!(
        "{}{}",
        crate::seiten::marke(&d.start),
        s.as_deref().unwrap_or("OFFEN")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chancen_nur_bei_beleg_und_ohne_ex_tag() -> Result<(), String> {
        use depot_lage::schattenkandidaten::{Kandidat, Kaufthese, Phase};
        let tag = Datum::neu(2026, 12, 7).ok_or("Tag")?;
        let bis = Datum::neu(2026, 12, 14).ok_or("Ziel")?;
        let heute = Datum::neu(2026, 12, 15).ok_or("Heute")?;
        let zeile = kandidatenschatten::KaufthesenZeile {
            kandidat: Kandidat {
                tag,
                lauf: Some(1),
                topf: TopfId::A,
                phase: Phase::Erstmeinung,
                isin: Isin::neu("DE0007164600").map_err(|_| "Wert")?,
                ziel_bp: 1000,
                stueck: Some(1),
                limit: Some(Cent(10000)),
                stopp_bp: None,
                plan: None,
                bereit_ab: Zeitpunkt::frankfurt(tag, 10, 0, 0),
                kaufkalkulation: None,
            },
            auswahl: Auswahl::NichtUebernommen,
            these: Some(Kaufthese {
                netto_eunl_5_bp: Some(25),
                netto_eunl_60_bp: None,
                chance_5_bp: Some(8000),
                chance_60_bp: None,
                ausloeser: "A".into(),
                widerlegung: "B".into(),
            }),
            kurz: Thesenstand::Bewertet {
                bis,
                netto_gegen_eunl_bp: 20,
                netto_gegen_nichtkauf_bp: 30,
            },
            lang: Thesenstand::PrognoseFehlt,
            rueckblick: [Thesenstand::NichtBewertbar; 3],
        };
        let mut aus = String::new();
        let mut ex = ExTage(BTreeMap::new());
        chancen(&mut aus, std::slice::from_ref(&zeile), &ex, bis);
        assert!(aus.is_empty());
        chancen(&mut aus, std::slice::from_ref(&zeile), &ex, heute);
        assert!(aus.contains("Dachs · 5 Handelstage · 1 Fall · Brier-Wert 0,040000"));
        assert!(!aus.contains("Maus"));
        aus.clear();
        ex.0.insert("DE0007164600".into(), BTreeSet::from([bis]));
        chancen(&mut aus, &[zeile], &ex, heute);
        assert!(aus.is_empty());
        Ok(())
    }

    #[test]
    fn ciss_erscheint_ausschliesslich_im_papierbereich() -> Result<(), String> {
        let jetzt = Zeitpunkt::lies("2026-12-18T07:15:00Z").ok_or("Zeit")?;
        let daten = std::env::temp_dir().join(crate::neues_token());
        let stand = Stand::default();
        assert!(anzeigen(&stand, &[], jetzt, false, &daten).contains("EZB New CISS"));
        assert!(!anzeigen(&stand, &[], jetzt, true, &daten).contains("EZB New CISS"));
        assert!(!daten.exists());
        Ok(())
    }

    #[test]
    fn faelligkeit_ist_kein_ergebnis() -> Result<(), String> {
        let tag = depot_kern::Datum::neu(2026, 11, 24).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let s = Stand::default();
        let zeit = Boerse::Xetra.schluss(tag).ok_or("Schluss")?;
        let a = Ausfuehrung {
            stueck: 2,
            kurs: Cent(500),
            gebuehr: Cent(7),
            kurszeit: Some(zeit),
        };
        for n in TAGE {
            let ziel = zieltag(&isin, tag, n).ok_or("Ziel")?;
            assert_eq!(
                ist(&s, &ExTage::default(), &isin, Richtung::Kauf, &a, n, zeit),
                Some(format!("Fällig am {}", datum_text(ziel)))
            );
            assert_eq!(
                ist(
                    &s,
                    &ExTage::default(),
                    &isin,
                    Richtung::Kauf,
                    &a,
                    n,
                    Boerse::Xetra.schluss(ziel).ok_or("Schluss")?
                ),
                None
            );
        }
        Ok(())
    }

    #[test]
    fn feine_kurse_runden_erst_nach_stueckzahl_und_gegen_die_variante() -> Result<(), String> {
        let kurs = Preis::lies_euro("5.005").ok_or("Kurs")?;
        assert_eq!(schlusswert(kurs, 3, Richtung::Kauf), Some(Cent(1501)));
        assert_eq!(schlusswert(kurs, 3, Richtung::Verkauf), Some(Cent(1502)));
        for richtung in [Richtung::Kauf, Richtung::Verkauf] {
            assert_eq!(schlusswert(kurs, 2, richtung), Some(Cent(1001)));
        }
        Ok(())
    }

    #[test]
    fn ex_tag_nur_nach_beginn_bis_einschliesslich_ziel_und_erst_ab_beleg() -> Result<(), String> {
        let von = Datum::neu(2026, 11, 24).ok_or("Start")?;
        let tag = von.plus_tage(1).ok_or("Ex-Tag")?;
        let bis = tag.plus_tage(1).ok_or("Ende")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let andere = Isin::neu("DE0008430026").map_err(|e| format!("{e:?}"))?;
        let vorher = Boerse::Xetra.schluss(von).ok_or("Schluss")?;
        let abruf = Boerse::Xetra.schluss(tag).ok_or("Abruf")?;
        let text = format!("Tiingo: Probe ({isin}) · Dividende 0,40 USD, ex {tag}");
        let belege = [NachrichtBeleg::neu(
            depot_kern::tiingo::QUELLE_KAPITAL,
            abruf,
            text.as_bytes(),
            abruf,
            &text,
        )?];
        assert!(!ExTage::aus(&belege, vorher).betroffen(isin.als_str(), von, bis));
        let ex = ExTage::aus(&belege, abruf);
        assert!(ex.betroffen(isin.als_str(), von, tag));
        assert!(!ex.betroffen(isin.als_str(), tag, bis));
        assert!(!ex.betroffen(andere.als_str(), von, bis));
        assert_eq!(ex.modell(&isin, Some(von), bis, false), Some(DIVIDENDE));
        let a = Ausfuehrung {
            stueck: 2,
            kurs: Cent(500),
            gebuehr: Cent(7),
            kurszeit: Some(vorher),
        };
        let s = Stand::default();
        for richtung in [Richtung::Kauf, Richtung::Verkauf] {
            let ziel = zieltag(&isin, von, 5).ok_or("Fenster")?;
            let jetzt = Boerse::Xetra.schluss(ziel).ok_or("Frist")?;
            assert_eq!(
                ist(&s, &ex, &isin, richtung, &a, 5, jetzt).as_deref(),
                Some(DIVIDENDE)
            );
            assert!(
                ist(&s, &ex, &isin, richtung, &a, 5, abruf)
                    .is_some_and(|x| x.starts_with("Fällig am"))
            );
        }
        let eunl = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin)
            .map_err(|e| format!("{e:?}"))?;
        let referenz = ExTage(BTreeMap::from([(eunl.to_string(), BTreeSet::from([tag]))]));
        assert_eq!(
            referenz.modell(&isin, Some(von), bis, true),
            Some(DIVIDENDE)
        );
        assert_eq!(referenz.modell(&isin, Some(von), bis, false), None);
        Ok(())
    }

    #[test]
    fn gebuehr_und_verkaufsrichtung() {
        let a = Ausfuehrung {
            stueck: 2,
            kurs: Cent(500),
            gebuehr: Cent(7),
            kurszeit: None,
        };
        assert_eq!(vorteil(&a, Richtung::Kauf, Cent(1040)), Some(Cent(33)));
        assert_eq!(vorteil(&a, Richtung::Verkauf, Cent(1040)), Some(Cent(-47)));
        assert_eq!(vorteil(&a, Richtung::Verkauf, Cent(950)), Some(Cent(43)));
    }
    #[test]
    fn sperre_und_luecke_sind_kein_halten() {
        let e = Entscheidung::default();
        assert!(ursache(&e, &e).contains("OFFEN"));
        let halt = Entscheidung {
            regelwerk: vec!["Halt"],
            ..Entscheidung::default()
        };
        assert!(ursache(&halt, &e).contains("Gesperrt"));
        assert_eq!(kauf(Thesenstand::NichtBewertbar), "OFFEN");
        assert_eq!(position(Positionsstand::NichtBewertbar), "OFFEN");
    }
}
