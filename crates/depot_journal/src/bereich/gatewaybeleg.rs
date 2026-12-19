//! Letzte erfolgreiche, rein lesende Identitätsprüfung am Echt-Gateway.
use depot_kern::Zeitpunkt;

use super::{Bereich, BereichFehler, Echt, einrichtung_sperren, lies};
use crate::datei::schreibe_atomar;

const DATEI: &str = "gateway-identitaet.txt";
const FORMAT: &str = "echt-gateway-identitaet-v1";

const KONTOART_DATEI: &str = "gateway-kontoart.txt";
const KONTOART_FORMAT: &str = "echt-gateway-kontoart-v1";

// v1 wird nie rückwirkend aufgewertet. Der gebundene Befund bleibt auch
// für ältere Programmstände gesperrt, die das neue Format nicht kennen.
const GEBUNDEN: &str = "echt-gateway-kontoart-v2";
const BINDUNG: &str = "stkcash.bindung";
// Unabhängig vom Konto erzeugter öffentlicher Ed25519-Schlüssel.
// Die private Datei enthält 32 Zufallsbytes und die Signatur für genau
// diese Bytes, den Zweck, den Port und die geprüfte Kontokennung.
const PRUEFSCHLUESSEL: [u8; 32] = [
    154, 213, 57, 77, 180, 74, 124, 168, 222, 122, 138, 98, 196, 145, 203, 168, 31, 219, 86, 37,
    114, 183, 181, 46, 141, 34, 150, 97, 10, 140, 2, 76,
];

fn nachricht(konto: &str, zufall: &[u8]) -> Vec<u8> {
    let mut text = b"DepotSchlopf/STKCASH/4001/v1\0".to_vec();
    text.extend_from_slice(zufall);
    text.extend_from_slice(konto.as_bytes());
    text
}

fn bindung_passt(konto: &str, lokal: &[u8], schluessel: &[u8]) -> bool {
    use ring::signature::{ED25519, UnparsedPublicKey};
    let Some((zufall, signatur)) = lokal.split_at_checked(32) else {
        return false;
    };
    signatur.len() == 64
        && UnparsedPublicKey::new(&ED25519, schluessel)
            .verify(&nachricht(konto, zufall), signatur)
            .is_ok()
}

pub const KONTOART_FEHLT: &str = "Kontoart noch nicht gelesen: Echt-Gateway (Port 4001) anmelden.";
pub const KONTOART_UNLESBAR: &str = "Kontoart-Beleg unlesbar. Echtgeld bleibt gesperrt.";

/// Letzter abgeschlossener Versuch, die Handelsart des zugeordneten Kontos festzustellen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayKontoart {
    pub zeit: Zeitpunkt,
    pub rohwert: Option<String>,
    gebunden: bool,
}

impl GatewayKontoart {
    pub fn ist_cash(&self) -> bool {
        self.rohwert.as_ref().is_some_and(|wert| {
            wert.eq_ignore_ascii_case("CASH") || (self.gebunden && wert == "STKCASH")
        })
    }

    pub(crate) fn haltgrund(&self) -> Option<String> {
        if self.ist_cash() {
            return None;
        }
        let Some(wert) = &self.rohwert else {
            return Some(KONTOART_FEHLT.into());
        };
        let norm = wert.to_ascii_uppercase();
        let grund = if ["MARGIN", "REG T", "PORTFOLIO"]
            .iter()
            .any(|art| norm.contains(art))
        {
            "Margin-Konto erkannt"
        } else {
            "Kontoart unbekannt"
        };
        Some(format!("Echtgeld angehalten. {grund} ({wert})."))
    }
}

fn gueltiger_rohwert(wert: &str) -> bool {
    !wert.is_empty()
        && wert.len() <= 64
        && wert
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'))
}

impl Bereich<Echt> {
    fn stkcash_gebunden(&self) -> bool {
        use std::io::Read as _;
        let pfad = self.daten.join(BINDUNG);
        if self.port() != 4001
            || super::pfad_pruefen(&pfad).is_err()
            || !matches!(crate::datei::datei_da(&pfad), Ok(true))
        {
            return false;
        }
        let mut lokal = Vec::new();
        std::fs::File::open(pfad)
            .and_then(|datei| datei.take(97).read_to_end(&mut lokal))
            .is_ok_and(|n| n == 96 && bindung_passt(self.konto(), &lokal, &PRUEFSCHLUESSEL))
    }

    /// Historischer Befund für genau dieses Konto. Versand braucht einen frischen Abruf.
    pub fn letzte_gatewaykontoart(&self) -> Result<Option<GatewayKontoart>, BereichFehler> {
        if Self::laden(&self.basis)?.as_ref() != Some(self) {
            return Err(BereichFehler::Kontobeleg);
        }
        let Some(text) = lies(&self.daten.join(KONTOART_DATEI))? else {
            return Ok(None);
        };
        let mut felder = text
            .strip_suffix('\n')
            .ok_or(BereichFehler::Kontobeleg)?
            .split(';');
        let gebunden = match felder.next() {
            Some(KONTOART_FORMAT) => false,
            Some(GEBUNDEN) => true,
            _ => return Err(BereichFehler::Kontobeleg),
        };
        if felder.next() != Some(self.konto()) {
            return Err(BereichFehler::Kontobeleg);
        }
        let zeit = felder
            .next()
            .and_then(Zeitpunkt::lies)
            .ok_or(BereichFehler::Kontobeleg)?;
        let rohwert = felder.next().ok_or(BereichFehler::Kontobeleg)?;
        if (gebunden && rohwert != "STKCASH")
            || felder.next().is_some()
            || (!rohwert.is_empty() && !gueltiger_rohwert(rohwert))
        {
            return Err(BereichFehler::Kontobeleg);
        }
        Ok(Some(GatewayKontoart {
            zeit,
            gebunden: gebunden && self.stkcash_gebunden(),
            rohwert: (!rohwert.is_empty()).then(|| rohwert.to_owned()),
        }))
    }

    /// Speichert ein kontogebundenes Ergebnis. Ein später gestarteter Abruf hat Vorrang.
    pub fn belege_gatewaykontoart(
        &self,
        zeit: Zeitpunkt,
        rohwert: Option<&str>,
    ) -> Result<GatewayKontoart, BereichFehler> {
        let _sperre = einrichtung_sperren(&self.daten)?;
        let alt = self.letzte_gatewaykontoart()?;
        let gebunden = rohwert == Some("STKCASH") && self.stkcash_gebunden();
        let rohwert = rohwert
            .map(str::trim)
            .filter(|wert| gueltiger_rohwert(wert));
        if let Some(alt) = alt
            && (alt.zeit > zeit || alt.zeit == zeit && !alt.ist_cash())
        {
            return Ok(alt);
        }
        let format = if gebunden { GEBUNDEN } else { KONTOART_FORMAT };
        let beleg = format!(
            "{format};{};{zeit};{}\n",
            self.konto(),
            rohwert.unwrap_or_default()
        );
        schreibe_atomar(&self.daten.join(KONTOART_DATEI), beleg.as_bytes())
            .map_err(|_| BereichFehler::Kontobeleg)?;
        Ok(GatewayKontoart {
            zeit,
            gebunden,
            rohwert: rohwert.map(str::to_owned),
        })
    }

    /// Historischer Identitätsbeleg für dieses Konto. Er belegt weder Salden noch Handelsrechte.
    pub fn letzte_gatewayidentitaet(&self) -> Result<Option<Zeitpunkt>, BereichFehler> {
        if Self::laden(&self.basis)?.as_ref() != Some(self) {
            return Err(BereichFehler::Kontobeleg);
        }
        let Some(text) = lies(&self.daten.join(DATEI))? else {
            return Ok(None);
        };
        let mut f = text.trim_end_matches('\n').split(';');
        if f.next() != Some(FORMAT) || f.next() != Some("4001") || f.next() != Some(self.konto()) {
            return Err(BereichFehler::Kontobeleg);
        }
        let zeit = f
            .next()
            .and_then(Zeitpunkt::lies)
            .ok_or(BereichFehler::Kontobeleg)?;
        if text != self.gatewaybeleg_text(zeit) {
            return Err(BereichFehler::Kontobeleg);
        }
        Ok(Some(zeit))
    }

    fn gatewaybeleg_text(&self, zeit: Zeitpunkt) -> String {
        format!("{FORMAT};{};{};{zeit}\n", self.port(), self.konto())
    }

    /// Schreibt nach dem lesenden Gateway-Abruf nur bei exakt einer passenden Kennung.
    /// Die Kontonummer bleibt im lokalen Beleg, der Export erhält nur den Zeitpunkt.
    pub fn belege_gatewayidentitaet(
        &self,
        port: u16,
        konten: &[String],
        zeit: Zeitpunkt,
    ) -> Result<(), BereichFehler> {
        if port != self.port() || !matches!(konten, [konto] if konto == self.konto()) {
            return Err(BereichFehler::Gateway);
        }
        let _sperre = einrichtung_sperren(&self.daten)?;
        if self
            .letzte_gatewayidentitaet()?
            .is_none_or(|alt| zeit > alt)
        {
            schreibe_atomar(
                &self.daten.join(DATEI),
                self.gatewaybeleg_text(zeit).as_bytes(),
            )
            .map_err(|_| BereichFehler::Kontobeleg)?;
        }
        Ok(())
    }
}

impl Bereich<Echt> {
    /// Nur ein lesender Abruf, getrennt von jeder Handelsfreigabe.
    pub fn leseautomatik(&self) -> Result<bool, BereichFehler> {
        Ok(self.leseplan()?.unwrap_or(false))
    }

    /// Die Einrichtung unterscheidet einen fehlenden Plan von einem bewussten Stopp.
    pub fn leseplan(&self) -> Result<Option<bool>, BereichFehler> {
        let Some(text) = lies(&self.daten.join("leseabgleich.txt"))? else {
            return Ok(None);
        };
        if Self::laden(&self.basis)?.as_ref() != Some(self) {
            return Err(BereichFehler::Kontobeleg);
        }
        match text.strip_suffix('\n').and_then(|s| s.split_once(';')) {
            Some((konto, "an")) if konto == self.konto() => Ok(Some(true)),
            Some((konto, "aus")) if konto == self.konto() => Ok(Some(false)),
            _ => Err(BereichFehler::Kontobeleg),
        }
    }

    pub fn setze_leseautomatik(&self, an: bool) -> Result<(), BereichFehler> {
        self.speichere_leseplan(an, false)
    }

    /// Ein alter Einrichtungsdialog darf einen expliziten Stopp nie rückgängig machen.
    pub fn erster_leseplan(&self) -> Result<(), BereichFehler> {
        self.speichere_leseplan(true, true)
    }

    fn speichere_leseplan(&self, an: bool, nur_erstmals: bool) -> Result<(), BereichFehler> {
        let _sperre = einrichtung_sperren(&self.daten)?;
        if Self::laden(&self.basis)?.as_ref() != Some(self) {
            return Err(BereichFehler::Kontobeleg);
        }
        // Unter derselben Sperre wie der Stopp, auch bei zwei Browserfenstern.
        let vorher = self.leseplan();
        if nur_erstmals && vorher != Ok(None) {
            return Err(BereichFehler::Kontobeleg);
        }
        if !an || vorher != Ok(Some(true)) {
            crate::freigaben::abnahme::neuer_schalter(self)
                .map_err(|_| BereichFehler::Kontobeleg)?;
        }
        let wert = if an { "an" } else { "aus" };
        schreibe_atomar(
            &self.daten.join("leseabgleich.txt"),
            format!("{};{wert}\n", self.konto()).as_bytes(),
        )
        .map_err(|_| BereichFehler::Kontobeleg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stkcash_braucht_genau_das_paar_aus_konto_und_datei() -> Result<(), &'static str> {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let paar = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
            .ok()
            .and_then(|der| Ed25519KeyPair::from_pkcs8(der.as_ref()).ok())
            .ok_or("Testschlüssel")?;
        let public = paar.public_key().as_ref();
        let mut lokal = vec![1; 32];
        let signatur = paar.sign(&nachricht("U61723", &lokal));
        lokal.extend_from_slice(signatur.as_ref());
        assert!(bindung_passt("U61723", &lokal, public));
        assert!(!bindung_passt("U61723", &lokal, &PRUEFSCHLUESSEL));
        assert!(!bindung_passt("U61724", &lokal, public));
        assert!(!bindung_passt("U61723", &[], public));
        lokal.push(0);
        assert!(!bindung_passt("U61723", &lokal, public));
        lokal.pop();
        *lokal.first_mut().ok_or("Testdaten")? = 2;
        assert!(!bindung_passt("U61723", &lokal, public));
        Ok(())
    }

    #[test]
    fn nur_der_exakte_gebundene_wert_ergaenzt_cash() -> Result<(), &'static str> {
        let zeit = Zeitpunkt::lies("2026-12-19T10:00:00Z").ok_or("Zeit")?;
        let pruefe = |wert: &str, gebunden| {
            GatewayKontoart {
                zeit,
                rohwert: Some(wert.to_owned()),
                gebunden,
            }
            .ist_cash()
        };
        assert!(pruefe("Cash", false));
        assert!(pruefe("STKCASH", true));
        assert!(!pruefe("STKCASH", false));
        for wert in ["STKMRGN", "Margin", "stkcash", "STKCASH ", ""] {
            assert!(!pruefe(wert, true));
        }
        Ok(())
    }
}
