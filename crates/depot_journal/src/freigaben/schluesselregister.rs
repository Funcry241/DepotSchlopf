//! Kontogebundene Schlüssel und Signaturzähler für persönliche Freigaben.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};

use crate::ki_einstellungen::KI_BUDGET_REGISTER_KOPF as KOPF;
use depot_kern::abdruck::sha256_hex;
use ring::digest::{self, SHA256};

use super::{
    hex_text, lies_hex,
    webauthn::{self, MAX_KENNUNG, MAX_RSA_BYTES, Schluessel, Zugang},
};

pub const MAX_DATEI: usize = 1024 * 1024;
const MAX_AKTIV: usize = 2;

/// Auswahl für den Browserdialog. Der Server erkennt die Marke des Schlüssels nicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verfahren {
    Plattform,
    Sicherheitsschluessel,
}

impl Verfahren {
    fn text(self) -> &'static str {
        match self {
            Self::Plattform => "plattform",
            Self::Sicherheitsschluessel => "sicherheitsschluessel",
        }
    }

    fn lesen(text: &str) -> Option<Self> {
        match text {
            "plattform" => Some(Self::Plattform),
            "sicherheitsschluessel" => Some(Self::Sicherheitsschluessel),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct Eintrag {
    verfahren: Verfahren,
    zugang: Zugang<Schluessel>,
    registrierungszaehler: u32,
    aktiv: bool,
}

#[derive(Clone)]
pub struct Schluesselregister {
    konto: String,
    generation: u64,
    eintraege: Vec<Eintrag>,
}

impl fmt::Debug for Schluesselregister {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Schluesselregister")
            .field("generation", &self.generation)
            .field("eintraege", &self.eintraege.len())
            .finish_non_exhaustive()
    }
}

pub struct Nachweis<'a> {
    pub id: &'a [u8],
    pub clientdaten: &'a [u8],
    pub authentifikatordaten: &'a [u8],
    pub signatur: &'a [u8],
}

impl fmt::Debug for Nachweis<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Nachweis").finish_non_exhaustive()
    }
}

impl Nachweis<'_> {
    fn pruefe(&self, challenge: &[u8; 32], zugang: &Zugang<Schluessel>) -> Option<u32> {
        webauthn::bestaetige(
            challenge,
            self.clientdaten,
            self.authentifikatordaten,
            self.signatur,
            self.id,
            zugang,
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Wechsel<'a> {
    Hinzufuegen(Verfahren, &'a Zugang<Schluessel>),
    Ersetzen {
        bisher: &'a [u8],
        verfahren: Verfahren,
        neu: &'a Zugang<Schluessel>,
    },
    Widerrufen(&'a [u8]),
}

impl<'a> Wechsel<'a> {
    fn bisher(self) -> Option<&'a [u8]> {
        match self {
            Self::Ersetzen { bisher, .. } | Self::Widerrufen(bisher) => Some(bisher),
            Self::Hinzufuegen(..) => None,
        }
    }

    fn neu(self) -> Option<(Verfahren, &'a Zugang<Schluessel>)> {
        match self {
            Self::Hinzufuegen(verfahren, neu) | Self::Ersetzen { verfahren, neu, .. } => {
                Some((verfahren, neu))
            }
            Self::Widerrufen(..) => None,
        }
    }
}

#[derive(Debug)]
pub struct WechselChallenges {
    pub bestaetigen: [u8; 32],
    pub neuer_schluessel: Option<[u8; 32]>,
}

fn konto_gueltig(konto: &str) -> bool {
    konto
        .strip_prefix('U')
        .is_some_and(|nr| (1..=20).contains(&nr.len()) && nr.bytes().all(|b| b.is_ascii_digit()))
        || depot_kern::ibkr_papier::kontonummer_gueltig(konto)
}

fn schluesseltext(schluessel: &Schluessel) -> String {
    match schluessel {
        Schluessel::Es256(punkt) => format!("es256;{}", hex_text(punkt)),
        Schluessel::Rs256 { modulus, exponent } => {
            format!("rs256;{};{}", hex_text(modulus), hex_text(exponent))
        }
    }
}

fn zugang_gueltig(zugang: &Zugang<Schluessel>) -> bool {
    (1..=MAX_KENNUNG).contains(&zugang.id.len())
        && match &zugang.schluessel {
            Schluessel::Es256(punkt) => punkt.first() == Some(&4),
            Schluessel::Rs256 { modulus, exponent } => {
                Schluessel::rs256(modulus, exponent).is_some()
            }
        }
}

impl Eintrag {
    fn lesen(zeile: &str) -> Option<Self> {
        let mut felder = zeile.split(';');
        let aktiv = match felder.next()? {
            "aktiv" => true,
            "widerrufen" => false,
            _ => return None,
        };
        let verfahren = Verfahren::lesen(felder.next()?)?;
        let registrierungszaehler = felder.next()?.parse().ok()?;
        let zaehler = felder.next()?.parse().ok()?;
        let id = lies_hex(felder.next()?, MAX_KENNUNG)?;
        let schluessel = match felder.next()? {
            "es256" => Schluessel::Es256(lies_hex(felder.next()?, 65)?.try_into().ok()?),
            "rs256" => Schluessel::rs256(
                &lies_hex(felder.next()?, MAX_RSA_BYTES)?,
                &lies_hex(felder.next()?, 5)?,
            )?,
            _ => return None,
        };
        felder.next().is_none().then_some(Self {
            verfahren,
            zugang: Zugang {
                id,
                schluessel,
                zaehler,
            },
            registrierungszaehler,
            aktiv,
        })
    }
}

impl Schluesselregister {
    /// Für die getrennt abgesicherte Ersteinrichtung oder den geprüften Import eines Altbelegs.
    pub fn ersteinrichtung(
        konto: &str,
        verfahren: Verfahren,
        zugang: Zugang<Schluessel>,
        registrierungszaehler: u32,
    ) -> Option<Self> {
        (konto_gueltig(konto) && zugang_gueltig(&zugang) && zugang.zaehler >= registrierungszaehler)
            .then(|| Self {
                konto: konto.to_owned(),
                generation: 1,
                eintraege: vec![Eintrag {
                    verfahren,
                    zugang,
                    registrierungszaehler,
                    aktiv: true,
                }],
            })
    }

    pub fn lesen(text: &str, konto: &str) -> Option<Self> {
        if text.len() > MAX_DATEI || !konto_gueltig(konto) {
            return None;
        }
        let mut zeilen = text.lines();
        if zeilen.next()? != KOPF || zeilen.next()?.strip_prefix("konto=")? != konto {
            return None;
        }
        let generation: u64 = zeilen.next()?.strip_prefix("generation=")?.parse().ok()?;
        let eintraege = zeilen.map(Eintrag::lesen).collect::<Option<Vec<_>>>()?;
        let mut ids = BTreeSet::new();
        let mut schluessel = BTreeSet::new();
        if generation == 0
            || !(1..=MAX_AKTIV).contains(&eintraege.iter().filter(|e| e.aktiv).count())
            || !eintraege.iter().all(|e| {
                zugang_gueltig(&e.zugang)
                    && e.zugang.zaehler >= e.registrierungszaehler
                    && ids.insert(e.zugang.id.as_slice())
                    && schluessel.insert(schluesseltext(&e.zugang.schluessel))
            })
            || !eintraege.is_sorted_by(|alt, neu| alt.zugang.id < neu.zugang.id)
        {
            return None;
        }
        let register = Self {
            konto: konto.to_owned(),
            generation,
            eintraege,
        };
        (register.als_text() == text).then_some(register)
    }

    pub fn als_text(&self) -> String {
        let mut text = format!(
            "{KOPF}\nkonto={}\ngeneration={}\n",
            self.konto, self.generation
        );
        for e in &self.eintraege {
            let _ = writeln!(
                text,
                "{};{};{};{};{};{}",
                if e.aktiv { "aktiv" } else { "widerrufen" },
                e.verfahren.text(),
                e.registrierungszaehler,
                e.zugang.zaehler,
                hex_text(&e.zugang.id),
                schluesseltext(&e.zugang.schluessel),
            );
        }
        text
    }

    pub fn abdruck(&self) -> String {
        sha256_hex(self.als_text().as_bytes())
    }

    pub fn aktive(&self) -> impl Iterator<Item = (Verfahren, &Zugang<Schluessel>)> {
        self.eintraege
            .iter()
            .filter(|e| e.aktiv)
            .map(|e| (e.verfahren, &e.zugang))
    }

    /// Für einen dauerhaft gültigen Beleg gilt der Zähler bei der Registrierung
    /// als Untergrenze. Ein widerrufener Schlüssel kann keine Wirkung behalten.
    pub fn aktiver_schluessel_fuer_beleg(
        &self,
        konto: &str,
        id: &[u8],
    ) -> Option<Zugang<Schluessel>> {
        if self.konto != konto {
            return None;
        }
        let eintrag = self
            .eintraege
            .iter()
            .find(|e| e.aktiv && e.zugang.id == id)?;
        let mut zugang = eintrag.zugang.clone();
        zugang.zaehler = eintrag.registrierungszaehler;
        Some(zugang)
    }

    /// Auch widerrufene Schlüssel bleiben zur Prüfung früherer Belege lesbar.
    pub fn historisch(&self, id: &[u8]) -> Option<(&Zugang<Schluessel>, u32)> {
        let e = self.eintraege.iter().find(|e| e.zugang.id == id)?;
        Some((&e.zugang, e.registrierungszaehler))
    }

    /// Prüft eine an die Aktion gebundene Einmalanfrage. Der Aufrufer verbraucht sie und
    /// speichert den veränderten Registerstand zusammen mit der Wirkung.
    pub fn bestaetige(&mut self, challenge: &[u8; 32], nachweis: &Nachweis<'_>) -> Option<()> {
        let e = self
            .eintraege
            .iter_mut()
            .find(|e| e.aktiv && e.zugang.id == nachweis.id)?;
        e.zugang.zaehler = nachweis.pruefe(challenge, &e.zugang)?;
        Some(())
    }

    /// Bindet beide Prüfungen an das Register und den vollständigen Schlüsselwechsel.
    pub fn wechsel_challenges(
        &self,
        wechsel: Wechsel<'_>,
        freigebender: &[u8],
        zufall: &[u8; 32],
    ) -> Option<WechselChallenges> {
        if !self.aktive().any(|(_, z)| z.id == freigebender) {
            return None;
        }
        let anzahl = self.aktive().count();
        if let Some(bisher) = wechsel.bisher() {
            if !self.aktive().any(|(_, z)| z.id == bisher) {
                return None;
            }
        } else if anzahl >= MAX_AKTIV {
            return None;
        }
        let neuer_schluessel = if let Some((verfahren, neu)) = wechsel.neu() {
            if !zugang_gueltig(neu)
                || self
                    .eintraege
                    .iter()
                    .any(|e| e.zugang.id == neu.id || e.zugang.schluessel == neu.schluessel)
            {
                return None;
            }
            format!(
                "{};{};{};{}",
                verfahren.text(),
                neu.zaehler,
                hex_text(&neu.id),
                schluesseltext(&neu.schluessel),
            )
        } else if anzahl > 1 {
            String::new()
        } else {
            return None;
        };
        let bezug = format!(
            "{}\nfreigebender={}\nbisher={}\nneu={}\n",
            self.abdruck(),
            hex_text(freigebender),
            wechsel.bisher().map_or_else(String::new, hex_text),
            neuer_schluessel,
        );
        let bestaetigen = challenge(
            b"depotschlopf-e3-schluesselwechsel-v2\0",
            zufall,
            bezug.as_bytes(),
        );
        let neuer_schluessel = wechsel.neu().map(|_| {
            challenge(
                b"depotschlopf-e3-schluesselbesitz-v2\0",
                zufall,
                &bestaetigen,
            )
        });
        Some(WechselChallenges {
            bestaetigen,
            neuer_schluessel,
        })
    }

    /// Übernimmt einen Wechsel erst mit dem Nachweis eines aktiven und gegebenenfalls des neuen Schlüssels.
    pub fn wechsle(
        &mut self,
        wechsel: Wechsel<'_>,
        zufall: &[u8; 32],
        freigabe: &Nachweis<'_>,
        besitz: Option<&Nachweis<'_>>,
    ) -> Option<()> {
        let challenges = self.wechsel_challenges(wechsel, freigabe.id, zufall)?;
        let mut neu = self.clone();
        neu.generation = neu.generation.checked_add(1)?;
        neu.bestaetige(&challenges.bestaetigen, freigabe)?;
        if let Some(bisher) = wechsel.bisher() {
            neu.eintraege
                .iter_mut()
                .find(|e| e.zugang.id == bisher)?
                .aktiv = false;
        }
        match (wechsel.neu(), challenges.neuer_schluessel, besitz) {
            (Some((verfahren, zugang)), Some(challenge), Some(besitz)) => {
                let registrierungszaehler = zugang.zaehler;
                let mut zugang = zugang.clone();
                zugang.zaehler = besitz.pruefe(&challenge, &zugang)?;
                neu.eintraege.push(Eintrag {
                    verfahren,
                    zugang,
                    registrierungszaehler,
                    aktiv: true,
                });
                neu.eintraege
                    .sort_unstable_by(|a, b| a.zugang.id.cmp(&b.zugang.id));
            }
            (None, None, None) => {}
            _ => return None,
        }
        if neu.als_text().len() > MAX_DATEI {
            return None;
        }
        *self = neu;
        Some(())
    }
}

fn challenge(domaene: &[u8], zufall: &[u8; 32], bezug: &[u8]) -> [u8; 32] {
    let mut digest = digest::Context::new(&SHA256);
    digest.update(domaene);
    digest.update(zufall);
    digest.update(bezug);
    let mut bytes = [0; 32];
    bytes.copy_from_slice(digest.finish().as_ref());
    bytes
}

#[cfg(test)]
mod tests;
