//! Der bestätigte Jahresrahmen und sein Schlüsselregisterübergang sind eine Buchung.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use depot_kern::{
    Cent, Datum, Zeitpunkt, abdruck::sha256_hex, ibkr_papier, messlatte::ibkr::LANGFRIST,
};

use crate::bereich::{Bereich, Echt, Papier, echtkonto_gueltig};
use crate::datei::hex;
use crate::ki_einstellungen::{
    KiBudgetStand, KiKontobereich, REGISTER_BELEG_MAX, altes_budget_laden, budget_laden_mit_stand,
    kleiner_hash, kleinhex, register_aus_hex, registerkopf_passt,
};
use crate::{Journal, JournalFehler, Stand};

/// Vorgängerabdruck vor dem ersten Beleg.
pub const KEIN_BELEG: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jahresrahmen {
    pub orders: u64,
    pub gebuehren: Cent,
    pub gesamtkosten: Cent,
}

impl Jahresrahmen {
    pub fn profil() -> Self {
        Self::fuer_profil(&LANGFRIST)
    }

    pub fn fuer_profil(p: &depot_kern::messlatte::ibkr::Profil) -> Self {
        Self {
            orders: u64::from(p.orders_je_jahr_max_ohne_erstkauf),
            gebuehren: p.handelsbudget_jahr_ohne_erstkauf,
            gesamtkosten: p.ki_und_gebuehrenbudget_jahr,
        }
    }

    fn deckt(self, alt: Self) -> bool {
        self.orders >= alt.orders
            && self.gebuehren >= alt.gebuehren
            && self.gesamtkosten >= alt.gesamtkosten
    }

    fn lies<'a>(felder: &mut impl Iterator<Item = &'a str>) -> Option<Self> {
        Some(Self {
            orders: felder.next()?.parse().ok()?,
            gebuehren: Cent(felder.next()?.parse().ok()?),
            gesamtkosten: Cent(felder.next()?.parse().ok()?),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct JahresrahmenBezug<'a> {
    pub bereich: KiKontobereich,
    pub konto: &'a str,
    pub jahr: u16,
}

impl fmt::Debug for JahresrahmenBezug<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JahresrahmenBezug")
            .field("bereich", &self.bereich)
            .field("jahr", &self.jahr)
            .finish_non_exhaustive()
    }
}

impl JahresrahmenBezug<'_> {
    fn gueltig(self) -> bool {
        let konto_passt = match self.bereich {
            KiKontobereich::Papier => ibkr_papier::kontonummer_gueltig(self.konto),
            KiKontobereich::Echt => echtkonto_gueltig(self.konto),
        };
        konto_passt && Datum::neu(self.jahr, 1, 1).is_some()
    }

    pub(crate) fn ist_eingerichtet(self, daten: &Path) -> bool {
        match self.bereich {
            KiKontobereich::Papier => {
                Bereich::<Papier>::laden(daten).is_ok_and(|b| b.konto() == self.konto)
            }
            KiKontobereich::Echt => Bereich::<Echt>::laden(daten)
                .is_ok_and(|b| b.is_some_and(|b| b.konto() == self.konto)),
        }
    }
}

#[derive(Clone, Copy)]
pub struct JahresrahmenAenderung<'a> {
    pub bezug: JahresrahmenBezug<'a>,
    pub zeit: Zeitpunkt,
    pub alt: Jahresrahmen,
    pub neu: Jahresrahmen,
    pub kapital: Cent,
    pub erwartet: &'a str,
    pub register_erwartet: &'a str,
    pub register_konto: &'a str,
    pub register: &'a str,
    pub beleg: &'a str,
}

impl fmt::Debug for JahresrahmenAenderung<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JahresrahmenAenderung")
            .field("bezug", &self.bezug)
            .field("zeit", &self.zeit)
            .finish_non_exhaustive()
    }
}

impl JahresrahmenAenderung<'_> {
    pub(crate) fn text(self) -> Result<String, JournalFehler> {
        if !self.bezug.gueltig()
            || self.zeit.frankfurt_tag().map(Datum::jahr) != Some(self.bezug.jahr)
            || !self.neu.deckt(self.alt)
            || self.neu == self.alt
            || self.alt.gebuehren < Cent::NULL
            || self.alt.gesamtkosten < Cent::NULL
            || self.kapital <= Cent::NULL
            || !kleiner_hash(self.erwartet)
            || !kleiner_hash(self.register_erwartet)
            || !echtkonto_gueltig(self.register_konto)
            || (self.bezug.bereich == KiKontobereich::Echt
                && self.bezug.konto != self.register_konto)
            || !registerkopf_passt(self.register, self.register_konto)
            || self.beleg.is_empty()
            || self.beleg.len() > REGISTER_BELEG_MAX
            || !self.beleg.len().is_multiple_of(2)
            || !kleinhex(self.beleg)
        {
            return Err(JournalFehler::Abgelehnt(
                "Jahresrahmenbeleg ungültig.".into(),
            ));
        }
        let bereich = match self.bezug.bereich {
            KiKontobereich::Papier => "papier",
            KiKontobereich::Echt => "echt",
        };
        Ok(format!(
            "v1;{bereich};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{}",
            self.bezug.konto,
            self.bezug.jahr,
            self.zeit,
            self.alt.orders,
            self.alt.gebuehren.0,
            self.alt.gesamtkosten.0,
            self.neu.orders,
            self.neu.gebuehren.0,
            self.neu.gesamtkosten.0,
            self.kapital.0,
            self.erwartet,
            self.register_erwartet,
            self.register_konto,
            hex(self.register.as_bytes()),
            self.beleg,
        ))
    }
}

/// Historisch bestätigter Rahmen mit dem zugehörigen Registerbeleg.
#[derive(Clone, PartialEq, Eq)]
pub struct JahresrahmenBeleg {
    pub bereich: KiKontobereich,
    pub konto: String,
    pub jahr: u16,
    pub zeit: Zeitpunkt,
    pub alt: Jahresrahmen,
    pub neu: Jahresrahmen,
    pub kapital: Cent,
    pub erwartet: String,
    pub register_erwartet: String,
    pub register_konto: String,
    pub register: String,
    pub beleg: String,
    pub abdruck: String,
}

impl fmt::Debug for JahresrahmenBeleg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JahresrahmenBeleg")
            .field("bereich", &self.bereich)
            .field("zeit", &self.zeit)
            .field("neu", &self.neu)
            .finish_non_exhaustive()
    }
}

impl JahresrahmenBeleg {
    fn lies(text: &str) -> Option<Self> {
        let mut felder = text.split(';');
        if felder.next()? != "v1" {
            return None;
        }
        let bereich = match felder.next()? {
            "papier" => KiKontobereich::Papier,
            "echt" => KiKontobereich::Echt,
            _ => return None,
        };
        let konto = felder.next()?;
        let jahr = felder.next()?.parse().ok()?;
        let zeit = Zeitpunkt::lies(felder.next()?)?;
        let alt = Jahresrahmen::lies(&mut felder)?;
        let neu = Jahresrahmen::lies(&mut felder)?;
        let kapital = Cent(felder.next()?.parse().ok()?);
        let erwartet = felder.next()?;
        let register_erwartet = felder.next()?;
        let register_konto = felder.next()?;
        let register = register_aus_hex(felder.next()?)?;
        let beleg = felder.next()?;
        let aenderung = JahresrahmenAenderung {
            bezug: JahresrahmenBezug {
                bereich,
                konto,
                jahr,
            },
            zeit,
            alt,
            neu,
            kapital,
            erwartet,
            register_erwartet,
            register_konto,
            register: &register,
            beleg,
        };
        if felder.next().is_some() || aenderung.text().ok()? != text {
            return None;
        }
        Some(Self {
            bereich,
            konto: konto.into(),
            jahr,
            zeit,
            alt,
            neu,
            kapital,
            erwartet: erwartet.into(),
            register_erwartet: register_erwartet.into(),
            register_konto: register_konto.into(),
            register,
            beleg: beleg.into(),
            abdruck: sha256_hex(text.as_bytes()),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct JahresrahmenJournal {
    belege: BTreeMap<(KiKontobereich, String, u16), Arc<JahresrahmenBeleg>>,
    jahresregister: Option<Arc<JahresrahmenBeleg>>,
}

impl JahresrahmenJournal {
    pub(crate) fn letzter_registerbeleg(&self) -> Option<&JahresrahmenBeleg> {
        self.jahresregister.as_deref()
    }

    pub(crate) fn register_aus_ki_budget(&mut self) {
        self.jahresregister = None;
    }
}

pub(crate) fn anwenden(stand: &mut Stand, text: &str) -> Result<(), String> {
    let neu = JahresrahmenBeleg::lies(text).ok_or("Jahresrahmenbeleg unlesbar")?;
    let schluessel = (neu.bereich, neu.konto.clone(), neu.jahr);
    let rahmen = &mut stand.jahresrahmen;
    let alt = rahmen.belege.get(&schluessel);
    let vorheriges_register = rahmen.letzter_registerbeleg().map_or_else(
        || {
            stand
                .ki_budget
                .as_ref()
                .map(|b| (b.register_konto(), b.register_abdruck()))
        },
        |b| Some((b.register_konto.as_str(), b.abdruck.as_str())),
    );
    if neu.erwartet != alt.map_or(KEIN_BELEG, |alt| alt.abdruck.as_str())
        || neu.register_erwartet != vorheriges_register.map_or(KEIN_BELEG, |(_, abdruck)| abdruck)
        || vorheriges_register.is_some_and(|(konto, _)| neu.register_konto != konto)
        || alt.is_some_and(|alt| neu.alt != alt.neu)
        || rahmen.belege.values().any(|alt| neu.zeit < alt.zeit)
    {
        return Err("Jahresrahmenbeleg passt nicht zum bisherigen Journalstand".into());
    }
    let neu = Arc::new(neu);
    rahmen.belege.insert(schluessel, Arc::clone(&neu));
    rahmen.jahresregister = Some(neu);
    Ok(())
}

impl Stand {
    pub fn jahresrahmen_beleg(&self, bezug: JahresrahmenBezug<'_>) -> Option<&JahresrahmenBeleg> {
        self.jahresrahmen
            .belege
            .get(&(bezug.bereich, bezug.konto.into(), bezug.jahr))
            .map(Arc::as_ref)
    }

    pub fn jahresrahmen(&self, bereich: KiKontobereich, konto: &str, tag: Datum) -> Jahresrahmen {
        self.jahresrahmen_beleg(JahresrahmenBezug {
            bereich,
            konto,
            jahr: tag.jahr(),
        })
        .map_or_else(Jahresrahmen::profil, |beleg| beleg.neu)
    }
}

/// Rahmen und Freigabestand aus demselben, bestätigten Journalabschnitt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JahresrahmenStand {
    pub rahmen: Jahresrahmen,
    pub beleg: Option<JahresrahmenBeleg>,
    pub budget: KiBudgetStand,
}

impl JahresrahmenStand {
    pub fn laden(daten: &Path, bezug: JahresrahmenBezug<'_>) -> Result<Self, JournalFehler> {
        let pfad = daten.join("journal.txt");
        if !bezug.gueltig() {
            return Err(JournalFehler::Abgelehnt(
                "Kontobereich oder Jahr des Jahresrahmens ungültig.".into(),
            ));
        }
        if Journal::eingerichtet(&pfad)? {
            return Journal::pruefe_lesend(&pfad, |stand| {
                let beleg = stand.jahresrahmen_beleg(bezug).cloned();
                let rahmen = beleg.as_ref().map_or_else(Jahresrahmen::profil, |b| b.neu);
                let budget = budget_laden_mit_stand(daten, stand)
                    .map_err(|e| JournalFehler::Halt(format!("Freigabestand: {e:?}")))?;
                Ok(Self {
                    rahmen,
                    beleg,
                    budget,
                })
            })?;
        }
        let budget = altes_budget_laden(daten)
            .map_err(|e| JournalFehler::Halt(format!("Freigabestand: {e:?}")))?;
        Ok(Self {
            rahmen: Jahresrahmen::profil(),
            beleg: None,
            budget,
        })
    }
}

/// Verwendet nur einen zur gegebenen IBKR-Papierkontonummer passenden Beleg.
pub fn papierrahmen_laden(
    daten: &Path,
    konto: &str,
    tag: Datum,
) -> Result<Jahresrahmen, JournalFehler> {
    if !ibkr_papier::kontonummer_gueltig(konto) {
        return Err(JournalFehler::Abgelehnt(
            "Papierkonto des Jahresrahmens ungültig.".into(),
        ));
    }
    rahmen_laden(daten, KiKontobereich::Papier, konto, tag)
}

pub(crate) fn echtrahmen_laden(
    daten: &Path,
    konto: &str,
    tag: Datum,
    profil: &depot_kern::messlatte::ibkr::Profil,
) -> Result<Jahresrahmen, JournalFehler> {
    let basis = Jahresrahmen::fuer_profil(profil);
    let pfad = daten.join("journal.txt");
    if !Journal::eingerichtet(&pfad)? {
        return Ok(basis);
    }
    Journal::pruefe_lesend(&pfad, |s| {
        s.jahresrahmen_beleg(JahresrahmenBezug {
            bereich: KiKontobereich::Echt,
            konto,
            jahr: tag.jahr(),
        })
        .filter(|b| b.kapital == profil.startkapital)
        .map_or(basis, |b| b.neu)
    })
}

pub(crate) fn rahmen_laden(
    daten: &Path,
    bereich: KiKontobereich,
    konto: &str,
    tag: Datum,
) -> Result<Jahresrahmen, JournalFehler> {
    let pfad = daten.join("journal.txt");
    if !Journal::eingerichtet(&pfad)? {
        return Ok(Jahresrahmen::profil());
    }
    Journal::pruefe_lesend(&pfad, |stand| stand.jahresrahmen(bereich, konto, tag))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Art;
    use crate::ki_einstellungen::{KI_BUDGET_REGISTER_KOPF, KiBudgetAenderung, budget_laden};

    const PAPIER: &str = "DU123456";
    const ECHT: &str = "U345678";

    fn register(zaehler: u32) -> String {
        format!(
            "{KI_BUDGET_REGISTER_KOPF}\nkonto={ECHT}\ngeneration=1\naktiv;sicherheitsschluessel;0;{zaehler};aa;es256;04{}\n",
            "01".repeat(64)
        )
    }

    fn buche_ki(
        journal: &mut Journal,
        daten: &Path,
        tag: Datum,
        vorher: &KiBudgetStand,
        zaehler: u32,
        beleg: &str,
    ) -> Result<(), String> {
        journal
            .setze_ki_budget_mit_register(
                daten,
                KiBudgetAenderung {
                    konto: ECHT,
                    tag,
                    erwartet: &vorher.abdruck,
                    paket: vorher.paket,
                    beleg,
                },
                &register(zaehler),
                |aktuell| aktuell == vorher,
            )
            .map_err(|e| format!("{e:?}"))
    }

    fn pruefe_ablehnungen(
        journal: &mut Journal,
        daten: &Path,
        aenderung: JahresrahmenAenderung<'_>,
        folgejahr: Datum,
    ) -> Result<(), String> {
        let vorher = journal.bestaetigt();
        let text = aenderung.text().map_err(|e| format!("{e:?}"))?;
        assert!(journal.anhaengen(Art::Jahresrahmen, &text).is_err());
        assert!(
            journal
                .setze_jahresrahmen(daten, aenderung, |_| false)
                .is_err()
        );
        let alter_vorgaenger = JahresrahmenAenderung {
            register_erwartet: KEIN_BELEG,
            ..aenderung
        };
        assert!(
            journal
                .setze_jahresrahmen(daten, alter_vorgaenger, |_| true)
                .is_err()
        );
        let anderes_jahr = JahresrahmenAenderung {
            bezug: JahresrahmenBezug {
                jahr: folgejahr.jahr(),
                ..aenderung.bezug
            },
            ..aenderung
        };
        assert!(
            journal
                .setze_jahresrahmen(daten, anderes_jahr, |_| true)
                .is_err()
        );
        assert_eq!(journal.bestaetigt(), vorher);
        Ok(())
    }

    #[test]
    fn jahresrahmen_und_register_haben_eine_buchung_und_bleiben_getrennt_vom_ki_budget()
    -> Result<(), String> {
        let uhr = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?;
        let daten = std::env::temp_dir().join(format!(
            "depot-jahresrahmen-{}-{}",
            std::process::id(),
            uhr.as_nanos()
        ));
        std::fs::create_dir(&daten).map_err(|e| e.to_string())?;
        Bereich::<Papier>::einrichten(&daten, PAPIER).map_err(|e| e.to_string())?;
        Bereich::<Echt>::einrichten(&daten, ECHT).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let initial = budget_laden(&daten).map_err(|e| format!("{e:?}"))?;
        let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let zeit = Zeitpunkt::lies("2026-12-31T22:59:59Z").ok_or("Zeitpunkt")?;
        let tag = zeit.frankfurt_tag().ok_or("Abrechnungstag")?;
        let folgejahr = Zeitpunkt::lies("2026-12-31T23:00:00Z")
            .and_then(Zeitpunkt::frankfurt_tag)
            .ok_or("Folgejahr")?;
        buche_ki(&mut journal, &daten, tag, &initial, 1, "12")?;

        let ki_budget =
            budget_laden_mit_stand(&daten, journal.stand()).map_err(|e| format!("{e:?}"))?;
        let alt = Jahresrahmen::profil();
        let bezug = JahresrahmenBezug {
            bereich: KiKontobereich::Papier,
            konto: PAPIER,
            jahr: tag.jahr(),
        };
        let neu = Jahresrahmen { orders: 500, ..alt };
        let register_neu = register(2);
        let aenderung = JahresrahmenAenderung {
            bezug,
            zeit,
            alt,
            neu,
            kapital: LANGFRIST.startkapital,
            erwartet: KEIN_BELEG,
            register_erwartet: ki_budget.register_abdruck(),
            register_konto: ECHT,
            register: &register_neu,
            beleg: "34",
        };
        pruefe_ablehnungen(&mut journal, &daten, aenderung, folgejahr)?;
        journal
            .setze_jahresrahmen(&daten, aenderung, |vorher| vorher == &ki_budget)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            journal.eintraege().last().map(|(art, _)| *art),
            Some(Art::Jahresrahmen)
        );
        drop(journal);

        let stand = JahresrahmenStand::laden(&daten, bezug).map_err(|e| format!("{e:?}"))?;
        assert_eq!(stand.rahmen, neu);
        assert_eq!(stand.budget.beleg.as_deref(), Some("12"));
        assert_eq!(
            stand
                .budget
                .jahresregister
                .as_ref()
                .map(|b| b.register.as_str()),
            Some(register_neu.as_str())
        );
        assert_eq!(
            stand.budget.register_abdruck(),
            stand.beleg.as_ref().ok_or("Jahresbeleg")?.abdruck
        );

        let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            journal
                .stand()
                .jahresrahmen(KiKontobereich::Papier, PAPIER, folgejahr),
            alt
        );
        assert_eq!(
            journal
                .stand()
                .jahresrahmen(KiKontobereich::Papier, "DU654321", tag),
            alt
        );
        assert_eq!(
            journal
                .stand()
                .jahresrahmen(KiKontobereich::Echt, ECHT, tag),
            alt
        );
        buche_ki(&mut journal, &daten, tag, &stand.budget, 3, "56")?;
        drop(journal);
        let nachher = JahresrahmenStand::laden(&daten, bezug).map_err(|e| format!("{e:?}"))?;
        assert_eq!(nachher.beleg, stand.beleg);
        assert_eq!(nachher.rahmen, neu);
        assert_eq!(nachher.budget.beleg.as_deref(), Some("56"));
        assert_eq!(nachher.budget.register, Some(register(3)));
        assert!(nachher.budget.jahresregister.is_none());
        pruefe_echt_erhoehung(&daten, aenderung, &nachher.budget, tag, folgejahr)?;
        std::fs::remove_dir_all(&daten).map_err(|e| e.to_string())
    }

    fn pruefe_echt_erhoehung(
        daten: &Path,
        aenderung: JahresrahmenAenderung<'_>,
        budget: &KiBudgetStand,
        tag: Datum,
        folgejahr: Datum,
    ) -> Result<(), String> {
        let mut journal =
            Journal::oeffnen(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
        let bezug_echt = JahresrahmenBezug {
            bereich: KiKontobereich::Echt,
            konto: ECHT,
            ..aenderung.bezug
        };
        let erhoeht = Jahresrahmen {
            orders: 25,
            ..aenderung.alt
        };
        let register_echt = register(4);
        journal
            .setze_jahresrahmen(
                daten,
                JahresrahmenAenderung {
                    bezug: bezug_echt,
                    neu: erhoeht,
                    register_erwartet: budget.register_abdruck(),
                    register: &register_echt,
                    beleg: "78",
                    ..aenderung
                },
                |vorher| vorher == budget,
            )
            .map_err(|e| format!("{e:?}"))?;
        drop(journal);
        for (konto, datum, erwartet) in [
            (ECHT, tag, erhoeht),
            (ECHT, folgejahr, aenderung.alt),
            ("U654321", tag, aenderung.alt),
        ] {
            assert_eq!(
                rahmen_laden(daten, KiKontobereich::Echt, konto, datum)
                    .map_err(|e| format!("{e:?}"))?,
                erwartet
            );
        }
        Ok(())
    }
}
