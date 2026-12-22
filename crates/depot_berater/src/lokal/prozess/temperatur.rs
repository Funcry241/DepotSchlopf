//! Nur Messwerte und bekannte Modellnamen aus der lokalen nvidia-smi-Ausgabe weiterreichen, keine Kennungen.
fn feld<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = s.split_once(&format!("<{name}>"))?;
    rest.split_once(&format!("</{name}>"))
        .map(|(v, _)| v.trim())
}

fn zahl(s: &str, name: &str, einheit: &str) -> Option<i32> {
    feld(s, name)?.strip_suffix(einheit)?.trim().parse().ok()
}

fn leistung(gpu: &str) -> Option<i32> {
    let block = feld(gpu, "gpu_power_readings").or_else(|| feld(gpu, "power_readings"))?;
    ["instant_power_draw", "power_draw", "average_power_draw"]
        .into_iter()
        .find_map(|name| {
            let wert = feld(block, name)?.strip_suffix('W')?.trim();
            let (ganz, rest) = wert.split_once('.').unwrap_or((wert, ""));
            if !rest.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            ganz.parse().ok().filter(|w| (0..=10000).contains(w))
        })
}

fn karte(gpu: &str) -> Option<String> {
    let name = match feld(gpu, "product_name") {
        Some("Tesla P40" | "NVIDIA Tesla P40") => "Tesla P40",
        Some("NVIDIA GeForce RTX 3070" | "GeForce RTX 3070") => "RTX 3070",
        _ => "NVIDIA",
    };
    let block = feld(gpu, "temperature")?;
    let c = |name| zahl(block, name, "C");
    let temp = c("gpu_temp").filter(|v| (1..=150).contains(v))?;
    // T.Limit ist der verbleibende Abstand, keine absolute Temperatur.
    let relativ = c("gpu_temp_tlimit").and_then(|rest| temp.checked_add(rest));
    let grenze = [
        c("gpu_temp_max_gpu_threshold"),
        c("gpu_temp_slow_threshold"),
        relativ,
    ]
    .into_iter()
    .flatten()
    .filter(|v| (1..=150).contains(v))
    .min();
    let stopp = grenze.map_or(70, |v| v.saturating_sub(5).min(70));
    let luefter = zahl(gpu, "fan_speed", "%").filter(|v| (0..=200).contains(v));
    let wert = |n: Option<i32>| n.map_or_else(|| "null".to_owned(), |v| v.to_string());
    Some(format!(
        r#"{{"name":"{name}","grad":{temp},"stopp":{stopp},"watt":{},"luefter":{}}}"#,
        wert(leistung(gpu)),
        wert(luefter)
    ))
}

pub(super) fn ausgabe(xml: &str) -> Option<String> {
    let n = feld(xml, "attached_gpus")?
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=64).contains(n))?;
    let karten = xml
        .split("<gpu id=")
        .skip(1)
        .map(|s| karte(s.split_once("</gpu>")?.0))
        .collect::<Option<Vec<_>>>()?;
    (karten.len() == n).then(|| format!(r#"{{"karten":[{}]}}"#, karten.join(",")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mehrere_karten_und_unterschiedliche_treiber() {
        let xml = r#"<attached_gpus>2</attached_gpus>
        <gpu id="privat"><product_name>NVIDIA GeForce RTX 3070</product_name><fan_speed>35 %</fan_speed><temperature><gpu_temp>66 C</gpu_temp><gpu_temp_max_gpu_threshold>82 C</gpu_temp_max_gpu_threshold></temperature><gpu_power_readings><instant_power_draw>267.12 W</instant_power_draw></gpu_power_readings></gpu>
        <gpu id="zweite"><product_name>Tesla P40</product_name><temperature><gpu_temp>69 C</gpu_temp><gpu_temp_tlimit>3 C</gpu_temp_tlimit></temperature><fan_speed>N/A</fan_speed></gpu>"#;
        assert_eq!(
            ausgabe(xml).as_deref(),
            Some(
                r#"{"karten":[{"name":"RTX 3070","grad":66,"stopp":70,"watt":267,"luefter":35},{"name":"Tesla P40","grad":69,"stopp":67,"watt":null,"luefter":null}]}"#
            )
        );
        for schlecht in [
            xml.replace("69 C", "N/A"),
            xml.replace("66 C", "0 C"),
            xml.replace(">2<", ">3<"),
            xml.replace("</gpu>", ""),
        ] {
            assert!(ausgabe(&schlecht).is_none());
        }
    }

    #[test]
    fn ohne_grenze_gilt_die_obergrenze_und_alte_leistung_bleibt_lesbar() {
        let s = "<temperature><gpu_temp>45 C</gpu_temp></temperature><power_readings><power_draw>12.90 W</power_draw></power_readings>";
        assert!(karte(s).is_some_and(|v| v.contains(r#""stopp":70,"watt":12"#)));
    }
}
