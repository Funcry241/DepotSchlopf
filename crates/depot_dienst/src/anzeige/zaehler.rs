//! Summen für den Analyse-Export. Keine Einzelereignisse, keine eigene Abfrage der Quellen.
use std::fmt::Write;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Quellen {
    pub minute: i64,
    pub tag: Option<depot_kern::Datum>,
    pub zeitplan: bool,
    pub journal: u64,
    pub praxis: u64,
    pub abruf: u64,
    pub ki: u64,
    pub dialog: u64,
    pub betrieb: u64,
    pub ki_budget: u64,
    pub sicherung: bool,
    pub halt: u64,
    pub echt: u64,
    pub freigaben: u64,
    pub papier: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Baustein {
    Lage,
    Front,
    Uebersicht,
    Echtstand,
    Aufgaben,
    PanelGemeinsam,
    PanelPapier,
    PanelEcht,
    InstrumentePapier,
    InstrumenteEcht,
    ChronikPapier,
    ChronikEcht,
    AuswertungPapier,
    AuswertungEcht,
}

pub(super) const ALLE: [Baustein; 14] = [
    Baustein::Lage,
    Baustein::Front,
    Baustein::Uebersicht,
    Baustein::Echtstand,
    Baustein::Aufgaben,
    Baustein::PanelGemeinsam,
    Baustein::PanelPapier,
    Baustein::PanelEcht,
    Baustein::InstrumentePapier,
    Baustein::InstrumenteEcht,
    Baustein::ChronikPapier,
    Baustein::ChronikEcht,
    Baustein::AuswertungPapier,
    Baustein::AuswertungEcht,
];

#[derive(Clone, Copy, Default)]
struct Laufzeit {
    anzahl: u64,
    summe: Duration,
    maximum: Duration,
}

impl Laufzeit {
    fn erfasse(&mut self, dauer: Duration) {
        self.anzahl = self.anzahl.saturating_add(1);
        self.summe = self.summe.saturating_add(dauer);
        self.maximum = self.maximum.max(dauer);
    }

    fn zeile(self, text: &mut String) {
        if self.anzahl == 0 {
            text.push_str("0\t–\t–\n");
            return;
        }
        let _ = writeln!(
            text,
            "{}\t{}\t{}",
            self.anzahl,
            self.summe.as_micros(),
            self.maximum.as_micros()
        );
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Zaehler {
    pub(super) pruefungen: super::pruefung::Statistik,
    seit: Option<Instant>,
    vorher: Option<Quellen>,
    lesen: Laufzeit,
    verworfen: u64,
    minute: u64,
    tag: u64,
    journal: u64,
    praxis: u64,
    abruf: u64,
    ki: u64,
    ki_budget: u64,
    sicherung: u64,
    dialog: u64,
    betrieb: u64,
    halt: u64,
    echt: u64,
    freigaben: u64,
    papier: u64,
    in_arbeit: u64,
    aufgaben: u64,
    abgelaufen: u64,
    laufzeiten: [Laufzeit; ALLE.len()],
}

impl Zaehler {
    pub(super) fn ungeklaert(&mut self, start: Instant) {
        self.seit.get_or_insert(start);
        self.lesen.erfasse(start.elapsed());
    }

    pub(super) fn uebernommen(&mut self, start: Instant) {
        self.lesen.erfasse(start.elapsed());
        self.pruefungen.uebernommen();
    }

    pub(super) fn lesung(
        &mut self,
        neu: Quellen,
        nachlesen: bool,
        abgelaufen: bool,
        in_arbeit: bool,
        start: Instant,
    ) {
        self.seit.get_or_insert(start);
        self.lesen.erfasse(start.elapsed());
        if let Some(alt) = self.vorher.replace(neu) {
            for (zahl, wechsel) in [
                (&mut self.minute, alt.minute != neu.minute),
                (&mut self.tag, alt.tag != neu.tag),
                (&mut self.journal, alt.journal != neu.journal),
                (&mut self.praxis, alt.praxis != neu.praxis),
                (&mut self.abruf, alt.abruf != neu.abruf),
                (&mut self.ki, alt.ki != neu.ki),
                (&mut self.ki_budget, alt.ki_budget != neu.ki_budget),
                (&mut self.sicherung, alt.sicherung != neu.sicherung),
                (&mut self.dialog, alt.dialog != neu.dialog),
                (&mut self.betrieb, alt.betrieb != neu.betrieb),
                (&mut self.halt, alt.halt != neu.halt),
                (&mut self.echt, alt.echt != neu.echt),
                (&mut self.freigaben, alt.freigaben != neu.freigaben),
                (&mut self.papier, alt.papier != neu.papier),
                (&mut self.in_arbeit, in_arbeit),
                (&mut self.aufgaben, nachlesen),
                (&mut self.abgelaufen, abgelaufen),
            ] {
                if wechsel {
                    *zahl = zahl.saturating_add(1);
                }
            }
        }
    }

    pub(super) fn verworfen(&mut self) {
        // Beim ersten Aufbau war noch kein Stand vorhanden.
        if self.lesen.anzahl > 1 {
            self.verworfen = self.verworfen.saturating_add(1);
        }
    }

    pub(crate) fn berechnet(&mut self, typ: Baustein, dauer: Duration) {
        if let Some(zeit) = self.laufzeiten.get_mut(typ as usize) {
            zeit.erfasse(dauer);
        }
    }

    pub(crate) fn text(&self) -> String {
        let berechnungen = self
            .laufzeiten
            .iter()
            .fold(0_u64, |summe, zeit| summe.saturating_add(zeit.anzahl));
        let mut text = format!(
            "Schaltwarte · alle Bereiche seit Dienststart\n\
             Sekunden seit dem ersten lesen() {}\n\
             Erstaufbau {}\nVerwerfungen nach Erstaufbau {}\n\
             Mehrere Ursachen je Verwerfung sind möglich.\n\
             Minute {}\nKalendertag {}\nStammjournal {}\nPapierpraxis {}\nPapierabruf {}\nKI {}\nBudgetkarten {}\nSicherungssperre {}\nDialog {}\nBetrieb {}\n\
             Papierquelle {}\nEchtquelle {}\nNot-Halt {}\nFreigaben {}\n\
             Papier in Arbeit {}\nAufgaben nachlesen {}\nEchtstand abgelaufen {}\n\n\
             Bausteinberechnungen insgesamt {berechnungen}\n\
             Messung\tAnzahl\tSumme_us\tMaximum_us\nlesen()\t",
            self.seit.map_or_else(
                || "–".to_owned(),
                |seit| seit.elapsed().as_secs().to_string()
            ),
            u8::from(self.seit.is_some()),
            self.verworfen,
            self.minute,
            self.tag,
            self.journal,
            self.praxis,
            self.abruf,
            self.ki,
            self.ki_budget,
            self.sicherung,
            self.dialog,
            self.betrieb,
            self.papier,
            self.echt,
            self.halt,
            self.freigaben,
            self.in_arbeit,
            self.aufgaben,
            self.abgelaufen,
        );
        self.lesen.zeile(&mut text);
        for typ in ALLE {
            if let Some(zeit) = self.laufzeiten.get(typ as usize) {
                if matches!(typ, Baustein::Uebersicht) {
                    text.push_str("Übersicht\t");
                } else {
                    let _ = write!(text, "{typ:?}\t");
                }
                zeit.zeile(&mut text);
            }
        }
        text.push_str(
            "Bausteine zählen alle Berechnungsversuche einschließlich verworfener Ergebnisse.\n\
            Laufzeiten in Mikrosekunden können sich bei verschachtelten Aufrufen überschneiden.\n",
        );
        text.push_str(&self.pruefungen.text());
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anzeige::{Dienst, Zeitpunkt, baustein, lesbarer_baustein, zaehlertext};

    #[test]
    fn ohne_messung_fehlen_zeiten() {
        let text = Zaehler::default().text();
        assert!(text.contains("Sekunden seit dem ersten lesen() –\n"));
        assert!(text.contains("Bausteinberechnungen insgesamt 0\n"));
        assert!(text.contains("lesen()\t0\t–\t–\n"));
        assert!(text.contains("Front\t0\t–\t–\n"));
    }

    #[test]
    fn kalt_warm_minutenwechsel_und_lesesperre() -> Result<(), String> {
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        std::fs::create_dir_all(wurzel.join("daten")).map_err(|e| e.to_string())?;
        let d = Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        );
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:59Z").ok_or("Zeit")?;
        let spaeter = Zeitpunkt::lies("2026-12-21T11:21:00Z").ok_or("Zeit")?;
        let front = |zeit, wert: &str| {
            baustein(
                &d,
                zeit,
                Baustein::Front,
                |s| &mut s.front,
                true,
                || wert.to_owned(),
            )
        };
        assert_eq!(front(jetzt, "kalt").as_deref(), Some("kalt"));
        assert_eq!(front(jetzt, "warm").as_deref(), Some("kalt"));
        assert_eq!(front(spaeter, "neu").as_deref(), Some("neu"));
        assert!(
            lesbarer_baustein(
                &d,
                spaeter,
                Baustein::Uebersicht,
                |s| &mut s.uebersicht,
                true,
                || None
            )
            .is_none()
        );
        // Kalt 2, warm 1, neu 2, gesperrt 1. Der Export zählt selbst keine Lesung.
        for _ in 0..2 {
            let text = zaehlertext(&d);
            assert!(text.contains("lesen()\t6\t"));
            assert!(text.contains("Bausteinberechnungen insgesamt 3\n"));
            assert!(text.contains("Front\t2\t"));
            assert!(text.contains("Übersicht\t1\t"));
            assert!(text.contains("Erstaufbau 1\nVerwerfungen nach Erstaufbau 1\n"));
            assert!(text.contains("Minute 1\n"));
            assert!(text.contains("Papierquelle 0\nEchtquelle 0\n"));
        }
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn gleichzeitige_ursachen_und_laufzeiten_zaehlen_getrennt() {
        let mut z = Zaehler::default();
        z.lesung(Quellen::default(), false, false, false, Instant::now());
        let neu = Quellen {
            minute: 1,
            ki: 1,
            papier: 1,
            ..Quellen::default()
        };
        z.lesung(neu, true, true, false, Instant::now());
        z.verworfen();
        z.lesung(neu, false, false, false, Instant::now());
        assert_eq!((z.verworfen, z.aufgaben, z.abgelaufen), (1, 1, 1));
        assert_eq!((z.minute, z.ki, z.papier), (1, 1, 1));
        assert_eq!((z.echt, z.freigaben, z.betrieb, z.halt), (0, 0, 0, 0));
        z.berechnet(Baustein::Aufgaben, Duration::from_micros(81));
        z.berechnet(Baustein::Aufgaben, Duration::from_micros(10));
        assert!(z.text().contains("Aufgaben\t2\t91\t81\n"));
    }
}
