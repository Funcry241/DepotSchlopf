//! Ein Reststorno ist keine Ausführungsmeldung. Der normale Abgleich liest
//! danach neu, auch wenn zwischen Abruf und Storno noch Stücke gefüllt wurden.
use super::{DATEN, STOP, Sitzung, verlaufswerte};
use crate::{versand, vorpruefung};
use depot_journal::{
    AuftragsBeleg, Journal, KontoStatus, bereichshalt, echtversand::Versandabsicht,
    ibkr_auftrag::Brokerausfall,
};
use depot_kern::{Cent, Datum, Rundung, messlatte::ibkr::Profil};
use depot_regelwerk::{Richtung, langfrist};
use ibapi::orders::{Order, OrderData};
use std::path::Path;

pub(super) fn identitaet(
    echo: &OrderData,
    soll: &Order,
    gesendet: Option<u64>,
    gebucht: Option<u64>,
) -> Result<u64, Brokerausfall> {
    let id = versand::pruefe_orderdaten(echo, &echo.contract, soll)?.ok_or(DATEN)?;
    if !versand::handelskontrakt(&echo.contract)
        || gesendet.is_some_and(|p| p != id)
        || gebucht.is_some_and(|p| p != id)
    {
        return Err(DATEN);
    }
    Ok(id)
}

// Kein stiller Wechsel auf einen unimplementierten Verkaufs- oder Brokerstopp.
pub(super) fn profil(p: &Profil) -> bool {
    !p.margin_erlaubt
        && p.verkaufserloes_nur_nach_gutschrift
        && p.schutz.notbremse_storniert_kauforders
        && p.schutz.notbremse_verkauf_nur_nach_bestaetigung
        && !p.schutz.schutzstopp_beim_broker
}

pub(super) fn wert(
    journal: &mut Journal,
    pfad: &Path,
    tag: Datum,
    wert: Cent,
) -> Result<bool, &'static str> {
    let p = journal.stand().echtprofil().ok_or(STOP)?;
    let halt = bereichshalt::wertpruefung(pfad, || {
        let (start, hoch, alt) = verlaufswerte(journal.stand(), tag).ok_or(STOP)?;
        if alt || langfrist::verlusthalt(wert, start, hoch, &p.schutz).ok_or(STOP)? {
            return Ok(true);
        }
        let text = format!("echt-wert-v1;{}", wert.0);
        if journal.stand().beobachtungen().last() != Some(&(tag, text.clone())) {
            journal.beobachte(tag, &text).map_err(|_| STOP)?;
        }
        Ok(false)
    })
    .map_err(|_| STOP)?;
    if halt {
        let text = format!("echt-verlustpruefung-gesperrt-v1;{}", wert.0);
        if journal.stand().beobachtungen().last() != Some(&(tag, text.clone())) {
            journal.beobachte(tag, &text).map_err(|_| STOP)?;
        }
    }
    Ok(halt)
}

fn fehlender_kurs(e: Brokerausfall) -> bool {
    matches!(
        e,
        Brokerausfall::GeldOderBriefkursFehlt | Brokerausfall::VortagesschlussFehlt
    )
}

fn restpruefung(
    journal: &mut Journal,
    pfad: &Path,
    bewertung: Option<Result<(Datum, Cent), Brokerausfall>>,
    halt: impl Fn() -> Result<bool, Brokerausfall>,
    storno: impl FnOnce(&mut Journal) -> Result<(), Brokerausfall>,
) -> Result<(), Brokerausfall> {
    if matches!(bewertung, Some(Err(Brokerausfall::Unvollstaendig))) {
        return Err(DATEN);
    }
    let p = journal.stand().echtprofil().ok_or(DATEN)?;
    if !halt()? {
        match bewertung.ok_or(DATEN)? {
            Ok((tag, w)) => {
                wert(journal, pfad, tag, w).map_err(|_| DATEN)?;
            }
            Err(e) if fehlender_kurs(e) => {
                return bei_stornorecht(p, || storno(journal));
            }
            Err(e) => return Err(e),
        }
    }
    if !halt()? {
        return Ok(());
    }
    bei_stornorecht(p, || storno(journal))
}

/// Ein Bestandswiderspruch sperrt die Abrechnung auch nach erfolgreichem
/// Stornoversuch. Der Aufrufer prüft vor dem Versand Order und Konto erneut.
pub fn bestandspruefung<T>(
    journal: &mut Journal,
    bereich: &super::Bereich<super::Echt>,
    absicht: &Versandabsicht,
    id: u64,
    lesen: impl FnOnce() -> Result<(u64, T), Brokerausfall>,
    storno: impl FnOnce(&mut Journal) -> Result<(), Brokerausfall>,
) -> Result<Option<T>, Brokerausfall> {
    use depot_journal::datei::Schutzbefund;
    match journal
        .schutzbefund(bereich, absicht, id, lesen)
        .map_err(|_| DATEN)?
    {
        Schutzbefund::Abruf(wert) => Ok(wert),
        Schutzbefund::Widerspruch => {
            let pfad = bereich.daten();
            restpruefung(
                journal,
                pfad,
                None,
                || bereichshalt::ist_bereichshalt(pfad, pfad).map_err(|_| DATEN),
                storno,
            )?;
            Err(DATEN)
        }
    }
}

fn abriss_storno(
    journal: &mut Journal,
    pfad: &Path,
    storno: impl FnOnce(&mut Journal) -> Result<(), Brokerausfall>,
) -> Result<(), Brokerausfall> {
    let halt = || bereichshalt::ist_bereichshalt(pfad, pfad).map_err(|_| DATEN);
    if !halt()? {
        bereichshalt::setzen(pfad).map_err(|_| DATEN)?;
    }
    restpruefung(journal, pfad, None, halt, storno)
}

fn bei_stornorecht(
    p: &Profil,
    storno: impl FnOnce() -> Result<(), Brokerausfall>,
) -> Result<(), Brokerausfall> {
    if !p.schutz.notbremse_storniert_kauforders {
        return Err(DATEN);
    }
    storno()
}

fn sichere_halt<T>(
    pfad: &Path,
    ergebnis: Result<T, Brokerausfall>,
    halt: impl FnOnce() -> Result<bool, Brokerausfall>,
) -> Result<T, Brokerausfall> {
    if matches!(ergebnis, Err(Brokerausfall::Unvollstaendig)) && !halt()? {
        bereichshalt::setzen(pfad).map_err(|_| DATEN)?;
    }
    ergebnis
}

#[derive(Clone, Copy)]
pub(super) struct Kennung {
    pub id: u64,
    pub api: (i32, i32),
}

impl Sitzung<'_> {
    fn halt(&self) -> Result<bool, Brokerausfall> {
        Ok(bereichshalt::nothalt_aktiv(self.daten).map_err(|_| DATEN)?
            || bereichshalt::ist_bereichshalt(self.daten, self.bereich.daten())
                .map_err(|_| DATEN)?)
    }

    pub(super) fn lese_order(
        &self,
        a: &Versandabsicht,
        auftrag: &AuftragsBeleg,
        erste: Option<Kennung>,
    ) -> Result<super::Brokerorder, Brokerausfall> {
        sichere_halt(
            self.bereich.daten(),
            self.orderbeleg(a, auftrag, erste),
            || self.halt(),
        )
    }

    pub(super) fn schuetzen(
        &self,
        absicht: &Versandabsicht,
        auftrag: &AuftragsBeleg,
    ) -> Result<Option<Kennung>, Brokerausfall> {
        let mut erste = None;
        sichere_halt(
            self.bereich.daten(),
            self.pruefe_rest(absicht, auftrag, &mut erste),
            || self.halt(),
        )?;
        Ok(erste)
    }

    pub(super) fn schutzjournal(
        &self,
        absicht: &Versandabsicht,
        auftrag: &AuftragsBeleg,
        id: u64,
    ) -> Result<Journal, Brokerausfall> {
        let bereich = self.bereich;
        let journal = Journal::oeffnen(&bereich.daten().join("journal.txt")).map_err(|_| DATEN)?;
        let stand = journal.stand();
        if journal.echtversand_absicht(absicht.nr()).as_ref() != Some(absicht)
            || stand
                .auftrag(absicht.nr())
                .is_none_or(|o| &o.beleg != auftrag || !o.zustand.beim_broker())
            || stand
                .echt_broker_id(absicht.nr())
                .is_some_and(|alt| alt != id)
        {
            return Err(DATEN);
        }
        bereich.pruefe_schutzlauf().map_err(|_| DATEN)?;
        self.gesund()?;
        Ok(journal)
    }

    fn bewerte_rest(
        &self,
        absicht: &Versandabsicht,
        auftrag: &AuftragsBeleg,
        (stueck, bargeld): (u64, Cent),
        details: vorpruefung::Kontraktpaar<'_>,
    ) -> Result<(Datum, Cent), Brokerausfall> {
        if u64::try_from(details.0.contract.contract_id).ok() != absicht.kontrakt() {
            return Err(DATEN);
        }
        let (markt, _) = vorpruefung::echtkurse(&self.client, details)?;
        if Some(markt.id) != absicht.kontrakt() || markt.isin != auftrag.isin {
            return Err(DATEN);
        }
        let jetzt = depot_sammler::jetzt().ok_or(Brokerausfall::KeineAntwort)?;
        if !markt.markt_passt(jetzt) {
            return Err(DATEN);
        }
        let wert = markt
            .geld
            .mal_stueck(1, Rundung::Ab)
            .and_then(|g| g.mal_stueck(stueck))
            .and_then(|v| v.checked_add(bargeld))
            .ok_or(DATEN)?;
        Ok((jetzt.frankfurt_tag().ok_or(DATEN)?, wert))
    }

    fn pruefe_rest(
        &self,
        absicht: &Versandabsicht,
        auftrag: &AuftragsBeleg,
        erste: &mut Option<Kennung>,
    ) -> Result<(), Brokerausfall> {
        let bereich = self.bereich;
        if auftrag.richtung != Richtung::Kauf {
            return Ok(());
        }
        let soll = versand::limitorder(
            bereich.konto(),
            absicht.referenz(),
            auftrag.richtung,
            auftrag.limit,
            auftrag.stueck,
        )?;
        let gebucht = self.stand.echt_broker_id(absicht.nr());
        let kennung = |o: &OrderData| identitaet(o, &soll, self.broker_id, gebucht);
        let passt = |o: &OrderData| kennung(o).map(|_| ());
        let blick = super::orderstand(
            &self.client,
            self.daten,
            bereich,
            absicht,
            auftrag,
            &self.stand,
            (self.broker_id, None, passt),
        )?;
        let id = kennung(&blick.echo)?;
        *erste = Some(Kennung {
            id,
            api: (blick.echo.order.client_id, blick.echo.order_id),
        });
        if blick.zustand != KontoStatus::Offen {
            return Ok(());
        }
        let mut journal = self.schutzjournal(absicht, auftrag, id)?;
        let stornieren = |journal: &mut Journal, kurs_fehlt| {
            let api_id = versand::stornoziel(&blick.echo, self.client.client_id())?;
            self.storno(absicht, auftrag, journal, &soll, (id, api_id), kurs_fehlt)
        };
        if journal.schutzabriss(absicht, id).map_err(|_| DATEN)? {
            return abriss_storno(&mut journal, bereich.daten(), |j| stornieren(j, false));
        }
        let grenzen = journal.schutzgrenzen(absicht, id).map_err(|_| DATEN)?;
        let mut bestandskonflikt = false;
        let saldo = bestandspruefung(
            &mut journal,
            bereich,
            absicht,
            id,
            || {
                let saldo = blick.schutzsaldo(
                    |n| {
                        if !grenzen.contains(&n) {
                            bestandskonflikt = true;
                            return Err(DATEN);
                        }
                        Ok(())
                    },
                    passt,
                )?;
                let bestand = &saldo.bestand;
                let n = bestand.get(&auftrag.isin).copied().unwrap_or_default();
                Ok((n, (n, saldo.bargeld)))
            },
            |j| stornieren(j, false),
        );
        if bestandskonflikt {
            // Der Einzelwert ist kein Paar. Erst nach Halt und erneutem
            // Nachweis des Ziels den offenen Kaufrest zurückziehen.
            if bereichshalt::ist_bereichshalt(bereich.daten(), bereich.daten())
                .map_err(|_| DATEN)?
            {
                stornieren(&mut journal, false)?;
            }
            return Err(DATEN);
        }
        let saldo = saldo?;
        let bewertung = if self.halt()? {
            None
        } else {
            Some(saldo.ok_or(Brokerausfall::KeineAntwort).and_then(|saldo| {
                self.bewerte_rest(absicht, auftrag, saldo, blick.schutzkontrakt()?.paar())
            }))
        };
        let kurs_fehlt = matches!(bewertung, Some(Err(e)) if fehlender_kurs(e));
        restpruefung(
            &mut journal,
            bereich.daten(),
            bewertung,
            || self.halt(),
            |journal| stornieren(journal, kurs_fehlt),
        )
    }

    fn storno(
        &self,
        absicht: &Versandabsicht,
        auftrag: &AuftragsBeleg,
        journal: &mut Journal,
        soll: &Order,
        (id, api_id): (u64, i32),
        kurs_fehlt: bool,
    ) -> Result<(), Brokerausfall> {
        let bereich = self.bereich;
        bereich.pruefe_schutzlauf().map_err(|_| DATEN)?;
        let neu = super::orderstand(
            &self.client,
            self.daten,
            bereich,
            absicht,
            auftrag,
            journal.stand(),
            (Some(id), Some((self.client.client_id(), api_id)), |o| {
                identitaet(
                    o,
                    soll,
                    Some(id),
                    journal.stand().echt_broker_id(absicht.nr()),
                )?;
                if matches!(
                    o.order_state.status,
                    ibapi::orders::OrderStatusKind::PreSubmitted
                        | ibapi::orders::OrderStatusKind::Submitted
                ) && versand::stornoziel(o, self.client.client_id())? != api_id
                {
                    return Err(DATEN);
                }
                Ok(())
            }),
        )?;
        let ziel = zweitblick(neu.zustand, || {
            if versand::stornoziel(&neu.echo, self.client.client_id())? != api_id {
                return Err(DATEN);
            }
            neu.konto_pruefen()?;
            self.gesund()?;
            bereich.pruefe_schutzlauf().map_err(|_| DATEN)?;
            identitaet(
                &neu.echo,
                soll,
                Some(id),
                journal.stand().echt_broker_id(absicht.nr()),
            )?;
            if !kurs_fehlt && !self.halt()? {
                return Err(DATEN);
            }
            Ok(neu.echo)
        })?;
        let Some(echo) = ziel else {
            return Ok(());
        };
        let tag = absicht.zeit().frankfurt_tag().ok_or(DATEN)?;
        mit_stornovermerk(journal, tag, absicht.nr(), id, |_| {
            // Zwischen dem letzten Abruf und dem Versand liegt eine
            // synchrone Journaloperation. Die Berechtigung erneut prüfen.
            bereich.pruefe_schutzlauf().map_err(|_| DATEN)?;
            self.gesund()?;
            if !kurs_fehlt && !self.halt()? {
                return Err(DATEN);
            }
            versand::kaufrest(&self.client, &echo)?;
            self.gesund()
        })
    }
}

fn zweitblick(
    zustand: KontoStatus,
    pruefen: impl FnOnce() -> Result<OrderData, Brokerausfall>,
) -> Result<Option<OrderData>, Brokerausfall> {
    if zustand != KontoStatus::Offen {
        return Ok(None);
    }
    pruefen().map(Some)
}

fn mit_stornovermerk(
    journal: &mut Journal,
    tag: Datum,
    nr: u64,
    id: u64,
    senden: impl FnOnce(&Journal) -> Result<(), Brokerausfall>,
) -> Result<(), Brokerausfall> {
    let pin = format!("echt-reststorno-v1;{nr};{id}");
    if !journal
        .stand()
        .beobachtungen()
        .iter()
        .any(|(_, t)| t == &pin)
    {
        journal.beobachte(tag, &pin).map_err(|_| DATEN)?;
    }
    senden(journal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::{
        Topf, TopfId,
        messlatte::ibkr::{LANGFRIST, PLAN_ECHT},
    };
    use ibapi::{
        contracts::Contract,
        orders::{OrderState, OrderStatusKind},
    };

    #[test]
    fn halt_ohne_profilrecht_ruft_keinen_storno_auf() {
        for mut p in [LANGFRIST, PLAN_ECHT] {
            for erlaubt in [false, true] {
                p.schutz.notbremse_storniert_kauforders = erlaubt;
                let mut aufgerufen = false;
                let ergebnis = bei_stornorecht(&p, || {
                    aufgerufen = true;
                    Ok(())
                });
                assert_eq!((aufgerufen, ergebnis.is_ok()), (erlaubt, erlaubt));
            }
        }
    }

    #[test]
    fn profilgrenzen_wirken_oder_sperren() {
        for p in [LANGFRIST, PLAN_ECHT] {
            assert!(profil(&p));
            for aendern in [
                (|q: &mut Profil| q.margin_erlaubt = true) as fn(&mut Profil),
                |q| q.verkaufserloes_nur_nach_gutschrift = false,
                |q| q.schutz.notbremse_storniert_kauforders = false,
                |q| q.schutz.notbremse_verkauf_nur_nach_bestaetigung = false,
                |q| q.schutz.schutzstopp_beim_broker = true,
            ] {
                let mut neu = p;
                aendern(&mut neu);
                assert!(!profil(&neu));
            }
            let mut s = p.schutz;
            let halt = |s: &depot_kern::messlatte::ibkr::Schutz| {
                langfrist::verlusthalt(Cent(95_000), Cent(100_000), Cent(100_000), s)
            };
            assert_eq!(halt(&s), Some(true));
            s.halt_tagesverlust_bp = 501;
            assert_eq!(halt(&s), Some(false));
            let hoch = |s: &depot_kern::messlatte::ibkr::Schutz| {
                langfrist::verlusthalt(Cent(80_000), Cent(80_000), Cent(100_000), s)
            };
            assert_eq!(hoch(&s), Some(true));
            s.notbremse_hochstand_bp = 2001;
            assert_eq!(hoch(&s), Some(false));
        }
    }

    #[test]
    fn verlust_bleibt_trotz_erholung_und_neustart() -> Result<(), String> {
        pruefe_verlust(&["alt", "fehler", "abbruch"])
    }

    #[test]
    fn offener_rest_storno_erst_nach_halt_und_abbruch_bleibt_gesperrt() -> Result<(), String> {
        pruefe_verlust(&["neu"])
    }

    fn pruefe_stornovermerk(j: &Journal) {
        let n = j
            .stand()
            .beobachtungen()
            .iter()
            .filter(|(_, t)| t == "echt-reststorno-v1;1;4711")
            .count();
        assert_eq!(n, 1);
    }

    fn pruefe_verlust(faelle: &[&str]) -> Result<(), String> {
        let tag = Datum::lies("2026-11-02").ok_or("Tag")?;
        for &fall in faelle {
            let dir = std::env::temp_dir().join(format!("verlust-{}-{fall}", std::process::id()));
            std::fs::create_dir(&dir).map_err(|e| format!("{e:?}"))?;
            let pfad = dir.join("journal.txt");
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            j.setze_topf(&Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?)
                .map_err(|e| format!("{e:?}"))?;
            assert!(!wert(&mut j, &dir, tag, Cent(100_000))?);
            match fall {
                "alt" => j
                    .beobachte(tag, "echt-wert-v1;94000")
                    .map_err(|e| format!("{e:?}"))?,
                "neu" => {
                    let halt = || bereichshalt::ist_bereichshalt(&dir, &dir).map_err(|_| DATEN);
                    let mut storniert = false;
                    restpruefung(&mut j, &dir, Some(Ok((tag, Cent(99_000)))), halt, |_| {
                        Err(DATEN)
                    })
                    .map_err(|_| "Storno ohne Halt")?;
                    let abbruch = restpruefung(
                        &mut j,
                        &dir,
                        Some(Ok((tag, Cent(94_000)))),
                        halt,
                        |journal| {
                            assert!(halt()?);
                            mit_stornovermerk(journal, tag, 1, 4711, |j| {
                                pruefe_stornovermerk(j);
                                assert!(!storniert);
                                storniert = true;
                                Err(Brokerausfall::KeineAntwort)
                            })
                        },
                    );
                    assert!(storniert && matches!(abbruch, Err(Brokerausfall::KeineAntwort)));
                }
                "fehler" => {
                    assert!(bereichshalt::wertpruefung(&dir, || Err("Schreibfehler")).is_err());
                }
                _ => {
                    std::fs::create_dir(dir.join("halt-generation.txt.tmp"))
                        .map_err(|e| format!("{e:?}"))?;
                    assert!(wert(&mut j, &dir, tag, Cent(94_000)).is_err());
                }
            }
            drop(j);
            let mut neu = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            if fall == "neu" {
                pruefe_stornovermerk(&neu);
            }
            assert!(wert(
                &mut neu,
                &dir,
                tag.plus_tage(1).ok_or("Tag")?,
                Cent(94_400)
            )?);
            assert!(bereichshalt::ist_bereichshalt(&dir, &dir)?);
            drop(neu);
            std::fs::remove_dir_all(dir).map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }

    #[test]
    fn abrufausfall_ist_kein_verlust_und_kursausfall_schuetzt_den_rest() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("restkurs-{}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        let pfad = dir.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        j.setze_topf(&Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?)
            .map_err(|e| format!("{e:?}"))?;
        for e in [
            Brokerausfall::KeineAntwort,
            Brokerausfall::GeldOderBriefkursFehlt,
            Brokerausfall::VortagesschlussFehlt,
        ] {
            let mut aufgerufen = false;
            let befund = restpruefung(
                &mut j,
                &dir,
                Some(Err(e)),
                || Ok(false),
                |_| {
                    aufgerufen = true;
                    Ok(())
                },
            );
            assert_eq!(aufgerufen, e != Brokerausfall::KeineAntwort);
            assert_eq!(befund.is_ok(), aufgerufen);
            assert!(!bereichshalt::ist_bereichshalt(&dir, &dir)?);
        }
        let mut versuche = 0;
        for antwort in [Err(Brokerausfall::KeineAntwort), Ok(())] {
            let befund = abriss_storno(&mut j, &dir, |_| {
                assert!(bereichshalt::ist_bereichshalt(&dir, &dir).map_err(|_| DATEN)?);
                versuche += 1;
                antwort
            });
            assert_eq!(befund, antwort);
            assert!(bereichshalt::ist_bereichshalt(&dir, &dir)?);
        }
        assert_eq!(versuche, 2);
        drop(j);
        std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
    }

    #[test]
    fn gekreuzte_kurse_sperren_statt_storno_ohne_halt() -> Result<(), String> {
        let alt = depot_kern::Grenzen::standard()
            .kurs_hoechstalter_s()
            .checked_add(1)
            .ok_or("Frist")?;
        let fehlt = Brokerausfall::GeldOderBriefkursFehlt;
        for (geld, brief, alter, verbunden, erwartet, storno) in [
            (100.0, None, 0, true, fehlt, true),
            (100.0, Some(100.0), alt, true, fehlt, true),
            (
                100.0,
                Some(100.0),
                0,
                false,
                Brokerausfall::KeineAntwort,
                false,
            ),
            (100.0, None, -60, true, DATEN, false),
            (101.0, Some(100.0), 0, true, DATEN, false),
        ] {
            let dir = std::env::temp_dir().join(format!("restwiderspruch-{}", std::process::id()));
            std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
            let pfad = dir.join("journal.txt");
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            j.setze_topf(&Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?)
                .map_err(|e| format!("{e:?}"))?;
            let halt = || bereichshalt::ist_bereichshalt(&dir, &dir).map_err(|_| DATEN);
            assert_eq!(
                restpruefung(&mut j, &dir, Some(Err(DATEN)), || Ok(true), |_| Ok(())),
                Err(DATEN)
            );
            assert_eq!(halt(), Ok(false));
            let fehler = vorpruefung::kursprobe(geld, brief, alter, verbunden)
                .err()
                .ok_or("Kurs fehlt oder widerspricht")?;
            assert_eq!(fehler, erwartet);
            let mut gesendet = false;
            let befund = restpruefung(&mut j, &dir, Some(Err(fehler)), halt, |_| {
                gesendet = true;
                Ok(())
            });
            let ergebnis = sichere_halt(&dir, befund, halt);
            assert_eq!(gesendet, storno);
            assert_eq!(ergebnis, if storno { Ok(()) } else { Err(erwartet) });
            assert_eq!(halt(), Ok(erwartet == DATEN));
            drop(j);
            std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    #[test]
    fn abschluss_sichert_halt_auch_ohne_orderbeleg() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("abschluss-halt-{}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        let halt = || bereichshalt::ist_bereichshalt(&dir, &dir).map_err(|_| DATEN);
        for e in [Brokerausfall::KeineAntwort, DATEN] {
            let result = sichere_halt::<super::super::Brokerorder>(&dir, Err(e), halt);
            assert_eq!(result.err(), Some(e));
            assert_eq!(halt(), Ok(e == DATEN));
        }
        std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
    }

    #[test]
    fn nur_eigener_offener_kaufrest() -> Result<(), Brokerausfall> {
        let soll = versand::limitorder("U61723", "test", Richtung::Kauf, Cent(9600), 10)?;
        let mut echo = OrderData {
            order_id: 42,
            contract: Contract::stock("EUNL").build(),
            order: Order {
                perm_id: 4711,
                client_id: 357,
                ..soll.clone()
            },
            order_state: OrderState {
                status: OrderStatusKind::Submitted,
                ..OrderState::default()
            },
        };
        echo.contract.contract_id = 123;
        echo.contract.currency = "EUR".into();
        echo.contract.exchange = "SMART".into();
        let ziel = |e: &OrderData| {
            identitaet(e, &soll, Some(4711), Some(4711))?;
            versand::stornoziel(e, 357)
        };
        assert_eq!(ziel(&echo)?, 42);
        let pruefen = || {
            ziel(&echo)?;
            Ok(echo.clone())
        };
        let offen = zweitblick(KontoStatus::Offen, pruefen)?.ok_or(DATEN)?;
        assert_eq!(offen.order_id, 42);
        // Füllung zwischen den Abrufen. Auch ein vormals stimmiges
        // Echo darf jetzt weder geprüft noch zum Versand gereicht werden.
        for ende in [
            KontoStatus::Gefuellt,
            KontoStatus::Storniert,
            KontoStatus::Verfallen,
            KontoStatus::Abgelehnt,
        ] {
            assert!(zweitblick(ende, || Err(DATEN))?.is_none());
        }
        for aendern in [
            (|e: &mut OrderData| e.order.account.push('x')) as fn(&mut OrderData),
            |e| e.order.order_ref.push('x'),
            |e| e.order.perm_id = 4712,
            |e| e.order.client_id = 358,
            |e| e.order_id = 0,
            |e| e.order.action = ibapi::orders::Action::Sell,
            |e| e.order_state.status = OrderStatusKind::Filled,
        ] {
            let mut fremd = echo.clone();
            aendern(&mut fremd);
            assert!(
                zweitblick(KontoStatus::Offen, || {
                    ziel(&fremd)?;
                    Ok(fremd)
                })
                .is_err()
            );
        }
        Ok(())
    }
}
