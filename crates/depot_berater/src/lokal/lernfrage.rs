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
    let payload = format!(
        r#"{{"model":{},"stream":false,"think":false,"format":"json","keep_alive":45,"options":{{"num_ctx":32768,"num_predict":64,"temperature":0,"seed":703}},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}]}}"#,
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
