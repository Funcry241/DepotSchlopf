//! Lokale Übergabe an den Handy-Sender. Nur fertige JSON-Dateien gehören zum Versand.
//! Der Sender verschiebt sie nach erfolgreicher Zustellung unter demselben Namen nach gesendet/.

use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};
use depot_kern::{Datum, json::zitiere};
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

const SAMMELDATEI: &str = "ueberlauf.json";
const MAX_OFFEN: usize = 200;

#[derive(Clone, Copy, Debug)]
pub enum Meldebereich {
    Papier,
    Echt,
}

impl Meldebereich {
    fn daten(self, stamm: &Path) -> PathBuf {
        match self {
            Self::Papier => stamm.to_owned(),
            Self::Echt => stamm.join("echt"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Papier => "Papier",
            Self::Echt => "Echt",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abendstand {
    Abgeglichen { kaeufe: usize, verkaeufe: usize },
    AnzahlUnklar,
    AusfuehrungsnachweisFehlt,
    Halt,
}

#[derive(Clone, Copy)]
pub(crate) enum Schutzgrund {
    Kurs,
    Grenzen,
}

impl Schutzgrund {
    pub(crate) fn fuer(beleg: &depot_regelwerk::RegelBeleg) -> Self {
        if beleg.schutzgrenzen_passen() {
            Self::Kurs
        } else {
            Self::Grenzen
        }
    }

    pub(crate) fn hinweis(self) -> &'static str {
        match self {
            Self::Kurs => {
                "Kein verwendbarer aktueller Kurs. Bitte Gateway, Kursversorgung und offene Aufträge prüfen."
            }
            Self::Grenzen => {
                "Die genehmigten Handelsgrenzen weichen von den aktuellen ab. Bitte in DepotSchlopf die Grenzen und offenen Aufträge prüfen."
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Nachricht<'a> {
    Abend(Abendstand),
    Teilfuellung {
        kauf: u64,
        isin: &'a depot_kern::Isin,
        stueck: u64,
    },
    GatewayAnmeldung,
    SchutzUngewiss(Schutzgrund),
    Stau,
}

impl Nachricht<'_> {
    fn art(self) -> &'static str {
        match self {
            Self::Teilfuellung { .. } => "teilfuellung",
            Self::Abend(_) => "abendbericht",
            Self::GatewayAnmeldung => "gateway-anmeldung",
            Self::SchutzUngewiss(_) => "schutz-ungewiss",
            Self::Stau => "aufgabe",
        }
    }

    fn json(self, bereich: Meldebereich, tag: Datum) -> String {
        // Keine Freitexte, Adressen, Konten, Geldbeträge oder Broker-Rohdaten übernehmen.
        let (titel, text, prioritaet) = match self {
            Self::Teilfuellung { isin, stueck, .. } => (
                "Schutz ungewiss",
                format!(
                    "Halt. Schutz für {stueck} Stück {isin} prüfen. Im Papierkonto die offenen Aufträge und den Stopp kontrollieren."
                ),
                "hoch",
            ),
            Self::Abend(Abendstand::Abgeglichen { kaeufe, verkaeufe }) => {
                let kauf = if kaeufe == 1 { "Kauf" } else { "Käufe" };
                let verkauf = if verkaeufe == 1 {
                    "Verkauf"
                } else {
                    "Verkäufe"
                };
                (
                    "Abendbericht",
                    format!("{kaeufe} {kauf}, {verkaeufe} {verkauf}. Abgleich in Ordnung."),
                    "normal",
                )
            }
            Self::Abend(Abendstand::AnzahlUnklar) => (
                "Abendbericht",
                "Abgleich in Ordnung. Anzahl der Käufe und Verkäufe ungeklärt.".into(),
                "normal",
            ),
            Self::Abend(Abendstand::AusfuehrungsnachweisFehlt) => (
                "Abendbericht",
                "Ausführungsnachweis fehlt. Details unter „Heute“ am Rechner.".into(),
                "hoch",
            ),
            Self::Abend(Abendstand::Halt) => (
                "Abendbericht",
                "Halt – Abgleich fehlgeschlagen. Details unter „Heute“ am Rechner.".into(),
                "hoch",
            ),
            Self::SchutzUngewiss(grund) => (
                "Schutz ungewiss",
                format!("Halt. {}", grund.hinweis()),
                "hoch",
            ),
            Self::GatewayAnmeldung => (
                "Gateway-Anmeldung",
                "IB Gateway aus. Am Rechner starten und anmelden.".into(),
                "hoch",
            ),
            Self::Stau => (
                "Handy-Nachrichten stauen sich",
                "Bitte den Handy-Versand am Rechner prüfen.".into(),
                "hoch",
            ),
        };
        let name = bereich.name();
        format!(
            "{{\"art\":\"{}\",\"bereich\":\"{}\",\"datum\":\"{tag}\",\"titel\":{},\"text\":{},\"prioritaet\":\"{prioritaet}\"}}\n",
            self.art(),
            name.to_ascii_lowercase(),
            zitiere(&format!("{name} · {titel}")),
            zitiere(&format!("{name} {tag}: {text}"))
        )
    }
}

/// Der erste belegte Abendstand des Handelstags behält seinen Namen auch nach der Zustellung.
pub fn abendbericht(
    stammdaten: &Path,
    bereich: Meldebereich,
    tag: Datum,
    stand: Abendstand,
) -> io::Result<()> {
    uebergebe(stammdaten, bereich, tag, Nachricht::Abend(stand))
}

/// Nur die Warnung geht ans Handy. Wert und Menge bleiben im lokalen Journal.
pub(crate) fn schutz_ungewiss(
    stammdaten: &Path,
    bereich: Meldebereich,
    tag: Datum,
    grund: Schutzgrund,
) -> io::Result<()> {
    uebergebe(stammdaten, bereich, tag, Nachricht::SchutzUngewiss(grund))
}

/// Ein bestätigter Anmeldebedarf ergibt höchstens eine Bitte je Bereich und Tag.
pub fn gateway_anmeldung(stammdaten: &Path, bereich: Meldebereich, tag: Datum) -> io::Result<()> {
    uebergebe(stammdaten, bereich, tag, Nachricht::GatewayAnmeldung)
}

pub(crate) fn teilfuellung(
    stamm: &Path,
    tag: Datum,
    kauf: u64,
    isin: &depot_kern::Isin,
    stueck: u64,
) -> io::Result<()> {
    uebergebe(
        stamm,
        Meldebereich::Papier,
        tag,
        Nachricht::Teilfuellung { kauf, isin, stueck },
    )
}

fn sicher(pfad: &Path) -> io::Result<()> {
    kein_link_im_pfad(pfad).map_err(|_| io::Error::other("Unsicherer Postausgangspfad"))
}

fn vorhanden(pfad: &Path) -> io::Result<bool> {
    datei_da(pfad).map_err(|_| io::Error::other("Nachricht im Postausgang nicht prüfbar"))
}

fn offene_einzeldateien(ordner: &Path) -> io::Result<usize> {
    let mut anzahl = 0_usize;
    for eintrag in fs::read_dir(ordner)? {
        let eintrag = eintrag?;
        if eintrag.path().extension().is_some_and(|ext| ext == "json")
            && eintrag.file_name() != SAMMELDATEI
            && eintrag.file_type()?.is_file()
        {
            anzahl = anzahl.saturating_add(1);
        }
    }
    Ok(anzahl)
}

/// Sichtbarer Stau im gewählten Bereich. Das Lesen legt keine Dateien an.
pub fn staut_sich(bereichsdaten: &Path) -> io::Result<bool> {
    let ordner = bereichsdaten.join("postausgang");
    sicher(&ordner)?;
    Ok(vorhanden(&ordner.join(SAMMELDATEI))?
        || (vorhanden(&ordner.join("stau.vermerkt"))?
            && offene_einzeldateien(&ordner)? >= MAX_OFFEN.saturating_sub(1)))
}

fn uebergebe(
    stamm: &Path,
    bereich: Meldebereich,
    tag: Datum,
    nachricht: Nachricht<'_>,
) -> io::Result<()> {
    let daten = bereich.daten(stamm);
    // Ein Produzent darf keinen neuen Datenbereich einrichten.
    sicher(&daten)?;
    if !daten.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Datenbereich fehlt",
        ));
    }
    let ordner = daten.join("postausgang");
    let gesendet = ordner.join("gesendet");
    sicher(&gesendet)?;
    fs::create_dir_all(&gesendet)?;
    let sperrpfad = ordner.join("schreiben.lock");
    sicher(&sperrpfad)?;
    let sperre = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(sperrpfad)?;
    // Nur Produzenten sperren. Auf den Sender wartet der Abgleich nie.
    sperre.lock()?;
    let name = match nachricht {
        Nachricht::Teilfuellung { kauf, stueck, .. } => {
            format!("{tag}_teilfuellung_{kauf}_{stueck}.json")
        }
        _ => format!("{tag}_{}.json", nachricht.art()),
    };
    let ziel = ordner.join(&name);
    // Erst offen, dann gesendet: Ein dazwischen verschobener Brief bleibt auffindbar.
    if vorhanden(&ziel)? || vorhanden(&gesendet.join(&name))? {
        return Ok(());
    }

    let vermerk = ordner.join("stau.vermerkt");
    let ueberlauf = ordner.join(SAMMELDATEI);
    if offene_einzeldateien(&ordner)? >= MAX_OFFEN.saturating_sub(1) {
        if !vorhanden(&vermerk)? {
            if !vorhanden(&ueberlauf)? {
                schreibe_atomar(&ueberlauf, Nachricht::Stau.json(bereich, tag).as_bytes())
                    .map_err(io::Error::other)?;
            }
            schreibe_atomar(&vermerk, b"stau\n").map_err(io::Error::other)?;
        }
        // Der belegte Abendbericht bleibt im Journal und wird später erneut angeboten.
        return Ok(());
    }
    if vorhanden(&vermerk)? {
        fs::remove_file(vermerk)?;
    }
    schreibe_atomar(&ziel, nachricht.json(bereich, tag).as_bytes()).map_err(io::Error::other)
}

#[cfg(test)]
pub(crate) mod tests;
