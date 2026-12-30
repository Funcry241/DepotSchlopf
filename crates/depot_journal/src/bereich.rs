//! Die lokale Bindung eines IB-Gateway-Kontos an genau einen Depotbereich.
//! Der Papierordner bleibt bestehen. Ein Echtgeldbereich entsteht ausdrücklich und setzt
//! zusätzlich zum eigenen Ordner einen gültigen Umgebungsbeleg voraus.

mod gatewaybeleg;
mod lernbericht;
mod profilwechsel;
pub use gatewaybeleg::{GatewayKontoart, KONTOART_FEHLT, KONTOART_UNLESBAR};

use std::fmt;
use std::fs::{self, OpenOptions};
use std::marker::PhantomData;
use std::path::{Component, Path, PathBuf};

use depot_kern::ibkr_papier::{KONTO_DATEI, kontonummer_gueltig};

use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};

const ECHT_BELEG: &str = "umgebung.txt";

#[derive(Debug, PartialEq, Eq)]
pub enum Papier {}
#[derive(Debug, PartialEq, Eq)]
pub enum Echt {}

/// Ein über seinen lokalen Beleg identifiziertes Konto. Es gibt keine Konvertierung
/// zwischen einem Papier- und einem Echtgeldbereich.
///
/// ```compile_fail,E0308
/// use depot_journal::bereich::{Bereich, Echt, Papier};
/// fn papierpilot(_: &Bereich<Papier>) {}
/// fn verwechslung(echt: &Bereich<Echt>) { papierpilot(echt); }
/// ```
#[derive(PartialEq, Eq)]
pub struct Bereich<T> {
    basis: PathBuf,
    daten: PathBuf,
    konto: String,
    port: u16,
    art: PhantomData<T>,
}

// Auch Diagnoseausgaben sollen keine Kontonummer veröffentlichen.
impl<T> fmt::Debug for Bereich<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bereich")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BereichFehler {
    Kontonummer,
    Kontobeleg,
    FremdesKonto,
    Gateway,
    Programmstand,
    Halt,
    Echtfreigabe,
}

impl fmt::Display for BereichFehler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Kontonummer => "Die Kontonummer passt nicht zum Bereich.",
            Self::Kontobeleg => "Der lokale Kontobeleg fehlt, ist ungültig oder nicht lesbar.",
            Self::FremdesKonto => "Der Bereich ist bereits für ein anderes Konto eingerichtet.",
            Self::Gateway => "Gateway-Port oder angemeldetes Konto passt nicht zum Bereich.",
            Self::Programmstand => "Der laufende Programmstand stimmt nicht mit dem geprüften und aktiven Stand überein.",
            Self::Halt => "Der Bereich oder der gesamte Dienst ist angehalten.",
            Self::Echtfreigabe => "Für Echtgeldaufträge fehlt die persönliche Freigabe.",
        })
    }
}

impl std::error::Error for BereichFehler {}

impl<T> Bereich<T> {
    fn neu(basis: &Path, daten: PathBuf, konto: String, port: u16) -> Self {
        Self {
            basis: basis.to_owned(),
            daten,
            konto,
            port,
            art: PhantomData,
        }
    }

    pub(crate) fn basis(&self) -> &Path {
        &self.basis
    }

    pub fn daten(&self) -> &Path {
        &self.daten
    }

    pub fn konto(&self) -> &str {
        &self.konto
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    fn versandbedingungen(&self, port: u16, konto: &str, baum: &str) -> Result<(), BereichFehler> {
        if self.port != port || self.konto != konto {
            return Err(BereichFehler::Gateway);
        }
        crate::bereichshalt::pruefe(&self.basis, &self.daten).map_err(|_| BereichFehler::Halt)?;
        let aktiv = crate::programmbeleg::aktiver_stand(&self.basis)
            .map_err(|_| BereichFehler::Programmstand)?;
        if aktiv.baum != baum {
            return Err(BereichFehler::Programmstand);
        }
        let geprueft = lies(&self.basis.join("geprueft.txt"))
            .ok()
            .flatten()
            .ok_or(BereichFehler::Programmstand)?;
        if geprueft
            .lines()
            .any(|z| z.strip_prefix("geprueft-v1;") == Some(baum))
        {
            Ok(())
        } else {
            Err(BereichFehler::Programmstand)
        }
    }
}

impl Bereich<Papier> {
    /// Lädt die bisherige Papierkonto-Konfiguration am bisherigen Ort.
    pub fn laden(daten: &Path) -> Result<Self, BereichFehler> {
        let text = lies(&daten.join(KONTO_DATEI))?.ok_or(BereichFehler::Kontobeleg)?;
        let konto = text.trim();
        if !kontonummer_gueltig(konto) {
            return Err(BereichFehler::Kontonummer);
        }
        Ok(Self::neu(daten, daten.to_owned(), konto.to_owned(), 4002))
    }

    /// Speichert die Papierkonto-Einrichtung. Eine Kontoumstellung während einer
    /// Verwechslung verlangt anschließend wieder beide Identitätsbelege.
    pub fn einrichten(daten: &Path, konto: &str) -> Result<(), BereichFehler> {
        if !kontonummer_gueltig(konto) {
            return Err(BereichFehler::Kontonummer);
        }
        let _halt = crate::bereichshalt::sperren(daten).map_err(|_| BereichFehler::Kontobeleg)?;
        let ziel = daten.join(KONTO_DATEI);
        pfad_pruefen(&ziel)?;
        datei_da(&ziel).map_err(|_| BereichFehler::Kontobeleg)?;
        let alt = match fs::read_to_string(&ziel) {
            Ok(text) => Some(text),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
                ) =>
            {
                None
            }
            Err(_) => return Err(BereichFehler::Kontobeleg),
        };
        if alt.is_none_or(|alt| alt.trim() != konto) {
            crate::bereichshalt::vor_kontowechsel(daten, false)
                .map_err(|_| BereichFehler::Kontobeleg)?;
            crate::ibkr_kontobestaetigung::vor_kontowechsel(daten)
                .map_err(|_| BereichFehler::Kontobeleg)?;
            schreibe_atomar(&ziel, format!("{konto}\n").as_bytes())
                .map_err(|_| BereichFehler::Kontobeleg)?;
        }
        Ok(())
    }

    /// Prüft den aktuellen Kontobeleg und die tatsächlichen Verbindungsdaten unmittelbar
    /// vor dem Senden. Der Aufrufer ermittelt den Baum aus dem laufenden Programm.
    pub fn pruefe_versand(&self, port: u16, konto: &str, baum: &str) -> Result<(), BereichFehler> {
        if Self::laden(&self.basis)?.konto != self.konto {
            return Err(BereichFehler::Kontobeleg);
        }
        self.versandbedingungen(port, konto, baum)
    }
}

pub(super) fn echtkonto_gueltig(konto: &str) -> bool {
    konto
        .strip_prefix('U')
        .is_some_and(|nr| (1..=20).contains(&nr.len()) && nr.bytes().all(|b| b.is_ascii_digit()))
}

fn pfad_pruefen(pfad: &Path) -> Result<(), BereichFehler> {
    if pfad.components().any(|teil| teil == Component::ParentDir) {
        return Err(BereichFehler::Kontobeleg);
    }
    kein_link_im_pfad(pfad).map_err(|_| BereichFehler::Kontobeleg)
}

fn lies(pfad: &Path) -> Result<Option<String>, BereichFehler> {
    pfad_pruefen(pfad)?;
    if !datei_da(pfad).map_err(|_| BereichFehler::Kontobeleg)? {
        return Ok(None);
    }
    fs::read_to_string(pfad)
        .map(Some)
        .map_err(|_| BereichFehler::Kontobeleg)
}

fn einrichtung_sperren(ordner: &Path) -> Result<fs::File, BereichFehler> {
    let pfad = ordner.join("einrichtung.lock");
    pfad_pruefen(&pfad)?;
    datei_da(&pfad).map_err(|_| BereichFehler::Kontobeleg)?;
    let sperre = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(pfad)
        .map_err(|_| BereichFehler::Kontobeleg)?;
    sperre.lock().map_err(|_| BereichFehler::Kontobeleg)?;
    Ok(sperre)
}

impl Bereich<Echt> {
    pub(crate) fn pruefe_kontosperre(&self) -> Result<(), BereichFehler> {
        if Self::laden(&self.basis)?.as_ref() != Some(self) {
            return Err(BereichFehler::Kontobeleg);
        }
        crate::bereichshalt::pruefe(&self.basis, &self.daten).map_err(|_| BereichFehler::Halt)
    }

    /// Ob noch ein eindeutiger Rohwert aus einem abgeschlossenen Abruf fehlt.
    pub fn kontoart_ungelesen(&self) -> Result<bool, BereichFehler> {
        Ok(self
            .letzte_gatewaykontoart()?
            .is_none_or(|beleg| beleg.rohwert.is_none()))
    }

    /// Liest zwei vollständige Zeilen aus daten/echt/umgebung.txt: `echt` und das U-Konto.
    /// Allein das Vorhandensein eines Verzeichnisses richtet keinen Echtgeldbereich ein.
    pub fn laden(daten: &Path) -> Result<Option<Self>, BereichFehler> {
        let echt = daten.join("echt");
        let Some(text) = lies(&echt.join(ECHT_BELEG))? else {
            return Ok(None);
        };
        let mut zeilen = text.lines();
        if zeilen.next() != Some("echt") {
            return Err(BereichFehler::Kontobeleg);
        }
        let konto = zeilen
            .next()
            .filter(|k| echtkonto_gueltig(k))
            .ok_or(BereichFehler::Kontobeleg)?;
        if zeilen.next().is_some() {
            return Err(BereichFehler::Kontobeleg);
        }
        Ok(Some(Self::neu(daten, echt, konto.to_owned(), 4001)))
    }

    /// Erstellt den lokalen Beleg. Eine Wiederholung mit demselben Konto ist idempotent.
    /// Ein bestehender Beleg für ein anderes Konto oder ein ungültiger Beleg bleibt erhalten.
    pub fn einrichten(daten: &Path, konto: &str) -> Result<Self, BereichFehler> {
        if !echtkonto_gueltig(konto) {
            return Err(BereichFehler::Kontonummer);
        }
        // Eine gleichzeitige Aufhebung des gemeinsamen Halts muss alle zu diesem
        // Zeitpunkt eingerichteten Echtgeldbereiche sicher unter E3 verriegeln.
        let _halt = crate::bereichshalt::sperren(daten).map_err(|_| BereichFehler::Kontobeleg)?;
        let ordner = daten.join("echt");
        pfad_pruefen(&ordner)?;
        fs::create_dir_all(&ordner).map_err(|_| BereichFehler::Kontobeleg)?;
        let _sperre = einrichtung_sperren(&ordner)?;
        match Self::laden(daten)? {
            Some(alt) if alt.konto == konto => Ok(alt),
            Some(_) => Err(BereichFehler::FremdesKonto),
            None => {
                // Vor dem Schreiben: selbst bei einem Abbruch zwischen Umgebungsbeleg
                // und Rückmeldung darf das neue Konto bei der Freigabe nicht fehlen.
                crate::bereichshalt::vor_kontowechsel(daten, true)
                    .map_err(|_| BereichFehler::Kontobeleg)?;
                let text = format!("echt\n{konto}\n");
                schreibe_atomar(&ordner.join(ECHT_BELEG), text.as_bytes())
                    .map_err(|_| BereichFehler::Kontobeleg)?;
                Ok(Self::neu(daten, ordner, konto.to_owned(), 4001))
            }
        }
    }

    /// E3 muss später eine persönliche, an die einzelne Aktion gebundene Freigabe belegen.
    /// E1 allein erteilt keine Versandberechtigung für Echtgeld.
    pub fn pruefe_versand(&self, port: u16, konto: &str, baum: &str) -> Result<(), BereichFehler> {
        if Self::laden(&self.basis)?.is_none_or(|aktuell| aktuell.konto != self.konto) {
            return Err(BereichFehler::Kontobeleg);
        }
        self.versandbedingungen(port, konto, baum)?;
        Err(BereichFehler::Echtfreigabe)
    }
}

/// Bleibt bis zur Übergabe an den Broker im Besitz der Auftragsstelle.
/// Ein erfolgreicher Stopp und die Übergabe haben damit eine eindeutige Reihenfolge.
#[must_use]
#[derive(Debug)]
pub struct Versandschutz {
    _einrichtung: fs::File,
    _bereich: fs::File,
    _gemeinsam: fs::File,
}

impl Bereich<Echt> {
    pub fn handelsgeneration(&self) -> Option<String> {
        if self.leseautomatik() != Ok(true) {
            return None;
        }
        crate::freigaben::abnahme::schalter(self)
    }

    /// Die Reihenfolge entspricht der Kontoeinrichtung. Erst nach dem zweiten
    /// Saldenabruf sperren, vor dem Warten auf die Brokerantwort wieder freigeben.
    pub fn versandschutz(&self, generation: &str) -> Result<Versandschutz, BereichFehler> {
        let gemeinsam =
            crate::bereichshalt::sperren(&self.basis).map_err(|_| BereichFehler::Halt)?;
        let bereich = crate::bereichshalt::sperren(&self.daten).map_err(|_| BereichFehler::Halt)?;
        let einrichtung = einrichtung_sperren(&self.daten)?;
        self.pruefe_kontosperre()?;
        if self.handelsgeneration().as_deref() != Some(generation) {
            return Err(BereichFehler::Echtfreigabe);
        }
        Ok(Versandschutz {
            _einrichtung: einrichtung,
            _bereich: bereich,
            _gemeinsam: gemeinsam,
        })
    }

    /// Nur zur Risikominderung einer bereits gebundenen Order. Ein Halt
    /// darf die Schutzaktion nicht selbst sperren. Keine Versandfreigabe.
    pub fn pruefe_schutzlauf(&self) -> Result<(), BereichFehler> {
        crate::programmbeleg::laufender_auftragsbaum(&self.basis)
            .map_err(|_| BereichFehler::Programmstand)?;
        if Self::laden(&self.basis)?.as_ref() != Some(self)
            || self.port() != 4001
            || !self.leseautomatik()?
            || crate::bereichshalt::ist_kontoverwechslung(&self.basis)
                .map_err(|_| BereichFehler::Halt)?
        {
            return Err(BereichFehler::Echtfreigabe);
        }
        Ok(())
    }

    /// Nur die aktive Auftragsstelle darf mit gültigem Eigentümerbeleg senden.
    pub fn pruefe_echtlauf(
        &self,
        stand: crate::freigaben::erstfreigabe::Stand<'_>,
        jetzt: depot_kern::Zeitpunkt,
    ) -> Result<(), BereichFehler> {
        let baum = crate::programmbeleg::laufender_auftragsbaum(&self.basis)
            .map_err(|_| BereichFehler::Programmstand)?;
        self.versandbedingungen(4001, self.konto(), &baum)?;
        self.pruefe_kontosperre()?;
        let aktiv = crate::programmbeleg::aktiver_stand(&self.basis)
            .map_err(|_| BereichFehler::Programmstand)?;
        if Self::laden(&self.basis)?.as_ref() != Some(self)
            || !self.leseautomatik()?
            || aktiv.baum != baum
            || depot_kern::abdruck::sha256_hex(aktiv.als_text().as_bytes()) != stand.build
            || !stand.geld.is_some_and(|geld| {
                aktiv.geldabdruck(stand.commit).as_deref() == Some(geld.abdruck)
            })
            || depot_kern::messlatte::ibkr::echtprofil(stand.betrag).is_none()
            || !crate::freigaben::erstfreigabe::pruefe_gespeichert(&self.basis, stand, jetzt)
        {
            return Err(BereichFehler::Echtfreigabe);
        }
        Ok(())
    }
}
