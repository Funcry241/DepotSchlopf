//! R35 für den Kurzfrist-Testbroker. Jeder Aufruf verarbeitet eine Meldung
//! oder einen Zeitschritt. Weder der Langfristpilot noch der Echtversand
//! implementieren diese Schnittstelle. Beim Wiederanlauf zuerst abgleichen.
use crate::{
    Art, AuftragsLage, AuftragsZustand as Z, Journal, JournalFehler, Konto, KontoOrder,
    KontoStatus, Kontoauszug, KursBeleg, Meldung, Stand, bereichshalt, postausgang,
};
use depot_kern::{Cent, Datum, Grenzen, Herkunft, Isin, Kurse, TopfId, Zeitpunkt};
use depot_regelwerk::{GenehmigterAuftrag, Richtung};
use std::collections::BTreeMap;

const NEUVERSUCH: i64 = 30;
const SCHUTZFRIST: i64 = 60;

/// Bestätigung eines aktiven, unbefristeten Verkaufsstopps zum Marktpreis.
/// Eine Eingangsbestätigung oder eine lokal errechnete Schwelle genügt nie.
#[derive(Clone, Debug)]
pub struct AktiverStopp {
    pub broker_id: u64,
    pub kauf: u64,
    pub isin: Isin,
    pub stueck: u64,
    pub schwelle: Cent,
}

/// Vollständige einheitliche Antwort. Bei unklarer Orderlage liefert der
/// Broker keine Sicht. Eine leere Stoppliste bestätigt das Fehlen von Stopps.
#[derive(Debug)]
pub struct Sicht {
    pub abruf: Zeitpunkt,
    pub auszug: Kontoauszug,
    pub orders: BTreeMap<u64, KontoOrder>,
    pub stopps: Vec<AktiverStopp>,
    pub kurs: Option<KursBeleg>,
}

impl Konto for Sicht {
    fn auszug(&self) -> Kontoauszug {
        self.auszug.clone()
    }
    fn order(&self, nr: u64) -> Option<KontoOrder> {
        self.orders.get(&nr).cloned()
    }
}

/// Nur für das isolierte Papiermodell. Jede Anforderung ist bis zum
/// Folgeabgleich unbestätigt. Stoppänderungen ersetzen die Gesamtmenge.
pub trait Schutzbroker {
    fn lesen(&mut self, kauf: u64) -> Option<Sicht>;
    fn setze_stopp(&mut self, kauf: u64, isin: &Isin, stueck: u64, schwelle: Cent);
    fn storniere_rest(&mut self, kauf: u64, rest: u64);
    fn sende_ausstieg(&mut self, auftrag: &GenehmigterAuftrag);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schutz {
    Ungewiss,
    StoppAngefordert,
    ReststornoAngefordert,
    VerkaufOffen,
    Bestaetigt(u64),
    Verkauft,
}

struct Position {
    kauf: u64,
    topf: TopfId,
    isin: Isin,
    bestand: u64,
    rest: u64,
}

fn fehler(text: &str) -> JournalFehler {
    JournalFehler::Halt(format!("Schutz ungewiss. {text}"))
}

impl Position {
    fn aus(stand: &Stand, kauf: u64) -> Result<Self, JournalFehler> {
        let lage = stand
            .auftrag(kauf)
            .filter(|l| {
                l.beleg.richtung == Richtung::Kauf
                    && l.beleg.stopp_bp.is_some()
                    && l.gefuellt() > 0
                    && stand.ausstiegsreserve(kauf).is_some()
            })
            .ok_or_else(|| fehler("Kein belegter Kurzfristkauf."))?;
        let isin = lage.beleg.isin.clone();
        let topf = lage.beleg.topf;
        let bestand = stand
            .toepfe()
            .get(&topf)
            .ok_or_else(|| fehler("Topf fehlt."))?
            .stueck(&isin);
        let rest = if lage.zustand.offen() {
            lage.offen_stueck()
        } else {
            0
        };
        Ok(Self {
            kauf,
            topf,
            isin,
            bestand,
            rest,
        })
    }

    fn passt(&self, l: &AuftragsLage) -> bool {
        l.beleg.topf == self.topf && l.beleg.isin == self.isin
    }

    fn gedeckt(&self, stand: &Stand, sicht: &Sicht) -> Option<u64> {
        match sicht.stopps.as_slice() {
            [] => Some(0),
            [s] if s.kauf == self.kauf
                && s.broker_id > 0
                && s.isin == self.isin
                && s.stueck > 0
                && s.stueck <= self.bestand
                && Some(s.schwelle) == stand.stoppkurs(self.topf, &self.isin) =>
            {
                Some(s.stueck)
            }
            _ => None,
        }
    }

    fn ausstieg_belegt(&self, stand: &Stand, sicht: &Sicht) -> bool {
        self.rest == 0
            && sicht.stopps.is_empty()
            && stand.ausstiegsreserve(self.kauf) == Some(Cent::NULL)
            && stand
                .auftraege()
                .iter()
                .rev()
                .find(|l| l.beleg.nr > self.kauf && self.passt(l) && l.gefuellt() > 0)
                .is_some_and(|l| {
                    l.beleg.richtung == Richtung::Verkauf
                        && l.beleg.anlass.zwingend()
                        && vollstaendig(l, sicht)
                })
    }
}

/// Auch eine bereits abgeschlossene Order muss in der neuen Sicht wieder
/// auftauchen. Die Übereinstimmung des Saldos allein belegt keinen Verkauf.
fn vollstaendig(lage: &AuftragsLage, sicht: &Sicht) -> bool {
    sicht.orders.get(&lage.beleg.nr).is_some_and(|o| {
        matches!(
            (lage.zustand, o.status),
            (Z::Teilgefuellt, KontoStatus::Offen)
                | (Z::Gefuellt, KontoStatus::Gefuellt)
                | (Z::Storniert, KontoStatus::Storniert)
                | (Z::Verfallen, KontoStatus::Verfallen)
        ) && o.ausfuehrungen == lage.ausfuehrungen
            && o.versand == lage.versand.zip(lage.frist)
    })
}

struct Schritt {
    tag: Datum,
    jetzt: Zeitpunkt,
    beginn: Zeitpunkt,
    letzter: Zeitpunkt,
    zustand: Option<Schutz>,
    menge: u64,
}

impl Schritt {
    fn laden(stand: &Stand, kauf: u64, jetzt: Zeitpunkt) -> Result<Self, JournalFehler> {
        let tag = jetzt
            .frankfurt_tag()
            .ok_or_else(|| fehler("Datum fehlt."))?;
        let schluessel = format!("R35 {kauf} ");
        let Some(zeile) = stand
            .beobachtungen()
            .iter()
            .rev()
            .find_map(|(_, text)| text.strip_prefix(&schluessel))
        else {
            return Ok(Self {
                tag,
                jetzt,
                beginn: jetzt,
                letzter: jetzt,
                zustand: None,
                menge: 0,
            });
        };
        let unlesbar = || fehler("Schutzverlauf unlesbar.");
        let mut f = zeile.split_whitespace();
        let letzter = f.next().and_then(Zeitpunkt::lies).ok_or_else(unlesbar)?;
        let beginn = f.next().and_then(Zeitpunkt::lies).ok_or_else(unlesbar)?;
        let menge = f.next().and_then(|v| v.parse().ok()).ok_or_else(unlesbar)?;
        let zustand = match f.next() {
            Some("ungewiss") => Schutz::Ungewiss,
            Some("stopp") => Schutz::StoppAngefordert,
            Some("storno") => Schutz::ReststornoAngefordert,
            Some("verkauf") => Schutz::VerkaufOffen,
            Some("aktiv") => Schutz::Bestaetigt(menge),
            Some("verkauft") => Schutz::Verkauft,
            _ => return Err(unlesbar()),
        };
        if beginn > letzter || jetzt < letzter || f.next().is_some() {
            return Err(unlesbar());
        }
        Ok(Self {
            tag,
            jetzt,
            beginn,
            letzter,
            zustand: Some(zustand),
            menge,
        })
    }

    fn merke(&self, j: &mut Journal, p: &Position, neu: Schutz) -> Result<Schutz, JournalFehler> {
        let name = match neu {
            Schutz::Ungewiss => "ungewiss",
            Schutz::StoppAngefordert => "stopp",
            Schutz::ReststornoAngefordert => "storno",
            Schutz::VerkaufOffen => "verkauf",
            Schutz::Bestaetigt(_) => "aktiv",
            Schutz::Verkauft => "verkauft",
        };
        if self.zustand != Some(neu) || self.menge != p.bestand || neu == Schutz::Ungewiss {
            j.beobachte(
                self.tag,
                &format!(
                    "R35 {} {} {} {} {name}",
                    p.kauf, self.jetzt, self.beginn, p.bestand
                ),
            )?;
        }
        Ok(neu)
    }

    // Eine Verbindungsstörung darf eine offene Anforderung nicht vergessen.
    fn letzte_aktion(stand: &Stand, kauf: u64) -> Option<(&str, u64)> {
        let start = format!("R35 {kauf} ");
        stand.beobachtungen().iter().rev().find_map(|(_, text)| {
            let mut teile = text.strip_prefix(&start)?.split_whitespace().rev();
            let aktion = teile.next()?;
            let stueck = teile.next()?.parse().ok()?;
            (aktion != "ungewiss").then_some((aktion, stueck))
        })
    }

    fn bestaetige(
        &self,
        j: &mut Journal,
        p: &Position,
        sicht: &Sicht,
    ) -> Result<Schutz, JournalFehler> {
        let [s] = sicht.stopps.as_slice() else {
            return self.ungewiss(j, p);
        };
        let text = format!(
            "Kauf {} · Broker-Stopp {} für {} Stück {} aktiv bei {} Cent.",
            p.kauf, s.broker_id, s.stueck, s.isin, s.schwelle.0
        );
        if self.zustand != Some(Schutz::Bestaetigt(s.stueck))
            || j.stand()
                .begruendungen()
                .iter()
                .rev()
                .find(|(_, wer, _)| wer == "Kurzfriststopp")
                .is_none_or(|(_, _, alt)| *alt != text)
        {
            j.begruende(self.tag, "Kurzfriststopp", &text)?;
        }
        self.merke(j, p, Schutz::Bestaetigt(s.stueck))
    }

    fn halt(&self, j: &mut Journal, p: &Position) -> Result<(), JournalFehler> {
        let daten = j
            .pfad
            .parent()
            .ok_or_else(|| fehler("Journalpfad fehlt."))?;
        let sperre = if matches!(bereichshalt::ist_bereichshalt(daten, daten), Ok(true)) {
            Ok(())
        } else {
            bereichshalt::setzen(daten)
        };
        let brief = postausgang::teilfuellung(daten, self.tag, p.kauf, &p.isin, p.bestand);
        if self.zustand != Some(Schutz::Ungewiss) || self.menge != p.bestand {
            j.begruende(self.tag, "Kurzfristschutz", &format!(
                "Papiergeld · Schutz ungewiss für {} Stück {}. Halt. Im Papierkonto Stopp und offene Aufträge prüfen.", p.bestand, p.isin
            ))?;
        }
        sperre.map_err(JournalFehler::Halt)?;
        brief.map_err(|_| fehler("Handy-Hinweis konnte nicht gespeichert werden."))
    }

    fn ungewiss(&self, j: &mut Journal, p: &Position) -> Result<Schutz, JournalFehler> {
        self.halt(j, p)?;
        self.merke(j, p, Schutz::Ungewiss)
    }
}

impl Journal {
    pub(crate) fn pruefe_kurzfristhalt(&self) -> Result<(), JournalFehler> {
        if self
            .stand()
            .beobachtungen()
            .iter()
            .any(|(_, text)| text.starts_with("R35 "))
        {
            let daten = self
                .pfad
                .parent()
                .ok_or_else(|| fehler("Journalpfad fehlt."))?;
            bereichshalt::pruefe(daten, daten).map_err(JournalFehler::Halt)?;
        }
        Ok(())
    }

    /// Auch ein Fehler vor dem regulären Abgleich darf eine bekannte
    /// Teilfüllung nicht ohne Halt, lokalen Hinweis und Nachricht lassen.
    /// Die Laufuhr erst bei einer betroffenen Teilfüllung und dann einmal
    /// für den gesamten Abbruch lesen. Bei fehlender Zeit bleibt der Halt.
    pub fn melde_schutzabbruch(
        &mut self,
        uhr: &dyn Fn() -> Option<Zeitpunkt>,
    ) -> Result<(), JournalFehler> {
        if self.stand().hat_ibkr_papier_start() {
            return Ok(());
        }
        let kaeufer: Vec<_> = self
            .stand()
            .offene_auftraege()
            .filter(|l| l.zustand == Z::Teilgefuellt)
            .filter_map(|l| {
                self.stand()
                    .auftraege()
                    .iter()
                    .rev()
                    .find(|k| {
                        k.beleg.topf == l.beleg.topf
                            && k.beleg.isin == l.beleg.isin
                            && k.beleg.richtung == Richtung::Kauf
                            && k.beleg.stopp_bp.is_some()
                            && k.gefuellt() > 0
                            && self
                                .stand()
                                .ausstiegsreserve(k.beleg.nr)
                                .is_some_and(|betrag| betrag > Cent::NULL)
                    })
                    .map(|k| k.beleg.nr)
            })
            .collect();
        if kaeufer.is_empty()
            || self
                .eintraege()
                .iter()
                .any(|(art, _)| matches!(art, Art::EchtVersand | Art::IbkrPilot))
        {
            return Ok(());
        }
        let daten = self
            .pfad
            .parent()
            .ok_or_else(|| fehler("Journalpfad fehlt."))?
            .to_owned();
        if daten.ends_with("echt") {
            return Ok(());
        }
        let jetzt = uhr();
        let mut ergebnis = Ok(());
        for kauf in kaeufer {
            let meldung = (|| {
                let p = Position::aus(self.stand(), kauf)?;
                let schritt = Schritt::laden(
                    self.stand(),
                    kauf,
                    jetzt.ok_or_else(|| fehler("Zeit fehlt."))?,
                )?;
                if schritt.zustand == Some(Schutz::Ungewiss) && p.bestand == schritt.menge {
                    return schritt.halt(self, &p);
                }
                schritt.ungewiss(self, &p).map(|_| ())
            })();
            if meldung.is_err() {
                let _ = bereichshalt::setzen(&daten);
                ergebnis = meldung;
            }
        }
        ergebnis
    }

    /// Bei der ersten Teilfüllung und bei jeder Mengenänderung aufrufen.
    /// Bei fehlender Verbindung darf frühestens nach 30 Sekunden wieder
    /// gelesen werden. Der Bereichshalt wird hier niemals aufgehoben.
    pub fn pruefe_papierschutz(
        &mut self,
        kauf: u64,
        jetzt: Zeitpunkt,
        broker: &mut impl Schutzbroker,
    ) -> Result<Schutz, JournalFehler> {
        let daten = self
            .pfad
            .parent()
            .ok_or_else(|| fehler("Journalpfad fehlt."))?
            .to_owned();
        if self.pfad != daten.join("journal.txt")
            || daten.ends_with("echt")
            || self.stand().hat_ibkr_papier_start()
            || self
                .eintraege()
                .iter()
                .any(|(art, _)| matches!(art, Art::EchtVersand | Art::IbkrPilot))
        {
            return Err(JournalFehler::Abgelehnt(
                "Nur im Kurzfrist-Papiermodell.".into(),
            ));
        }
        let p = Position::aus(self.stand(), kauf)?;
        let schritt = Schritt::laden(self.stand(), kauf, jetzt).inspect_err(|_| {
            let _ = bereichshalt::setzen(&daten);
        })?;
        if schritt.zustand == Some(Schutz::Ungewiss)
            && p.bestand == schritt.menge
            && jetzt
                .sekunden_seit(schritt.letzter)
                .is_none_or(|s| s < NEUVERSUCH)
        {
            return Ok(Schutz::Ungewiss);
        }
        let Some(sicht) = broker.lesen(kauf).filter(|s| s.abruf == jetzt) else {
            return schritt.ungewiss(self, &p);
        };
        // Ein abgeschlossener Kauf wird im allgemeinen Abgleich nicht mehr
        // abgefragt. Für R35 muss auch dieser Nachweis weiterhin stimmen.
        if self
            .stand()
            .auftrag(kauf)
            .is_none_or(|l| !l.zustand.offen() && !vollstaendig(l, &sicht))
        {
            return schritt.ungewiss(self, &p);
        }
        let abgleich = self.gleiche_kontosicht_ab(&sicht);
        let p = Position::aus(self.stand(), kauf)?;
        if !matches!(&abgleich, Ok(a) if a.is_empty())
            || !self
                .stand()
                .auftrag(kauf)
                .is_some_and(|l| vollstaendig(l, &sicht))
        {
            let halt = schritt.ungewiss(self, &p);
            abgleich?;
            return halt;
        }
        if p.bestand == 0 {
            return if p.ausstieg_belegt(self.stand(), &sicht) {
                schritt.merke(self, &p, Schutz::Verkauft)
            } else {
                schritt.ungewiss(self, &p)
            };
        }
        self.sichere_rest(&p, schritt, sicht, &daten, broker)
    }

    fn sichere_rest(
        &mut self,
        p: &Position,
        mut schritt: Schritt,
        sicht: Sicht,
        daten: &std::path::Path,
        broker: &mut impl Schutzbroker,
    ) -> Result<Schutz, JournalFehler> {
        let kauf = p.kauf;
        let jetzt = schritt.jetzt;
        let letzte = Schritt::letzte_aktion(self.stand(), kauf);
        let gedeckt = match p.gedeckt(self.stand(), &sicht) {
            Some(menge) => menge,
            None if matches!(sicht.stopps.as_slice(), [s] if s.kauf == kauf && s.isin == p.isin
                && s.broker_id > 0 && s.stueck > p.bestand && letzte == Some(("aktiv",s.stueck))
                && Some(s.schwelle) == self.stand().stoppkurs(p.topf,&p.isin)) =>
            {
                0
            }
            None => return schritt.ungewiss(self, p),
        };
        let verkauf_offen = self
            .stand()
            .offene_auftraege()
            .any(|l| p.passt(l) && l.beleg.richtung == Richtung::Verkauf);
        if gedeckt == p.bestand {
            return schritt.bestaetige(self, p, &sicht);
        }
        if bereichshalt::pruefe_gemeinsam(daten).is_err() {
            return schritt.ungewiss(self, p);
        }
        if matches!(schritt.zustand, Some(Schutz::Bestaetigt(_))) {
            schritt.beginn = jetzt;
        }
        let frist = jetzt
            .sekunden_seit(schritt.beginn)
            .is_none_or(|s| s >= SCHUTZFRIST);
        // Auch nach einer längeren Trennung zuerst Schutz anfordern.
        // Der nächste Abgleich übernimmt die bereits abgelaufene Frist.
        if !frist || letzte.is_none() {
            if letzte != Some(("stopp", p.bestand)) {
                let schwelle = self
                    .stand()
                    .stoppkurs(p.topf, &p.isin)
                    .ok_or_else(|| fehler("Stopp fehlt."))?;
                schritt.merke(self, p, Schutz::StoppAngefordert)?;
                broker.setze_stopp(kauf, &p.isin, p.bestand, schwelle);
            }
            return Ok(Schutz::StoppAngefordert);
        }
        let storno_offen = matches!(letzte, Some(("storno", _)));
        schritt.halt(self, p)?;
        if p.rest > 0 {
            if !storno_offen {
                schritt.merke(self, p, Schutz::ReststornoAngefordert)?;
                broker.storniere_rest(kauf, p.rest);
            }
            return Ok(Schutz::ReststornoAngefordert);
        }
        if verkauf_offen {
            return schritt.merke(self, p, Schutz::VerkaufOffen);
        }
        self.sende_papierausstieg(p, &schritt, gedeckt, sicht.kurs, broker)
    }

    fn sende_papierausstieg(
        &mut self,
        p: &Position,
        schritt: &Schritt,
        gedeckt: u64,
        beleg: Option<KursBeleg>,
        broker: &mut impl Schutzbroker,
    ) -> Result<Schutz, JournalFehler> {
        let Some(k) = beleg.filter(|b| {
            b.isin() == &p.isin
                && b.abruf() == schritt.jetzt
                && b.kurs().herkunft() == Herkunft::Broker
                && b.kurs().zeitpunkt().frankfurt_tag() == Some(schritt.tag)
        }) else {
            return schritt.merke(self, p, Schutz::Ungewiss);
        };
        let kurse = Kurse::neu(schritt.jetzt, vec![(p.isin.clone(), k.kurs().clone())])
            .map_err(|_| fehler("Kurs ungültig."))?;
        let topf = self
            .stand()
            .toepfe()
            .get(&p.topf)
            .ok_or_else(|| fehler("Topf fehlt."))?;
        let Some(verkauf) = depot_regelwerk::papierprobe::schutzverkauf(
            topf,
            &p.isin,
            gedeckt,
            &kurse,
            &mut self.kennungsvergabe(),
        ) else {
            return schritt.merke(self, p, Schutz::Ungewiss);
        };
        let a = verkauf.auftrag();
        if !verkauf.ist_papierprobe()
            || a.richtung != Richtung::Verkauf
            || a.stueck.checked_add(gedeckt) != Some(p.bestand)
        {
            return Err(fehler("Schutzverkauf nicht gedeckt."));
        }
        let gebuehr = a
            .limit
            .mal_stueck(a.stueck)
            .and_then(|v| Grenzen::standard().gebuehren().fuer(v))
            .ok_or_else(|| fehler("Gebühr nicht berechenbar."))?;
        let kosten = crate::stand::HandelskostenBeleg::neu(Some(schritt.tag), gebuehr);
        self.belege_kurs(&k)?;
        // Die Deckung wird beim Anhängen gegen die aktuelle Position samt
        // allen Reservierungen geprüft. Nach Versandabsicht nur abgleichen.
        self.schreibe_auftrag(p.topf, &verkauf, None, Some(kosten))?;
        self.melde(a.kennung.nr(), &Meldung::Gesendet)?;
        schritt.merke(self, p, Schutz::VerkaufOffen)?;
        broker.sende_ausstieg(&verkauf);
        Ok(Schutz::VerkaufOffen)
    }
}
