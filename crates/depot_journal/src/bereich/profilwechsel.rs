//! Einmalige, ausdrücklich gewählte Eröffnung nach dem vollständigen Brokerabgleich.
//! Der bestehende Handelsschalter und damit jede frühere Freigabe werden entwertet.
use super::{Bereich, Echt, einrichtung_sperren};
use crate::{
    Art, Journal, Stand, bereichshalt,
    datei::{schreibe_atomar, verzeichnis_sync},
    freigaben::abnahme,
};
use depot_kern::{
    Cent, Datum, Topf, TopfId,
    abdruck::sha256_hex,
    messlatte::ibkr::{LANGFRIST, PLAN_ECHT, Vorbereitung, vorbereiten},
};
use std::{fs, path::Path};

const FEHLER: &str = "Profilwechsel gesperrt. Journal, Vermerk und Archiv prüfen.";
const OFFEN: &str = "Nur ein eindeutig orderfreies Echtjournal mit 1.000 € darf wechseln.";

fn orderfrei(s: &Stand, zeilen: &[(Art, String)], konto: &str) -> bool {
    let Some(((Art::Topf, _), rest)) = zeilen.split_first() else {
        return false;
    };
    s.echte_reserve(konto).ok().flatten().is_some()
        && s.letzte_kennung() == 0
        && s.auftraege().is_empty()
        && s.toepfe()
            .get(&TopfId::A)
            .is_some_and(|t| t.positionen().is_empty() && t.bargeld() == LANGFRIST.startkapital)
        && rest.iter().all(|(art, _)| *art == Art::Beobachtung)
        && s.beobachtungen().len() == rest.len()
        && s.beobachtungen().iter().all(|(_, text)| {
            text.starts_with("echt-start-v1;")
                || text
                    .strip_prefix("echt-wert-v1;")
                    .and_then(|v| v.parse::<i64>().ok())
                    == Some(LANGFRIST.startkapital.0)
        })
}

fn archivieren(archiv: &Path, original: &str) -> Result<(), String> {
    let pfad = archiv.join("journal.txt");
    let vermerk = crate::vermerk_fuer(original.as_bytes(), 0).ok_or(FEHLER)?;
    schreibe_atomar(&pfad, original.as_bytes())?;
    schreibe_atomar(&pfad.with_extension("vermerk"), vermerk.as_bytes())?;
    if !Journal::pruefe_lesend_mit_eintraegen(&pfad, 48 * 1024 * 1024, |_, _, text| {
        text == original
    })
    .map_err(|_| FEHLER)?
    {
        return Err(FEHLER.into());
    }
    Ok(())
}

impl Bereich<Echt> {
    /// Nur eine Vorschau. Die bestätigte Fassung wird beim Tausch erneut geprüft.
    pub fn wechselstand(&self) -> Option<String> {
        if self.leseautomatik() != Ok(false) {
            return None;
        }
        self.wechselvorschau()
    }

    pub fn wechselvorschau(&self) -> Option<String> {
        if self.daten().join("profilwechsel-10000").try_exists().ok()? {
            return None;
        }
        self.pruefe_kontosperre().ok()?;
        Journal::pruefe_im_hintergrund(
            &self.daten().join("journal.txt"),
            48 * 1024 * 1024,
            &mut || Ok(()),
            |s, zeilen, bytes, _, _| orderfrei(s, zeilen, self.konto()).then(|| sha256_hex(bytes)),
        )
        .ok()
        .flatten()
    }

    /// Kein Kontoabruf und keine Order. Der Sammler liefert den geprüften Gesamtsaldo.
    pub fn profil_zehntausend(
        &self,
        gesamt: Cent,
        tag: Datum,
        bestaetigt: Option<&str>,
    ) -> Result<(), String> {
        let _gemeinsam = bereichshalt::sperren(self.basis())?;
        let _bereich = bereichshalt::sperren(self.daten())?;
        let _bindung = einrichtung_sperren(self.daten()).map_err(|_| FEHLER)?;
        self.pruefe_kontosperre().map_err(|_| FEHLER)?;
        if self.leseautomatik() != Ok(false) {
            return Err("Vor dem Wechsel Leseautomatik ausschalten.".into());
        }
        if gesamt < PLAN_ECHT.startkapital {
            return Err("10.000 € noch nicht verfügbar.".into());
        }
        let pfad = self.daten().join("journal.txt");
        let neu = !Journal::eingerichtet(&pfad).map_err(|_| FEHLER)?;
        let wechsel = |alt: Option<&str>| {
            let archiv = self.daten().join("profilwechsel-10000");
            fs::create_dir(&archiv).map_err(|_| FEHLER)?;
            verzeichnis_sync(&archiv)?;
            if let Some(text) = alt {
                archivieren(&archiv, text)?;
            }
            self.neustart(&archiv, gesamt, tag, neu)
        };
        if neu {
            if bestaetigt.is_some() {
                return Err(FEHLER.into());
            }
            return wechsel(None);
        }
        Journal::pruefe_lesend_mit_eintraegen(&pfad, 48 * 1024 * 1024, |s, zeilen, original| {
            if bestaetigt.is_some_and(|alt| alt != sha256_hex(original.as_bytes())) {
                return Err(FEHLER.into());
            }
            if vorbereiten(
                s.startgeld_je_topf(TopfId::A),
                orderfrei(s, zeilen, self.konto()),
            ) != Vorbereitung::NeueBindungNoetig
            {
                return Err(OFFEN.into());
            }
            wechsel(Some(original))
        })
        .map_err(|_| FEHLER)?
    }

    fn neustart(
        &self,
        archiv: &Path,
        gesamt: Cent,
        tag: Datum,
        erstmals: bool,
    ) -> Result<(), String> {
        let geld = PLAN_ECHT.startkapital;
        let rest = gesamt.checked_sub(geld).ok_or(FEHLER)?;
        let beleg = format!(
            "echt-start-v1;{};{}",
            sha256_hex(self.konto().as_bytes()),
            rest.0
        );
        let neu = if erstmals {
            self.daten().join("journal.txt")
        } else {
            archiv.join("neu.txt")
        };
        let topf = Topf::neu(TopfId::A, geld).map_err(|_| FEHLER)?;
        Journal::einrichten(&neu).map_err(|_| FEHLER)?;
        let mut j = Journal::oeffnen(&neu).map_err(|_| FEHLER)?;
        j.setze_topf(&topf)
            .and_then(|()| j.beobachte(tag, &beleg))
            .map_err(|_| FEHLER)?;
        if j.stand().echte_reserve(self.konto())? != Some(rest) {
            return Err(FEHLER.into());
        }
        abnahme::neuer_schalter(self)?;
        if erstmals {
            return Ok(());
        }
        // Beide Journaldateien bleiben beim Tausch gesperrt. Ein Abbruch zwischen
        // den Umbenennungen hinterlässt ungleiche Ketten und damit eine Sperre.
        let ziel = self.daten().join("journal.txt");
        crate::dateiersatz::ersetze(&neu, &ziel).map_err(|_| FEHLER)?;
        verzeichnis_sync(&ziel)?;
        crate::dateiersatz::ersetze(
            neu.with_extension("vermerk"),
            ziel.with_extension("vermerk"),
        )
        .map_err(|_| FEHLER)?;
        verzeichnis_sync(&ziel)?;
        drop(j);
        Ok(())
    }
}
