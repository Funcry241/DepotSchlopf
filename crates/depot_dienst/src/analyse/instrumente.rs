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

struct Vergleich {
    geld: Cent,
    bp: i64,
    rechnung: String,
}

fn vergleich(
    stand: &Stand,
    zeilen: &[(Art, String)],
    werte: &[Tagespunkt],
    von: Datum,
    bis: Datum,
    bereich: KiKontobereich,
) -> Result<Vergleich, &'static str> {
    if von >= bis {
        return Err("Zweiter Abschluss fehlt.");
    }
    if werte
        .iter()
        .any(|w| (von..=bis).contains(&w.tag) && (w.gesamt.is_none() || !w.ersatz.is_empty()))
    {
        return Err("Lücken oder Ersatzkurse im Depotverlauf.");
    }
    let wert = |tag| werte.iter().find(|w| w.tag == tag)?.gesamt;
    let start = wert(von).ok_or("Startwert fehlt.")?;
    let ende = wert(bis).ok_or("Letzter Xetra-Abschluss fehlt.")?;
    let kosten = stand
        .ki()
        .kosten_im_bereich(zeilen, von, bis, Some(bereich))
        .ok_or("KI-Kosten nicht vollständig belegt.")?;
    if kosten.kapitalwechsel {
        return Err("Kapital im Zeitraum geändert.");
    }
    if kosten.offen_reserviert != Cent::NULL {
        return Err("KI-Abrechnung steht aus.");
    }
    let ki = kosten.abgerechnet;
    let (geld, bp, etf) =
        super::ki_kosten::netto::vergleich(stand, [(von, start), (bis, ende)], ki)?;
    let rechnung = format!(
        "{} bis {} · Start {start} · Depot {ende} − KI-Kosten {ki} − ETF mit Restgeld {etf} = {geld}",
        depot_lage::datum_text(von),
        depot_lage::datum_text(bis)
    );
    Ok(Vergleich { geld, bp, rechnung })
}

fn stichtag(tag: Datum, jetzt: Zeitpunkt) -> Option<Datum> {
    if Boerse::Xetra.handelstag(tag) && Boerse::Xetra.schluss(tag)? <= jetzt {
        Some(tag)
    } else {
        Boerse::Xetra.bezugstag(tag)
    }
}

#[derive(Clone)]
pub(crate) struct Messung {
    wert: Result<(Cent, i64), &'static str>,
    details: String,
    zaehlwerk: String,
}

impl Messung {
    pub(crate) fn offen(grund: &'static str) -> Self {
        Self {
            wert: Err(grund),
            details: String::new(),
            zaehlwerk: String::new(),
        }
    }

    fn vergleich(&self, praefix: &str) -> String {
        format!("{}{}</details>", zeiger(self.wert, praefix), self.details)
    }

    pub(crate) fn uebersicht(&self, bereich: &str) -> String {
        let vergleich = self.vergleich(&format!("{bereich}-"));
        let monat = if self.zaehlwerk.is_empty() {
            String::new()
        } else {
            format!(
                r#"<details class="monatswerte" id="{bereich}-monat"><summary id="{bereich}-kosten">Kosten und Monatswerte</summary>{}</details>"#,
                self.zaehlwerk
            )
        };
        format!(r#"<div class="vergleich">{vergleich}{monat}</div>"#)
    }
}

fn werte(d: &Dienst, jetzt: Zeitpunkt, echt: bool) -> Messung {
    let Some(heute) = jetzt.frankfurt_tag() else {
        return Messung::offen("Uhrzeit ungeklärt");
    };
    let daten = d.wurzel.join("daten");
    if echt && matches!(Bereich::<Echt>::laden(&daten), Ok(None)) {
        return Messung::offen("Noch kein Echtkonto zugeordnet");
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
        let anfang = punkte.first().map(|punkt| punkt.tag);
        let seit = Boerse::Xetra.bezugstag(erster)?;
        // Echt-Abschlüsse können erst mit einem deckungsgleichen Kostenbeleg
        // verglichen werden. Keine Papierkosten, kein geschätzter Nullwert.
        let rechne = |von| {
            if echt {
                let gemeinsam = journal(d, false, |k, z| {
                    k.ki().kosten_im_bereich(z, von, ende, Some(bereich))
                })
                .flatten()
                .ok_or("Gemeinsamer KI-Kostenbeleg fehlt.")?;
                let lokal = s
                    .ki()
                    .kosten_im_bereich(zeilen, von, ende, Some(bereich))
                    .ok_or("Echtgeld-Kostenbeleg fehlt.")?;
                if gemeinsam.abgerechnet != lokal.abgerechnet
                    || gemeinsam.offen_reserviert != Cent::NULL
                {
                    return Err("Echtgeld-Kosten noch nicht abgeglichen.");
                }
            }
            vergleich(s, zeilen, &punkte, von, ende, bereich)
        };
        let monat = rechne(seit);
        kosten.mehrwert = monat.as_ref().ok().map(|p| p.geld);
        let gesamt = anfang
            .ok_or("Erster Depotabschluss fehlt.")
            .and_then(rechne);
        Some((gesamt, monat.err()))
    })
    .flatten()
    .unwrap_or((
        Err("Depotdaten noch nicht lesbar."),
        Some("Monatsdaten fehlen."),
    ));
    let (gesamt, monatsgrund) = wert;
    let wert = gesamt.as_ref().map(|v| (v.geld, v.bp)).map_err(|g| *g);
    let mut html = String::new();
    if let Ok(v) = &gesamt {
        let _ = write!(html, "<p>{}</p>", v.rechnung);
    } else if !echt
        && let Some((tag, (h, m))) = crate::ibkr_abgleich::naechster_termin(d, heute)
        && Zeitpunkt::frankfurt(tag, h, m, 0).is_some_and(|t| t > jetzt)
    {
        let _ = write!(
            html,
            r#"<p class="termin">Papierabgleich geplant · {} um {h:02}:{m:02} Uhr (Frankfurt)</p>"#,
            depot_lage::datum_text(tag)
        );
    }
    let mut zaehlwerk = String::new();
    zaehler(&mut zaehlwerk, &kosten, heute, monatsgrund);
    Messung {
        wert,
        details: html,
        zaehlwerk,
    }
}

fn grund(text: &str) -> String {
    text.trim()
        .trim_start_matches("Nettovorsprung offen. ")
        .replace("EUNL", "MSCI-World")
}

fn zeiger(wert: Result<(Cent, i64), &str>, praefix: &str) -> String {
    let (winkel, anzeige) = wert.map_or_else(
        |fehlt| {
            (
                "-64".to_owned(),
                format!(
                    r#"<span class="glas bernstein" aria-hidden="true"></span>OFFEN · {}"#,
                    depot_lage::html::maskiere(&grund(fehlt))
                ),
            )
        },
        |(betrag, bp)| {
            let ueberlauf = if bp.unsigned_abs() > 1000 {
                " · Überlauf"
            } else {
                ""
            };
            (
                {
                    let grad = bp.unsigned_abs().min(1000).saturating_mul(5);
                    let vorzeichen = if bp < 0 { "-" } else { "" };
                    format!("{vorzeichen}{}.{:02}", grad / 100, grad % 100)
                },
                format!(
                    "{betrag} · {} Pp.{ueberlauf}",
                    super::prozent(Some(bp)).trim_end_matches(" %")
                ),
            )
        },
    );
    let mut s = format!(
        r##"<details class="vumeter" id="{praefix}weltvergleich"><summary id="{praefix}weltvergleich-schalter"><svg viewBox="0 0 250 104" role="img" aria-label="MSCI World · Mehrwert seit Start in Prozentpunkten"><g fill="#292720" text-anchor="middle" font-size="10"><text x="30" y="61">−10</text><text x="74" y="26">−5</text><text x="125" y="13">0</text><text x="176" y="26">+5</text><text x="220" y="61">+10</text><text x="125" y="53" font-size="13" font-weight="bold" letter-spacing="1">MSCI WORLD</text><text x="125" y="68">MEHRWERT SEIT START</text><text x="125" y="82" font-size="9">IN PROZENTPUNKTEN</text></g><path d="M56 54 A90 90 0 0 1 194 54" fill="none" stroke="#26231d"/>"##,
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
        r##"<path d="M36 69l7 3" stroke="#76674e" stroke-width="3"/><path class="nadel" d="M123.6 39L125 17L126.4 39Z" fill="#b62c1e" style="transform:rotate({winkel}deg)"/><path d="M0 94H250V104H0Z" fill="#191816"/></svg><b>{anzeige}</b><small>Vergleich mit EUNL</small></summary><p>iShares Core MSCI World UCITS ETF · EUNL · IE00B4L5Y983</p><p>Gleicher Startbetrag, ganze ETF-Anteile und Restgeld. Die Ordergebühren stecken bereits im Depotwert. Die Differenz nach KI-Kosten geteilt durch den Startbetrag ergibt den Abstand der Renditen. Minus bedeutet Rückstand.</p>"##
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

fn zaehler(html: &mut String, m: &Monat, heute: Datum, monatsgrund: Option<&str>) {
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
            "<small>{n} abgeschlossene Beschlüsse · Monatsvergleich mit dem MSCI World zum letzten Xetra-Schluss.</small>"
        );
    }
    if let Some(fehlt) = monatsgrund {
        let _ = write!(
            html,
            "<small>Monatsvergleich · {}</small>",
            depot_lage::html::maskiere(&grund(fehlt))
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
    let m = messung(d, jetzt, echt);
    format!(
        "{}{}{}",
        crate::seiten::marke(&d.start),
        m.vergleich(""),
        m.zaehlwerk
    )
}

pub(crate) fn messung(d: &Dienst, jetzt: Zeitpunkt, echt: bool) -> Messung {
    crate::anzeige::baustein(
        d,
        jetzt,
        if echt {
            |s| &mut s.echt.instrumente
        } else {
            |s| &mut s.papier.instrumente
        },
        true,
        || werte(d, jetzt, echt),
    )
    .unwrap_or_else(|| Messung::offen("Vergleichsdaten werden geprüft."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monatsanzeige_unterscheidet_reservierungs_und_ausfuehrungstag() -> Result<(), String> {
        let mut html = String::new();
        let erster = Datum::neu(2026, 4, 1).ok_or("Monatsanfang")?;
        zaehler(&mut html, &Monat::default(), erster, None);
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
        let ruhe = zeiger(Err("Schlusskurs fehlt."), "");
        assert!(ruhe.contains("Schlusskurs fehlt.") && ruhe.contains("rotate(-64deg)"));
        assert!(ruhe.contains("OFFEN") && ruhe.contains("bernstein"));
        assert!(ruhe.contains("MSCI WORLD") && ruhe.contains("EUNL"));
        assert!(zeiger(Ok((Cent(1), -253)), "").contains("rotate(-12.65deg)"));
        assert!(zeiger(Ok((Cent(1), -253)), "").contains("-2,53 Pp."));
        assert!(!zeiger(Ok((Cent::NULL, 0)), "").contains("OFFEN"));
        for bp in [-1500, 1500] {
            assert!(zeiger(Ok((Cent(1), bp)), "").contains("Überlauf"));
        }
    }
}
