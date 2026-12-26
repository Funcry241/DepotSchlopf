use super::*;
use std::io::{self, Read, Write};

struct Probe {
    antwort: io::Cursor<Vec<u8>>,
    status: bool,
    folge: std::vec::IntoIter<u64>,
    falsch: bool,
}
impl Read for Probe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.antwort.read(buf)
    }
}
impl Write for Probe {
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let w: Vec<_> = b
            .as_chunks::<8>()
            .0
            .iter()
            .map(|x| u64::from_le_bytes(*x))
            .collect();
        let modus = u64::from(self.status);
        let antwort: Satz = match w.as_slice() {
            [0, 5, 1, 1, 0, m, 0, 0] if *m == modus => [0, 5, 4, 8, 1, 1, 0, modus],
            [20, _, 0, 0, 0, 0, 0, 0] if self.status => [0, 1, 1, 5000, 0, 2, 2, 0],
            [20, _, _, 0, 0, 0, 0, 0] if self.status && self.folge.next() == Some(21) => {
                [0, 3, 7, 5000, 4, 0, 1, 1]
            }
            [20, _, _, 0, 0, 0, 0, 0] if self.status => [0, 1, 1, 5000, 4, 1, 1, 1],
            [op, _, _, ..] if !self.status && self.folge.next() == Some(*op) => {
                match w.as_slice() {
                    [21, _, _, _, 7168, 0, 0, 0] => {
                        [0, 1, 7168, 0, 1, 2, 8000, u64::from(self.falsch)]
                    }
                    [22, _, _, 77, 0, 0, 0, 0] => [0, 7, 0, 0, 0, 0, 0, 0],
                    [23, _, _, 1, 96000, 96000, 0, 0] => [0, 96000, 125_000, 0, 0, 0, 0, 0],
                    [24, _, _, 1, 0, 0, 0, 0] | [26, _, _, 2, 8, 0, 0, 0] => [0; 8],
                    [25, _, _, 1, 0, 0, 0, 0] => [0, 8, 0, 0, 0, 0, 0, 0],
                    _ => return Err(io::Error::other("Felder")),
                }
            }
            _ => return Err(io::Error::other("Reihenfolge")),
        };
        self.antwort = io::Cursor::new(antwort.into_iter().flat_map(u64::to_le_bytes).collect());
        Ok(b.len())
    }
}
fn verbindung(status: bool, falsch: bool) -> Resultat<Leitung> {
    Leitung::oeffnen(status, move || {
        Some(Probe {
            status,
            falsch,
            folge: vec![21, 22, 23, 24, 25, 26].into_iter(),
            antwort: io::Cursor::default(),
        })
    })
}
fn probe(ort: &Path) -> Resultat<Steuerung> {
    let mut t = Arc::into_inner(Steuerung::laden(ort)).ok_or(FEHLER)?;
    t.verbinden = |s| verbindung(s, false);
    Ok(t)
}
#[test]
fn standard_an_schritt_aus_und_neustart() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let t = probe(&ort)?;
    assert!(t.aktiv());
    t.pruefen();
    assert_eq!(t.wert().0, "gut");
    let mut id = None;
    t.reservieren(7168, &mut id)?;
    assert_eq!(
        id.as_deref(),
        Some("GPU-00000000-0000-0001-0000-000000000002")
    );
    assert!(t.lesen("gpu-offen")?.is_some());
    t.anmelden(Some(77))?;
    assert!(t.fenster("modellholen")?.is_none());
    let bis = t.fenster("analyse")?.ok_or(FEHLER)?;
    t.gestartet(bis)?;
    assert_eq!(t.wert().0, "blau");
    t.schalten("gpu-aus");
    assert_eq!(t.wert().0, "bernstein");
    t.fertig(bis)?;
    assert!(t.fenster("weiter").is_err());
    t.beenden(true, true)?;
    let neu = probe(&ort)?;
    assert!(!neu.aktiv());
    assert_eq!(neu.wert().0, "grau");
    assert!(neu.lesen("gpu-offen")?.is_none());
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}
#[test]
fn widerspruch_und_neustart_sperren_ersatz() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let mut t = probe(&ort)?;
    t.verbinden = |s| verbindung(s, true);
    assert!(t.reservieren(7168, &mut None).is_err());
    t.schalten("gpu-aus");
    let neu = probe(&ort)?;
    assert_eq!(neu.wert().0, "rot");
    assert!(neu.reservieren(7168, &mut None).is_err());
    assert!(neu.lesen("gpu-offen")?.is_some());
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}
#[test]
fn falscher_gruss_und_abbruch() {
    assert!(Leitung::oeffnen(true, || Some(io::Cursor::new(Vec::new()))).is_err());
    assert!(Leitung::oeffnen(false, || None::<std::fs::File>).is_err());
}
#[test]
fn ablauf_und_freigabe() -> Resultat<()> {
    let bis = Instant::now();
    assert_eq!(Licht::Bereit(bis).wert(bis).0, "bernstein");
    assert_eq!(
        Licht::Bereit(bis)
            .wert(bis.checked_add(Duration::from_secs(30)).ok_or(FEHLER)?)
            .0,
        "rot"
    );
    for falsch in [
        [0, 3, 7, 5000, 4, 0, 1, 1],
        [0, 1, 1, 5001, 4, 1, 1, 1],
        [0, 1, 1, 5000, 4, 1, 0, 1],
        [0, 4, 6, 5000, 6, 1, 2, 1],
    ] {
        assert!(!frei(falsch, 2));
    }
    Ok(())
}
