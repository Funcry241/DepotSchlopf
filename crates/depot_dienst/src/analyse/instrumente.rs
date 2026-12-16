//! Nur Anzeigen. Keine Schätzung aus offenen Reservierungen oder fehlenden Kursen.
use crate::werkbank::Dienst;
use depot_journal::{
    Art, Stand,
    bereich::{Bereich, Echt},
    ki_einstellungen::{self, KiKontobereich},
};
use depot_kern::{BeraterId, Boerse, Cent, Datum, Zeitpunkt};
use depot_lage::{
    depotverlauf::{Tagespunkt, depotverlauf},
    schattenkandidaten::{Phase, beratungslaeufe, phasenbelege},
};
use std::{collections::BTreeSet, fmt::Write as _, sync::PoisonError};

pub(crate) fn journal<T>(
    d: &Dienst,
    echt: bool,
    f: impl FnOnce(&Stand, &[(Art, String)]) -> T,
) -> Option<T> {
    let daten = d.wurzel.join("daten");
    let (cache, pfad) = if echt {
        let bereich = Bereich::<Echt>::laden(&daten).ok()??;
        (&d.echt_lesecache, bereich.daten().join("journal.txt"))
    } else {
        (&d.depot_lesecache, daten.join("journal.txt"))
    };
    let mut leser = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let (stand, zeilen) = leser.lesen(&pfad, 32 * 1024 * 1024).ok()?;
    Some(f(stand, zeilen))
}

#[derive(Default)]
struct Monat {
    ki: Option<Cent>,
    reserviert: Option<Cent>,
    budget: Option<Cent>,
    gebuehren: Option<Cent>,
    beschluesse: Option<usize>,
    mehrwert: Option<Cent>,
}

fn monat(d: &Dienst, stand: &Stand, heute: Datum, echt: bool) -> Option<Monat> {
    let bereich = if echt {
        KiKontobereich::Echt
    } else {
        KiKontobereich::Papier
    };
    let budget = ki_einstellungen::budget_laden_mit_stand(&d.wurzel.join("daten"), stand)
        .ok()
        .and_then(|b| {
            b.paket
                .fuer_bereich(BeraterId::Dachs, bereich)
                .checked_add(b.paket.fuer_bereich(BeraterId::Maus, bereich))
        });
    let mut ki = Cent::NULL;
    let mut reserviert = Cent::NULL;
    let erster = Datum::neu(heute.jahr(), heute.monat(), 1)?;
    for (nr, b) in stand.ki().buchungen().iter().enumerate() {
        if !(erster..=heute).contains(&b.datum) || stand.ki().buchungsbereich(nr)? != bereich {
            continue;
        }
        if stand.ki().buchungsbeleg(nr)?.1 {
            ki = ki.checked_add(b.reserviert)?;
        } else {
            reserviert = reserviert.checked_add(b.reserviert)?;
        }
    }
    Some(Monat {
        ki: Some(ki),
        reserviert: Some(reserviert),
        budget,
        ..Monat::default()
    })
}

fn je_beschluss(kosten: Option<Cent>, anzahl: Option<usize>) -> Option<Cent> {
    let n = i64::try_from(anzahl?).ok()?;
    Some(Cent(
        kosten?.0.checked_add(n.checked_div(2)?)?.checked_div(n)?,
    ))
}

fn beschluesse(stand: &Stand, von: Datum, bis: Datum) -> usize {
    let laeufe: BTreeSet<_> = beratungslaeufe(stand)
        .into_iter()
        .filter(|l| (von..=bis).contains(&l.tag))
        .map(|l| (l.tag, l.lauf))
        .collect();
    phasenbelege(stand)
        .into_iter()
        .filter(|p| p.phase == Phase::Gemeinsam && laeufe.contains(&(p.tag, p.lauf)))
        .map(|p| (p.tag, p.lauf, p.topf))
        .collect::<BTreeSet<_>>()
        .len()
}

fn vergleich(
    stand: &Stand,
    zeilen: &[(Art, String)],
    werte: &[Tagespunkt],
    von: Datum,
    bis: Datum,
    bereich: KiKontobereich,
) -> Option<(Cent, i64)> {
    if von >= bis
        || werte
            .iter()
            .any(|w| (von..=bis).contains(&w.tag) && (w.gesamt.is_none() || !w.ersatz.is_empty()))
    {
        return None;
    }
    let wert = |tag| werte.iter().find(|w| w.tag == tag)?.gesamt;
    let kosten = stand
        .ki()
        .kosten_im_bereich(zeilen, von, bis, Some(bereich))?;
    if kosten.kapitalwechsel || kosten.offen_reserviert != Cent::NULL {
        return None;
    }
    let (geld, bp, _) = super::ki_kosten::netto::vergleich(
        stand,
        [(von, wert(von)?), (bis, wert(bis)?)],
        kosten.abgerechnet,
    )
    .ok()?;
    Some((geld, bp))
}

fn stichtag(tag: Datum, jetzt: Zeitpunkt) -> Option<Datum> {
    if Boerse::Xetra.handelstag(tag) && Boerse::Xetra.schluss(tag)? <= jetzt {
        Some(tag)
    } else {
        Boerse::Xetra.bezugstag(tag)
    }
}

fn werte(d: &Dienst, jetzt: Zeitpunkt, echt: bool) -> String {
    let Some(heute) = jetzt.frankfurt_tag() else {
        return "Uhrzeit ungeklärt".into();
    };
    let daten = d.wurzel.join("daten");
    if echt && matches!(Bereich::<Echt>::laden(&daten), Ok(None)) {
        return "<small>Echtgeld · AUS · Noch kein Echtkonto zugeordnet</small>".into();
    }
    let mut kosten = if echt {
        journal(d, false, |s, _| monat(d, s, heute, true))
            .flatten()
            .unwrap_or_default()
    } else {
        Monat::default()
    };
    let wert = journal(d, echt, |s, zeilen| {
        if !echt {
            kosten = monat(d, s, heute, false).unwrap_or_default();
        }
        let erster = Datum::neu(heute.jahr(), heute.monat(), 1)?;
        kosten.gebuehren = s
            .auftraege()
            .iter()
            .flat_map(|a| &a.ausfuehrungen)
            .try_fold(Cent::NULL, |summe, a| {
                let tag = a.kurszeit?.frankfurt_tag()?;
                if (erster..=heute).contains(&tag) {
                    summe.checked_add(a.gebuehr)
                } else {
                    Some(summe)
                }
            });
        kosten.beschluesse = Some(beschluesse(s, erster, heute));
        let bereich = if echt {
            KiKontobereich::Echt
        } else {
            KiKontobereich::Papier
        };
        let liste = depot_kern::liste::beobachtungsliste().ok()?;
        let punkte = depotverlauf(s, &liste);
        let ende = stichtag(heute, jetzt)?;
        let anfang = punkte.first()?.tag;
        let seit = Boerse::Xetra.bezugstag(erster)?;
        // Echt-Abschlüsse können erst mit einem deckungsgleichen Kostenbeleg
        // verglichen werden. Keine Papierkosten, kein geschätzter Nullwert.
        let rechne = |von| {
            if echt {
                let gemeinsam = journal(d, false, |k, z| {
                    k.ki().kosten_im_bereich(z, von, ende, Some(bereich))
                })??;
                let lokal = s.ki().kosten_im_bereich(zeilen, von, ende, Some(bereich))?;
                if gemeinsam.abgerechnet != lokal.abgerechnet
                    || gemeinsam.offen_reserviert != Cent::NULL
                {
                    return None;
                }
            }
            vergleich(s, zeilen, &punkte, von, ende, bereich)
        };
        kosten.mehrwert = rechne(seit).map(|p| p.0);
        rechne(anfang)
    })
    .flatten();
    let mut html = zeiger(wert);
    zaehler(&mut html, &kosten, heute);
    if echt && wert.is_none() {
        html.push_str("<small>Echtgeld · Eigene Abschlüsse, KI-Kosten und EUNL-Kurse noch nicht lückenlos belegt.</small>");
    }
    html
}

fn zeiger(wert: Option<(Cent, i64)>) -> String {
    let (winkel, anzeige) = wert.map_or_else(
        || (-82, "OFFEN".to_owned()),
        |(betrag, bp)| {
            let ueberlauf = if bp.unsigned_abs() > 1000 {
                " · Überlauf"
            } else {
                ""
            };
            (
                bp.clamp(-1000, 1000).div_euclid(20),
                format!("{betrag} · {}{ueberlauf}", super::prozent(Some(bp))),
            )
        },
    );
    let mut s = String::from(
        r##"<div class="vumeter"><svg viewBox="0 0 250 104" aria-hidden="true"><g fill="#292720" text-anchor="middle" font-size="10"><text x="30" y="61">−10</text><text x="74" y="26">−5</text><text x="125" y="13">0</text><text x="176" y="26">+5</text><text x="220" y="61">+10</text><text x="125" y="69" font-size="12" letter-spacing="2">EUNL · %</text><text x="125" y="84">NETTO SEIT START</text></g><path d="M56 54 A90 90 0 0 1 194 54" fill="none" stroke="#26231d"/>"##,
    );
    for grad in (-50_i32..=50).step_by(5) {
        let ende = if grad.rem_euclid(25) == 0 { 12 } else { 17 };
        let _ = write!(
            s,
            r##"<path d="M125 22V{ende}" stroke="#26231d" transform="rotate({grad} 125 112)"/>"##
        );
    }
    let _ = write!(
        s,
        r##"<path class="nadel" d="M123 112L125 17L127 112Z" fill="#b62c1e" style="transform:rotate({winkel}deg)"/><path d="M0 94H250V104H0Z" fill="#191816"/></svg><b>{anzeige}</b></div>"##
    );
    s
}

fn budgethinweis(m: &Monat) -> Option<&'static str> {
    let budget = i128::from(m.budget?.0);
    let gebunden = i128::from(m.ki?.checked_add(m.reserviert?)?.0);
    if budget <= 0 {
        return Some("Kein KI-Budget eingerichtet");
    }
    if gebunden >= budget {
        return Some("KI-Budget ausgeschöpft");
    }
    (gebunden.checked_mul(5)? >= budget.checked_mul(4)?)
        .then_some("Mindestens 80 % des KI-Budgets gebunden")
}

fn zaehler(html: &mut String, m: &Monat, heute: Datum) {
    let _ = write!(
        html,
        r#"<div class="zaehlwerk"><small>Monat · {:02}/{} · KI-Buchungen und offene Beträge nach Reservierungstag · Ordergebühren nach Ausführungstag</small>"#,
        heute.monat(),
        heute.jahr()
    );
    for (name, wert) in [
        ("KI gebucht", m.ki),
        ("Ordergebühren", m.gebuehren),
        ("KI-Budget", m.budget),
        ("Reserviert", m.reserviert),
        ("Mehrwert", m.mehrwert),
        ("KI je Beschluss", je_beschluss(m.ki, m.beschluesse)),
    ] {
        let text = wert.map_or_else(|| "OFFEN".into(), |x| x.to_string());
        let _ = write!(html, r#"<label>{name} <b aria-label="{text}">"#);
        for z in text.chars() {
            let _ = write!(html, r#"<i aria-hidden="true">{z}</i>"#);
        }
        html.push_str("</b></label>");
    }
    if let Some(hinweis) = budgethinweis(m) {
        let _ = write!(html, "<strong>{hinweis}</strong>");
    }
    if let Some(n) = m.beschluesse {
        let _ = write!(
            html,
            "<small>{n} abgeschlossene Beschlüsse · Mehrwert zum letzten Xetra-Schluss gegenüber EUNL. OFFEN bei fehlenden Belegen.</small>"
        );
    }
    html.push_str("</div>");
}

pub(crate) fn html(d: &Dienst, jetzt: Zeitpunkt, abfrage: &str) -> String {
    let echt = match abfrage {
        "profil=echt" => true,
        "profil=papier" => false,
        _ => return "Bereich ungeklärt".into(),
    };
    let inhalt = crate::anzeige::baustein(
        d,
        jetzt,
        if echt {
            |s| &mut s.echt.instrumente
        } else {
            |s| &mut s.papier.instrumente
        },
        true,
        || werte(d, jetzt, echt),
    );
    format!(
        "{}{}",
        crate::seiten::marke(&d.start),
        inhalt.as_deref().unwrap_or("OFFEN")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monatsanzeige_unterscheidet_reservierungs_und_ausfuehrungstag() -> Result<(), String> {
        let mut html = String::new();
        let erster = Datum::neu(2026, 4, 1).ok_or("Monatsanfang")?;
        zaehler(&mut html, &Monat::default(), erster);
        assert!(html.contains("04/2026 · KI-Buchungen und offene Beträge nach Reservierungstag"));
        assert!(html.contains("Ordergebühren nach Ausführungstag"));
        Ok(())
    }

    #[test]
    fn budget_mit_reservierung() {
        let mut m = Monat {
            budget: Some(Cent(100)),
            ki: Some(Cent(79)),
            reserviert: Some(Cent(0)),
            ..Monat::default()
        };
        assert_eq!(budgethinweis(&m), None);
        m.reserviert = Some(Cent(1));
        assert!(budgethinweis(&m).is_some_and(|s| s.contains("80 %")));
        m.reserviert = Some(Cent(21));
        assert!(budgethinweis(&m).is_some_and(|s| s.contains("ausgeschöpft")));
    }
    #[test]
    fn monatswechsel_am_wochenende_und_heute_vor_schluss() -> Result<(), String> {
        let sonntag = Datum::neu(2026, 3, 1).ok_or("Sonntag")?;
        let freitag = Datum::neu(2026, 2, 27);
        let montag = sonntag.plus_tage(1).ok_or("Montag")?;
        assert_eq!(Boerse::Xetra.bezugstag(sonntag), freitag);
        assert_eq!(
            stichtag(montag, Zeitpunkt::frankfurt(montag, 9, 0, 0).ok_or("Zeit")?),
            freitag
        );
        assert_eq!(
            stichtag(montag, Boerse::Xetra.schluss(montag).ok_or("Schluss")?),
            Some(montag)
        );
        Ok(())
    }
    #[test]
    fn kein_quotient_ohne_beschluss_und_offene_werte_bleiben_ausserhalb_der_skala() {
        assert_eq!(je_beschluss(Some(Cent(20)), Some(0)), None);
        assert_eq!(je_beschluss(Some(Cent(15)), Some(2)), Some(Cent(8)));
        assert!(zeiger(None).contains("OFFEN"));
        assert!(!zeiger(Some((Cent::NULL, 0))).contains("OFFEN"));
        for bp in [-1500, 1500] {
            assert!(zeiger(Some((Cent(1), bp))).contains("Überlauf"));
        }
    }
}
