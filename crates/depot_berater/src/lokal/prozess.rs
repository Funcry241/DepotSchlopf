#[cfg(any(windows, test))]
use std::io::Read;
#[cfg(any(windows, test))]
use std::process::Command;

#[cfg(windows)]
fn client(pfad: std::path::PathBuf) -> Option<Command> {
    use std::os::windows::process::CommandExt;

    let pfad = pfad.canonicalize().ok()?;
    if !pfad.is_file() {
        return None;
    }
    let mut c = Command::new(pfad);
    c.creation_flags(0x0800_0000);
    Some(c)
}

#[cfg(any(windows, test))]
fn beaufsichtigen(c: &mut Command, mut pipe: impl Read) -> Result<(), &'static str> {
    let mut kind = c.spawn().map_err(|_| "installation")?;
    let _ = std::io::copy(&mut pipe, &mut std::io::sink());
    let _ = kind.kill();
    kind.wait().map_err(|_| "ollama")?;
    Ok(())
}

pub(super) fn server(daten: &std::path::Path, tag: &str) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        use std::process::Stdio;

        let programm = super::verwaltung::programm(daten, tag).ok_or("installation")?;
        let root = programm
            .parent()
            .and_then(std::path::Path::parent)
            .ok_or("installation")?;
        let port = super::port()?;
        let mut c = client(programm).ok_or("installation")?;
        c.arg("serve")
            .env("OLLAMA_HOST", format!("127.0.0.1:{port}"))
            .env(
                "OLLAMA_MODELS",
                root.parent().ok_or("installation")?.join("modelle"),
            )
            .env("OLLAMA_NO_CLOUD", "1")
            .env("OLLAMA_KEEP_ALIVE", "45s")
            .env("OLLAMA_NUM_PARALLEL", "1")
            .env("OLLAMA_MAX_LOADED_MODELS", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        beaufsichtigen(&mut c, std::io::stdin().lock())
    }
    #[cfg(not(windows))]
    {
        let _ = (daten, tag);
        Err("plattform")
    }
}

#[cfg(any(windows, test))]
fn vram(text: &str) -> Option<u64> {
    let werte = text
        .lines()
        .map(|w| w.trim().parse::<u64>())
        .collect::<Result<Vec<_>, _>>();
    werte.ok()?.into_iter().max()
}

fn freier_vram() -> Option<u64> {
    #[cfg(windows)]
    {
        use std::process::Stdio;
        use std::time::{Duration, Instant};

        let ort = |variable, relativ| {
            let root = std::path::PathBuf::from(std::env::var_os(variable)?);
            root.is_absolute()
                .then(|| client(root.join(relativ)))
                .flatten()
        };
        let mut c = ort("SystemRoot", "System32/nvidia-smi.exe")
            .or_else(|| ort("ProgramFiles", "NVIDIA Corporation/NVSMI/nvidia-smi.exe"))?;
        let Ok(mut kind) = c
            .args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return None;
        };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            match kind.try_wait() {
                Ok(Some(_)) => {
                    let a = kind
                        .wait_with_output()
                        .ok()
                        .filter(|a| a.status.success())?;
                    return vram(std::str::from_utf8(&a.stdout).ok()?);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        let _ = kind.kill();
        let _ = kind.wait();
    }
    None
}

pub(super) fn gpu() -> String {
    let frei = freier_vram().map_or_else(|| "null".into(), |m| m.to_string());
    format!("{{\"frei_mib\":{frei}}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vram_probe_verschiebt_nur_bei_bekannten_knappen_gpus() {
        assert_eq!(vram("1024\n512\n"), Some(1024));
        assert_eq!(vram("1024\n2048\n"), Some(2048));
        assert_eq!(vram("1024\nN/A\n"), None);
        assert_eq!(vram(""), None);
    }

    #[cfg(unix)]
    #[test]
    fn ende_der_pipe_beendet_das_eigene_kind() -> Result<(), String> {
        let start = std::time::Instant::now();
        let mut c = Command::new("sleep");
        c.arg("60");
        beaufsichtigen(&mut c, std::io::empty())?;
        assert!(start.elapsed() < std::time::Duration::from_secs(3));
        Ok(())
    }
}
