//! Letzte erfolgreiche, rein lesende Identitätsprüfung am Echt-Gateway.
use depot_kern::Zeitpunkt;

use super::{Bereich, BereichFehler, Echt, einrichtung_sperren, lies};
use crate::datei::schreibe_atomar;

const DATEI: &str = "gateway-identitaet.txt";
const FORMAT: &str = "echt-gateway-identitaet-v1";

const KONTOART_DATEI: &str = "gateway-kontoart.txt";
const KONTOART_FORMAT: &str = "echt-gateway-kontoart-v1";

// v1 hat Leerzeichen entfernt, v2 setzte eine lokale Signatur voraus.
// Erst ein neuer, exakt gelesener Wert darf die Segmentregel verwenden.
const SIGNIERT: &str = "echt-gateway-kontoart-v2";
const WERTPAPIERE: &str = "echt-gateway-kontoart-v3";
const STKCASH: &str = "STKCASH";

pub const KONTOART_FEHLT: &str = "Kontoart noch nicht gelesen: Echt-Gateway (Port 4001) anmelden.";
pub const KONTOART_UNLESBAR: &str = "Kontoart-Beleg unlesbar. Echtgeld bleibt gesperrt.";

/// Letzter abgeschlossener Versuch, die Handelsart des zugeordneten Kontos festzustellen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayKontoart {
    pub zeit: Zeitpunkt,
    pub rohwert: Option<String>,
}

impl GatewayKontoart {
    /// Für den Wertpapierhandel. Keine Aussage über andere IBKR-Segmente.
    pub fn ist_cash(&self) -> bool {
        self.rohwert
            .as_ref()
            .is_some_and(|wert| wert.eq_ignore_ascii_case("CASH") || wert == STKCASH)
    }

    pub(crate) fn haltgrund(&self) -> Option<String> {
        if self.ist_cash() {
            return None;
        }
        let Some(wert) = &self.rohwert else {
            return Some(KONTOART_FEHLT.into());
        };
        let norm = wert.to_ascii_uppercase();
        let grund = if matches!(norm.as_str(), "STKMRGN" | "PMRGN")
            || ["MARGIN", "REG T", "PORTFOLIO"]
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
        let format = felder.next().ok_or(BereichFehler::Kontobeleg)?;
        if !matches!(format, KONTOART_FORMAT | SIGNIERT | WERTPAPIERE)
            || felder.next() != Some(self.konto())
        {
            return Err(BereichFehler::Kontobeleg);
        }
        let zeit = felder
            .next()
            .and_then(Zeitpunkt::lies)
            .ok_or(BereichFehler::Kontobeleg)?;
        let rohwert = felder.next().ok_or(BereichFehler::Kontobeleg)?;
        if (format != KONTOART_FORMAT && rohwert != STKCASH)
            || felder.next().is_some()
            || (!rohwert.is_empty() && !gueltiger_rohwert(rohwert))
        {
            return Err(BereichFehler::Kontobeleg);
        }
        Ok(Some(GatewayKontoart {
            zeit,
            rohwert: (!rohwert.is_empty() && (rohwert != STKCASH || format == WERTPAPIERE))
                .then(|| rohwert.to_owned()),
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
        let rohwert = rohwert
            .map(|wert| {
                if wert.trim().eq_ignore_ascii_case("CASH") {
                    wert.trim()
                } else {
                    wert
                }
            })
            .filter(|wert| gueltiger_rohwert(wert));
        if let Some(alt) = alt
            && (alt.zeit > zeit || alt.zeit == zeit && !alt.ist_cash())
        {
            return Ok(alt);
        }
        let format = if rohwert == Some(STKCASH) {
            WERTPAPIERE
        } else {
            KONTOART_FORMAT
        };
        let beleg = format!(
            "{format};{};{zeit};{}\n",
            self.konto(),
            rohwert.unwrap_or_default()
        );
        schreibe_atomar(&self.daten.join(KONTOART_DATEI), beleg.as_bytes())
            .map_err(|_| BereichFehler::Kontobeleg)?;
        Ok(GatewayKontoart {
            zeit,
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
    /// Vor dem ersten Diensttakt und vor jedem Schutzlauf frisch prüfen.
    /// Auch ein noch vorhandener Belegordner sperrt bei verlorenem Marker.
    pub fn ruecksicherung_offen(daten: &std::path::Path) -> Result<bool, BereichFehler> {
        let echt = daten.join("echt");
        super::pfad_pruefen(&echt)?;
        for name in ["ruecksicherung.halt", "ruhend"] {
            match std::fs::symlink_metadata(echt.join(name)) {
                Ok(_) => return Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err(BereichFehler::Halt),
            }
        }
        Ok(false)
    }

    /// Nur ein lesender Abruf, getrennt von jeder Handelsfreigabe.
    pub fn leseautomatik(&self) -> Result<bool, BereichFehler> {
        Ok(self.leseplan()?.unwrap_or(false))
    }

    /// Die Einrichtung unterscheidet einen fehlenden Plan von einem bewussten Stopp.
    pub fn leseplan(&self) -> Result<Option<bool>, BereichFehler> {
        // Auch ein versehentlich zurückkopierter Leseplan bleibt unwirksam.
        if Self::ruecksicherung_offen(&self.basis)? {
            return Ok(Some(false));
        }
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
        if an && Self::ruecksicherung_offen(&self.basis)? {
            return Err(BereichFehler::Halt);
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
