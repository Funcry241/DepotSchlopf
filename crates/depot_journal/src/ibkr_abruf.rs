//! Lokaler Anzeigestand des lesenden IBKR-Papierabrufs. Kein Buchungsbeleg.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use depot_kern::ibkr_papier::kontonummer_gueltig;
use depot_kern::{Cent, Zeitpunkt};

/// Prozessausgang des Papierabrufs nach belegter Verbindungsverweigerung.
pub const EXIT_PORT_VERWEIGERT: u8 = 21;

/// Automatischer Papierabgleich ohne Gateway-Verbindung vor dem Journalbeginn.
pub const EXIT_WIEDERANLAUF_GATEWAY: u8 = 22;

const FORMAT: &str = "ibkr-abruf-v1";

/// Der Prozess- und Portbeleg beziehen sich auf denselben abgeschlossenen Abruf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gatewayfehler {
    PortVerweigert(Zeitpunkt),
    Geschlossen(Zeitpunkt),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Abrufstand {
    pub erfolg: Option<(Zeitpunkt, Cent)>,
    pub fehlgeschlagen: bool,
    pub gatewayfehler: Option<Gatewayfehler>,
}

fn pfad(wurzel: &Path, konto: &str) -> io::Result<PathBuf> {
    if !kontonummer_gueltig(konto) {
        return Err(io::Error::from(ErrorKind::InvalidInput));
    }
    let pfad = wurzel
        .join("daten/ibkr-papier")
        .join(konto)
        .join("abrufstand.txt");
    crate::datei::kein_link_im_pfad(&pfad).map_err(|_| io::Error::from(ErrorKind::InvalidInput))?;
    Ok(pfad)
}

impl Abrufstand {
    fn aus_text(text: &str) -> Option<Self> {
        let mut felder = text.strip_suffix('\n')?.split(';');
        let format = felder.next()?;
        let status = felder.next()?;
        let zeit = felder.next()?;
        let betrag = felder.next()?;
        let (fehlgeschlagen, gatewayfehler) = match (format, status) {
            (FORMAT, "ok") => (false, None),
            (FORMAT, "fehler") => (true, None),
            ("ibkr-abruf-v2", "geschlossen") => (
                true,
                Some(Gatewayfehler::Geschlossen(Zeitpunkt::lies(felder.next()?)?)),
            ),
            ("ibkr-abruf-v2", "port-verweigert") => (
                true,
                Some(Gatewayfehler::PortVerweigert(Zeitpunkt::lies(
                    felder.next()?,
                )?)),
            ),
            _ => return None,
        };
        if felder.next().is_some() {
            return None;
        }
        let erfolg = if fehlgeschlagen && zeit.is_empty() && betrag.is_empty() {
            None
        } else {
            Some((Zeitpunkt::lies(zeit)?, Cent(betrag.parse().ok()?)))
        };
        Some(Self {
            erfolg,
            fehlgeschlagen,
            gatewayfehler,
        })
    }

    fn als_text(self) -> String {
        if let Some(fehler) = self.gatewayfehler {
            let (art, zeit) = match fehler {
                Gatewayfehler::PortVerweigert(zeit) => ("port-verweigert", zeit),
                Gatewayfehler::Geschlossen(zeit) => ("geschlossen", zeit),
            };
            let stand = self
                .erfolg
                .map_or_else(|| ";".into(), |(am, wert)| format!("{am};{}", wert.0));
            return format!("ibkr-abruf-v2;{art};{stand};{zeit}\n");
        }
        let status = if self.fehlgeschlagen { "fehler" } else { "ok" };
        match self.erfolg {
            Some((zeit, betrag)) => format!("{FORMAT};{status};{zeit};{}\n", betrag.0),
            None => format!("{FORMAT};{status};;\n"),
        }
    }
}

/// Liest den letzten Stand des angegebenen Papierkontos.
///
/// # Errors
/// Kontonummer ungültig oder vorhandener Stand unlesbar.
pub fn lesen(wurzel: &Path, konto: &str) -> io::Result<Option<Abrufstand>> {
    let pfad = pfad(wurzel, konto)?;
    regulaer_oder_fehlend(&pfad)?;
    match fs::read_to_string(pfad) {
        Ok(text) => Abrufstand::aus_text(&text)
            .map(Some)
            .ok_or_else(|| io::Error::from(ErrorKind::InvalidData)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn regulaer_oder_fehlend(pfad: &Path) -> io::Result<()> {
    crate::datei::datei_da(pfad)
        .map(|_| ())
        .map_err(|_| io::Error::from(ErrorKind::InvalidData))
}

/// Hält einen abgeschlossenen Versuch fest. Ein Fehlschlag bewahrt den letzten Erfolg.
///
/// # Errors
/// Kontonummer ungültig, lokale Sperre belegt oder Stand nicht speicherbar.
pub fn vermerken(wurzel: &Path, konto: &str, abruf: Option<(Zeitpunkt, Cent)>) -> io::Result<()> {
    vermerke(wurzel, konto, abruf, None)
}

/// Meldet ausschließlich eine abgelehnte erste Verbindung zum lokalen Papierport.
///
/// # Errors
/// Kontonummer ungültig, lokale Sperre belegt oder Stand nicht speicherbar.
pub fn port_verweigert(wurzel: &Path, konto: &str, zeit: Zeitpunkt) -> io::Result<()> {
    vermerke(
        wurzel,
        konto,
        None,
        Some(Gatewayfehler::PortVerweigert(zeit)),
    )
}

/// Vermerkt das am Windows-Rechner nachgewiesene Fehlen des Papier-Gateways.
///
/// # Errors
/// Kontonummer ungültig, lokale Sperre belegt oder Stand nicht speicherbar.
pub fn gateway_geschlossen(wurzel: &Path, konto: &str, zeit: Zeitpunkt) -> io::Result<()> {
    vermerke(wurzel, konto, None, Some(Gatewayfehler::Geschlossen(zeit)))
}

fn vermerke(
    wurzel: &Path,
    konto: &str,
    abruf: Option<(Zeitpunkt, Cent)>,
    gatewayfehler: Option<Gatewayfehler>,
) -> io::Result<()> {
    let ziel = pfad(wurzel, konto)?;
    let ordner = ziel
        .parent()
        .ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?;
    fs::create_dir_all(ordner)?;
    let sperrpfad = ziel.with_extension("lock");
    regulaer_oder_fehlend(&sperrpfad)?;
    let sperre = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(sperrpfad)?;
    sperre.try_lock().map_err(io::Error::from)?;
    let ergebnis = vermerken_gesperrt(wurzel, konto, abruf, gatewayfehler, &ziel);
    // Ein gleichzeitig gestarteter Kindprozess kann die Datei bis zum exec erben.
    let _ = sperre.unlock();
    ergebnis
}

fn vermerken_gesperrt(
    wurzel: &Path,
    konto: &str,
    abruf: Option<(Zeitpunkt, Cent)>,
    gatewayfehler: Option<Gatewayfehler>,
    ziel: &Path,
) -> io::Result<()> {
    let erfolg = if let Some(neu) = abruf {
        Some(neu)
    } else {
        let alt = lesen(wurzel, konto)?;
        if let Some(Gatewayfehler::Geschlossen(zeit)) = gatewayfehler
            && alt.and_then(|stand| stand.gatewayfehler)
                != Some(Gatewayfehler::PortVerweigert(zeit))
        {
            return Err(io::Error::other(
                "Der Papierabruf hat sich inzwischen geändert.",
            ));
        }
        alt.and_then(|alt| alt.erfolg)
    };
    let text = Abrufstand {
        erfolg,
        fehlgeschlagen: abruf.is_none(),
        gatewayfehler,
    }
    .als_text();
    let neben = ziel.with_extension("neu");
    match fs::remove_file(&neben) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut datei = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&neben)?;
    datei.write_all(text.as_bytes())?;
    datei.sync_all()?;
    drop(datei);
    crate::dateiersatz::ersetze(&neben, ziel)
}
