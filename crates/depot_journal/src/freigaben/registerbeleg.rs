//! Prüfbeleg für einen signierten Übergang des Budget-Schlüsselregisters.
//! Auf Kennung, Aktion und Zufall folgen längengebundene Felder. Der erste
//! Registertext ist die signierte Grundlage, der zweite liegt im Budgetartikel.

use std::collections::BTreeSet;

use crate::jahresrahmen::{Jahresrahmen, JahresrahmenBeleg, JahresrahmenBezug};
use crate::ki_einstellungen::{KiBudgetPaket, KiKontobereich};
use depot_kern::{Cent, abdruck::sha256_hex};
use ring::digest::{self, SHA256};

use super::beleg;
use crate::freigaben::{
    hex_text, lies_hex,
    schluesselregister::{Nachweis, Schluesselregister, Verfahren, Wechsel},
    webauthn::{MAX_KENNUNG, MAX_RSA_BYTES, Schluessel, Zugang},
};

const KOPF: &[u8] = b"ki-budget-registerbeleg-v2\0";
const MAX_REGISTER: usize = 64 * 1_024;
const MAX_BELEG: usize = MAX_REGISTER + 32 * 1_024;
// Zwei aktive Kennungen können im Wechselauftrag zusätzlich als Freigebender
// und als bisheriger Schlüssel vorkommen.
const MAX_AUFGABE: usize = 12 * 1_024;
const MAX_NEUER_SCHLUESSEL: usize = 8 * 1_024;
const MAX_CLIENTDATEN: usize = 2_048;
const MAX_AUTHENTIFIKATORDATEN: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Art {
    Budget,
    Jahresrahmen,
    Hinzufuegen,
    Ersetzen,
    Widerrufen,
}

impl Art {
    fn aktion(self) -> &'static str {
        match self {
            Self::Budget => "aktion=ki-budget-v2",
            Self::Jahresrahmen => "aktion=jahresrahmen-v1",
            Self::Hinzufuegen | Self::Ersetzen | Self::Widerrufen => {
                "aktion=ki-budget-schluesselwechsel-v2"
            }
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Budget => b'B',
            Self::Jahresrahmen => b'J',
            Self::Hinzufuegen => b'H',
            Self::Ersetzen => b'E',
            Self::Widerrufen => b'W',
        }
    }

    fn lesen(code: u8) -> Option<Self> {
        match code {
            b'B' => Some(Self::Budget),
            b'J' => Some(Self::Jahresrahmen),
            b'H' => Some(Self::Hinzufuegen),
            b'E' => Some(Self::Ersetzen),
            b'W' => Some(Self::Widerrufen),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Auftrag<'a> {
    pub konto: &'a str,
    pub paket: KiBudgetPaket,
    pub aufgabe: &'a str,
    pub zufall: &'a [u8; 32],
}

impl std::fmt::Debug for Auftrag<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auftrag").finish_non_exhaustive()
    }
}

pub fn zaehlerliste(register: &Schluesselregister) -> String {
    register
        .aktive()
        .map(|(_, zugang)| format!("{}:{}", hex_text(&zugang.id), zugang.zaehler))
        .collect::<Vec<_>>()
        .join(",")
}

impl Auftrag<'_> {
    fn pruefe(&self, vorher: &Schluesselregister, art: Art) -> Option<()> {
        if self.aufgabe.len() > MAX_AUFGABE
            || !self
                .aufgabe
                .bytes()
                .all(|byte| matches!(byte, b'\n' | b' '..=b'~'))
        {
            return None;
        }
        let mut zeilen = self.aufgabe.strip_suffix('\n')?.split('\n');
        if zeilen.next()? != art.aktion()
            || zeilen.next()? != format!("konto={}", self.konto)
            || zeilen.next_back()? != format!("neu={}", beleg::betragsfolge(self.paket))
        {
            return None;
        }
        let mut gesehen = BTreeSet::from(["aktion", "konto", "neu"]);
        for zeile in zeilen {
            let (feld, wert) = zeile.split_once('=')?;
            if feld.is_empty() || !gesehen.insert(feld) {
                return None;
            }
            match feld {
                "register" if wert != vorher.abdruck() => return None,
                "zaehler" if wert != zaehlerliste(vorher) => return None,
                _ => {}
            }
        }
        (gesehen.contains("register") && gesehen.contains("zaehler")).then_some(())
    }
}

fn feld_schreiben(ziel: &mut Vec<u8>, daten: &[u8], max: usize) -> Option<()> {
    if daten.is_empty() || daten.len() > max {
        return None;
    }
    ziel.extend_from_slice(&u32::try_from(daten.len()).ok()?.to_be_bytes());
    ziel.extend_from_slice(daten);
    Some(())
}

fn nachweis_schreiben(ziel: &mut Vec<u8>, nachweis: &Nachweis<'_>) -> Option<()> {
    feld_schreiben(ziel, nachweis.id, MAX_KENNUNG)?;
    feld_schreiben(ziel, nachweis.clientdaten, MAX_CLIENTDATEN)?;
    feld_schreiben(
        ziel,
        nachweis.authentifikatordaten,
        MAX_AUTHENTIFIKATORDATEN,
    )?;
    feld_schreiben(ziel, nachweis.signatur, MAX_RSA_BYTES)
}

struct Felder<'a>(&'a [u8]);

impl<'a> Felder<'a> {
    fn feld(&mut self, max: usize) -> Option<&'a [u8]> {
        let (laenge, rest) = self.0.split_first_chunk::<4>()?;
        let laenge = usize::try_from(u32::from_be_bytes(*laenge)).ok()?;
        if laenge == 0 || laenge > max {
            return None;
        }
        let (feld, rest) = rest.split_at_checked(laenge)?;
        self.0 = rest;
        Some(feld)
    }

    fn text(&mut self, max: usize) -> Option<&'a str> {
        std::str::from_utf8(self.feld(max)?).ok()
    }

    fn nachweis(&mut self) -> Option<Nachweis<'a>> {
        Some(Nachweis {
            id: self.feld(MAX_KENNUNG)?,
            clientdaten: self.feld(MAX_CLIENTDATEN)?,
            authentifikatordaten: self.feld(MAX_AUTHENTIFIKATORDATEN)?,
            signatur: self.feld(MAX_RSA_BYTES)?,
        })
    }
}

fn beginne(
    vorher: &Schluesselregister,
    auftrag: &Auftrag<'_>,
    art: Art,
    freigabe: &Nachweis<'_>,
) -> Option<(Schluesselregister, Vec<u8>)> {
    auftrag.pruefe(vorher, art)?;
    beginne_beleg(
        vorher,
        auftrag.konto,
        auftrag.aufgabe,
        auftrag.zufall,
        art,
        freigabe,
    )
}

fn beginne_beleg(
    vorher: &Schluesselregister,
    konto: &str,
    aufgabe: &str,
    zufall: &[u8; 32],
    art: Art,
    freigabe: &Nachweis<'_>,
) -> Option<(Schluesselregister, Vec<u8>)> {
    let vorher_text = vorher.als_text();
    if vorher_text.len() > MAX_REGISTER {
        return None;
    }
    let kanonisch = Schluesselregister::lesen(&vorher_text, konto)?;
    let mut beleg = KOPF.to_vec();
    beleg.push(art.code());
    beleg.extend_from_slice(zufall);
    feld_schreiben(&mut beleg, vorher_text.as_bytes(), MAX_REGISTER)?;
    feld_schreiben(&mut beleg, aufgabe.as_bytes(), MAX_AUFGABE)?;
    nachweis_schreiben(&mut beleg, freigabe)?;
    Some((kanonisch, beleg))
}

fn fertig(register: Schluesselregister, beleg: &[u8]) -> Option<(Schluesselregister, String)> {
    (beleg.len() <= MAX_BELEG && register.als_text().len() <= MAX_REGISTER)
        .then(|| (register, hex_text(beleg)))
}

pub fn budget(
    vorher: &Schluesselregister,
    konto: &str,
    paket: KiBudgetPaket,
    aufgabe: &str,
    zufall: &[u8; 32],
    nachweis: &Nachweis<'_>,
) -> Option<(Schluesselregister, String)> {
    let auftrag = Auftrag {
        konto,
        paket,
        aufgabe,
        zufall,
    };
    let (mut register, beleg) = beginne(vorher, &auftrag, Art::Budget, nachweis)?;
    register.bestaetige(&beleg::challenge(aufgabe.as_bytes(), zufall), nachweis)?;
    fertig(register, &beleg)
}

#[derive(Clone, Copy)]
pub struct Jahresauftrag<'a> {
    pub bezug: JahresrahmenBezug<'a>,
    pub alt: Jahresrahmen,
    pub neu: Jahresrahmen,
    pub kapital: Cent,
    pub erwartet: &'a str,
    pub register_erwartet: &'a str,
    pub register_konto: &'a str,
}

impl std::fmt::Debug for Jahresauftrag<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Jahresauftrag")
            .field("bezug", &self.bezug)
            .finish_non_exhaustive()
    }
}

pub fn jahresaufgabe(
    auftrag: Jahresauftrag<'_>,
    register: &Schluesselregister,
    kontext: &str,
    kennung: &[u8],
) -> String {
    let bereich = match auftrag.bezug.bereich {
        KiKontobereich::Papier => "papier",
        KiKontobereich::Echt => "echt",
    };
    let werte = |r: Jahresrahmen| format!("{};{};{}", r.orders, r.gebuehren.0, r.gesamtkosten.0);
    let kontobindung = sha256_hex(auftrag.bezug.konto.as_bytes());
    let kontoende = auftrag
        .bezug
        .konto
        .get(auftrag.bezug.konto.len().saturating_sub(4)..)
        .unwrap_or_default();
    format!(
        "{}\nkontext={kontext}\nkonto={}\nbereich={bereich}\nkontomaske=...{kontoende}\nkontobindung={kontobindung}\njahr={}\nvorher={}\nregister_vorher={}\nalt={}\nneu={}\nkapital={}\nregister={}\nzaehler={}\nfreigabe={}\n",
        Art::Jahresrahmen.aktion(),
        auftrag.register_konto,
        auftrag.bezug.jahr,
        auftrag.erwartet,
        auftrag.register_erwartet,
        werte(auftrag.alt),
        werte(auftrag.neu),
        auftrag.kapital.0,
        register.abdruck(),
        zaehlerliste(register),
        hex_text(kennung),
    )
}

pub fn jahreschallenge(aufgabe: &str, zufall: &[u8; 32]) -> [u8; 32] {
    let mut d = digest::Context::new(&SHA256);
    d.update(b"depotschlopf-hello-jahresrahmen-v1\0");
    d.update(zufall);
    d.update(aufgabe.as_bytes());
    let mut hash = [0; 32];
    hash.copy_from_slice(d.finish().as_ref());
    hash
}

fn jahresbestaetigung(
    register: &mut Schluesselregister,
    aufgabe: &str,
    zufall: &[u8; 32],
    nachweis: &Nachweis<'_>,
) -> Option<()> {
    register
        .aktive()
        .any(|(verfahren, zugang)| {
            verfahren == Verfahren::Sicherheitsschluessel && zugang.id == nachweis.id
        })
        .then_some(())?;
    register.bestaetige(&jahreschallenge(aufgabe, zufall), nachweis)?;
    Some(())
}

pub fn jahresrahmen(
    vorher: &Schluesselregister,
    konto: &str,
    aufgabe: &str,
    zufall: &[u8; 32],
    nachweis: &Nachweis<'_>,
) -> Option<(Schluesselregister, String)> {
    let (mut register, beleg) =
        beginne_beleg(vorher, konto, aufgabe, zufall, Art::Jahresrahmen, nachweis)?;
    jahresbestaetigung(&mut register, aufgabe, zufall, nachweis)?;
    fertig(register, &beleg)
}

pub fn jahresrahmen_lesen(beleg: &JahresrahmenBeleg) -> Option<Schluesselregister> {
    let bytes = lies_hex(&beleg.beleg, MAX_BELEG)?;
    let (&art, rest) = bytes.strip_prefix(KOPF)?.split_first()?;
    if Art::lesen(art)? != Art::Jahresrahmen || beleg.register.len() > MAX_REGISTER {
        return None;
    }
    let (zufall, felder) = rest.split_first_chunk::<32>()?;
    let mut felder = Felder(felder);
    let mut register =
        Schluesselregister::lesen(felder.text(MAX_REGISTER)?, &beleg.register_konto)?;
    let aufgabe = felder.text(MAX_AUFGABE)?;
    let kontext = aufgabe.lines().nth(1)?.strip_prefix("kontext=")?;
    if kontext.len() != 64
        || !kontext
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        return None;
    }
    let nachweis = felder.nachweis()?;
    let erwartet = jahresaufgabe(
        Jahresauftrag {
            bezug: JahresrahmenBezug {
                bereich: beleg.bereich,
                konto: &beleg.konto,
                jahr: beleg.jahr,
            },
            alt: beleg.alt,
            neu: beleg.neu,
            kapital: beleg.kapital,
            erwartet: &beleg.erwartet,
            register_erwartet: &beleg.register_erwartet,
            register_konto: &beleg.register_konto,
        },
        &register,
        kontext,
        nachweis.id,
    );
    if aufgabe != erwartet || !felder.0.is_empty() {
        return None;
    }
    jahresbestaetigung(&mut register, aufgabe, zufall, &nachweis)?;
    (register.als_text() == beleg.register).then_some(register)
}

pub fn wechsel_zufall(aufgabe: &str, zufall: &[u8; 32]) -> [u8; 32] {
    let mut digest = digest::Context::new(&SHA256);
    digest.update(b"depotschlopf-ki-budget-registerwechsel-v2\0");
    digest.update(zufall);
    digest.update(aufgabe.as_bytes());
    let mut ergebnis = [0; 32];
    ergebnis.copy_from_slice(digest.finish().as_ref());
    ergebnis
}

fn neuer_schluessel(
    konto: &str,
    verfahren: Verfahren,
    zugang: &Zugang<Schluessel>,
) -> Option<String> {
    Schluesselregister::ersteinrichtung(konto, verfahren, zugang.clone(), zugang.zaehler)
        .map(|register| register.als_text())
}

pub fn wechsel(
    vorher: &Schluesselregister,
    auftrag: Auftrag<'_>,
    wechsel: Wechsel<'_>,
    freigabe: &Nachweis<'_>,
    besitz: Option<&Nachweis<'_>>,
) -> Option<(Schluesselregister, String)> {
    let art = match wechsel {
        Wechsel::Hinzufuegen(..) => Art::Hinzufuegen,
        Wechsel::Ersetzen { .. } => Art::Ersetzen,
        Wechsel::Widerrufen(..) => Art::Widerrufen,
    };
    let (mut register, mut beleg) = beginne(vorher, &auftrag, art, freigabe)?;
    register.wechsle(
        wechsel,
        &wechsel_zufall(auftrag.aufgabe, auftrag.zufall),
        freigabe,
        besitz,
    )?;
    if let Wechsel::Ersetzen { bisher, .. } | Wechsel::Widerrufen(bisher) = wechsel {
        feld_schreiben(&mut beleg, bisher, MAX_KENNUNG)?;
    }
    if let Wechsel::Hinzufuegen(verfahren, neu) | Wechsel::Ersetzen { verfahren, neu, .. } = wechsel
    {
        let schluessel = neuer_schluessel(auftrag.konto, verfahren, neu)?;
        feld_schreiben(&mut beleg, schluessel.as_bytes(), MAX_NEUER_SCHLUESSEL)?;
        nachweis_schreiben(&mut beleg, besitz?)?;
    }
    fertig(register, &beleg)
}

fn wechsel_nachvollziehen(
    register: &mut Schluesselregister,
    auftrag: &Auftrag<'_>,
    art: Art,
    felder: &mut Felder<'_>,
    freigabe: &Nachweis<'_>,
) -> Option<()> {
    let zufall = wechsel_zufall(auftrag.aufgabe, auftrag.zufall);
    if art == Art::Widerrufen {
        let bisher = felder.feld(MAX_KENNUNG)?;
        return register.wechsle(Wechsel::Widerrufen(bisher), &zufall, freigabe, None);
    }
    let bisher = if art == Art::Ersetzen {
        Some(felder.feld(MAX_KENNUNG)?)
    } else {
        None
    };
    let text = felder.text(MAX_NEUER_SCHLUESSEL)?;
    let schluessel = Schluesselregister::lesen(text, auftrag.konto)?;
    let (verfahren, neu) = schluessel.aktive().next()?;
    if neuer_schluessel(auftrag.konto, verfahren, neu)? != text {
        return None;
    }
    let wechsel = if let Some(bisher) = bisher {
        Wechsel::Ersetzen {
            bisher,
            verfahren,
            neu,
        }
    } else {
        Wechsel::Hinzufuegen(verfahren, neu)
    };
    let besitz = felder.nachweis()?;
    register.wechsle(wechsel, &zufall, freigabe, Some(&besitz))
}

pub fn lesen(
    konto: &str,
    paket: KiBudgetPaket,
    register_text: &str,
    beleg_hex: &str,
) -> Option<Schluesselregister> {
    if register_text.len() > MAX_REGISTER {
        return None;
    }
    let bytes = lies_hex(beleg_hex, MAX_BELEG)?;
    let (&art, rest) = bytes.strip_prefix(KOPF)?.split_first()?;
    let art = Art::lesen(art)?;
    if art == Art::Jahresrahmen {
        return None;
    }
    let (zufall, felder) = rest.split_first_chunk::<32>()?;
    let mut felder = Felder(felder);
    let mut register = Schluesselregister::lesen(felder.text(MAX_REGISTER)?, konto)?;
    let aufgabe = felder.text(MAX_AUFGABE)?;
    let auftrag = Auftrag {
        konto,
        paket,
        aufgabe,
        zufall,
    };
    auftrag.pruefe(&register, art)?;
    let freigabe = felder.nachweis()?;
    if art == Art::Budget {
        register.bestaetige(&beleg::challenge(aufgabe.as_bytes(), zufall), &freigabe)?;
    } else {
        wechsel_nachvollziehen(&mut register, &auftrag, art, &mut felder, &freigabe)?;
    }
    (felder.0.is_empty() && register.als_text() == register_text).then_some(register)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{EcdsaKeyPair, KeyPair as _, Signature};

    use crate::freigaben::{
        ORIGIN, RP_ID,
        webauthn::tests::{authentifikatordaten, clientdaten_fuer, schluessel, signiere},
    };

    const KONTO: &str = "U123";
    const ZUFALL: [u8; 32] = [41; 32];

    fn zugang(id: &[u8]) -> Result<(Zugang<Schluessel>, EcdsaKeyPair), &'static str> {
        let privat = schluessel().map_err(|_| "Testschlüssel")?;
        let punkt = privat
            .public_key()
            .as_ref()
            .try_into()
            .map_err(|_| "ES256-Punkt")?;
        Ok((
            Zugang {
                id: id.into(),
                schluessel: Schluessel::Es256(punkt),
                zaehler: 0,
            },
            privat,
        ))
    }

    struct Signiert {
        clientdaten: String,
        authentifikatordaten: Vec<u8>,
        signatur: Signature,
    }

    impl Signiert {
        fn neu(
            privat: &EcdsaKeyPair,
            challenge: &[u8; 32],
            zaehler: u32,
        ) -> Result<Self, &'static str> {
            let clientdaten = clientdaten_fuer("webauthn.get", ORIGIN, challenge);
            let authentifikatordaten = authentifikatordaten(RP_ID.as_bytes(), 0x05, zaehler);
            let signatur = signiere(privat, clientdaten.as_bytes(), &authentifikatordaten)
                .map_err(|_| "Signatur")?;
            Ok(Self {
                clientdaten,
                authentifikatordaten,
                signatur,
            })
        }

        fn nachweis<'a>(&'a self, id: &'a [u8]) -> Nachweis<'a> {
            Nachweis {
                id,
                clientdaten: self.clientdaten.as_bytes(),
                authentifikatordaten: &self.authentifikatordaten,
                signatur: self.signatur.as_ref(),
            }
        }
    }

    fn aufgabe(register: &Schluesselregister, art: Art, paket: KiBudgetPaket) -> String {
        format!(
            "{}\nkonto={KONTO}\nregister={}\nzaehler={}\nneu={}\n",
            art.aktion(),
            register.abdruck(),
            zaehlerliste(register),
            beleg::betragsfolge(paket)
        )
    }

    fn auftrag(aufgabe: &str, paket: KiBudgetPaket) -> Auftrag<'_> {
        Auftrag {
            konto: KONTO,
            paket,
            aufgabe,
            zufall: &ZUFALL,
        }
    }

    fn mit_zwei_schluesseln()
    -> Result<(Schluesselregister, EcdsaKeyPair, EcdsaKeyPair), &'static str> {
        let paket = KiBudgetPaket::default();
        let (a, privat_a) = zugang(b"a")?;
        let (b, privat_b) = zugang(b"b")?;
        let vorher = Schluesselregister::ersteinrichtung(KONTO, Verfahren::Plattform, a, 0)
            .ok_or("Erster Schlüssel")?;
        let aufgabe = aufgabe(&vorher, Art::Hinzufuegen, paket);
        let aktion = Wechsel::Hinzufuegen(Verfahren::Sicherheitsschluessel, &b);
        let challenges = vorher
            .wechsel_challenges(aktion, b"a", &wechsel_zufall(&aufgabe, &ZUFALL))
            .ok_or("Wechselanfrage")?;
        let freigabe = Signiert::neu(&privat_a, &challenges.bestaetigen, 1)?;
        let besitz = Signiert::neu(
            &privat_b,
            &challenges.neuer_schluessel.ok_or("Besitzanfrage")?,
            4,
        )?;
        let (resultat, gespeichert) = wechsel(
            &vorher,
            auftrag(&aufgabe, paket),
            aktion,
            &freigabe.nachweis(b"a"),
            Some(&besitz.nachweis(b"b")),
        )
        .ok_or("Hinzufügen und prüfen")?;
        assert_eq!(zaehlerliste(&resultat), "61:1,62:4");
        assert!(lesen(KONTO, paket, &resultat.als_text(), &gespeichert).is_some());
        assert!(
            wechsel(
                &vorher,
                auftrag(&aufgabe, paket),
                aktion,
                &freigabe.nachweis(b"a"),
                None
            )
            .is_none()
        );
        Ok((resultat, privat_a, privat_b))
    }

    #[test]
    fn budget_belegt_passiven_zaehler_und_exaktes_nachfolgeregister() -> Result<(), &'static str> {
        let paket = KiBudgetPaket::default();
        let (vorher, _, privat_b) = mit_zwei_schluesseln()?;
        let aufgabe = aufgabe(&vorher, Art::Budget, paket);
        let signiert = Signiert::neu(&privat_b, &beleg::challenge(aufgabe.as_bytes(), &ZUFALL), 5)?;
        let b = signiert.nachweis(b"b");
        let (nachher, gespeichert) =
            budget(&vorher, KONTO, paket, &aufgabe, &ZUFALL, &b).ok_or("Budgetfreigabe")?;
        assert_eq!(zaehlerliste(&nachher), "61:1,62:5");
        let text = nachher.als_text();
        assert_eq!(
            lesen(KONTO, paket, &text, &gespeichert)
                .ok_or("Wiederöffnung")?
                .als_text(),
            text
        );
        assert!(lesen("U124", paket, &text, &gespeichert).is_none());
        for manipuliert in [
            text.replace("plattform;0;1;61", "plattform;0;2;61"),
            text.replace(
                "sicherheitsschluessel;0;5;62",
                "sicherheitsschluessel;0;4;62",
            ),
            text.replace("generation=2", "generation=3"),
        ] {
            assert_ne!(manipuliert, text);
            assert!(lesen(KONTO, paket, &manipuliert, &gespeichert).is_none());
        }
        let lueckenhafte_aufgabe = aufgabe.replace("zaehler=61:1,62:4", "zaehler=62:4");
        let lueckenhaft_signiert = Signiert::neu(
            &privat_b,
            &beleg::challenge(lueckenhafte_aufgabe.as_bytes(), &ZUFALL),
            5,
        )?;
        assert!(
            budget(
                &vorher,
                KONTO,
                paket,
                &lueckenhafte_aufgabe,
                &ZUFALL,
                &lueckenhaft_signiert.nachweis(b"b")
            )
            .is_none()
        );
        let alter_text = vorher
            .als_text()
            .replace("plattform;0;1;61", "plattform;0;0;61");
        let alter_register =
            Schluesselregister::lesen(&alter_text, KONTO).ok_or("Manipuliertes Vorregister")?;
        let aufgabe_gefalscht = aufgabe
            .replace(&vorher.abdruck(), &alter_register.abdruck())
            .replace("zaehler=61:1,62:4", "zaehler=61:0,62:4");
        let (_, gefaelschter_beleg) = beginne(
            &alter_register,
            &auftrag(&aufgabe_gefalscht, paket),
            Art::Budget,
            &b,
        )
        .ok_or("Manipulierter Belegcontainer")?;
        let gefaelschter_nachfolger = text.replace("plattform;0;1;61", "plattform;0;0;61");
        assert!(
            lesen(
                KONTO,
                paket,
                &gefaelschter_nachfolger,
                &hex_text(&gefaelschter_beleg)
            )
            .is_none()
        );
        assert!(lesen(KONTO, paket, &text, &format!("{gespeichert}00")).is_none());
        Ok(())
    }

    #[test]
    fn budget_wechsel_a_b_a_behaelt_jeweils_den_nicht_signierenden_zaehler()
    -> Result<(), &'static str> {
        let paket = KiBudgetPaket::default();
        let (mut register, privat_a, privat_b) = mit_zwei_schluesseln()?;
        for (id, privat, zaehler, erwartet, zufall) in [
            (b"a", &privat_a, 2, "61:2,62:4", [42; 32]),
            (b"b", &privat_b, 5, "61:2,62:5", [43; 32]),
            (b"a", &privat_a, 3, "61:3,62:5", [44; 32]),
        ] {
            let aufgabe = aufgabe(&register, Art::Budget, paket);
            let challenge = beleg::challenge(aufgabe.as_bytes(), &zufall);
            let rueckfall = Signiert::neu(privat, &challenge, zaehler - 1)?;
            assert!(
                budget(
                    &register,
                    KONTO,
                    paket,
                    &aufgabe,
                    &zufall,
                    &rueckfall.nachweis(id)
                )
                .is_none()
            );
            let signiert = Signiert::neu(privat, &challenge, zaehler)?;
            let (nachfolger, beleg) = budget(
                &register,
                KONTO,
                paket,
                &aufgabe,
                &zufall,
                &signiert.nachweis(id),
            )
            .ok_or("Budgetfreigabe nach Schlüsselwechsel")?;
            register = lesen(KONTO, paket, &nachfolger.als_text(), &beleg)
                .ok_or("Erneut geöffnetes Register")?;
            assert_eq!(zaehlerliste(&register), erwartet);
        }
        Ok(())
    }

    #[test]
    fn freigebender_schluessel_kann_sich_signiert_ersetzen() -> Result<(), &'static str> {
        let paket = KiBudgetPaket::default();
        let (vorher, privat_a, _) = mit_zwei_schluesseln()?;
        let (c, privat_c) = zugang(b"c")?;
        let aufgabe = aufgabe(&vorher, Art::Ersetzen, paket);
        let aktion = Wechsel::Ersetzen {
            bisher: b"a",
            verfahren: Verfahren::Plattform,
            neu: &c,
        };
        let challenges = vorher
            .wechsel_challenges(aktion, b"a", &wechsel_zufall(&aufgabe, &ZUFALL))
            .ok_or("Anfrage für Ersatz")?;
        let freigabe = Signiert::neu(&privat_a, &challenges.bestaetigen, 2)?;
        let besitz = Signiert::neu(
            &privat_c,
            &challenges.neuer_schluessel.ok_or("Besitzanfrage")?,
            3,
        )?;
        let (nachher, gespeichert) = wechsel(
            &vorher,
            auftrag(&aufgabe, paket),
            aktion,
            &freigabe.nachweis(b"a"),
            Some(&besitz.nachweis(b"c")),
        )
        .ok_or("Signierter Ersatz")?;
        assert_eq!(zaehlerliste(&nachher), "62:4,63:3");
        assert_eq!(
            nachher
                .historisch(b"a")
                .ok_or("Historischer Schlüssel")?
                .0
                .zaehler,
            2
        );
        let text = nachher.als_text();
        assert_eq!(
            lesen(KONTO, paket, &text, &gespeichert)
                .ok_or("Wechsel erneut prüfen")?
                .als_text(),
            text
        );
        let andere_aufgabe = aufgabe.replace("register=", "grundlage=neu\nregister=");
        assert!(
            wechsel(
                &vorher,
                auftrag(&andere_aufgabe, paket),
                aktion,
                &freigabe.nachweis(b"a"),
                Some(&besitz.nachweis(b"c"))
            )
            .is_none()
        );
        assert!(lesen(KONTO, paket, &vorher.als_text(), &gespeichert).is_none());
        Ok(())
    }
}
