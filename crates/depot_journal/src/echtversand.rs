//! Dauerhafte Absicht für einen einzelnen Echtgeldauftrag. Aus einem gelesenen
//! Beleg folgt nur die Referenz für den Abgleich.

use depot_kern::{Zeitpunkt, abdruck::sha256_hex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versandabsicht {
    nr: u64,
    zeit: Zeitpunkt,
    frist: Zeitpunkt,
    referenz: String,
    kontrakt: Option<u64>,
}

impl Versandabsicht {
    pub(crate) fn neu(
        konto: &str,
        nr: u64,
        zeit: Zeitpunkt,
        frist: Zeitpunkt,
        kontrakt: Option<u64>,
    ) -> Option<Self> {
        if !crate::bereich::echtkonto_gueltig(konto)
            || kontrakt == Some(0)
            || nr == 0
            || frist <= zeit
        {
            return None;
        }
        let basis = match kontrakt {
            Some(id) => format!("echt-versand-v2\n{konto}\n{nr}\n{zeit}\n{frist}\n{id}\n"),
            None => format!("echt-versand-v1\n{konto}\n{nr}\n{zeit}\n"),
        };
        let abdruck = sha256_hex(basis.as_bytes());
        Some(Self {
            nr,
            kontrakt,
            zeit,
            frist,
            referenz: format!("e1-{}", abdruck.get(..24)?),
        })
    }

    pub fn kontrakt(&self) -> Option<u64> {
        self.kontrakt
    }

    pub fn nr(&self) -> u64 {
        self.nr
    }

    pub fn zeit(&self) -> Zeitpunkt {
        self.zeit
    }

    pub fn frist(&self) -> Zeitpunkt {
        self.frist
    }

    pub fn referenz(&self) -> &str {
        &self.referenz
    }

    pub(crate) fn text(&self, konto: &str, auftrag: &str) -> String {
        let zusatz = self
            .kontrakt
            .map_or_else(String::new, |id| format!("conid={id};"));
        format!(
            "{konto};{};{};{};{};{zusatz}{auftrag}",
            self.nr, self.zeit, self.frist, self.referenz
        )
    }

    pub(crate) fn lesen(text: &str) -> Option<(Self, &str)> {
        let mut felder = text.splitn(6, ';');
        let konto = felder.next()?;
        let nr = felder.next()?.parse().ok()?;
        let zeit = Zeitpunkt::lies(felder.next()?)?;
        let frist = Zeitpunkt::lies(felder.next()?)?;
        let referenz = felder.next()?;
        let auftrag = felder.next()?;
        let (kontrakt, auftrag) = if let Some(rest) = auftrag.strip_prefix("conid=") {
            let (id, rest) = rest.split_once(';')?;
            (Some(id.parse().ok()?), rest)
        } else {
            (None, auftrag)
        };
        let versuch = Self::neu(konto, nr, zeit, frist, kontrakt)?;
        (referenz == versuch.referenz && versuch.text(konto, auftrag) == text)
            .then_some((versuch, auftrag))
    }
}

/// Der laufende Versuch hält das exklusive Journal offen. Eine nach Neustart
/// gelesene Absicht erlaubt nur Abgleich, keinen Vorversand-Abbruch.
#[derive(Debug)]
pub struct BegonnenerVersand<'a> {
    anker: (u64, String),
    journal: &'a mut crate::Journal,
    absicht: Versandabsicht,
}

impl<'a> BegonnenerVersand<'a> {
    pub(crate) fn neu(
        journal: &'a mut crate::Journal,
        absicht: Versandabsicht,
        anker: (u64, String),
    ) -> Self {
        Self {
            anker,
            journal,
            absicht,
        }
    }

    pub fn absicht(&self) -> &Versandabsicht {
        &self.absicht
    }

    /// Rekonstruiert den Auftrag unmittelbar vor der Übergabe aus dem dauerhaften Eintrag.
    pub fn pruefe_beleg(
        &mut self,
        konto: &str,
    ) -> Result<(Versandabsicht, crate::AuftragsBeleg), crate::JournalFehler> {
        let fehler = || {
            crate::JournalFehler::Halt("Versandbeleg widerspricht dem laufenden Auftrag.".into())
        };
        let text = self.journal.versandzeile(&self.anker)?;
        let (absicht, teil) = Versandabsicht::lesen(&text).ok_or_else(fehler)?;
        let (beleg, reserve, kosten) = crate::stand::lies_auftrag(teil).ok_or_else(fehler)?;
        if absicht != self.absicht
            || absicht.text(konto, teil) != text
            || beleg.nr != absicht.nr()
            || beleg.topf != depot_kern::TopfId::A
            || reserve.is_some()
            || kosten.is_some()
        {
            return Err(fehler());
        }
        Ok((absicht, beleg))
    }

    pub fn nicht_gesendet(self) -> Result<(), crate::JournalFehler> {
        self.journal
            .schreibe_meldung(self.absicht.nr(), &crate::Meldung::NichtGesendet)
    }

    pub fn unklar(
        self,
        bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
    ) -> Result<(), crate::JournalFehler> {
        self.journal
            .halte_echtversand_an(bereich, self.absicht.nr())
    }

    pub fn in_absicht(self) -> Versandabsicht {
        self.absicht
    }
}

/// Liest ausschließlich das bestätigte Echtjournal. Ein leerer Brokerabruf
/// darf eine vorhandene Absicht nach einem Neustart nicht aufheben.
///
/// # Errors
/// Unlesbarer Stand, falsches Konto oder uneindeutige Referenzen.
pub fn offene_absichten(
    bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
) -> Result<Vec<(Versandabsicht, crate::AuftragsBeleg)>, crate::JournalFehler> {
    use crate::{Journal, JournalFehler};
    let pfad = bereich.daten().join("journal.txt");
    if !Journal::eingerichtet(&pfad)? {
        return Ok(Vec::new());
    }
    Journal::pruefe_lesend_mit_eintraegen(&pfad, 48 * 1024 * 1024, |stand, _, _| {
        let mut offen = Vec::new();
        for lage in stand.offene_auftraege().filter(|l| l.zustand.beim_broker()) {
            let absicht = stand
                .echt_absichten
                .get(&lage.beleg.nr)
                .filter(|a| {
                    Versandabsicht::neu(bereich.konto(), a.nr(), a.zeit(), a.frist(), a.kontrakt())
                        .as_ref()
                        == Some(*a)
                })
                .ok_or_else(|| {
                    JournalFehler::Halt("Echtgeld-Versandabsicht nicht eindeutig.".into())
                })?;
            offen.push((absicht.clone(), lage.beleg.clone()));
        }
        Ok(offen)
    })?
}

impl crate::Stand {
    /// Der letzte protokollierte Echtauftrag. Ein offener Vorgang hat Vorrang.
    /// Die zweite Angabe erfordert einen geprüften Brokerbeleg genau dieser Nummer.
    pub fn letzter_echtauftrag(&self) -> Option<(&crate::AuftragsLage, bool)> {
        let letzter = self
            .offene_auftraege()
            .next()
            .or_else(|| self.auftraege().last())?;
        let nr = letzter.beleg.nr;
        self.echt_absichten.get(&nr)?;
        Some((letzter, self.echt_abgleiche.contains_key(&nr)))
    }

    pub fn echtprofil(&self) -> Option<&'static depot_kern::messlatte::ibkr::Profil> {
        depot_kern::messlatte::ibkr::echtprofil(self.startgeld_je_topf(depot_kern::TopfId::A)?)
    }

    /// Nur ein nachweislich ungesendeter Versuch entfällt. Die erste Kaufkennung bleibt auch bei Storno, Teilfüllung und Neustart dieselbe.
    pub fn erster_echtkauf(&self, nr: u64) -> bool {
        self.auftraege()
            .iter()
            .find(|a| {
                a.zustand != crate::AuftragsZustand::Verworfen
                    && a.beleg.topf == depot_kern::TopfId::A
                    && a.beleg.richtung == depot_regelwerk::Richtung::Kauf
            })
            .map_or_else(|| nr > self.letzte_kennung(), |a| a.beleg.nr == nr)
    }

    pub fn echtgebuehr(
        &self,
        nr: u64,
        richtung: depot_regelwerk::Richtung,
    ) -> Option<depot_kern::Cent> {
        use depot_kern::messlatte::ibkr::{PLAN_ECHT, VERKAUF_MAX, kaufprofil};
        let p = self.echtprofil()?;
        match richtung {
            depot_regelwerk::Richtung::Kauf => {
                Some(kaufprofil(p.startkapital, self.erster_echtkauf(nr))?.ordergebuehr_max)
            }
            depot_regelwerk::Richtung::Verkauf if p == &PLAN_ECHT => Some(VERKAUF_MAX),
            depot_regelwerk::Richtung::Verkauf => Some(p.ordergebuehr_max),
        }
    }

    /// Auch ein abgebrochener Versuch verbraucht für diesen Tag das Sendefenster.
    pub fn echtfenster_frei(&self, tag: depot_kern::Datum) -> bool {
        let Some(profil) = self.echtprofil() else {
            return false;
        };
        let mut erster = None;
        let mut anzahl = 0_u64;
        for absicht in self.echt_absichten.values() {
            let Some(datum) = absicht.zeit().frankfurt_tag() else {
                return false;
            };
            if datum >= tag {
                return false;
            }
            let monat = (datum.jahr(), datum.monat());
            if monat == *erster.get_or_insert(monat) {
                anzahl = anzahl.saturating_add(1);
            }
        }
        erster != Some((tag.jahr(), tag.monat()))
            || anzahl < u64::from(profil.orders_im_ersten_monat_max)
    }
}
