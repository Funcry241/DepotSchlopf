//! Beschluss und spätere Ausführung getrennt halten. Keine rückwirkende Neubewertung.
use super::{
    Dienst, Zeitraum,
    instrumente::journal,
    prozent,
    pruefbericht::{Entscheidung, entscheidungsbelege, grund_ohne_vorschlag},
};
use crate::protokoll::Schutz;
use depot_journal::{Art, Ausfuehrung, Stand, aufloesung::zieltag};
use depot_kern::{Boerse, Cent, Isin, Rundung, TopfId, Zeitpunkt, liste::boerse_von};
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
use std::fmt::Write as _;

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

fn warum(s: &mut String, stand: &Stand, zeilen: &[(Art, String)], zeit: Zeitraum) {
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

fn vorteil(a: &Ausfuehrung, richtung: Richtung, wert: Cent) -> Option<Cent> {
    let betrag = a.kurs.mal_stueck(a.stueck)?;
    match richtung {
        Richtung::Kauf => wert.checked_sub(betrag.checked_add(a.gebuehr)?),
        Richtung::Verkauf => betrag.checked_sub(a.gebuehr)?.checked_sub(wert),
    }
}

fn ist(
    stand: &Stand,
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
    let wert = beleg.kurs().preis().mal_stueck(a.stueck, Rundung::Ab)?;
    Some(format!("{datum} · {}", vorteil(a, richtung, wert)?))
}

fn ausgefuehrt(s: &mut String, stand: &Stand, jetzt: Zeitpunkt) {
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
                ist(stand, &b.isin, b.richtung, a, n, jetzt).unwrap_or_else(|| "OFFEN".into())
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

fn gegenrechnung(s: &mut String, stand: &Stand, zeit: Zeitraum, jetzt: Zeitpunkt) {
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
        fenster(s, [z.kurz, z.mittel, z.lang].map(position));
        vorhanden = true;
    }
    let mut kaeufe = kandidatenschatten::kaufthesen_auswertung(stand, zeit.von, zeit.bis, jetzt);
    kaeufe.sort_by_key(|z| z.kandidat.tag);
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
            fenster(s, z.rueckblick.map(kauf));
        }
        vorhanden = true;
    }
    if !vorhanden {
        s.push_str("<p>OFFEN · Noch kein passender Vorschlag belegt.</p>");
    }
}

fn anzeigen(stand: &Stand, zeilen: &[(Art, String)], jetzt: Zeitpunkt, echt: bool) -> String {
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
    warum(&mut s, stand, zeilen, zeit);
    let pfad = if echt {
        "/echt/gespraeche"
    } else {
        "/papier/gespraeche"
    };
    let _ = write!(
        s,
        r#"<a href="{pfad}">Gespräche nachlesen</a></div><div><h2>Rückblick</h2>"#
    );
    ausgefuehrt(&mut s, stand, jetzt);
    if !echt {
        gegenrechnung(&mut s, stand, zeit, jetzt);
    }
    s.push_str("<small>OFFEN bei fehlendem Kurs, ungeklärter Währung, Kapitalmaßnahme oder fehlendem Beleg.</small></div></div>");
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
            |s| &mut s.echt.auswertung
        } else {
            |s| &mut s.papier.auswertung
        },
        true,
        || {
            journal(d, echt, |s, z| anzeigen(s, z, jetzt, echt))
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
                ist(&s, &isin, Richtung::Kauf, &a, n, zeit),
                Some(format!("Fällig am {}", datum_text(ziel)))
            );
            assert_eq!(
                ist(
                    &s,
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
