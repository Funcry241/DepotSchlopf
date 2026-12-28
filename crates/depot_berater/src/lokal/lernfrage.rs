//! S4 verwendet ausschließlich das lokal bestätigte Modell des laufenden Dienstes.
use super::{Json, KURZ, agent, lesen, modellliste, url, vollstaendige_antwort, zitiere};
use std::io::Read as _;
use std::time::Duration;

fn digest<'a>(tags: &'a Json, modell: &str) -> Option<&'a str> {
    if tags.doppelte_felder() || !modellliste(tags).ok()?.contains(&modell) {
        return None;
    }
    let mut treffer = tags
        .feld("models")?
        .liste()?
        .iter()
        .filter(|m| m.feld("name").and_then(Json::text) == Some(modell));
    let wert = treffer.next()?.feld("digest")?.text()?;
    let hex = wert.strip_prefix("sha256:").unwrap_or(wert);
    (treffer.next().is_none() && hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(hex)
}

fn stand(modell: &str) -> Result<String, &'static str> {
    let tags = lesen(agent(KURZ).get(url("/api/tags")?).call())?;
    digest(&tags, modell).map(str::to_owned).ok_or("modell")
}

pub(super) fn kennung(modell: &str) -> Result<String, &'static str> {
    Ok(format!("{{\"digest\":{}}}", zitiere(&stand(modell)?)))
}

fn inhalt<'a>(eingabe: &'a Json, digest: &str) -> Option<(&'a str, &'a str)> {
    if eingabe.doppelte_felder() || eingabe.feld("digest")?.text()? != digest {
        return None;
    }
    let kern = eingabe.feld("kern")?.text()?;
    let lage = eingabe.feld("lage")?.text()?;
    if kern.trim().is_empty()
        || lage.trim().is_empty()
        || kern.len().checked_add(lage.len())? > 30_000
    {
        return None;
    }
    Some((kern, lage))
}

// Für die kurze Papierprüfung genügen der Kontext des Belegpakets und
// eine Reserve für Chatvorlage und Antwort. S4 behält seinen großen Kontext.
fn kontext(j: &Json, kern: &str, lage: &str) -> Result<u32, &'static str> {
    let papier = j.feld("papierprobe").and_then(Json::wahr) == Some(true);
    let bytes = kern.len().checked_add(lage.len()).ok_or("kontext")?;
    // Die Tagesnotiz nennt stets ihren Betriebsmodus. Bei Überlänge keinen
    // größeren Kontext anfordern, auch wenn der Dienst einen Fehler macht.
    if let Some(sparsam) = j.feld("sparsam") {
        return match (papier, sparsam.wahr()) {
            (true, Some(true)) if bytes <= 1500 => Ok(2048),
            (true, Some(false)) if bytes <= 3000 => Ok(4096),
            _ => Err("kontext"),
        };
    }
    Ok(if papier && bytes <= 3000 { 4096 } else { 32768 })
}

pub(super) fn frage(modell: &str) -> Result<String, &'static str> {
    let mut text = String::new();
    std::io::stdin()
        .take(64_001)
        .read_to_string(&mut text)
        .map_err(|_| "format")?;
    if text.len() > 64_000 {
        return Err("kontext");
    }
    let eingabe = depot_kern::json::lies(&text).map_err(|_| "format")?;
    let vor = stand(modell)?;
    let (kern, lage) = inhalt(&eingabe, &vor).ok_or("format")?;
    let kontext = kontext(&eingabe, kern, lage)?;
    let payload = format!(
        r#"{{"model":{},"stream":false,"think":false,"format":"json","keep_alive":45,"options":{{"num_ctx":{kontext},"num_predict":64,"temperature":0,"seed":703}},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}]}}"#,
        zitiere(modell),
        zitiere(kern),
        zitiere(lage)
    );
    let antwort = lesen(
        agent(Duration::from_secs(60))
            .post(url("/api/chat")?)
            .header("Content-Type", "application/json")
            .send(payload),
    )?;
    if antwort.doppelte_felder()
        || antwort.feld("model").and_then(Json::text) != Some(modell)
        || stand(modell)? != vor
    {
        return Err("modell");
    }
    let inhalt = vollstaendige_antwort(&antwort)
        .filter(|s| s.len() <= 256)
        .ok_or("format")?;
    Ok(super::mit_ladezeit(
        &antwort,
        inhalt,
        &format!(r#","digest":{}"#, zitiere(&vor)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kurze_papierprobe_behaelt_paketkontext() -> Result<(), String> {
        let j = depot_kern::json::lies(r#"{"papierprobe":true}"#)?;
        assert_eq!(kontext(&j, "x", &"a".repeat(2999))?, 4096);
        assert_eq!(kontext(&j, "x", &"ä".repeat(1500))?, 32768);
        assert_eq!(kontext(&Json::Null, "x", "y")?, 32768);
        Ok(())
    }

    #[test]
    fn tagesnotiz_ueberschreitet_den_gewaehlten_kontext_nie() -> Result<(), String> {
        let klein = depot_kern::json::lies(r#"{"papierprobe":true,"sparsam":true}"#)?;
        let gross = depot_kern::json::lies(r#"{"papierprobe":true,"sparsam":false}"#)?;
        let text = "ä".repeat(749);
        assert_eq!(kontext(&klein, "ab", &text)?, 2048);
        assert_eq!(kontext(&klein, "abc", &text), Err("kontext"));
        assert_eq!(kontext(&gross, "abc", &text)?, 4096);
        assert_eq!(kontext(&gross, "x", &"ä".repeat(1500)), Err("kontext"));
        for falsch in [r#"{"papierprobe":true,"sparsam":1}"#, r#"{"sparsam":true}"#] {
            let j = depot_kern::json::lies(falsch)?;
            assert_eq!(kontext(&j, "x", "y"), Err("kontext"));
        }
        Ok(())
    }

    #[test]
    fn gleicher_name_braucht_eindeutigen_lokalen_abdruck() -> Result<(), String> {
        let id = "a".repeat(64);
        let modell =
            format!(r#"{{"name":"test","digest":"{id}","size":1,"details":{{"format":"gguf"}}}}"#);
        for (zeile, ok) in [
            (modell.clone(), true),
            (format!("{modell},{modell}"), false),
            (modell.replace("gguf", "fremd"), false),
        ] {
            let j = depot_kern::json::lies(&format!(r#"{{"models":[{zeile}]}}"#))?;
            assert_eq!(digest(&j, "test").is_some(), ok);
        }
        let j = depot_kern::json::lies(r#"{"digest":"alt","kern":"A","lage":"B"}"#)?;
        assert!(inhalt(&j, "neu").is_none());
        Ok(())
    }
}
