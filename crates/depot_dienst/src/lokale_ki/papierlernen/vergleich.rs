//! Gepaarte Vergleiche auf denselben Papierfällen. Keine Rückgabe an die Beratung.
use super::{BTreeMap, Datum, Fall, Urteil, Zeitpunkt, qwen::Herkunft, tagesmittel};
use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frist {
    Vorab,
    Spaet,
    Fehlt,
    Unklar,
}

fn frist(f: &Fall, u: Option<&Urteil>) -> Frist {
    let Some(u) = u else { return Frist::Fehlt };
    let Some((ab, bis)) = f.kauf.as_ref().and_then(|k| k.bereit_ab).zip(f.schluss) else {
        return Frist::Unklar;
    };
    if u.zeit < ab || ab >= bis || u.zeit.frankfurt_tag().is_none_or(|tag| tag < f.tag) {
        Frist::Unklar
    } else if u.zeit >= bis {
        Frist::Spaet
    } else {
        Frist::Vorab
    }
}

pub(super) fn gemeinsam(f: &Fall) -> bool {
    f.kauf
        .as_ref()
        .is_some_and(|k| k.herkunft == Herkunft::Abstimmung)
}

pub(super) fn vorab(f: &Fall, u: &Urteil) -> bool {
    frist(f, Some(u)) == Frist::Vorab
}

#[derive(Default)]
struct Abdeckung {
    vorab: usize,
    spaet: usize,
    fehlt: usize,
    unklar: usize,
}

#[derive(Default)]
struct Reihe(BTreeMap<Datum, Vec<i64>>);

impl Reihe {
    fn erfasse(&mut self, tag: Datum, wert: i64) {
        self.0.entry(tag).or_default().push(wert);
    }

    fn mittel(&self) -> String {
        let tage: Vec<_> = self.0.values().filter_map(|v| tagesmittel(v)).collect();
        tagesmittel(&tage).map_or_else(|| "offen".into(), |w| format!("{w:+} bp"))
    }
}

#[derive(Default)]
struct Paar {
    ohne: Reihe,
    mit: Reihe,
    delta: Reihe,
    bewertbar: usize,
    vermieden: usize,
    verpasst: usize,
    neutral: usize,
    widerspruch: usize,
    konsistent: usize,
    unbelegt: usize,
    unklar: usize,
}

impl Paar {
    fn erfasse(&mut self, f: &Fall, u: &Urteil) {
        let anzahl = match u.code.as_str() {
            "widerspruch" => &mut self.widerspruch,
            "konsistent" => &mut self.konsistent,
            "unbelegt" => &mut self.unbelegt,
            "unklar" => &mut self.unklar,
            _ => return,
        };
        *anzahl = anzahl.saturating_add(1);
        let Some(wert) = f.vorteil else { return };
        let mit = if u.code == "widerspruch" { 0 } else { wert };
        let Some(delta) = mit.checked_sub(wert) else {
            return;
        };
        self.bewertbar = self.bewertbar.saturating_add(1);
        self.ohne.erfasse(f.tag, wert);
        self.mit.erfasse(f.tag, mit);
        self.delta.erfasse(f.tag, delta);
        if u.code == "widerspruch" {
            let folge = match wert.cmp(&0) {
                std::cmp::Ordering::Less => &mut self.vermieden,
                std::cmp::Ordering::Greater => &mut self.verpasst,
                std::cmp::Ordering::Equal => &mut self.neutral,
            };
            *folge = folge.saturating_add(1);
        }
    }

    fn bericht(&self, text: &mut String) {
        let _ = writeln!(
            text,
            "Vorab · Widersprüche {} · konsistent {} · unbelegt {} · unklar {}",
            self.widerspruch, self.konsistent, self.unbelegt, self.unklar
        );
        let _ = writeln!(
            text,
            "20 T · auswertbare Paare {} · Tage {} · ohne Prüfung {} · bei Widerspruch bar {} · Differenz {}",
            self.bewertbar,
            self.delta.0.len(),
            self.ohne.mittel(),
            self.mit.mittel(),
            self.delta.mittel()
        );
        let _ = writeln!(
            text,
            "Bewertbare Widersprüche · Verluste vermieden {} · Gewinne verpasst {} · neutral {}",
            self.vermieden, self.verpasst, self.neutral
        );
    }
}

#[derive(Default)]
struct Prognose {
    fehler: Reihe,
    null: Reihe,
    anzahl: usize,
}

impl Prognose {
    fn erfasse(&mut self, tag: Datum, (soll, ist): (i64, i64)) -> Option<()> {
        let fehler = soll.checked_sub(ist)?.checked_abs()?;
        let null = ist.checked_abs()?;
        self.fehler.erfasse(tag, fehler);
        self.null.erfasse(tag, null);
        self.anzahl = self.anzahl.saturating_add(1);
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Vergleich {
    abdeckung: BTreeMap<Herkunft, Abdeckung>,
    geprueft: BTreeMap<(Herkunft, Zeitpunkt), usize>,
    paare: BTreeMap<(Herkunft, String), Paar>,
    prognosen: BTreeMap<(Herkunft, u8), Prognose>,
}

impl Vergleich {
    pub(super) fn erfasse(&mut self, f: &Fall, u: Option<&Urteil>) {
        let Some(k) = &f.kauf else { return };
        let gruppe = self.abdeckung.entry(k.herkunft).or_default();
        let anzahl = match frist(f, u) {
            Frist::Vorab => {
                if let (Some(u), Some(bis)) = (u, f.schluss) {
                    let n = self.geprueft.entry((k.herkunft, bis)).or_default();
                    *n = n.saturating_add(1);
                    self.paare
                        .entry((k.herkunft, u.modell.clone()))
                        .or_default()
                        .erfasse(f, u);
                }
                &mut gruppe.vorab
            }
            Frist::Spaet => &mut gruppe.spaet,
            Frist::Fehlt => &mut gruppe.fehlt,
            Frist::Unklar => &mut gruppe.unklar,
        };
        *anzahl = anzahl.saturating_add(1);
        if matches!(k.herkunft, Herkunft::Erstmeinung(_)) {
            for (tage, werte) in [(5, k.nach_5), (60, k.nach_60)] {
                if let Some(paar) = werte {
                    self.prognosen
                        .entry((k.herkunft, tage))
                        .or_default()
                        .erfasse(f.tag, paar);
                }
            }
        }
    }

    pub(super) fn rang<'a>(
        &self,
        wer: Option<Herkunft>,
        (rang, bis, id): (u8, Option<Zeitpunkt>, &'a str),
    ) -> (u8, Option<Zeitpunkt>, usize, &'a str) {
        let zahl = wer
            .zip(bis)
            .filter(|_| rang == 1)
            .and_then(|k| self.geprueft.get(&k))
            .copied()
            .unwrap_or_default();
        (rang, bis, zahl, id)
    }

    pub(super) fn bericht(&self, text: &mut String) {
        text.push_str("Qwen · Blindprüfung der Kaufideen nach Herkunft · explorativ, gleiche Gewichtung je Tag\n");
        if self.abdeckung.is_empty() {
            text.push_str("Noch keine dokumentierten Kaufideen.\n");
            return;
        }
        for (wer, a) in &self.abdeckung {
            let _ = writeln!(
                text,
                "{} · {} rechtzeitig · {} verspätet · {} ohne gültige Antwort · {} zeitlich unklar",
                wer.name(),
                a.vorab,
                a.spaet,
                a.fehlt,
                a.unklar
            );
        }
        text.push_str("Vergleich gegen Bar nach 20 Handelstagen. Nur rechtzeitige, bewertbare Paare. Differenz separat gerundet.\n");
        for ((wer, modell), paar) in &self.paare {
            let _ = writeln!(text, "{} · Modell {:.12}", wer.name(), modell);
            paar.bericht(text);
        }
        text.push_str("Erstprognosen gegen EUNL · mittlerer absoluter Fehler aller bewertbaren Fälle, unabhängig von Qwen. Kleiner ist besser.\n");
        if self.prognosen.is_empty() {
            text.push_str("Noch kein auswertbarer Prognosevergleich.\n");
        }
        for ((wer, tage), p) in &self.prognosen {
            let _ = writeln!(
                text,
                "{} · {tage} T · Fälle {} · Tage {} · Prognose {} · Annahme Gleichstand {}",
                wer.name(),
                p.anzahl,
                p.fehler.0.len(),
                p.fehler.mittel(),
                p.null.mittel()
            );
        }
    }
}
