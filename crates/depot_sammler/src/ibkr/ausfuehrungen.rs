//! Befristeter Ausführungsabruf der bestehenden IBKR-Papier-Sitzung.
//! Der Nachweis erfasst die Antwort dieser API-Sitzung bis zum Abrufzeitpunkt.

use depot_journal::bereich::{Bereich, Papier};
use std::collections::{BTreeMap, BTreeSet};

use depot_kern::ibkr_papier::{MAX_AUSFUEHRUNGEN, ausfuehrungs_id_gueltig};
use depot_kern::{Boerse, Datum, Zeitpunkt};
use ibapi::Client;
use ibapi::orders::{Execution, ExecutionFilter, ExecutionSide, Executions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fehler {
    Gateway,
    Zeitfenster,
    Daten,
}

impl Fehler {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Gateway => "gateway",
            Self::Zeitfenster => "zeitfenster",
            Self::Daten => "daten",
        }
    }

    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Gateway => "Gateway-Ausführungsabruf fehlgeschlagen oder unvollständig.",
            Self::Zeitfenster => {
                "Der Ausführungsabruf liegt nicht im belegbaren Gateway-Handelstag."
            }
            Self::Daten => {
                "Ausführungen sind nicht eindeutig dem Papierkonto und dem Abruffenster zugeordnet."
            }
        }
    }
}

pub(super) struct Nachweis {
    pub(super) zeit: Zeitpunkt,
    pub(super) ids: BTreeSet<String>,
    /// Eindeutige Brokeraufträge mit einer Ausführung an diesem Tag, nicht die Zahl der Teilfüllungen.
    pub(super) geschaefte: Option<(usize, usize)>,
}

struct Fenster {
    tag: Datum,
    beginn: Zeitpunkt,
    schluss: Zeitpunkt,
    gateway_versatz: i64,
}

pub(super) fn nach_schluss(tag: Datum, zeit: Zeitpunkt) -> bool {
    Boerse::Xetra.handelstag(tag)
        && zeit.frankfurt_tag() == Some(tag)
        && Boerse::Xetra
            .schluss(tag)
            .is_some_and(|schluss| zeit > schluss)
}

impl Fenster {
    fn neu(tag: Datum, gateway_versatz: i64) -> Result<Self, Fehler> {
        if !Boerse::Xetra.handelstag(tag) {
            return Err(Fehler::Zeitfenster);
        }
        let beginn = Zeitpunkt::frankfurt(tag, 0, 0, 0).ok_or(Fehler::Zeitfenster)?;
        let utc = Zeitpunkt::neu(tag, 0, 0, 0).ok_or(Fehler::Zeitfenster)?;
        if utc.sekunden_seit(beginn) != Some(gateway_versatz) {
            return Err(Fehler::Zeitfenster);
        }
        Ok(Self {
            tag,
            beginn,
            schluss: Boerse::Xetra.schluss(tag).ok_or(Fehler::Zeitfenster)?,
            gateway_versatz,
        })
    }

    fn gateway_tag(&self, zeit: Zeitpunkt) -> Option<Datum> {
        Zeitpunkt::aus_sekunden(zeit.sekunden().checked_add(self.gateway_versatz)?)?.datum()
    }

    fn zeit_pruefen(&self, uhr: Zeitpunkt) -> Result<(), Fehler> {
        if uhr <= self.schluss
            || uhr.frankfurt_tag() != Some(self.tag)
            || self.gateway_tag(uhr) != Some(self.tag)
        {
            return Err(Fehler::Zeitfenster);
        }
        Ok(())
    }

    fn filter(&self, konto: &str) -> Result<ExecutionFilter, Fehler> {
        let tag = self.beginn.datum().ok_or(Fehler::Zeitfenster)?;
        let (h, m, s) = self.beginn.uhrzeit().ok_or(Fehler::Zeitfenster)?;
        Ok(ExecutionFilter {
            account_code: konto.to_owned(),
            time: format!(
                "{:04}{:02}{:02}-{h:02}:{m:02}:{s:02}",
                tag.jahr(),
                tag.monat(),
                tag.tag()
            ),
            ..ExecutionFilter::default()
        })
    }

    fn nachweis(
        &self,
        konto: &str,
        ende: Zeitpunkt,
        ausfuehrungen: impl IntoIterator<Item = Execution>,
    ) -> Result<Nachweis, Fehler> {
        let mut ids = BTreeSet::new();
        let mut auftraege = BTreeMap::new();
        let mut zaehlbar = true;
        let mut ausfuehrungsgruppen = BTreeSet::new();
        for meldung in ausfuehrungen {
            let zeit = ausfuehrungszeit(&meldung.time).ok_or(Fehler::Daten)?;
            if meldung.account_number != konto
                || !(self.beginn..=ende).contains(&zeit)
                || !ausfuehrungs_id_gueltig(&meldung.execution_id)
                || meldung.execution_id.contains(konto)
                || ids.len() >= MAX_AUSFUEHRUNGEN
            {
                return Err(Fehler::Daten);
            }
            // Korrekturen können frühere Ausführungen ersetzen. In Zweifelsfällen bleibt
            // der bestehende Nachweis intakt, nur die Zahl der Geschäfte entfällt.
            if let Some((gruppe, _)) = meldung.execution_id.rsplit_once('.') {
                zaehlbar &= ausfuehrungsgruppen.insert(gruppe.to_owned());
            }
            zaehlbar &= meldung.perm_id > 0 && meldung.shares.is_finite() && meldung.shares > 0.0;
            if let Some(frueher) = auftraege.insert(meldung.perm_id, meldung.side) {
                zaehlbar &= frueher == meldung.side;
            }
            if !ids.insert(meldung.execution_id) {
                return Err(Fehler::Daten);
            }
        }
        let kaeufe = auftraege
            .values()
            .filter(|seite| **seite == ExecutionSide::Bought)
            .count();
        let verkaeufe = auftraege.len().saturating_sub(kaeufe);
        Ok(Nachweis {
            zeit: ende,
            ids,
            geschaefte: zaehlbar.then_some((kaeufe, verkaeufe)),
        })
    }
}

fn ausfuehrungszeit(text: &str) -> Option<Zeitpunkt> {
    ausfuehrungszeit_mit_versatz(text, None)
}

pub(super) fn ausfuehrungszeit_mit_versatz(
    text: &str,
    gateway_versatz: Option<i64>,
) -> Option<Zeitpunkt> {
    if let Some(zeit) = Zeitpunkt::lies(text) {
        return Some(zeit);
    }
    let (tag, uhr, zone) = if text.as_bytes().get(8) == Some(&b'-') {
        (text.get(..8)?, text.get(9..)?, Some("UTC"))
    } else {
        let (tag, rest) = text.split_once(' ')?;
        let rest = rest.trim_start_matches(' ');
        let (uhr, zone) = rest
            .split_once(' ')
            .map_or((rest, None), |(uhr, name)| (uhr, Some(name.trim())));
        (tag, uhr, zone)
    };
    if tag.len() != 8 || !tag.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let iso = format!(
        "{}-{}-{}T{uhr}Z",
        tag.get(..4)?,
        tag.get(4..6)?,
        tag.get(6..8)?
    );
    let ortszeit = Zeitpunkt::lies(&iso)?;
    let tag = ortszeit.datum()?;
    let (h, m, s) = ortszeit.uhrzeit()?;
    match zone {
        Some("UTC" | "GMT" | "Etc/UTC" | "Etc/GMT") => Some(ortszeit),
        Some("Europe/Berlin") => Zeitpunkt::frankfurt(tag, h, m, s),
        Some("US/Eastern" | "America/New_York") => Zeitpunkt::new_york(tag, h, m, s),
        None => match gateway_versatz {
            Some(versatz) => Zeitpunkt::aus_sekunden(ortszeit.sekunden().checked_sub(versatz)?),
            None => Zeitpunkt::frankfurt(tag, h, m, s),
        },
        _ => None,
    }
}

pub(super) fn gateway_uhr(client: &Client) -> Result<Zeitpunkt, Fehler> {
    let zeit = client.server_time().map_err(|_| Fehler::Gateway)?;
    Zeitpunkt::aus_sekunden(zeit.unix_timestamp()).ok_or(Fehler::Zeitfenster)
}

pub(super) fn verbindung_unterbrochen(code: i32) -> bool {
    matches!(
        code,
        1100..=1102 | 1300 | ibapi::TRANSPORT_RECONNECT_CODE | ibapi::NOTICE_STREAM_LAG_CODE
    )
}

pub(super) fn lesen(
    client: &Client,
    bereich: &Bereich<Papier>,
    tag: Datum,
) -> Result<Nachweis, Fehler> {
    let konto = bereich.konto();
    let hinweise = client.notice_stream().map_err(|_| Fehler::Gateway)?;
    // Aus dem Gateway-Handshake übernehmen wir den aktuellen UTC-Versatz.
    // Nur ein mit Frankfurt übereinstimmendes Tagesfenster deckt auch den
    // Anfang des Frankfurter Tages ab. Zeitangaben ohne Zone gelten nur dort.
    let verbunden = client.connection_time().ok_or(Fehler::Zeitfenster)?;
    let handshake =
        Zeitpunkt::aus_sekunden(verbunden.unix_timestamp()).ok_or(Fehler::Zeitfenster)?;
    let fenster = Fenster::neu(tag, i64::from(verbunden.offset().whole_seconds()))?;
    let begann = gateway_uhr(client)?;
    if handshake.frankfurt_tag() != Some(tag) || begann < handshake {
        return Err(Fehler::Zeitfenster);
    }
    fenster.zeit_pruefen(begann)?;
    fenster.zeit_pruefen(crate::jetzt().ok_or(Fehler::Zeitfenster)?)?;
    let meldungen = client
        .executions(fenster.filter(konto)?)
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| Fehler::Gateway)?;
    let ende = gateway_uhr(client)?;
    fenster.zeit_pruefen(ende)?;
    if ende < begann {
        return Err(Fehler::Zeitfenster);
    }
    super::konten_pruefen(client, bereich, false).map_err(|_| Fehler::Gateway)?;
    if !client.is_connected()
        || std::iter::from_fn(|| hinweise.try_next()).any(|n| verbindung_unterbrochen(n.code))
    {
        return Err(Fehler::Gateway);
    }
    let zeit = crate::jetzt().ok_or(Fehler::Zeitfenster)?;
    fenster.zeit_pruefen(zeit)?;
    let daten = meldungen.into_iter().filter_map(|meldung| match meldung {
        Executions::ExecutionData(daten) => Some(daten.execution),
        Executions::CommissionReport(_) => None,
    });
    fenster.nachweis(konto, ende, daten)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prueft_xetra_schluss_und_beide_tagesgrenzen() -> Result<(), Fehler> {
        let tag = Datum::neu(2026, 12, 30).ok_or(Fehler::Zeitfenster)?;
        let schluss = Zeitpunkt::frankfurt(tag, 14, 5, 0).ok_or(Fehler::Zeitfenster)?;
        let danach = Zeitpunkt::frankfurt(tag, 14, 5, 1).ok_or(Fehler::Zeitfenster)?;
        let morgen = tag.plus_tage(1).ok_or(Fehler::Zeitfenster)?;
        let mitternacht = Zeitpunkt::frankfurt(morgen, 0, 0, 0).ok_or(Fehler::Zeitfenster)?;
        let fenster = Fenster::neu(tag, 3_600)?;
        assert!(!nach_schluss(tag, schluss));
        assert!(nach_schluss(tag, danach));
        assert_eq!(fenster.zeit_pruefen(schluss), Err(Fehler::Zeitfenster));
        assert_eq!(fenster.zeit_pruefen(danach), Ok(()));
        assert_eq!(fenster.zeit_pruefen(mitternacht), Err(Fehler::Zeitfenster));
        assert_eq!(fenster.filter("DU1234")?.time, "20261229-23:00:00");
        assert!(matches!(
            Fenster::neu(tag, -18_000),
            Err(Fehler::Zeitfenster)
        ));
        assert!(verbindung_unterbrochen(1100));
        assert!(verbindung_unterbrochen(ibapi::TRANSPORT_RECONNECT_CODE));
        assert!(!verbindung_unterbrochen(2104));
        Ok(())
    }

    #[test]
    fn liest_dokumentierte_zeitzonen_und_verwirft_doppeldeutige_uhrzeiten() {
        assert_eq!(
            ausfuehrungszeit("20251022 14:56:24 US/Eastern"),
            Zeitpunkt::lies("2025-10-22T18:56:24Z")
        );
        assert_eq!(
            ausfuehrungszeit("20251022  14:56:24"),
            Zeitpunkt::lies("2025-10-22T12:56:24Z")
        );
        assert_eq!(
            ausfuehrungszeit("20251022-14:56:24"),
            Zeitpunkt::lies("2025-10-22T14:56:24Z")
        );
        assert!(ausfuehrungszeit("20261101 01:30:00 US/Eastern").is_none());
        assert!(ausfuehrungszeit("20260308 02:30:00 US/Eastern").is_none());
        assert!(ausfuehrungszeit("20261101 01:30:00 unbekannt").is_none());
    }

    #[test]
    fn zaehlt_kauf_und_verkauf_nach_auftrag_und_verwirft_unklare_zahlen() -> Result<(), Fehler> {
        let tag = Datum::neu(2026, 12, 7).ok_or(Fehler::Zeitfenster)?;
        let ende = Zeitpunkt::frankfurt(tag, 20, 0, 0).ok_or(Fehler::Zeitfenster)?;
        let fenster = Fenster::neu(tag, 3_600)?;
        let fill = |id: &str, perm_id, side| Execution {
            execution_id: id.into(),
            account_number: "DU1234".into(),
            time: "20261207 18:02:52 Europe/Berlin".into(),
            shares: 1.0,
            perm_id,
            side,
            ..Execution::default()
        };
        let kauf = fill("aa.01.01", 42, ExecutionSide::Bought);
        let teilkauf = fill("aa.02.01", 42, ExecutionSide::Bought);
        let verkauf = fill("bb.01.01", 43, ExecutionSide::Sold);
        assert_eq!(
            fenster
                .nachweis("DU1234", ende, [kauf.clone(), teilkauf, verkauf])?
                .geschaefte,
            Some((1, 1))
        );
        for unklar in [
            fill("aa.01.02", 42, ExecutionSide::Bought),
            fill("aa.03.01", 0, ExecutionSide::Bought),
            fill("aa.04.01", 42, ExecutionSide::Sold),
        ] {
            let stand = fenster.nachweis("DU1234", ende, [kauf.clone(), unklar])?;
            assert!(stand.geschaefte.is_none());
            assert_eq!(stand.ids.len(), 2);
        }
        Ok(())
    }

    #[test]
    fn nur_eindeutige_kennungen_des_richtigen_kontos_im_fenster() -> Result<(), Fehler> {
        let tag = Datum::neu(2026, 11, 20).ok_or(Fehler::Zeitfenster)?;
        let ende = Zeitpunkt::frankfurt(tag, 20, 0, 0).ok_or(Fehler::Zeitfenster)?;
        let fenster = Fenster::neu(tag, 3_600)?;
        let execution = |id: &str, konto: &str, zeit: &str| Execution {
            execution_id: id.into(),
            account_number: konto.into(),
            time: zeit.into(),
            ..Execution::default()
        };
        let gut = execution(
            "0000a.555.01.01",
            "DU1234",
            "20261120 18:02:52 Europe/Berlin",
        );
        assert!(fenster.nachweis("DU1234", ende, [])?.ids.is_empty());
        assert_eq!(
            fenster.nachweis("DU1234", ende, [gut.clone()])?.ids,
            BTreeSet::from([gut.execution_id.clone()])
        );
        assert_eq!(
            fenster.nachweis("DU1234", ende, [gut.clone(), gut]).err(),
            Some(Fehler::Daten)
        );
        for (kennung, konto, zeit) in [
            ("0000a.555.01.01", "DU9999", "20261120 18:02:52"),
            ("0000a.555.01.01", "DU1234", "20261119 18:02:52"),
            ("0000a.555.01.01", "DU1234", "20261120 21:02:52"),
            ("DU1234", "DU1234", "20261120 18:02:52"),
            ("0000a|555", "DU1234", "20261120 18:02:52"),
        ] {
            assert_eq!(
                fenster
                    .nachweis("DU1234", ende, [execution(kennung, konto, zeit)])
                    .err(),
                Some(Fehler::Daten)
            );
        }
        Ok(())
    }
}
