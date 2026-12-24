//! Einmalige Zuordnung der Quellen, Beschlüsse und Kosten zu den Handelstagen.
//! Kein Rang und kein Limit verwenden den späteren Ausführungskurs.
use std::collections::{BTreeMap, BTreeSet};

use depot_journal::{KiZweck, Stand, ki_einstellungen::KiKontobereich};
use depot_kern::{
    BP_GANZ, Cent, Datum, Grenzen, Isin, Kurse, Preis, Rundung, Universum, Zeitpunkt,
    liste::{als_universum, beobachtungsliste, boerse_von, papierorder_schluss},
};

use super::{Kauf, RECHNUNG};
use crate::schattenkandidaten::{Kandidat, Phase, beratungslaeufe, phasenbelege, vergleichsziele};

// Beide Auswahlverfahren erhalten dieselbe Größe und Frist. Die individuelle
// Stückzahl im 10.000-Euro-Papierdepot ist nicht auf den Versuch übertragbar.
const FRIST: u16 = 5;

pub(super) fn auswahl(reihe: &'static str, isin: Isin, limit: Cent) -> Kauf {
    Kauf {
        reihe,
        isin,
        gewicht: super::GEWICHT,
        limit,
        dauer: FRIST,
        verlaengert: true,
        stopp: Some(Grenzen::standard().stopp_min_bp()),
    }
}

#[derive(Default)]
pub(super) struct Belege {
    pub ohne_rang: BTreeSet<Datum>,
    pub kaeufe: BTreeMap<Datum, Vec<Kauf>>,
    pub gruende: BTreeMap<Datum, Vec<String>>,
    pub preise: BTreeMap<(Datum, Isin), Preis>,
    pub kosten: BTreeMap<Datum, Option<Cent>>,
    sperren: BTreeSet<(Datum, Isin)>,
    luecken: BTreeMap<Datum, String>,
}

impl Belege {
    pub(super) fn preisstand(stand: &Stand, start: Datum, jetzt: Zeitpunkt) -> Self {
        let mut b = Self::default();
        for beleg in stand.kurse().iter().filter(|b| {
            b.kurs().handelstag() >= start
                && b.abruf() <= jetzt
                && crate::handelsvergleich::ist_quellen_schlusskurs(b)
        }) {
            // Der erste belegte Schluss ist bindend. Spätere Abrufe ersetzen ihn nicht.
            b.preise
                .entry((beleg.kurs().handelstag(), beleg.isin().clone()))
                .or_insert(beleg.kurs().preis());
        }
        for gebucht in stand.kapitalmassnahmen() {
            let m = &gebucht.massnahme;
            b.sperren.insert((m.wirksam, m.isin.clone()));
        }
        for (isin, beleg) in depot_journal::splitverdacht::aktiv(stand, Some(jetzt)) {
            if let Some(tag) = beleg.zeit().frankfurt_tag() {
                b.sperren.insert((tag, isin));
            }
        }
        b
    }

    pub(super) fn fuer_versuch(
        stand: &Stand,
        start: Datum,
        jetzt: Zeitpunkt,
        archiv: bool,
    ) -> Self {
        let mut b = Self::preisstand(stand, start, jetzt);
        b.kosten_erfassen(stand, start, None);
        match beobachtungsliste() {
            Ok(werte) => b.vorschlaege(stand, start, jetzt, &als_universum(&werte), archiv),
            Err(_) => {
                b.luecken.insert(start, "Beobachtungsliste fehlt".into());
            }
        }
        b
    }

    pub(super) fn kosten_erfassen(
        &mut self,
        stand: &Stand,
        start: Datum,
        topf: Option<depot_kern::TopfId>,
    ) {
        let ki = stand.ki();
        for (nr, buchung) in ki.buchungen().iter().enumerate() {
            if topf.is_some_and(|t| t.berater() != buchung.berater)
                || buchung.datum < start
                || ki.buchungsbereich(nr) == Some(KiKontobereich::Echt)
            {
                continue;
            }
            let beleg = ki.buchungsbeleg(nr);
            if matches!(beleg, Some((KiZweck::Simulation, _))) {
                continue;
            }
            let summe = self.kosten.entry(buchung.datum).or_insert(Some(Cent::NULL));
            // Erst nach Abrechnung enthält das Feld die tatsächliche Belastung.
            *summe = match (ki.buchungsbereich(nr), beleg) {
                (Some(KiKontobereich::Papier), Some((_, true))) => {
                    summe.and_then(|c| c.checked_add(buchung.reserviert))
                }
                _ => None,
            };
        }
    }

    pub fn kosten(&self, tag: Datum) -> Result<Cent, String> {
        if let Some(grund) = self.luecken.get(&tag) {
            return Err(grund.clone());
        }
        self.kosten
            .get(&tag)
            .copied()
            .unwrap_or(Some(Cent::NULL))
            .ok_or_else(|| "KI-Abrechnung offen".into())
    }

    pub fn schluss(&self, isin: &Isin, tag: Datum) -> Result<Preis, String> {
        let key = (tag, isin.clone());
        if self.sperren.contains(&key) {
            return Err(format!("Kapitalmaßnahme bei {isin} prüfen"));
        }
        self.preise
            .get(&key)
            .copied()
            .ok_or_else(|| format!("Schlusskurs {isin} vom {tag} fehlt"))
    }

    pub fn bewertung(&self, isin: &Isin, tag: Datum) -> Result<Preis, String> {
        let platz = boerse_von(isin).ok_or(RECHNUNG)?;
        let bezug = if platz.handelstag(tag) {
            tag
        } else {
            platz.bezugstag(tag).ok_or(RECHNUNG)?
        };
        self.schluss(isin, bezug)
    }

    pub(super) fn einplanen(&mut self, bereit: Zeitpunkt, k: Kauf) {
        if let Some(tag) = papierorder_schluss(&k.isin, bereit).and_then(Zeitpunkt::frankfurt_tag) {
            self.kaeufe.entry(tag).or_default().push(k);
        } else if let Some(tag) = bereit.frankfurt_tag() {
            self.luecken
                .insert(tag, format!("Ausführungszeit für {} fehlt", k.isin));
        }
    }

    fn vorschlaege(
        &mut self,
        stand: &Stand,
        start: Datum,
        jetzt: Zeitpunkt,
        universum: &Universum,
        archiv: bool,
    ) {
        let (tage, ideen) = beschluesse(stand, start, universum, archiv);
        for (k, pruefung) in ideen {
            match pruefung {
                Ok((bereit, kauf)) if bereit <= jetzt => self.einplanen(bereit, kauf),
                Ok(_) => (),
                Err(grund) => self
                    .gruende
                    .entry(k.tag)
                    .or_default()
                    .push(format!("R2 {} {grund}", k.isin)),
            }
        }
        // Ein mechanischer Durchgang pro Beratungstag, auch bei leerer KI-Auswahl.
        for tag in tage {
            if let Err(grund) = self.rang(stand, universum, tag) {
                self.ohne_rang.insert(tag);
                self.gruende
                    .entry(tag)
                    .or_default()
                    .push(format!("R3 offen · {grund}"));
            }
        }
    }

    fn rang(
        &mut self,
        stand: &Stand,
        universum: &Universum,
        tag: Datum,
    ) -> Result<(), &'static str> {
        let (zeit, kurse, spitze) = rangdaten(stand, universum, tag)?;
        for isin in spitze.ok_or(RANG_FEHLT)? {
            let limit = standardlimit(&kurse, &isin)?;
            self.einplanen(zeit, auswahl("R3", isin, limit));
        }
        Ok(())
    }
}

pub(super) fn gemeinsame_ideen(
    stand: &Stand,
    start: Datum,
    universum: &Universum,
) -> Vec<super::bestaetigung::Ziel> {
    beschluesse(stand, start, universum, false).1
}

pub(super) fn beschluesse(
    stand: &Stand,
    start: Datum,
    universum: &Universum,
    archiv: bool,
) -> (BTreeSet<Datum>, Vec<super::bestaetigung::Ziel>) {
    let laeufe: BTreeSet<_> = beratungslaeufe(stand)
        .into_iter()
        .filter(|l| l.tag >= start)
        .map(|l| (l.tag, l.lauf))
        .collect();
    let gemeinsam: BTreeSet<_> = phasenbelege(stand)
        .into_iter()
        .filter(|p| p.phase == Phase::Gemeinsam && laeufe.contains(&(p.tag, p.lauf)))
        .map(|p| (p.tag, p.lauf, p.topf))
        .collect();
    let quelle = if archiv {
        crate::schattenkandidaten::kandidaten(stand)
    } else {
        vergleichsziele(stand)
    };
    let ideen = quelle
        .into_iter()
        .filter(|k| {
            k.phase == Phase::Gemeinsam
                && k.lauf
                    .is_some_and(|l| gemeinsam.contains(&(k.tag, l, k.topf)))
        })
        .collect();

    let ideen = super::bestaetigung::ordne(ideen, universum, archiv);
    (gemeinsam.iter().map(|t| t.0).collect(), ideen)
}

pub(super) const RANG_FEHLT: &str = "20-Tage-Rang unvollständig";

pub(super) fn rangdaten(
    stand: &Stand,
    universum: &Universum,
    tag: Datum,
) -> Result<(Zeitpunkt, Kurse, Option<Vec<Isin>>), &'static str> {
    let zeit = stand.wissensstichtag(tag).ok_or("Wissensstichtag fehlt")?;
    let belege = stand.kursgrundlage(tag).ok_or("Kursgrundlage fehlt")?;
    let kurse = Kurse::mit_abrufen(
        zeit,
        belege
            .iter()
            .filter(|b| crate::handelsvergleich::ist_quellen_schlusskurs(b))
            .map(|b| (b.isin().clone(), b.kurs().clone(), b.abruf()))
            .collect(),
    )
    .map_err(|_| "Kursgrundlage ungültig")?;
    let g = Grenzen::standard();
    let rang = crate::relative_staerke::kurzrang(stand, &kurse, universum, tag);
    let spitze: Vec<_> = rang
        .into_iter()
        .filter(|(i, _)| universum.handelbar(i, &g))
        .map(|(isin, _)| isin)
        .take(3)
        .collect();
    Ok((zeit, kurse, (spitze.len() == 3).then_some(spitze)))
}

pub(super) fn standardlimit(kurse: &Kurse, isin: &Isin) -> Result<Cent, &'static str> {
    let g = Grenzen::standard();
    kurse
        .kurs(isin)
        .and_then(|p| p.mal_bp(BP_GANZ.checked_add(g.limit_abstand_bp())?, Rundung::Ab))
        .ok_or(RECHNUNG)
}

pub(super) fn forschung(
    k: &Kandidat,
    universum: &Universum,
) -> Result<(Zeitpunkt, Kauf), &'static str> {
    let g = Grenzen::standard();
    if !universum.handelbar(&k.isin, &g) {
        return Err("außerhalb der Beobachtungsliste");
    }
    if !(1..=g.max_anteil_bp()).contains(&k.ziel_bp) {
        return Err("Zielgewicht unzulässig");
    }
    if k.stueck.ok_or("Stückzahl fehlt")? == 0 {
        return Err("im Papierdepot nicht stückelbar");
    }
    let zeit = k
        .bereit_ab
        .filter(|t| t.frankfurt_tag() == Some(k.tag))
        .ok_or("Zeitpunkt fehlt")?;
    let limit = k.limit.filter(|c| *c > Cent::NULL).ok_or("Limit fehlt")?;
    Ok((zeit, auswahl("R2", k.isin.clone(), limit)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{Journal, KursBeleg};
    use depot_kern::{Boerse, Herkunft, Kurs, liste::VERGLEICH_ISIN};

    fn kurse(j: &mut Journal, tag: Datum, staerke: bool) -> Result<Kurse, String> {
        let mut liste = Vec::new();
        for (nr, code) in VERGLEICH_ISIN.into_iter().enumerate() {
            let isin = Isin::neu(code).map_err(|e| format!("{e:?}"))?;
            let schluss = boerse_von(&isin)
                .and_then(|b| b.schluss(tag))
                .ok_or("Schluss")?;
            let wert = match (staerke, nr) {
                (true, 0) => 11_000,
                (true, 1) => 10_700,
                (true, 2) => 10_400,
                _ => 10_000,
            };
            let kurs = Kurs::neu(Cent(wert), "EUR", tag, schluss, Herkunft::Quelle)
                .map_err(|e| format!("{e:?}"))?;
            let b = KursBeleg::neu("test", schluss, b"Kurs", isin.clone(), kurs.clone())?;
            j.belege_kurs(&b).map_err(|e| format!("{e:?}"))?;
            liste.push((isin, kurs, schluss));
        }
        let zeit = Zeitpunkt::frankfurt(tag, 23, 0, 0).ok_or("Zeit")?;
        Kurse::mit_abrufen(zeit, liste).map_err(|e| format!("{e:?}"))
    }

    fn beratung(
        j: &mut Journal,
        tag: Datum,
        zeit: Zeitpunkt,
        grundlage: &Kurse,
    ) -> Result<(), String> {
        j.belege_wissensstichtag(tag, zeit)
            .map_err(|e| format!("{e:?}"))?;
        j.belege_kursgrundlage(tag, grundlage)
            .map_err(|e| format!("{e:?}"))?;
        let mut beleg = |wer, text: &str| j.begruende(tag, wer, text).map_err(|e| format!("{e:?}"));
        beleg("Schattenberatung", "v1 Beginn 1 0")?;
        beleg("Schattenphase", "v1 1 A Gemeinsam")?;
        beleg("Schattenphase", "v1 1 A Erstmeinung")?;
        beleg("Schattenphase", "v1 1 B Erstmeinung")?;
        // Nur Maus nennt diesen Wert. Ihr Limit verfehlt den nächsten Schluss.
        beleg(
            "Schattenkandidat",
            &format!(
                "v2 1 B Erstmeinung DE000BASF111 3500 6 9900 - - - {}",
                zeit.sekunden()
            ),
        )?;
        for (phase, isin) in [
            ("Erstmeinung", "DE0007100000"),
            ("Gemeinsam", "DE0005557508"),
        ] {
            beleg(
                "Schattenkandidat",
                &format!(
                    "v2 1 A {phase} {isin} 3500 6 10100 - - - {}",
                    zeit.sekunden()
                ),
            )?;
        }
        beleg("Schattenberatung", "v1 Ende 1 0")
    }

    fn pruefe_einzel(
        stand: &Stand,
        tag: Datum,
        folge: Datum,
        jetzt: Zeitpunkt,
    ) -> Result<(), String> {
        use crate::papiervergleich::{START, einzel::nachrechnen};
        use depot_kern::TopfId;
        let vorher = nachrechnen(stand, TopfId::A, tag, tag, jetzt)?;
        assert_eq!(vorher.wert.bar, START);
        assert!(vorher.luecken.is_empty());
        let dachs = nachrechnen(stand, TopfId::A, tag, folge, jetzt)?;
        let maus = nachrechnen(stand, TopfId::B, tag, folge, jetzt)?;
        assert_eq!(dachs.luecken, [folge]);
        assert_eq!(maus.luecken, [folge]);
        assert!(dachs.wert.bar < START);
        assert!(dachs.wert.netto < maus.wert.netto);
        assert_eq!(maus.wert.bar, START);
        Ok(())
    }

    #[test]
    fn nur_gemeinsamer_beschluss_und_alter_rang_am_ersten_erreichbaren_schluss()
    -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-m1-rang-{}", std::process::id()));
        std::fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let probe = (|| -> Result<(), String> {
            let pfad = ort.join("journal.txt");
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            let tag = Datum::neu(2026, 12, 17).ok_or("Datum")?;
            let mut von = tag;
            for _ in 0..20 {
                loop {
                    von = von.plus_tage(-1).ok_or("Datum")?;
                    if Boerse::ALLE.iter().all(|b| b.handelstag(von))
                        && !depot_kern::boerse::target_geschlossen(von)
                    {
                        break;
                    }
                }
            }
            kurse(&mut j, von, false)?;
            let grundlage = kurse(&mut j, tag, true)?;
            let zeit = Zeitpunkt::frankfurt(tag, 23, 0, 0).ok_or("Zeit")?;
            beratung(&mut j, tag, zeit, &grundlage)?;
            let folge = tag.plus_tage(1).ok_or("Tag")?;
            kurse(&mut j, folge, false)?;
            let bis = Zeitpunkt::frankfurt(folge, 23, 0, 0).ok_or("Zeit")?;
            pruefe_einzel(j.stand(), tag, folge, bis)?;
            let b = Belege::fuer_versuch(j.stand(), tag, bis, false);
            assert!(b.ohne_rang.is_empty(), "{:?}", b.gruende);
            assert!(!b.kaeufe.contains_key(&tag));
            let kaeufe = b.kaeufe.get(&folge).ok_or("Keine Käufe")?;
            let ideen = crate::papiervergleich::auswahl::vergleichen(j.stand(), tag, folge, bis)?;
            assert_eq!(ideen.len(), 1);
            let gruppe = ideen
                .first()
                .ok_or("Idee fehlt")?
                .ergebnis
                .as_ref()
                .map_err(Clone::clone)?;
            assert_eq!(gruppe.ki.isin.als_str(), "DE0005557508");
            assert_eq!(gruppe.ki.einstieg, folge);
            let rang = gruppe.alternativen.as_ref().ok_or("Rang fehlt")?;
            assert_eq!(rang.len(), 3);
            assert!(
                rang.iter()
                    .all(|(vorher, gleich)| vorher == gleich && gleich.einstieg == folge)
            );
            let auswahl: Vec<_> = kaeufe.iter().map(|k| (k.reihe, k.isin.als_str())).collect();
            assert_eq!(
                auswahl,
                [
                    ("R2", "DE0005557508"),
                    ("R3", "DE0007164600"),
                    ("R3", "DE0007236101"),
                    ("R3", "DE0008404005")
                ]
            );
            Ok(())
        })();
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        probe
    }
}
