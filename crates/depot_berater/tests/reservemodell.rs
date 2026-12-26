//! Echter Berater gegen eine lokale Ollama-Attrappe, deren Downloads immer scheitern.
//! Unter Windows verlangt der Berater zusätzlich den eigenen Prozess am Port.
#![cfg(not(windows))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};

use depot_kern::modelle::{LOKAL_GROSS as GROSS, LOKAL_KLEIN as KLEIN};

const ALIAS: &str = "depotschlopf-analyse:a";

fn antworten(mut strom: TcpStream, bestand: &str, rufe: &Sender<String>) -> std::io::Result<()> {
    let mut leser = BufReader::new(strom.try_clone()?);
    let mut kopf = String::new();
    leser.read_line(&mut kopf)?;
    let mut laenge = 0u64;
    loop {
        let mut zeile = String::new();
        if leser.read_line(&mut zeile)? == 0 || zeile.trim().is_empty() {
            break;
        }
        if let Some((name, wert)) = zeile.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            laenge = wert.trim().parse().unwrap_or_default();
        }
    }
    let mut eingabe = String::new();
    leser.take(laenge).read_to_string(&mut eingabe)?;
    let pfad = kopf.split(' ').nth(1).unwrap_or_default();
    let antwort = match pfad {
        "/api/tags" => bestand,
        "/api/pull" => r#"{"error":"Verbindung verloren"}"#,
        "/api/chat" => {
            r#"{"done":true,"done_reason":"stop","message":{"content":"{\"bereit\":true}"}}"#
        }
        _ => "{}",
    };
    let _ = rufe.send(format!("{pfad} {eingabe}"));
    write!(
        strom,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{antwort}",
        antwort.len()
    )
}

/// Ein Papierstand mit genau einem aktiven, in Ollama vorhandenen Modell.
fn stand(klasse: &str, (quelle, digest): (&str, &str)) -> std::io::Result<PathBuf> {
    let wurzel =
        std::env::temp_dir().join(format!("depot-reserve-{}-{klasse}", std::process::id()));
    let ablage = wurzel.join("daten/lokal/ollama");
    std::fs::create_dir_all(&ablage)?;
    std::fs::create_dir_all(wurzel.join("kodex"))?;
    std::fs::write(wurzel.join("kodex/festschreibung.txt"), "")?;
    std::fs::write(
        ablage.join("aktives-modell"),
        format!("{ALIAS};{digest};{klasse};{quelle}"),
    )?;
    Ok(wurzel)
}

fn berater(wurzel: &Path, modus: &str, klasse: &str) -> std::io::Result<String> {
    let aus = Command::new(env!("CARGO_BIN_EXE_depot_berater"))
        .current_dir(wurzel)
        .env("DEPOTSCHLOPF_OLLAMA_PORT", "11435")
        .env("DEPOTSCHLOPF_OLLAMA_VERSION", "v1.2.3")
        .args(["lokale-ki", modus, klasse])
        .output()?;
    Ok(String::from_utf8_lossy(&aus.stdout).into_owned())
}

fn rufe(empfang: &Receiver<String>, pfad: &str) -> Vec<String> {
    empfang.try_iter().filter(|r| r.starts_with(pfad)).collect()
}

/// Beide Fälle in einem Test, weil der Port fest vorgegeben ist.
#[test]
fn reserve_nur_bei_passender_modellklasse() -> std::io::Result<()> {
    let horcher = TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 11435))?;
    let (senden, empfang) = channel();
    let (wechsel, bestaende) = channel::<String>();
    std::thread::spawn(move || {
        let mut bestand = String::new();
        for strom in horcher.incoming().map_while(Result::ok) {
            if let Some(neu) = bestaende.try_iter().last() {
                bestand = neu;
            }
            let _ = antworten(strom, &bestand, &senden);
        }
    });
    let vorhanden = |digest: &str| {
        let _ = wechsel.send(format!(
            r#"{{"models":[{{"name":"{ALIAS}","digest":"{digest}","size":1,"details":{{"format":"gguf"}}}}]}}"#
        ));
    };

    // Das große Modell lädt nicht. Das geprüfte kleine Modell springt nach der Kurzprobe ein.
    vorhanden(KLEIN.1);
    let wurzel = stand("klein", KLEIN)?;
    assert_eq!(berater(&wurzel, "modellholen", "gross")?.trim(), "{}");
    assert_eq!(rufe(&empfang, "/api/pull").len(), 1);
    let aus = berater(&wurzel, "modellpruefen", "gross")?;
    assert!(
        aus.contains(ALIAS) && aus.contains(KLEIN.0) && aus.contains(r#""gross":false"#),
        "{aus}"
    );
    assert!(
        rufe(&empfang, "/api/chat")
            .iter()
            .any(|r| r.contains(ALIAS))
    );
    std::fs::remove_dir_all(wurzel)?;

    // Nur das große Modell ist da, der Speicher reicht aber bloß für das kleine.
    vorhanden(GROSS.1);
    let wurzel = stand("gross", GROSS)?;
    for modus in ["modellholen", "modellpruefen"] {
        let aus = berater(&wurzel, modus, "klein")?;
        assert!(
            aus.contains("fehler") && !aus.contains(ALIAS),
            "{modus}: {aus}"
        );
    }
    // Das zu große Modell wird nie auf die Karte geladen.
    assert!(rufe(&empfang, "/api/chat").is_empty());
    std::fs::remove_dir_all(wurzel)?;
    Ok(())
}
