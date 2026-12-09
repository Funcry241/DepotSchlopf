//! Ein vollständiger Kontoabgleich gilt nur für sein Papierjournal und dieselbe
//! Generation seit Dienststart und letzter Haltaufhebung.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::bereich::{Bereich, Papier};
use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};
use crate::{Art, IbkrPapierGeldbewegung, Journal, Stand};
use depot_kern::Datum;
use depot_kern::ibkr_papier::{ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_OK};
use sha2::{Digest, Sha256};

const GENERATION: &str = "dienstgeneration.txt";
const NACH_HALT: &str = "dienst-nach-halt-v1;";
const WIEDERANLAUF: &str = "abgleich-nach-halt.txt";
const BELEG: &str = "abgleich-dienststart.txt";
pub const FEHLT: &str = "Vollständiger Papierabgleich nötig.";

/// Ergebnis eines Abgleichs im bestätigten Papierjournal. Andere Beobachtungen
/// sind weder ein erfolgreicher Abgleich noch ein Journalhalt.
pub fn ergebnis(text: &str) -> Option<bool> {
    let anfang = text.split(ABGLEICH_FELDTRENNER).next()?;
    let titel = anfang.split_once(". ").map_or(anfang, |(titel, _)| titel);
    match titel {
        ABGLEICH_OK => Some(true),
        ABGLEICH_HALT => Some(false),
        _ => None,
    }
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn vorhanden(pfad: &Path) -> Result<bool, String> {
    kein_link_im_pfad(pfad)
        .and_then(|()| datei_da(pfad))
        .map_err(|e| format!("{e:?}"))
}

fn lesen(pfad: &Path) -> Result<Option<String>, String> {
    if vorhanden(pfad)? {
        fs::read_to_string(pfad)
            .map(Some)
            .map_err(|e| e.to_string())
    } else {
        Ok(None)
    }
}

fn schreiben(pfad: &Path, text: &str) -> Result<(), String> {
    vorhanden(pfad)?;
    schreibe_atomar(pfad, text.as_bytes())
}

fn sperrdatei(daten: &Path, anlegen: bool) -> Result<fs::File, String> {
    let pfad = daten.join("dienstgeneration.lock");
    vorhanden(&pfad)?;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(anlegen)
        .truncate(false)
        .open(&pfad)
        .map_err(|e| e.to_string())
}

/// Serialisiert Dienststart und Haltaufhebung mit Abgleichbelegen und Versand.
pub(crate) fn generation_sperren(daten: &Path) -> Result<fs::File, String> {
    let sperre = sperrdatei(daten, true)?;
    sperre.lock().map_err(|e| e.to_string())?;
    Ok(sperre)
}

/// Hält die geprüfte Generation über den letzten Nachweis und den eigentlichen Transportaufruf.
pub(crate) fn fuer_versand_sperren(daten: &Path) -> Result<fs::File, String> {
    let sperre = sperrdatei(daten, false)?;
    sperre.lock_shared().map_err(|e| e.to_string())?;
    Ok(sperre)
}

/// Ausschließlich der neu gestartete Dienst, nachdem er seinen exklusiven Port gebunden hat.
pub fn dienststart(daten: &Path, kennung: &str) -> Result<(), String> {
    if !hex64(kennung) {
        return Err("Ungültige Dienstgeneration.".into());
    }
    let pfad = daten.join(GENERATION);
    kein_link_im_pfad(&pfad).map_err(|e| format!("{e:?}"))?;
    fs::create_dir_all(daten).map_err(|e| e.to_string())?;
    let _sperre = generation_sperren(daten)?;
    let format = if halt_vermerkt(daten)? {
        NACH_HALT
    } else {
        "dienst-v1;"
    };
    schreiben(&pfad, &format!("{format}{kennung}\n"))
}

fn halt_vermerkt(daten: &Path) -> Result<bool, String> {
    Ok(vorhanden(&daten.join(WIEDERANLAUF))?
        || lesen(&daten.join(GENERATION))?.is_some_and(|text| text.starts_with(NACH_HALT)))
}

fn generation(daten: &Path) -> Result<Option<String>, String> {
    let Some(text) = lesen(&daten.join(GENERATION))? else {
        return Ok(None);
    };
    text.strip_prefix("dienst-v1;")
        .or_else(|| text.strip_prefix(NACH_HALT))
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| hex64(s))
        .map(|s| Some(s.to_owned()))
        .ok_or_else(|| "Ungültige Generation des Papierabgleichs.".into())
}

/// Der Aufrufer hält den exklusiven Generationslock bis der Halt dauerhaft aufgehoben ist.
/// Auch Belege derzeit abgemeldeter Papierkonten und bereits laufende Abgleiche verfallen.
pub(crate) fn nach_halt_entwerten(daten: &Path, angebot: &str) -> Result<(), String> {
    let vorher = generation(daten)?;
    // Der Hinweis gilt auch bei einer Haltaufhebung vor dem allerersten Dienststart.
    schreiben(&daten.join(WIEDERANLAUF), "Papierabgleich erforderlich.\n")?;
    if let Some(alt) = vorher {
        // Ein Verlust des zusätzlichen Hinweises darf einen alten Versandbeleg nie reaktivieren.
        let neu = Sha256::digest(format!("{alt};{angebot}"));
        schreiben(&daten.join(GENERATION), &format!("{NACH_HALT}{neu:x}\n"))?;
    }
    Ok(())
}

fn ordner(p: &Bereich<Papier>) -> PathBuf {
    p.daten().join("ibkr-papier").join(p.konto())
}

/// Bindet den automatischen Abgleich an das Papierkonto und die beim Einreihen gültige Generation.
pub fn wiederanlauf_abdruck(papier: &Bereich<Papier>) -> Result<String, String> {
    let lauf = generation(papier.daten())?.ok_or(FEHLT)?;
    Ok(depot_kern::abdruck::sha256_hex(
        format!("papierabgleich-dienststart;{};{lauf}", papier.konto()).as_bytes(),
    ))
}

/// Der exklusiv gesperrte Journalzugriff bleibt über Abruf, Vergleich und Beleg hinweg erhalten.
#[derive(Debug)]
pub struct Papierabgleich<'a> {
    papier: &'a Bereich<Papier>,
    journal: &'a mut Journal,
    generation: Option<String>,
    vorher: usize,
}

impl<'a> Papierabgleich<'a> {
    pub fn beginne(
        papier: &'a Bereich<Papier>,
        journal: &'a mut Journal,
        tag: depot_kern::Datum,
    ) -> Result<Self, String> {
        Self::beginne_geprueft(papier, journal, tag, None)
    }

    /// Beginnt den Wiederanlauf erst nach dem lesenden Brokerzugriff und erneuter Standprüfung.
    pub fn beginne_wiederanlauf(
        papier: &'a Bereich<Papier>,
        journal: &'a mut Journal,
        tag: depot_kern::Datum,
        erwarteter_abdruck: &str,
    ) -> Result<Self, String> {
        Self::beginne_geprueft(papier, journal, tag, Some(erwarteter_abdruck))
    }

    fn beginne_geprueft(
        papier: &'a Bereich<Papier>,
        journal: &'a mut Journal,
        tag: depot_kern::Datum,
        erwarteter_abdruck: Option<&str>,
    ) -> Result<Self, String> {
        let ort = ordner(papier);
        if !journal.liegt_an(&ort.join("journal.txt")) {
            return Err("Abgleich gehört zu einem anderen Journal.".into());
        }
        let sperre = sperrdatei(papier.daten(), true)?;
        sperre.lock_shared().map_err(|e| e.to_string())?;
        let _halt = if let Some(abdruck) = erwarteter_abdruck {
            let halt = crate::bereichshalt::sperren(papier.daten())?;
            crate::bereichshalt::pruefe(papier.daten(), papier.daten())?;
            if wiederanlauf_abdruck(papier)? != abdruck
                || Bereich::<Papier>::laden(papier.daten()).as_ref() != Ok(papier)
            {
                return Err(FEHLT.into());
            }
            Some(halt)
        } else {
            None
        };
        // Auch bei Abbruch, Gatewayfehler oder unvollständiger Sicht ist der alte Erfolg entwertet.
        schreiben(&ort.join(BELEG), "begonnen\n")?;
        let generation = generation(papier.daten())?;
        if let Some(lauf) = &generation {
            journal
                .beobachte(tag, &format!("papierabgleich-v1;begonnen;{lauf}"))
                .map_err(|e| format!("Beginn des Kontoabgleichs nicht belegt: {e:?}"))?;
        }
        Ok(Self {
            papier,
            vorher: journal.eintraege().len(),
            journal,
            generation,
        })
    }

    pub fn journal(&mut self) -> &mut Journal {
        self.journal
    }

    /// Übernimmt die Geldbewegung aus dem vollständigen Vergleich mit dem frischen IBKR-Auszug.
    /// Der Aufrufer hat Positionen, offene Orders und den korrigierten EUR-Saldo geprüft.
    pub fn bestaetige_geldbewegung(
        &mut self,
        bewegung: &IbkrPapierGeldbewegung,
    ) -> Result<(), String> {
        if self.journal.eintraege().len() != self.vorher {
            return Err(FEHLT.into());
        }
        let _sperre = crate::bereichshalt::sperren(self.papier.daten())?;
        if Bereich::<Papier>::laden(self.papier.daten()).as_ref() != Ok(self.papier) {
            return Err("Für die Geldbewegung ist ein anderes Papierkonto eingerichtet.".into());
        }
        self.journal
            .bestaetige_ibkr_papier_geldbewegung(self.papier.konto(), bewegung)
            .map_err(|e| format!("Geldbewegung konnte nicht dauerhaft belegt werden: {e:?}"))
    }

    /// Belegt das Ergebnis des automatischen Abgleichs für genau den noch gültigen Wiederanlauf.
    pub fn beende_wiederanlauf(
        mut self,
        tag: depot_kern::Datum,
        text: &str,
        abschliessen: bool,
    ) -> Result<(), String> {
        let lauf = self.generation.take().ok_or(FEHLT)?;
        let daten = self.papier.daten();
        let _generation = fuer_versand_sperren(daten)?;
        let _halt = crate::bereichshalt::sperren(daten)?;
        crate::bereichshalt::pruefe(daten, daten)?;
        self.pruefe_aktuellen_stand(&lauf)?;
        self.journal.beobachte(tag, text).map_err(|e| {
            format!("Abgleichergebnis konnte nicht im Journal belegt werden: {e:?}")
        })?;
        if abschliessen {
            self.abschluss_belegen(&lauf)?;
        }
        Ok(())
    }

    /// Erst nach erfolgreichem vollständigem Vergleich und dessen dauerhafter Journalbeobachtung.
    pub fn abschliessen(mut self) -> Result<(), String> {
        let Some(generation_alt) = self.generation.take() else {
            // Der reine CLI-Abgleich funktioniert auch vor dem allerersten Dienststart.
            return Ok(());
        };
        let _sperre = fuer_versand_sperren(self.papier.daten())?;
        self.pruefe_aktuellen_stand(&generation_alt)?;
        self.abschluss_belegen(&generation_alt)
    }

    fn pruefe_aktuellen_stand(&self, lauf: &str) -> Result<(), String> {
        if generation(self.papier.daten())?.as_deref() != Some(lauf)
            || Bereich::<Papier>::laden(self.papier.daten()).as_ref() != Ok(self.papier)
        {
            return Err(FEHLT.into());
        }
        Ok(())
    }

    fn abschluss_belegen(&mut self, lauf: &str) -> Result<(), String> {
        let eintraege = self
            .journal
            .eintraege()
            .get(self.vorher..)
            .unwrap_or_default();
        if !matches!(
            eintraege,
            [(Art::Beobachtung, _)] | [(Art::IbkrPapierGeldbewegung, _), (Art::Beobachtung, _)]
        ) {
            return Err(FEHLT.into());
        }
        let (tag, text) = self.journal.stand().beobachtungen().last().ok_or(FEHLT)?;
        if text != ABGLEICH_OK
            && !text
                .strip_prefix(ABGLEICH_OK)
                .is_some_and(|s| s.starts_with(". "))
        {
            return Err(FEHLT.into());
        }
        let (ende, hash) = self.journal.bestaetigt();
        let beleg = format!("papierabgleich-v1;{lauf};{ende};{hash}");
        self.journal
            .beobachte(*tag, &beleg)
            .map_err(|e| format!("Abgleichbeleg: {e:?}"))?;
        schreiben(&ordner(self.papier).join(BELEG), &format!("{beleg}\n"))
    }
}

fn belegstand<'a>(zeile: &'a str, lauf: &str) -> Option<(u64, &'a str)> {
    let mut felder = zeile.split(';');
    if felder.next()? != "papierabgleich-v1" || felder.next()? != lauf {
        return None;
    }
    let ende = felder.next()?.parse().ok()?;
    let hash = felder.next().filter(|h| hex64(h))?;
    felder.next().is_none().then_some((ende, hash))
}

/// Günstige, rein lesende Anzeige aus dem kontogebundenen Abschlussbeleg.
/// Der Versand prüft zusätzlich die vollständige Bindung an das gesperrte Journal.
pub fn nach_halt_noetig(daten: &Path) -> bool {
    if halt_vermerkt(daten) == Ok(false) {
        return false;
    }
    let Ok(Some(lauf)) = generation(daten) else {
        return true;
    };
    let Ok(papier) = Bereich::<Papier>::laden(daten) else {
        return true;
    };
    let ort = ordner(&papier);
    let Ok(Some(text)) = lesen(&ort.join(BELEG)) else {
        return true;
    };
    let Some((ende, _)) = text.strip_suffix('\n').and_then(|z| belegstand(z, &lauf)) else {
        return true;
    };
    let journal = ort.join("journal.txt");
    let Ok((laenge, _)) = Journal::hintergrund_abdruck(&journal) else {
        return true;
    };
    ende >= laenge || !fs::metadata(journal).is_ok_and(|m| m.is_file() && m.len() == laenge)
}

/// Abschlussdatum aus einem bestätigten, lesend geprüften Journalstand des Papierkontos.
/// Der Versand prüft weiterhin selbst unter der exklusiven Journalsperre.
pub fn aktueller_abschluss(
    papier: &Bereich<Papier>,
    stand: &Stand,
) -> Option<(Datum, Option<SystemTime>)> {
    let lauf = generation(papier.daten()).ok()??;
    let pfad = ordner(papier).join(BELEG);
    let text = lesen(&pfad).ok()??;
    let zeile = text.strip_suffix('\n')?;
    belegstand(zeile, &lauf)?;
    let (tag, letzter_beleg) = stand
        .beobachtungen()
        .iter()
        .rev()
        .find(|(_, text)| text.starts_with("papierabgleich-v1;"))?;
    let geschrieben = fs::metadata(&pfad).and_then(|m| m.modified()).ok();
    (*letzter_beleg == zeile
        && Bereich::<Papier>::laden(papier.daten()).as_ref() == Ok(papier)
        && generation(papier.daten()).ok().flatten().as_deref() == Some(&lauf))
    .then_some((*tag, geschrieben))
}

pub(crate) fn frisch(papier: &Bereich<Papier>, journal: &mut Journal) -> bool {
    let Some(lauf) = generation(papier.daten()).ok().flatten() else {
        return false;
    };
    let Some(text) = lesen(&ordner(papier).join(BELEG)).ok().flatten() else {
        return false;
    };
    let Some(zeile) = text.strip_suffix('\n') else {
        return false;
    };
    let Some((ende, hash)) = belegstand(zeile, &lauf) else {
        return false;
    };
    if journal
        .stand()
        .beobachtungen()
        .iter()
        .rev()
        .find(|(_, text)| text.starts_with("papierabgleich-v1;"))
        .is_none_or(|(_, text)| text != zeile)
    {
        return false;
    }
    journal.hat_abschnitt(ende, hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::ibkr_papier::{ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_HALTGRUND};
    use depot_kern::{Cent, Datum, Topf, TopfId};

    const KONTO: &str = "DU760523";
    const ANDERES_KONTO: &str = "DU760524";
    const BUDGET: Cent = Cent(100_000);

    fn fehler(e: impl std::fmt::Debug) -> String {
        format!("{e:?}")
    }

    fn mit_konto(
        fall: &str,
        pruefe: impl FnOnce(&Bereich<Papier>, &Path, Datum) -> Result<(), String>,
    ) -> Result<(), String> {
        let daten =
            std::env::temp_dir().join(format!("ibkr-geldbewegung-{fall}-{}", std::process::id()));
        fs::create_dir(&daten).map_err(fehler)?;
        let ergebnis = (|| {
            Bereich::<Papier>::einrichten(&daten, KONTO).map_err(fehler)?;
            let papier = Bereich::<Papier>::laden(&daten).map_err(fehler)?;
            let ort = ordner(&papier);
            fs::create_dir_all(&ort).map_err(fehler)?;
            let pfad = ort.join("journal.txt");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let tag = Datum::neu(2026, 12, 7).ok_or("Tag")?;
            dienststart(&daten, &"1".repeat(64))?;
            pruefe(&papier, &pfad, tag)
        })();
        fs::remove_dir_all(&daten).map_err(fehler)?;
        ergebnis
    }

    fn schliesse_ab(mut abgleich: Papierabgleich<'_>, tag: Datum) -> Result<(), String> {
        abgleich
            .journal()
            .beobachte(tag, ABGLEICH_OK)
            .map_err(fehler)?;
        abgleich.abschliessen()
    }

    #[test]
    fn geldbewegung_bleibt_nach_abbruch_einmalig_und_budgetneutral() -> Result<(), String> {
        mit_konto("neu", |papier, pfad, tag| {
            let mut j = Journal::oeffnen(pfad).map_err(fehler)?;
            let start = Cent(198_759);
            j.eroeffne_ibkr_papier(KONTO, start).map_err(fehler)?;
            schliesse_ab(Papierabgleich::beginne(papier, &mut j, tag)?, tag)?;
            assert!(frisch(papier, &mut j));
            let ein = IbkrPapierGeldbewegung::neu(tag, Cent(25_100), " aB - 42 ")?;
            assert_eq!(ein.referenz(), "AB-42");
            assert_eq!(
                j.stand().ibkr_papier_geldbewegung_vorschau(KONTO, &ein),
                Ok(Some(Cent(123_859)))
            );
            assert!(
                j.anhaengen(Art::IbkrPapierGeldbewegung, &ein.text(KONTO))
                    .is_err()
            );
            {
                let mut abgleich = Papierabgleich::beginne(papier, &mut j, tag)?;
                abgleich.bestaetige_geldbewegung(&ein)?;
                assert!(!frisch(papier, abgleich.journal()));
                let zweite = IbkrPapierGeldbewegung::neu(tag, Cent(1), "andere-referenz")?;
                assert!(abgleich.bestaetige_geldbewegung(&zweite).is_err());
            }
            drop(j);

            let mut j = Journal::oeffnen(pfad).map_err(fehler)?;
            assert!(!frisch(papier, &mut j));
            let wiederholt = IbkrPapierGeldbewegung::neu(tag, ein.betrag(), "ab-42")?;
            assert_eq!(
                j.stand()
                    .ibkr_papier_geldbewegung_vorschau(KONTO, &wiederholt),
                Ok(None)
            );
            let anders = IbkrPapierGeldbewegung::neu(tag, Cent(1), "ab-42")?;
            assert!(
                j.stand()
                    .ibkr_papier_geldbewegung_vorschau(KONTO, &anders)
                    .is_err()
            );
            let mut abgleich = Papierabgleich::beginne(papier, &mut j, tag)?;
            assert!(abgleich.bestaetige_geldbewegung(&wiederholt).is_err());
            schliesse_ab(abgleich, tag)?;
            assert!(frisch(papier, &mut j));

            let zu_viel = IbkrPapierGeldbewegung::neu(tag, Cent(-123_860), "AB-43")?;
            assert!(
                j.stand()
                    .ibkr_papier_geldbewegung_vorschau(KONTO, &zu_viel)
                    .is_err()
            );
            let aus = IbkrPapierGeldbewegung::neu(tag, Cent(-123_859), "AB-43")?;
            let mut abgleich = Papierabgleich::beginne(papier, &mut j, tag)?;
            abgleich.bestaetige_geldbewegung(&aus)?;
            schliesse_ab(abgleich, tag)?;
            assert!(frisch(papier, &mut j));
            assert_eq!(j.stand().ibkr_papier_ueberschuss(KONTO), Ok(Cent::NULL));
            assert_eq!(j.stand().ibkr_papier_geldbewegungen().count(), 2);
            assert_eq!(j.stand().startgeld_je_topf(TopfId::A), Some(BUDGET));
            assert_eq!(
                j.stand().toepfe().get(&TopfId::A).map(Topf::bargeld),
                Some(BUDGET)
            );
            assert_eq!(
                j.eintraege().first(),
                Some(&(Art::IbkrPapierStart, format!("{KONTO};{}", start.0)))
            );
            Ok(())
        })
    }

    #[test]
    fn geldbewegung_bindet_altjournal_und_lehnt_kontowechsel_ab() -> Result<(), String> {
        mit_konto("alt", |papier, pfad, tag| {
            let halt = format!("{ABGLEICH_HALT}{ABGLEICH_FELDTRENNER}{ABGLEICH_HALTGRUND}bargeld");
            let mut j = Journal::oeffnen(pfad).map_err(fehler)?;
            let topf = Topf::neu(TopfId::A, BUDGET).map_err(fehler)?;
            j.setze_topf(&topf).map_err(fehler)?;
            j.beobachte(tag, &halt).map_err(fehler)?;
            drop(j);
            assert!(crate::ibkr_neustart::moeglich(papier.daten(), KONTO));

            let mut j = Journal::oeffnen(pfad).map_err(fehler)?;
            assert_eq!(j.stand().ibkr_papier_ueberschuss(KONTO), Ok(Cent::NULL));
            let ein = IbkrPapierGeldbewegung::neu(tag, Cent(500), "ein-1")?;
            let mut abgleich = Papierabgleich::beginne(papier, &mut j, tag)?;
            Bereich::<Papier>::einrichten(papier.daten(), ANDERES_KONTO).map_err(fehler)?;
            assert!(abgleich.bestaetige_geldbewegung(&ein).is_err());
            assert_eq!(
                abgleich
                    .journal()
                    .stand()
                    .ibkr_papier_geldbewegungen()
                    .count(),
                0
            );
            Bereich::<Papier>::einrichten(papier.daten(), KONTO).map_err(fehler)?;
            abgleich.bestaetige_geldbewegung(&ein)?;
            schliesse_ab(abgleich, tag)?;
            j.beobachte(tag, &halt).map_err(fehler)?;
            drop(j);

            let j = Journal::oeffnen(pfad).map_err(fehler)?;
            assert_eq!(j.stand().ibkr_papier_ueberschuss(KONTO), Ok(Cent(500)));
            assert!(j.stand().ibkr_papier_ueberschuss(ANDERES_KONTO).is_err());
            drop(j);
            assert!(!crate::ibkr_neustart::moeglich(papier.daten(), KONTO));
            Ok(())
        })
    }
}
