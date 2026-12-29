//! B6: ein gemeinsamer Einstieg für alle drei Fristen, mit separater Auswertung der Auswahl.
mod auswahl;
pub(in crate::rueckschau) mod dax;
use super::{
    BP_GANZ, Boerse, Cent, Datum, Grenzen, Historie, Isin, Rundung, Zeitpunkt, handelstage_ab,
    kaufbetrag, stuecke, verkauf,
};
use depot_kern::dividenden::{Buch, Reihe};
use depot_kern::messlatte::ibkr::PLAN_PAPIER;
use std::fmt::Write as _;

const PLATZ: Cent = Cent(300_000);
const X: Boerse = Boerse::Xetra;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verlauf {
    Offen,
    KeinKauf,
    Luecke,
    Fertig([Cent; 3]),
}

fn weg(
    h: &Historie,
    id: &Isin,
    tage: &[Datum],
    jetzt: Zeitpunkt,
    g: &Grenzen,
    reihe: Option<&Reihe>,
) -> Option<Verlauf> {
    let anfang = h.fenster(id, tage.get(..2)?)?;
    let limit = anfang
        .first()?
        .preis
        .mal_bp(BP_GANZ.checked_add(g.limit_abstand_bp())?, Rundung::Ab)?;
    let anzahl = stuecke(PLATZ, limit, g)?;
    let brief = g.papierkurs(X, anfang.last()?.preis, Rundung::Auf)?;
    if anzahl == 0 || brief > limit || brief.mal_stueck(anzahl)? < g.min_order() {
        return Some(Verlauf::KeinKauf);
    }
    let aufwand = kaufbetrag(brief, anzahl, g)?;
    if X.schluss(*tage.get(61)?)? > jetzt {
        return Some(Verlauf::Offen);
    }
    let kurse = h.fenster(id, tage.get(1..=61)?)?;
    let ertrag = |frist: usize| {
        let netto = verkauf(X, kurse.get(frist)?.preis, anzahl, g)?.checked_sub(aufwand)?;
        let Some(r) = reihe else {
            return Some(netto);
        };
        let anspruch = r.anspruch(*tage.get(1)?, *tage.get(frist.checked_add(1)?)?, anzahl)?;
        // Vermögenswert am Verkaufstag, keine Verfügung über offene Forderungen.
        netto
            .checked_add(anspruch.bezahlt)?
            .checked_add(anspruch.ausstehend)
    };
    Some(Verlauf::Fertig([ertrag(5)?, ertrag(20)?, ertrag(60)?]))
}

#[derive(Default)]
struct Bilanz {
    auswahl: auswahl::Bericht,
    auswahl_fehler: bool,
    offen: usize,
    luecken: usize,
    ohne: usize,
    paare: usize,
    tage: usize,
    erster: Option<Datum>,
    letzter: Option<Datum>,
    summe: [i128; 3],
}

impl Bilanz {
    fn paar(&mut self, tag: Datum, aktie: Verlauf, eunl: Verlauf) -> Option<()> {
        use Verlauf::{Fertig, KeinKauf, Luecke, Offen};
        match (aktie, eunl) {
            (KeinKauf, _) | (_, KeinKauf) => self.ohne = self.ohne.checked_add(1)?,
            (Luecke, _) | (_, Luecke) => self.luecken = self.luecken.checked_add(1)?,
            (Offen, _) | (_, Offen) => self.offen = self.offen.checked_add(1)?,
            (Fertig(a), Fertig(e)) => {
                self.paare = self.paare.checked_add(1)?;
                self.erster.get_or_insert(tag);
                if self.letzter != Some(tag) {
                    self.tage = self.tage.checked_add(1)?;
                    self.letzter = Some(tag);
                }
                for ((summe, aktie), etf) in self.summe.iter_mut().zip(a).zip(e) {
                    *summe =
                        summe.checked_add(i128::from(aktie.0).checked_sub(i128::from(etf.0))?)?;
                }
            }
        }
        Some(())
    }

    fn zeilen(&self, text: &mut String) -> Option<()> {
        let _ = writeln!(
            text,
            "{} vollständige Paare an {} Einstiegstagen · {} ohne gemeinsamen Kauf · {} offen · {} mit Datenlücke oder Kursbruch.",
            self.paare, self.tage, self.ohne, self.offen, self.luecken
        );
        let _ = writeln!(
            text,
            "Einstiege von {} bis {}. Mittlerer Abstand zu EUNL je Paar in bp des Platzes.",
            self.erster?, self.letzter?
        );
        let basis = i128::try_from(self.paare)
            .ok()?
            .checked_mul(i128::from(PLATZ.0))?;
        let [kurz, mittel, lang] = self.summe;
        for (titel, wert) in [
            ("5 Tage", kurz),
            ("20 Tage", mittel),
            ("60 Tage", lang),
            ("20 gegenüber 5 Tagen", mittel.checked_sub(kurz)?),
            ("60 gegenüber 20 Tagen", lang.checked_sub(mittel)?),
        ] {
            let bp = wert
                .checked_mul(i128::from(BP_GANZ))?
                .checked_div_euclid(basis)?;
            let _ = writeln!(text, "- {titel} · {bp:+} bp");
        }
        Some(())
    }
}

#[cfg(test)]
fn messen(h: &Historie, jetzt: Zeitpunkt) -> Option<Bilanz> {
    auswerten(h, jetzt, None, None)
}

fn auswerten(
    h: &Historie,
    jetzt: Zeitpunkt,
    buch: Option<&Buch>,
    ab: Option<Datum>,
) -> Option<Bilanz> {
    let etf = Isin::neu(PLAN_PAPIER.etf_isin).ok()?;
    let aktien = PLAN_PAPIER
        .aktien_isins
        .iter()
        .map(|id| Isin::neu(id))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let mut bilanz = Bilanz::default();
    let g = Grenzen::standard();
    let mut kalender = handelstage_ab(X, Datum::neu(2014, 12, 29)?).peekable();
    let mut tage = Vec::new();
    while let Some(&tag) = kalender.peek() {
        if X.schluss(tag)? > jetzt {
            break;
        }
        tage.push(kalender.next()?);
    }
    tage.extend(kalender.take(60));
    let mut wege = Vec::with_capacity(aktien.len());
    for fenster in tage.windows(62) {
        let signale = bilanz
            .auswahl
            .signale(h, *fenster.first()?, &aktien, &etf, buch);
        let tag = *fenster.get(1)?;
        if tag.jahr() < 2015 || ab.is_some_and(|von| tag < von) {
            continue;
        }
        let pfad = |id: &Isin| {
            let reihe = match buch {
                Some(b) if id != &etf => {
                    let Some(r) = b.0.get(id) else {
                        return Verlauf::Luecke;
                    };
                    Some(r)
                }
                _ => None,
            };
            weg(h, id, fenster, jetzt, &g, reihe).unwrap_or(Verlauf::Luecke)
        };
        let bezug = pfad(&etf);
        wege.clear();
        for id in &aktien {
            let weg = pfad(id);
            bilanz.paar(tag, weg, bezug)?;
            wege.push(weg);
        }
        if X.schluss(*fenster.last()?).is_none_or(|t| t > jetzt) {
            bilanz.auswahl.offen();
        } else if bilanz.auswahl.tag(tag, &signale, &wege, bezug).is_none() {
            bilanz.auswahl_fehler = true;
        }
    }
    Some(bilanz)
}

pub(super) fn bericht(text: &mut String, h: &Historie, jetzt: Zeitpunkt, ab: Option<Datum>) {
    text.push_str("\n## Haltedauer ab Kauf gegen EUNL\n\nIm jeweiligen Abschnitt täglich je Papieraktie und EUNL getrennt mit 3.000 € am Xetra-Schluss, Limit vom Vortag. Ganze Stücke, Rest in bar, Gebühren und Spread auf beiden Seiten. Reine Kurse ohne Dividenden und Steuern. Nur gemeinsame Einstiege mit vollständigen 60 Folgetagen zählen für alle Fristen. Die Abstände zwischen Fristen zeigen die Änderung des Vorsprungs.\n\nHeutige feste Liste mit möglicher Auswahlverzerrung. Die Fenster überlappen sich. Einzelvergleiche ohne Wiederanlage und ohne Depoturteil.\n\n");
    let Some(b) = auswerten(h, jetzt, None, ab) else {
        text.push_str("Fristvergleich und Auswahl offen.\n");
        return;
    };
    if b.zeilen(text).is_none() {
        text.push_str("Fristvergleich offen.\n");
    }
    if b.auswahl_fehler {
        text.push_str("Auswahl offen.\n");
    } else {
        b.auswahl
            .schreiben(text, PLAN_PAPIER.aktien_isins.len(), false);
    }
}

pub(in crate::rueckschau) fn gesamtertrag(
    text: &mut String,
    h: &Historie,
    jetzt: Zeitpunkt,
    buch: &Buch,
) {
    text.push_str("\n## B6.4 · Gesamtertrag mit Bruttodividenden gegen EUNL\n\n");
    let mut fehlt = 0usize;
    for isin in PLAN_PAPIER.aktien_isins.iter().copied() {
        let daten = Isin::neu(isin)
            .ok()
            .and_then(|id| buch.0.get(&id))
            .and_then(|r| Some((r.beginn()?, r.abruf.frankfurt_tag()?)));
        if let Some((von, bis)) = daten {
            let _ = writeln!(text, "- {isin} · erster Ex-Tag {von} · Abruf {bis}");
        } else {
            fehlt = fehlt.saturating_add(1);
            let _ = writeln!(text, "- {isin} · Beleg offen");
        }
    }
    if fehlt > 0 {
        text.push_str(
            "\nGesamtvergleich offen. Dividenden für die vollständige Papierliste nachladen.\n",
        );
        return;
    }
    text.push_str("\nAlpha Vantage · Xetra in EUR. Der kompakte Kursabruf liefert etwa 100 Handelstage. Ältere Dividenden allein schließen keine Kurslücken. Anspruch ab Ex-Tag nur bei früherem Kauf, auch bei Verkauf am Ex-Tag. Erst ab Zahltag verfügbar, sonst Forderung. Keine Wiederanlage oder Steuern. EUNL unverändert. Zeiten vor dem ersten Beleg, volle fehlende Kalenderjahre und Zeiten nach Abruf bleiben offen. Einzelne fehlende Ausschüttungen sind nicht sicher erkennbar. Heutige feste Liste und überlappende Fenster, kein Depoturteil.\n\n");
    let Some(b) = auswerten(h, jetzt, Some(buch), None) else {
        text.push_str("Gesamtvergleich offen.\n");
        return;
    };
    if b.zeilen(text).is_none() {
        text.push_str("Fristvergleich offen.\n");
    }
    if b.auswahl_fehler {
        text.push_str("Auswahl offen.\n");
    } else {
        b.auswahl
            .schreiben(text, PLAN_PAPIER.aktien_isins.len(), true);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Schluss;
    use super::*;
    use depot_kern::Preis;

    fn vorlage() -> Result<(Historie, Vec<Datum>, Isin, Zeitpunkt), String> {
        let tage: Vec<_> = handelstage_ab(X, Datum::neu(2014, 12, 29).ok_or("Datum")?)
            .take(62)
            .collect();
        let jetzt = X.schluss(*tage.last().ok_or("Ende")?).ok_or("Zeit")?;
        let mut h = Historie::default();
        let aktie = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let etf = Isin::neu(PLAN_PAPIER.etf_isin).map_err(|e| format!("{e:?}"))?;
        for &tag in &tage {
            let kurs = Schluss {
                preis: Preis::aus_cent(Cent(10_000)).ok_or("Preis")?,
                abruf: X.schluss(tag).ok_or("Zeit")?,
            };
            for id in [&aktie, &etf] {
                h.kurse.entry(id.clone()).or_default().insert(tag, kurs);
            }
        }
        Ok((h, tage, aktie, jetzt))
    }

    #[test]
    fn gleicher_kauf_drei_fristen_mit_spread_und_gebuehren() -> Result<(), String> {
        let (mut h, tage, id, jetzt) = vorlage()?;
        let g = Grenzen::standard();
        // 29 Stück, 290 Cent Spread und 171 + 170 Cent Gebühren.
        assert_eq!(
            weg(&h, &id, &tage, jetzt, &g, None),
            Some(Verlauf::Fertig([Cent(-631); 3]))
        );
        h.kurse
            .get_mut(&id)
            .ok_or("Aktie")?
            .get_mut(tage.get(21).ok_or("Tag")?)
            .ok_or("Kurs")?
            .preis = Preis::aus_cent(Cent(11_000)).ok_or("Preis")?;
        let b = messen(&h, jetzt).ok_or("Bilanz")?;
        assert_eq!((b.paare, b.tage), (1, 1));
        assert_eq!(b.summe, [0, 28_956, 0]);
        let mut text = String::new();
        bericht(&mut text, &h, jetzt, None);
        assert!(text.contains("20 Tage · +965 bp"));
        assert!(text.contains("60 gegenüber 20 Tagen · -966 bp"));
        Ok(())
    }

    #[test]
    fn vor_fristende_und_bei_luecke_keine_kurzfrist_allein() -> Result<(), String> {
        let (mut h, tage, id, jetzt) = vorlage()?;
        let vorher = X.schluss(*tage.get(60).ok_or("Tag")?).ok_or("Zeit")?;
        let b = messen(&h, vorher).ok_or("Bilanz")?;
        assert_eq!(b.paare, 0);
        assert!(b.offen > 0);
        let tag = *tage.get(35).ok_or("Tag")?;
        h.kurse.get_mut(&id).ok_or("Aktie")?.remove(&tag);
        let b = messen(&h, jetzt).ok_or("Bilanz")?;
        assert_eq!(b.paare, 0);
        assert!(b.luecken > 0);
        Ok(())
    }

    #[test]
    fn schnitt_und_verfehltes_limit_getrennt() -> Result<(), String> {
        let (mut h, tage, id, jetzt) = vorlage()?;
        let g = Grenzen::standard();
        h.schnitt(&id, *tage.get(36).ok_or("Tag")?);
        assert_eq!(weg(&h, &id, &tage, jetzt, &g, None), None);
        h.kurse
            .get_mut(&id)
            .ok_or("Aktie")?
            .get_mut(tage.get(1).ok_or("Tag")?)
            .ok_or("Kurs")?
            .preis = Preis::aus_cent(Cent(10_200)).ok_or("Preis")?;
        assert_eq!(
            weg(&h, &id, &tage, jetzt, &g, None),
            Some(Verlauf::KeinKauf)
        );
        Ok(())
    }
}
