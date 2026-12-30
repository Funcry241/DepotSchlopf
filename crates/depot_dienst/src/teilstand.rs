//! Ein gemeinsamer Abgleich der sichtbaren Lesefelder nach einer Taktänderung.
//! Keine frei wählbaren Routen, kein Formularversand, kein Zustand je Browser.
use crate::anzeige::{self, Baustein, Speicher};
use crate::{Dienst, Umwelt, Zeitpunkt, http};
use depot_kern::{abdruck::sha256_hex, json::zitiere};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Ein Eintrag je erfolgreich gelesener, zugelassener URL, nie je Browser.
#[derive(Default)]
pub(super) struct Abgleich {
    bestaetigt: BTreeMap<String, ((u64, u64), String)>,
    budgetquelle: Option<u64>,
    budgetversion: u64,
    sicherung: bool,
    sicherungsversion: u64,
}

impl Abgleich {
    pub(super) fn zusatzquellen(&self) -> (u64, bool) {
        (self.budgetquelle.unwrap_or_default(), self.sicherung)
    }

    pub(super) fn aktualisieren(&mut self, quelle: u64, sicherung: bool) {
        if self.sicherung != sicherung {
            self.sicherung = sicherung;
            self.sicherungsversion = self.sicherungsversion.saturating_add(1);
        }
        if self.budgetquelle != Some(quelle) {
            self.budgetquelle = Some(quelle);
            self.budgetversion = self.budgetversion.saturating_add(1);
        }
    }
}

// Die Bausteinzähler wachsen je Dienst nur an. Bei zusammengesetzten Anzeigen
// muss sich jede beteiligte Änderung im Zähler der sichtbaren Zeile wiederfinden.
struct Versionen {
    gesamt: u64,
    bedienung: u64,
    teile: [(&'static str, u64); 17],
}

impl Versionen {
    fn aus(s: &Speicher) -> Self {
        use Baustein::{Aufgaben, Echtstand, Front, Lage, Uebersicht};
        let gesamt = s.version_gesamt();
        let v = |typ| s.version_fuer(typ);
        let aufgaben = v(Aufgaben);
        let echt = v(Echtstand);
        let sicherung = gesamt.saturating_add(s.teile.sicherungsversion);
        Self {
            gesamt,
            bedienung: s.bedienung(),
            teile: [
                ("live", sicherung.saturating_add(s.teile.budgetversion)),
                ("sicherung", sicherung),
                ("front", v(Front).saturating_add(aufgaben)),
                (
                    "lage",
                    v(Lage).saturating_add(echt).saturating_add(aufgaben),
                ),
                (
                    "gemeinsam",
                    v(Uebersicht)
                        .saturating_add(aufgaben)
                        .saturating_add(v(Baustein::InstrumentePapier))
                        .saturating_add(v(Baustein::InstrumenteEcht))
                        .saturating_add(echt),
                ),
                ("aufgaben", aufgaben),
                ("aufgabenliste", aufgaben),
                ("echtstand", echt),
                ("statuspanel?profil=papier", v(Baustein::PanelPapier)),
                ("statuspanel?profil=echt", v(Baustein::PanelEcht)),
                ("statuspanel?profil=gemeinsam", v(Baustein::PanelGemeinsam)),
                ("instrumente?profil=papier", v(Baustein::InstrumentePapier)),
                (
                    "instrumente?profil=echt",
                    v(Baustein::InstrumenteEcht).saturating_add(echt),
                ),
                (
                    "chronik?profil=papier",
                    v(Baustein::ChronikPapier).saturating_add(aufgaben),
                ),
                (
                    "chronik?profil=echt",
                    v(Baustein::ChronikEcht).saturating_add(aufgaben),
                ),
                ("auswertung?profil=papier", v(Baustein::AuswertungPapier)),
                ("auswertung?profil=echt", v(Baustein::AuswertungEcht)),
            ],
        }
    }

    fn fuer(&self, url: &str) -> (u64, u64) {
        let name = url.strip_prefix("/teil/").unwrap_or(url);
        let name = if name.starts_with("kreislauf?") {
            "gemeinsam"
        } else if name.starts_with("lage?") {
            "lage"
        } else {
            name
        };
        let version = self
            .teile
            .iter()
            .find(|(k, _)| *k == name)
            .map_or(self.gesamt, |(_, v)| *v);
        (version, self.bedienung)
    }
}

pub(super) fn versionen(s: &Speicher) -> String {
    let mut text = String::with_capacity(384);
    for (name, version) in Versionen::aus(s).teile {
        if !text.is_empty() {
            text.push(',');
        }
        let _ = write!(text, "{name}:{version}");
    }
    text
}

// Unbestätigte Messungen, Sperrproben und externe Daten (z.B. Sicherungsziel
// oder TENTAKEL) immer erneut lesen. Nur vollständige Speicherstände abkürzen.
fn bestaetigbar(s: &Speicher, url: &str) -> bool {
    match url {
        "/teil/instrumente?profil=papier" => s.papier.instrumente.is_some(),
        "/teil/instrumente?profil=echt" => s.echt.instrumente.is_some(),
        "/teil/kreislauf?bereich=papier" => {
            s.papier.instrumente.is_some() && lage_vollstaendig(s) && s.aufgaben.is_some()
        }
        "/teil/kreislauf?bereich=echt" => {
            s.echt.instrumente.is_some() && s.echtstand.is_some() && s.aufgaben.is_some()
        }
        "/teil/gemeinsam" => {
            s.uebersicht.is_some()
                && lage_vollstaendig(s)
                && s.lage
                    .as_ref()
                    .is_some_and(|l| l.papier.is_none() || s.papier.instrumente.is_some())
                && s.echtstand
                    .as_ref()
                    .is_some_and(|e| e.kurz.is_none() || s.echt.instrumente.is_some())
        }
        "/teil/lage?seite=papier"
        | "/teil/lage?seite=echt"
        | "/teil/lage?seite=beide"
        | "/teil/lage?seite=aufgaben"
        | "/teil/lage?seite=einrichtung" => lage_vollstaendig(s),
        "/teil/live" | "/teil/journal" | "/teil/update-hinweis" => true,
        _ => false,
    }
}

fn lage_vollstaendig(s: &Speicher) -> bool {
    s.lage.as_ref().is_some_and(|l| !l.lesefehler)
        && s.echtstand.as_ref().is_some_and(|e| !e.status.fehler)
        && s.aufgaben.as_ref().is_some_and(|a| !a.unvollstaendig())
}

fn lese(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, url: &str) -> Option<Vec<u8>> {
    let (pfad, abfrage) = url.split_once('?').unwrap_or((url, ""));
    let a = http::Anfrage {
        methode: "GET".into(),
        pfad: pfad.into(),
        abfrage: abfrage.into(),
        kopf: vec![("X-Anzeigetakt".into(), "1".into())],
        rumpf: vec![],
    };
    match url {
        "/teil/kreislauf?bereich=papier" | "/teil/kreislauf?bereich=echt" | "/teil/gemeinsam" => {
            crate::gemeinsam::get(d, u, &a, jetzt)
        }
        "/teil/statuspanel?profil=papier"
        | "/teil/statuspanel?profil=echt"
        | "/teil/statuspanel?profil=gemeinsam"
        | "/teil/instrumente?profil=echt"
        | "/teil/instrumente?profil=papier"
        | "/teil/lage?seite=papier"
        | "/teil/lage?seite=echt"
        | "/teil/lage?seite=beide"
        | "/teil/lage?seite=aufgaben"
        | "/teil/lage?seite=ki"
        | "/teil/lage?seite=neuro"
        | "/teil/lage?seite=einrichtung"
        | "/teil/klappe" => crate::front::get(d, u, &a, jetzt, pfad),
        "/teil/live"
        | "/teil/kopf"
        | "/teil/kopf?ansicht=live"
        | "/teil/update-hinweis"
        | "/teil/quellen"
        | "/teil/ibkr-depot"
        | "/teil/neuroschlopf-lokal"
        | "/teil/neuroschlopf-aktivitaet"
        | "/teil/sicherung"
        | "/teil/journal" => Some(crate::get(d, u, &a, jetzt, pfad)),
        _ => None,
    }
}

fn inhalt(antwort: &[u8]) -> Option<&str> {
    let (kopf, text) = std::str::from_utf8(antwort).ok()?.split_once("\r\n\r\n")?;
    kopf.starts_with("HTTP/1.1 200 ").then_some(text)
}

fn standwechsel() -> Vec<u8> {
    http::antwort(409, "application/json", br#"{"wechsel":true}"#)
}

pub(super) fn antwort(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, a: &http::Anfrage) -> Vec<u8> {
    mit_leser(d, jetzt, a, |url| lese(d, u, jetzt, url))
}

fn mit_leser(
    d: &Dienst,
    jetzt: Zeitpunkt,
    a: &http::Anfrage,
    mut lesen: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Vec<u8> {
    if a.kopf("x-teilstart")
        .is_some_and(|start| start != d.start.as_str())
    {
        return http::text(409, "Dienst neu gestartet");
    }
    let mut felder = BTreeMap::new();
    for feld in a.kopf("x-teile").unwrap_or_default().split(',') {
        let Some((url, alt)) = feld.split_once(':') else {
            return http::text(400, "Teile fehlen");
        };
        if felder.len() >= 12
            || felder.insert(url, alt).is_some()
            || !(alt.is_empty() || alt.len() == 64 && alt.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return http::text(400, "Teilstand ungültig");
        }
    }
    let mut ausstehend = Vec::new();
    let vorher = {
        let s = anzeige::lesen(d, jetzt);
        if s.quellen_offen() {
            return standwechsel();
        }
        let versionen = Versionen::aus(&s);
        for (&url, &alt) in &felder {
            let gleich = s.teile.bestaetigt.get(url).is_some_and(|(version, hash)| {
                *version == versionen.fuer(url) && hash == alt && bestaetigbar(&s, url)
            });
            if !gleich {
                ausstehend.push((url, alt));
            }
        }
        versionen
    };
    let mut json = String::from("{");
    let mut neu_gelesen = Vec::new();
    for (url, alt) in ausstehend {
        let teil = lesen(url);
        let Some(text) = teil.as_deref().and_then(inhalt) else {
            // Nur das Statuspanel meldet mit 409 einen Standwechsel schon
            // beim Aufbau. Wie beim Abschluss den ganzen Abruf wiederholen.
            if url.starts_with("/teil/statuspanel?")
                && teil
                    .as_deref()
                    .is_some_and(|a| a.starts_with(b"HTTP/1.1 409 "))
            {
                return standwechsel();
            }
            return http::text(409, "Teilstand fehlt");
        };
        let neu = sha256_hex(text.as_bytes());
        if neu != alt {
            if json.len() > 1 {
                json.push(',');
            }
            let _ = write!(json, r#"{}:["{neu}",{}]"#, zitiere(url), zitiere(text));
        }
        neu_gelesen.push((url, neu));
    }
    // Niemals unter der Anzeigesperre rendern oder einen überholten
    // Inhaltsabdruck einer neuen Teilversion zuschreiben.
    if !neu_gelesen.is_empty() {
        let mut s = anzeige::abschluss(d, jetzt, std::time::Instant::now());
        if s.quellen_offen() {
            return standwechsel();
        }
        let nachher = Versionen::aus(&s);
        if felder
            .keys()
            .any(|url| vorher.fuer(url) != nachher.fuer(url))
        {
            return standwechsel();
        }
        for (url, hash) in neu_gelesen {
            let version = vorher.fuer(url);
            if bestaetigbar(&s, url) {
                s.teile.bestaetigt.insert(url.to_owned(), (version, hash));
            }
        }
    }
    json.push('}');
    http::antwort(200, "application/json; charset=utf-8", json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::BeraterId;
    use depot_lage::BudgetStatus;
    use std::cell::Cell;

    fn anfrage(start: &str, teile: &str) -> http::Anfrage {
        http::Anfrage {
            methode: "GET".into(),
            pfad: "/teil/staende".into(),
            abfrage: String::new(),
            kopf: vec![
                ("X-Teile".into(), teile.into()),
                ("X-Teilstart".into(), start.into()),
            ],
            rumpf: vec![],
        }
    }

    fn testdienst() -> Result<(Dienst, Zeitpunkt, std::path::PathBuf), String> {
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        std::fs::create_dir_all(wurzel.join("daten")).map_err(|e| e.to_string())?;
        let d = Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        );
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        Ok((d, jetzt, wurzel))
    }

    #[test]
    fn gesperrte_lage_ist_keine_bestaetigte_teilversion() -> Result<(), String> {
        use depot_journal::Journal;
        let (d, jetzt, wurzel) = testdienst()?;
        let pfad = wurzel.join("daten/journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let sperre = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let lage = "/teil/lage?seite=papier";
        let echt = crate::echtstand::lesen(&d, jetzt);
        assert!(!echt.status.fehler);
        assert!(crate::lagezeile::lesen(&d, jetzt).lesefehler);
        {
            // Alle anderen Bedingungen sind erfüllt. Ausschlaggebend ist nur der Lesefehler.
            let mut s = anzeige::lesen(&d, jetzt);
            s.aufgaben = Some(std::sync::Arc::default());
            s.uebersicht = Some(String::new());
            assert!(!bestaetigbar(&s, lage));
            assert!(!bestaetigbar(&s, "/teil/gemeinsam"));
        }
        drop(sperre);
        assert!(!crate::lagezeile::lesen(&d, jetzt).lesefehler);
        {
            let mut s = anzeige::lesen(&d, jetzt);
            assert!(s.uebersicht.is_none());
            assert!(bestaetigbar(&s, lage));
            s.uebersicht = Some(String::new());
            assert!(bestaetigbar(&s, "/teil/gemeinsam"));
        }
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn panelwechsel_verwirft_sammelabruf_ohne_lesefehler() -> Result<(), String> {
        let (d, jetzt, wurzel) = testdienst()?;
        let laden = |teil: &str, status| {
            let a = anfrage(&d.start, &format!("/teil/journal:,{teil}:"));
            mit_leser(&d, jetzt, &a, |url| {
                if url == teil {
                    Some(http::antwort(status, crate::HTML, b"Stand wird erneuert"))
                } else {
                    Some(http::antwort(200, crate::HTML, b"Journal"))
                }
            })
        };
        for profil in ["papier", "echt", "gemeinsam"] {
            let panel = format!("/teil/statuspanel?profil={profil}");
            assert_eq!(
                laden(&panel, 409),
                http::antwort(409, "application/json", br#"{"wechsel":true}"#)
            );
            assert_eq!(laden(&panel, 404), http::text(409, "Teilstand fehlt"));
        }
        assert_eq!(laden("/teil/live", 409), http::text(409, "Teilstand fehlt"));
        assert!(anzeige::lesen(&d, jetzt).teile.bestaetigt.is_empty());
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn externe_sicherung_endet_ohne_neue_standdatei() -> Result<(), String> {
        let (d, jetzt, wurzel) = testdienst()?;
        let daten = wurzel.join("daten");
        std::fs::write(daten.join("sicherung_ziel.txt"), "test").map_err(|e| e.to_string())?;
        std::fs::write(
            daten.join("sicherung_stand.txt"),
            "sicherung-stand-v1\nergebnis=laeuft\n",
        )
        .map_err(|e| e.to_string())?;
        let sperre =
            std::fs::File::create(daten.join("sicherung.lock")).map_err(|e| e.to_string())?;
        sperre.try_lock().map_err(|e| e.to_string())?;
        let vorher = anzeige::version(&d, jetzt);
        let html = crate::live_inhalt(&d, jetzt);
        assert!(html.contains("Sicherung läuft"));
        let warm = anfrage(
            &d.start,
            &format!("/teil/live:{}", sha256_hex(html.as_bytes())),
        );
        let lesen = || antwort(&d, &crate::System, jetzt, &warm);
        assert!(lesen().ends_with(b"\r\n\r\n{}"));
        assert!(lesen().ends_with(b"\r\n\r\n{}"));
        drop(sperre);
        let nachher = anzeige::version(&d, jetzt);
        assert!(inhalt(&lesen()).is_some_and(|t| t.contains("letzter Versuch abgebrochen")));
        assert_eq!(vorher.0, nachher.0);
        let geaendert: Vec<_> = vorher
            .1
            .split(',')
            .zip(nachher.1.split(','))
            .filter(|(alt, neu)| alt != neu)
            .filter_map(|(alt, _)| alt.split_once(':').map(|(name, _)| name))
            .collect();
        assert_eq!(geaendert, ["live", "sicherung"]);
        assert_eq!(nachher, anzeige::version(&d, jetzt));
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn hundert_warme_sammelabrufe_bauen_nichts_und_budgetwechsel_nur_live() -> Result<(), String> {
        let (d, jetzt, wurzel) = testdienst()?;
        let tag = jetzt.frankfurt_tag().ok_or("Tag")?;
        let aufbauten = Cell::new(0_u32);
        let laden = |a: &http::Anfrage| {
            mit_leser(&d, jetzt, a, |url| {
                aufbauten.set(aufbauten.get().saturating_add(1));
                Some(http::antwort(200, crate::HTML, url.as_bytes()))
            })
        };
        let hash = |url: &str| sha256_hex(url.as_bytes());
        let teile = format!(
            "/teil/live:{},/teil/journal:{}",
            hash("/teil/live"),
            hash("/teil/journal")
        );
        let warm = anfrage(&d.start, &teile);
        assert!(laden(&warm).ends_with(b"\r\n\r\n{}"));
        assert_eq!(aufbauten.get(), 2);
        for _ in 0..100 {
            assert!(laden(&warm).ends_with(b"\r\n\r\n{}"));
        }
        assert_eq!(aufbauten.get(), 2);
        assert!(laden(&anfrage("anderer-dienst", &teile)).starts_with(b"HTTP/1.1 409 "));
        assert_eq!(aufbauten.get(), 2);

        // Der Dienst liest Live neu. Bei unverändertem HTML spart der SHA-Abgleich die Antwort.
        let vorher = anzeige::version(&d, jetzt);
        d.sperre()
            .letztes_ki_budget
            .insert(BeraterId::Maus, (tag, BudgetStatus::PausiertBisMorgen));
        let nachher = anzeige::version(&d, jetzt);
        assert_eq!(vorher.0, nachher.0);
        let wechselt: Vec<_> = vorher
            .1
            .split(',')
            .zip(nachher.1.split(','))
            .filter(|(alt, neu)| alt != neu)
            .filter_map(|(alt, _)| alt.split_once(':').map(|(name, _)| name))
            .collect();
        assert_eq!(wechselt, ["live"]);
        assert!(anzeige::zaehlertext(&d).contains("Budgetkarten 1\n"));
        assert!(laden(&warm).ends_with(b"\r\n\r\n{}"));
        assert_eq!(aufbauten.get(), 3);
        assert!(laden(&warm).ends_with(b"\r\n\r\n{}"));
        assert_eq!(aufbauten.get(), 3);

        // Eine unbestätigte Messung und ein falscher Abdruck dürfen nie getroffen werden.
        let messung = "/teil/instrumente?profil=papier";
        let offen = anfrage(&d.start, &format!("{messung}:{}", hash(messung)));
        for _ in 0..2 {
            assert!(laden(&offen).ends_with(b"\r\n\r\n{}"));
        }
        assert_eq!(aufbauten.get(), 5);
        let abweichend = anfrage(&d.start, &format!("/teil/live:{}", hash("alt")));
        let ausgabe = laden(&abweichend);
        assert!(inhalt(&ausgabe).is_some_and(|text| text.contains(r#""/teil/live":["#)));
        assert_eq!(aufbauten.get(), 6);

        let wechsel = mit_leser(&d, jetzt, &abweichend, |_| {
            d.sperre().letztes_ki_budget.clear();
            Some(http::antwort(200, crate::HTML, b"ueberholt"))
        });
        assert!(wechsel.starts_with(b"HTTP/1.1 409 "));
        assert!(wechsel.ends_with(br#"{"wechsel":true}"#));
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }
}
