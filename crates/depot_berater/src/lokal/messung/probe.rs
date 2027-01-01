use super::super::{agent, lesen, modellliste, vollstaendige_antwort};
use super::{ALT, BLIND, Duration, Ergebnis, Instant, Json, N, NEU, TITEL, json, zitiere};
use std::fmt::Write as _;

pub(super) struct Wert {
    gueltig: usize,
    us: u128,
}
pub(super) fn kurz([kalt, warm]: &[Wert; 2]) -> String {
    let lauf = |w: &Wert| format!("{}/{N} gültig, Ø {} ms/Beleg", w.gueltig, w.us / 20_000);
    format!("kalt {}, warm {}", lauf(kalt), lauf(warm))
}
impl Wert {
    pub(super) fn passt(&self, neu: &Self) -> bool {
        self.gueltig > 0
            && neu.gueltig >= self.gueltig
            && neu.us.saturating_mul(2) <= self.us.saturating_mul(3)
    }
}

fn liste(j: &Json) -> Ergebnis<&[Json]> {
    j.feld("models")
        .and_then(Json::liste)
        .filter(|_| !j.doppelte_felder())
        .ok_or("Modellliste")
}
pub(super) fn bestaetigt(j: &Json, (name, sha): (&str, &str)) -> Ergebnis<()> {
    let mut treffer = liste(j)?
        .iter()
        .filter(|m| m.feld("name").and_then(Json::text) == Some(name));
    let m = treffer.next().ok_or("Modell fehlt")?;
    if treffer.next().is_some()
        || m.doppelte_felder()
        || m.feld("model").is_some_and(|v| v.text() != Some(name))
        || m.feld("details").is_some_and(Json::doppelte_felder)
        || !modellliste(j)?.contains(&name)
        || m.feld("digest").and_then(Json::text) != Some(sha)
    {
        return Err("Modellstand");
    }
    Ok(())
}
fn korrekt(art: &str, antwort: &str) -> bool {
    let Ok(Json::Objekt(felder)) = json::lies(antwort) else {
        return false;
    };
    let [(k, Json::Text(code))] = felder.as_slice() else {
        return false;
    };
    k == "code"
        && match code.as_str() {
            "unklar" => true,
            "widerspruch" | "konsistent" | "unbelegt" => art == BLIND,
            "positiv" | "negativ" | "neutral" => art == TITEL,
            _ => false,
        }
}

fn fehlprobe(http: &ureq::Agent, tags: &Json) -> Ergebnis<bool> {
    let name = "qwen4:depotschlopf-fehlprobe";
    if liste(tags)?
        .iter()
        .any(|m| m.feld("name").and_then(Json::text) == Some(name))
    {
        return Err("Fehlprobe belegt");
    }
    let r = http
        .post("http://127.0.0.1:11436/api/chat")
        .header("Content-Type", "application/json")
        .send(format!(
            r#"{{"model":"{name}","messages":[],"stream":false}}"#
        ))
        .map_err(|_| "Fehlprobe")?;
    Ok(r.status().as_u16() == 404)
}

pub(super) fn messen(
    modell: (&str, &str),
    fragen: &[(&str, String)],
    bericht: &mut String,
    aktiv: &std::sync::atomic::AtomicBool,
) -> Ergebnis<([Wert; 2], bool)> {
    let http = agent(Duration::from_secs(60));
    let ps = || lesen(http.get("http://127.0.0.1:11436/api/ps").call());
    let tags = lesen(http.get("http://127.0.0.1:11436/api/tags").call())?;
    bestaetigt(&tags, modell)?;
    if !liste(&ps()?)?.is_empty() {
        return Err("kein Kaltstart");
    }
    let (name, sha) = modell;
    writeln!(bericht, "{name} · {sha}").map_err(|_| "Bericht")?;
    // Kontrollierter Fehlstart: Ein unpassender Abdruck muss vor dem Laden scheitern.
    let fehlstart = modell == ALT
        && bestaetigt(&tags, (NEU, ALT.1)) == Err("Modellstand")
        && fehlprobe(&http, &tags)?;
    let mut rueckfall = false;
    let mut lauf = |art: &str| -> Ergebnis<Wert> {
        let mut gueltig = 0_usize;
        let mut zeiten = Vec::new();
        for (system, text) in fragen {
            if !aktiv.load(std::sync::atomic::Ordering::Acquire) {
                return Err("Abbruch");
            }
            let body = format!(
                r#"{{"model":"{name}","stream":false,"think":false,"format":"json","options":{{"temperature":0,"num_ctx":4096,"num_predict":64}},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}]}}"#,
                zitiere(system),
                zitiere(text)
            );
            let start = Instant::now();
            let j = lesen(
                http.post("http://127.0.0.1:11436/api/chat")
                    .header("Content-Type", "application/json")
                    .send(body),
            )?;
            zeiten.push(start.elapsed().as_micros());
            if j.doppelte_felder()
                || j.feld("model").and_then(Json::text) != Some(name)
                || super::super::entfernt(&j)
            {
                return Err("Modellantwort");
            }
            let ok = !j.feld("message").is_some_and(Json::doppelte_felder)
                && vollstaendige_antwort(&j).is_some_and(|s| korrekt(system, s));
            if fehlstart && art == "Kaltstart" && zeiten.len() == 1 {
                rueckfall = ok;
            }
            gueltig = gueltig.saturating_add(usize::from(ok));
        }
        let status = ps()?;
        bestaetigt(&status, modell)?;
        let [m] = liste(&status)? else {
            return Err("Fremdmodell");
        };
        let gesamt = m.feld("size").and_then(Json::anzahl).ok_or("Größe")?;
        let vram = m
            .feld("size_vram")
            .and_then(Json::anzahl)
            .filter(|v| *v <= gesamt)
            .ok_or("VRAM")?;
        let gpu = vram
            .saturating_mul(100)
            .checked_div(gesamt)
            .ok_or("Größe")?;
        let us = zeiten.iter().copied().sum::<u128>();
        writeln!(bericht,"{art} · {gueltig}/{N} gültig · Ø {} µs/Beleg · ollama ps Speicher GPU {gpu} % CPU {} % · Einzelzeiten µs {zeiten:?}",us/20,100_u64.saturating_sub(gpu)).map_err(|_|"Bericht")?;
        Ok(Wert { gueltig, us })
    };
    Ok(([lauf("Kaltstart")?, lauf("Folgelauf")?], rueckfall))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn falscher_abdruck_sperrt_start() -> Result<(), String> {
        let tags=json::lies(r#"{"models":[{"name":"qwen4:test","details":{"format":"gguf"},"size":1,"digest":"richtig"}]}"#).map_err(|_|"JSON")?;
        assert!(bestaetigt(&tags, ("qwen4:test", "richtig")).is_ok());
        assert_eq!(
            bestaetigt(&tags, ("qwen4:test", "falsch")),
            Err("Modellstand")
        );
        assert!(bestaetigt(&tags, ALT).is_err());
        Ok(())
    }
    #[test]
    fn grenzen() {
        let alt = Wert {
            gueltig: 19,
            us: 100,
        };
        assert!(alt.passt(&Wert {
            gueltig: 19,
            us: 150
        }));
        assert!(!alt.passt(&Wert {
            gueltig: 20,
            us: 151
        }));
        assert!(!alt.passt(&Wert {
            gueltig: 18,
            us: 50
        }));
    }
    #[test]
    fn blind_ist_keine_meldung() {
        assert!(korrekt(BLIND, r#"{"code":"unbelegt"}"#));
        assert!(!korrekt(TITEL, r#"{"code":"unbelegt"}"#));
        assert!(!korrekt(BLIND, r#"{"code":"unklar","code":"unklar"}"#));
    }
}
