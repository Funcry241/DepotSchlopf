//! Der Fünf-Minuten-Takt prüft nur das Papierjournal. Eine unveränderte,
//! abgearbeitete Datenlage braucht weder eine neue Auswertung noch einen GPU-Start.

use std::path::Path;
use std::sync::PoisonError;

use depot_journal::Journal;
use depot_kern::{Boerse, Datum, Zeitpunkt};

use super::{Betrieb, Dienst, Steuerung, Vorschau, beginnen, belege, speicher};

const TAKT: i64 = 5 * 60;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Datenstand {
    journal: (u64, String),
    tag: Datum,
    schluss: Option<Zeitpunkt>,
}

impl Datenstand {
    fn neu(journal: (u64, String), jetzt: Zeitpunkt) -> Option<Self> {
        let tag = jetzt.frankfurt_tag()?;
        // Auch ohne neue Journalzeile können Vergleichsfristen ablaufen.
        let schluss = Boerse::ALLE
            .into_iter()
            .filter(|b| b.handelstag(tag))
            .filter_map(|b| b.schluss(tag))
            .filter(|s| *s <= jetzt)
            .max();
        Some(Self {
            journal,
            tag,
            schluss,
        })
    }
}

pub(super) fn vorschau(daten: &Path, jetzt: Zeitpunkt) -> Result<Vorschau, &'static str> {
    pruefen(daten, jetzt, false)
}

fn pruefen(daten: &Path, jetzt: Zeitpunkt, lokal: bool) -> Result<Vorschau, &'static str> {
    let erledigt = speicher::erledigt(daten).map_err(|_| "Die lokale Ablage ist nicht lesbar.")?;
    // Anders als Journal::oeffnen hält diese Prüfung keine exklusive Sperre
    // und schreibt selbst nach einem abgebrochenen Anhang nichts ins Journal.
    Journal::pruefe_im_hintergrund(
        &daten.join("journal.txt"),
        u64::MAX,
        &mut || Ok(()),
        |stand, _, _, abdruck, _| {
            let stand_bekannt = if stand.nachrichten().iter().any(|n| n.abruf() > jetzt) {
                None
            } else {
                Datenstand::neu(abdruck, jetzt)
            };
            Vorschau {
                vorbereitung: super::vorbereitung::plan(daten, stand, jetzt, lokal),
                lernfrage: super::papierlernen::plan(daten, stand, jetzt),
                muster: super::muster::offen(daten, stand, jetzt),
                offen: belege::offen(stand, jetzt, &erledigt),
                stand: stand_bekannt,
            }
        },
    )
    .map_err(|_| "Das Papierjournal ist gerade nicht lesbar.")
}

pub(super) fn vorrang(d: &Dienst) {
    let aktiv = d
        .lokale_ki
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .aktiv();
    if aktiv && !frei(d) {
        let mut a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
        if a.betrieb == Betrieb::Analysiert {
            a.vorrang = true;
            a.abbruch.store(true, std::sync::atomic::Ordering::Release);
            a.betrieb = Betrieb::Abbruch;
        }
    }
}

fn abendtermin(jetzt: Zeitpunkt) -> Option<Datum> {
    let heute = jetzt.frankfurt_tag()?;
    (0_i64..=7)
        .filter_map(|n| heute.plus_tage(n.checked_neg()?))
        .find(|tag| {
            Boerse::ALLE
                .into_iter()
                .filter(|b| b.handelstag(*tag))
                .filter_map(|b| b.schluss(*tag))
                .max()
                .and_then(|schluss| jetzt.sekunden_seit(schluss))
                .is_some_and(|sekunden| sekunden >= 15 * 60)
        })
}

pub(super) fn frei(d: &Dienst) -> bool {
    if d.update_offen() {
        return false;
    }
    let z = d.sperre();
    z.laufend.is_none() && z.warteschlange.is_empty() && !z.neustart
}

pub(super) fn automatisch(d: &Dienst, jetzt: Zeitpunkt) {
    let daten = d.wurzel.join("daten");
    let Some(plan) = Steuerung::laden(&daten).filter(|p| p.an && jetzt.sekunden() >= p.sperre_bis)
    else {
        return;
    };
    let abend = abendtermin(jetzt).filter(|a| plan.abend.is_none_or(|tag| tag < *a));
    if (plan.nur_abends && abend.is_none()) || !frei(d) {
        return;
    }
    let lokal = {
        let z = d.sperre();
        z.zeitplan.vorbereitung == crate::zeitplan::VorbereitungsPlan::Lokal
            && crate::werkbank::vorbereitungsfenster(&z, jetzt)
    };
    {
        let mut a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
        if a.aktiv()
            || a.geprueft
                .and_then(|z| jetzt.sekunden_seit(z))
                .is_some_and(|s| s < TAKT)
        {
            return;
        }
        let Ok(abdruck) = Journal::hintergrund_abdruck(&daten.join("journal.txt")) else {
            return;
        };
        a.geprueft = Some(jetzt);
        if a.leer.is_some()
            && a.leer == Datenstand::neu(abdruck, jetzt)
            && (!lokal || !super::vorbereitung::nicht_begonnen(&d.wurzel, jetzt))
        {
            return;
        }
        a.leer = None;
    }
    // Die Oberfläche und das Ausschalten bleiben auch bei großem Journal frei.
    let Ok(v) = pruefen(&daten, jetzt, lokal) else {
        return;
    };
    let mut a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
    // Unter der Anzeigesperre erneut prüfen. Eine inzwischen eingereihte
    // Installation und der Start der lokalen Analyse schließen sich aus.
    if a.aktiv() || !frei(d) || Steuerung::laden(&daten).as_ref() != Some(&plan) {
        return;
    }
    if v.offen.is_empty() && v.muster.is_none() && v.vorbereitung.is_none() {
        a.leer = v.stand;
        return;
    }
    beginnen(d, &mut a, plan, v, jetzt, abend);
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::NachrichtBeleg;
    use std::fs;

    #[test]
    fn boersenschluss_und_tageswechsel_beenden_den_leerlauf() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 11).ok_or("Tag")?;
        let zeit = |tag, stunde| Zeitpunkt::frankfurt(tag, stunde, 0, 0).ok_or("Uhrzeit");
        let stand = |z| Datenstand::neu((42, "a".into()), z);
        assert_eq!(stand(zeit(tag, 9)?), stand(zeit(tag, 10)?));
        assert_ne!(stand(zeit(tag, 9)?), stand(zeit(tag, 18)?));
        assert_ne!(stand(zeit(tag, 18)?), stand(zeit(tag, 23)?));
        let morgen = tag.plus_tage(1).ok_or("Morgen")?;
        assert_ne!(stand(zeit(tag, 23)?), stand(zeit(morgen, 1)?));
        assert_eq!(abendtermin(zeit(morgen, 1)?), Some(tag));
        Ok(())
    }

    #[test]
    fn frische_belege_vor_rueckstand_und_geaenderter_wortlaut_bleibt() -> Result<(), String> {
        let daten = std::env::temp_dir().join(crate::neues_token());
        fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let tag = Datum::neu(2026, 12, 11).ok_or("Tag")?;
        let zeit = |tag, minute| Zeitpunkt::frankfurt(tag, 9, minute, 0).ok_or("Zeit");
        let gestern = tag.plus_tage(-1).ok_or("Gestern")?;
        for (z, titel) in [
            (zeit(gestern, 0)?, "Alt"),
            (zeit(tag, 0)?, "A"),
            (zeit(tag, 1)?, "A"),
            (zeit(tag, 2)?, "B"),
            (zeit(tag, 3)?, "A"),
        ] {
            j.belege_nachricht(&NachrichtBeleg::neu(
                "tagesschau",
                z,
                titel.as_bytes(),
                z,
                &format!("{titel} | https://example.org/a"),
            )?)
            .map_err(|e| format!("{e:?}"))?;
        }
        drop(j);
        let frueh = vorschau(&daten, zeit(tag, 1)?)?;
        assert!(frueh.stand.is_none());
        assert_eq!(frueh.offen.len(), 2);
        let v = vorschau(&daten, zeit(tag, 3)?)?;
        assert_eq!(v.offen.len(), 4);
        assert_eq!(v.offen.first().map(|b| b.tag), Some(tag));
        assert_eq!(v.offen.get(2).map(|b| b.tag), Some(gestern));
        fs::remove_dir_all(&daten).map_err(|e| e.to_string())?;
        Ok(())
    }
}
