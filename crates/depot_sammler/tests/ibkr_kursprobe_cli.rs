use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Testwurzel(PathBuf);

impl Testwurzel {
    fn neu() -> io::Result<Self> {
        let zeit = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let pfad = std::env::temp_dir().join(format!(
            "depot-kursprobe-test-{}-{}",
            std::process::id(),
            zeit.as_nanos()
        ));
        fs::create_dir(&pfad)?;
        let wurzel = Self(pfad);
        fs::create_dir(wurzel.0.join("kodex"))?;
        fs::write(wurzel.0.join("kodex/festschreibung.txt"), b"")?;
        Ok(wurzel)
    }

    fn pruefe_befund(&self, isin: Option<&str>, befund: &str) -> io::Result<()> {
        let ergebnis = Command::new(env!("CARGO_BIN_EXE_depot_sammler"))
            .args(["ibkr", "papier", "kursprobe"])
            .args(isin)
            .current_dir(&self.0)
            .output()?;
        assert_eq!(ergebnis.status.code(), Some(1));
        assert_eq!(
            ergebnis.stdout,
            format!("[IBKR-Kursprobe] {befund}\n").as_bytes()
        );
        assert!(ergebnis.stderr.is_empty());
        Ok(())
    }
}

impl Drop for Testwurzel {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn kursprobe_ohne_papierkonto_meldet_einen_festen_befund() -> io::Result<()> {
    let wurzel = Testwurzel::neu()?;

    wurzel.pruefe_befund(None, "konfiguration")?;
    assert!(!wurzel.0.join("daten").exists());
    Ok(())
}

#[test]
fn kursprobe_unterscheidet_lokale_konto_und_kontraktfehler() -> io::Result<()> {
    let wurzel = Testwurzel::neu()?;
    let daten = wurzel.0.join("daten");
    let konto = daten.join("ibkr-papier/DU12345");
    let vorgabe = daten.join("ibkr-papierkonto.txt");
    let kontrakte = konto.join("kontrakte.txt");
    fs::create_dir_all(&konto)?;

    fs::write(&vorgabe, b"U54321\n")?;
    wurzel.pruefe_befund(None, "papierkonto-ungueltig")?;

    fs::write(&vorgabe, b"DU12345\n")?;
    wurzel.pruefe_befund(None, "kontraktdatei-fehlt")?;

    fs::write(&kontrakte, [0xff])?;
    wurzel.pruefe_befund(None, "kontraktdatei-unlesbar")?;

    fs::write(&kontrakte, b"123 DE0007164600\n124 DE0007164600\n")?;
    wurzel.pruefe_befund(None, "kontraktdatei-ungueltig")?;

    fs::write(&kontrakte, b"\n")?;
    wurzel.pruefe_befund(None, "xetra-zuordnung-fehlt")?;

    fs::write(&kontrakte, b"123 DE0007164600\n")?;
    wurzel.pruefe_befund(Some("DE0008404005"), "xetra-auswahl-nicht-zugeordnet")?;
    assert!(!daten.join("roh").exists());
    Ok(())
}

#[test]
fn kursprobe_legt_fremden_raw_pfad_auch_mit_papierkonfiguration_nicht_an() -> io::Result<()> {
    let wurzel = Testwurzel::neu()?;
    let daten = wurzel.0.join("daten");
    let konto = daten.join("ibkr-papier/DU12345");
    fs::create_dir_all(&konto)?;
    fs::write(daten.join("ibkr-papierkonto.txt"), b"DU12345\n")?;
    fs::write(konto.join("kontrakte.txt"), b"123 DE0007164600\n")?;
    let fremd = wurzel.0.join("depotschlopf-kursprobe-test");

    let ergebnis = Command::new(env!("CARGO_BIN_EXE_depot_sammler"))
        .args(["ibkr", "papier", "kursprobe"])
        .current_dir(&wurzel.0)
        .env("IBAPI_RAW_CAPTURE_DIR", &fremd)
        .env_remove("IBAPI_RECORDING_DIR")
        .output()?;
    assert_eq!(ergebnis.status.code(), Some(1));
    assert_eq!(ergebnis.stdout, b"[IBKR-Kursprobe] rohbeleg\n");
    assert!(ergebnis.stderr.is_empty());
    assert!(!fremd.exists());
    assert!(!daten.join("roh").exists());
    Ok(())
}
