//! Gegenproben #2207/#2208 und #2226 mit getrennten Handels- und Abrufzeiten.
use super::{Boerse, Cent, Datum, Schreiber, Verfahren, Zeitpunkt, lesen, lies, sha256_hex};
use depot_journal::{Journal, KursBeleg};
use depot_kern::{Herkunft, Isin, Kurs, Preis, liste};
use std::{fs, path::PathBuf};
const SAP: &str = "DE0007164600";
const SIE: &str = "DE0007236101";
const BAR: &str = "kein-kauf";
type Test<T = ()> = Result<T, String>;
fn zeit(d: Datum, h: u8, m: u8) -> Test<Zeitpunkt> {
    Zeitpunkt::frankfurt(d, h, m, 0).ok_or_else(|| "Zeit".into())
}
fn io(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}
struct Probe {
    basis: PathBuf,
    weg: PathBuf,
    quelle: PathBuf,
    fr: Datum,
    mo: Datum,
    di: Datum,
    j: Journal,
}
impl Probe {
    fn neu(alt: &str, neu: &str) -> Test<Self> {
        let fr = Datum::neu(2026, 1, 9).ok_or("Tag")?;
        let mo = fr.plus_tage(3).ok_or("Mo")?;
        let di = mo.plus_tage(1).ok_or("Di")?;
        let nr = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io)?
            .as_nanos();
        let basis = std::env::temp_dir().join(format!("s4-paar-{}-{nr}", std::process::id()));
        fs::create_dir(&basis).map_err(io)?;
        let weg = basis.join("papier/bewaehrung/S4");
        let lokal = basis.join("lokale-ki");
        fs::create_dir_all(&weg).map_err(io)?;
        fs::create_dir(&lokal).map_err(io)?;
        let jp = basis.join("journal.txt");
        Journal::einrichten(&jp).map_err(io)?;
        let j = Journal::oeffnen(&jp).map_err(io)?;
        let quelle = lokal.join(format!("s4-{fr}.txt"));
        let modell = sha256_hex(b"Modell");
        let fest = sha256_hex(b"Synthetische Frage");
        fs::write(
            weg.join("start.in"),
            format!(
                "S4 {fr} Start 1 2 4 5 100000 {} S4-v1:Termine:{modell}\n",
                sha256_hex(super::s4::REGEL.as_bytes())
            ),
        )
        .map_err(io)?;
        fs::write(quelle.with_extension("start"), format!("{fest}\n")).map_err(io)?;
        fs::write(
            &quelle,
            format!(
                "S4-v1|{fr}|{}|maus|17|{modell}|{fest}|{alt}|{neu}|kein-kauf\n",
                zeit(fr, 10, 0)?
            ),
        )
        .map_err(io)?;
        Ok(Self {
            basis,
            weg,
            quelle,
            fr,
            mo,
            di,
            j,
        })
    }
    fn tick(&self, d: Datum, h: u8, m: u8) -> Test {
        Schreiber::default().aktualisiere(
            &self.basis,
            self.j.stand(),
            self.j.eintraege(),
            zeit(d, h, m)?,
        );
        Ok(())
    }
    fn start(&mut self) -> Test {
        self.tick(self.fr, 8, 0)?;
        self.j
            .schliesse_ab(self.fr, Cent(100_000), &self.j.bestaetigt().1)
            .map_err(io)?;
        self.tick(self.fr, 19, 0)?;
        self.tick(self.mo, 8, 45)?;
        self.j
            .schliesse_ab(self.mo, Cent(100_000), &self.j.bestaetigt().1)
            .map_err(io)
    }
    fn kurs(&mut self, id: &str, p: i64, ab: Zeitpunkt) -> Test {
        let k = Kurs::exakt(
            Preis::aus_cent(Cent(p)).ok_or("Preis")?,
            "EUR",
            self.mo,
            Boerse::Xetra.schluss(self.mo).ok_or("Schluss")?,
            Herkunft::Quelle,
        )
        .map_err(|e| format!("{e:?}"))?;
        let b = KursBeleg::neu(
            liste::QUELLE,
            ab,
            format!("Probe {id} {p}").as_bytes(),
            Isin::neu(id).map_err(io)?,
            k,
        )?;
        self.j.belege_kurs(&b).map_err(io)?;
        Ok(())
    }
    fn datei(&self, e: &str) -> PathBuf {
        self.weg.join(format!("{}.{e}", self.mo))
    }
    fn lesbar(&self) -> bool {
        lesen(
            &self.basis,
            self.j.stand(),
            self.j.eintraege(),
            self.mo,
            "S4",
            Verfahren::Lernteil,
        )
        .is_ok()
    }
    fn offen(&self) {
        assert!(!self.lesbar());
        assert!(!self.datei("netto").exists());
        assert!(!self.datei("roh").exists());
    }
    fn pruefe(&self, soll: &str) -> Test {
        self.tick(self.di, 8, 46)?;
        let pfad = self.datei("netto");
        let text = lies(&pfad)?;
        assert!(text.starts_with(&format!("{} Netto {soll} 1 - ", self.mo)));
        assert!(self.lesbar());
        self.tick(self.di, 8, 55)?;
        assert_eq!(lies(&pfad)?, text);
        Ok(())
    }
    fn ende(self) -> Test {
        drop(self.j);
        fs::remove_dir_all(self.basis).map_err(io)
    }
}
#[test]
fn spaete_lieferung_und_widerspruch_nach_abschluss() -> Test {
    let mut p = Probe::neu(BAR, SAP)?;
    p.start()?;
    p.tick(p.mo, 17, 35)?;
    p.offen();
    p.kurs(SAP, 10000, zeit(p.mo, 18, 0)?)?;
    p.tick(p.mo, 18, 0)?;
    let roh = lies(&p.datei("roh"))?;
    p.pruefe("100000 99805")?;
    p.kurs(SAP, 10100, zeit(p.di, 8, 56)?)?;
    assert!(!p.lesbar());
    assert_eq!(lies(&p.datei("roh"))?, roh);
    p.ende()
}
#[test]
fn fremdkurs_ist_kein_ausfall() -> Test {
    for takt in [true, false] {
        let mut p = Probe::neu(BAR, SAP)?;
        p.start()?;
        p.kurs(SIE, 5000, zeit(p.di, 7, 30)?)?;
        if takt {
            p.tick(p.di, 8, 30)?;
            p.offen();
        }
        p.kurs(SAP, 10000, zeit(p.di, 8, 45)?)?;
        p.tick(p.di, 8, 45)?;
        p.pruefe("100000 99805")?;
        p.ende()?;
    }
    Ok(())
}
#[test]
fn teilstand_und_neustart() -> Test {
    let mut p = Probe::neu(SAP, SAP)?;
    p.start()?;
    let alt = p.datei("alt");
    let plan = lies(&p.datei("fix"))?;
    let id = plan.split_whitespace().nth(6).ok_or("Plan")?;
    fs::write(
        &alt,
        format!("{id} {} 100000 - 0:0:0:0:1:0 -\n", sha256_hex(b"Teil")),
    )
    .map_err(io)?;
    drop(p.j);
    p.j = Journal::oeffnen(&p.basis.join("journal.txt")).map_err(io)?;
    p.kurs(SAP, 10000, zeit(p.di, 8, 45)?)?;
    p.tick(p.di, 8, 45)?;
    p.offen();
    assert!(!p.datei("neu").exists());
    p.ende()?;
    let mut q = Probe::neu(SAP, SAP)?;
    q.start()?;
    q.kurs(SAP, 10000, zeit(q.mo, 18, 0)?)?;
    q.tick(q.mo, 18, 0)?;
    drop(q.j);
    q.j = Journal::oeffnen(&q.basis.join("journal.txt")).map_err(io)?;
    q.pruefe("99805 99805")?;
    q.ende()
}
#[test]
fn konflikt_vor_bindung_und_zu_spaet() -> Test {
    for spaet in [true, false] {
        let mut p = Probe::neu(SIE, SAP)?;
        p.start()?;
        p.kurs(SIE, 5000, zeit(p.mo, 17, 35)?)?;
        if spaet {
            p.kurs(SAP, 10000, zeit(p.di, 9, 0)?)?;
        } else {
            p.kurs(SAP, 10000, zeit(p.mo, 18, 0)?)?;
            p.kurs(SAP, 10100, zeit(p.mo, 18, 1)?)?;
        }
        p.tick(p.di, 8, 45)?;
        p.tick(p.di, 9, 0)?;
        p.offen();
        p.ende()?;
    }
    Ok(())
}
#[test]
fn keine_stille_ruhe_oder_fremder_markt() -> Test {
    for wahl in [BAR, "US67066G1040", "DE0000000000"] {
        let mut p = Probe::neu(BAR, wahl)?;
        if wahl == BAR {
            fs::remove_file(&p.quelle).map_err(io)?;
            fs::remove_file(p.quelle.with_extension("start")).map_err(io)?;
        }
        p.start()?;
        p.tick(p.mo, 18, 0)?;
        p.tick(p.di, 8, 30)?;
        p.offen();
        p.ende()?;
    }
    Ok(())
}
#[test]
fn original_und_start_bleiben_erforderlich() -> Test {
    let mut p = Probe::neu(SIE, SAP)?;
    p.start()?;
    p.kurs(SIE, 5000, zeit(p.mo, 17, 35)?)?;
    p.kurs(SAP, 10000, zeit(p.mo, 18, 0)?)?;
    p.tick(p.mo, 18, 0)?;
    p.pruefe("99793 99805")?;
    for datei in [
        p.quelle.clone(),
        p.quelle.with_extension("start"),
        p.weg.join("start.in"),
    ] {
        let text = fs::read_to_string(&datei).map_err(io)?;
        fs::remove_file(&datei).map_err(io)?;
        assert!(!p.lesbar());
        fs::write(
            &datei,
            text.replace(SAP, BAR)
                .replace("100000", "100001")
                .replace('a', "X"),
        )
        .map_err(io)?;
        assert!(!p.lesbar());
        fs::write(&datei, text).map_err(io)?;
        assert!(p.lesbar());
    }
    p.ende()
}
#[test]
fn falscher_regelabdruck() -> Test {
    let mut p = Probe::neu(BAR, SAP)?;
    let datei = p.weg.join("start.in");
    let text = fs::read_to_string(&datei).map_err(io)?;
    fs::write(
        &datei,
        text.replace(
            &sha256_hex(super::s4::REGEL.as_bytes()),
            &sha256_hex(b"andere Regel"),
        ),
    )
    .map_err(io)?;
    p.start()?;
    assert!(!p.weg.join("start.fix").exists());
    p.ende()
}

#[test]
fn teilzeile_kein_nachtrag_und_keine_doppelte_buchung() -> Test {
    let mut p = Probe::neu(BAR, SAP)?;
    p.start()?;
    p.kurs(SAP, 10000, zeit(p.mo, 18, 0)?)?;
    p.tick(p.mo, 18, 0)?;
    let datei = p.datei("roh");
    let text = fs::read_to_string(&datei).map_err(io)?;
    let teil = text.split_once(" - ").ok_or("Rohstand")?.0;
    fs::write(&datei, teil).map_err(io)?;
    p.tick(p.di, 8, 45)?;
    assert!(!p.lesbar());
    assert!(!p.datei("netto").exists());
    assert_eq!(fs::read_to_string(&datei).map_err(io)?, teil);
    fs::write(&datei, text).map_err(io)?;
    p.pruefe("100000 99805")?;
    fs::remove_file(&datei).map_err(io)?;
    p.tick(p.di, 8, 50)?;
    assert!(!datei.exists());
    assert!(!p.lesbar());
    p.ende()
}

#[test]
fn bestand_ohne_kapitalmassnahmenbeleg_bleibt_offen() -> Test {
    let mut p = Probe::neu(BAR, SAP)?;
    p.start()?;
    p.kurs(SAP, 10000, zeit(p.mo, 18, 0)?)?;
    p.tick(p.mo, 18, 0)?;
    let original = fs::read_to_string(&p.quelle).map_err(io)?;
    let neu = original.replace(&p.fr.to_string(), &p.mo.to_string());
    let ziel = p.quelle.with_file_name(format!("s4-{}.txt", p.mo));
    fs::write(&ziel, neu).map_err(io)?;
    fs::copy(
        p.quelle.with_extension("start"),
        ziel.with_extension("start"),
    )
    .map_err(io)?;
    p.pruefe("100000 99805")?;
    assert!(p.weg.join(format!("{}.fix", p.di)).exists());
    p.j.schliesse_ab(p.di, Cent(100_000), &p.j.bestaetigt().1)
        .map_err(io)?;
    let di = p.di;
    p.mo = di;
    p.kurs(SAP, 9900, zeit(di, 18, 0)?)?;
    p.tick(di, 18, 0)?;
    p.tick(di.plus_tage(1).ok_or("Mi")?, 8, 0)?;
    p.offen();
    p.ende()
}
mod folgetag;

#[test]
fn soll_bleibt_bei_verlust_und_neustart_erhalten() -> Test {
    let mut p = Probe::neu(BAR, BAR)?;
    p.start()?;
    let soll = p.basis.join(depot_journal::lernstand::DATEI);
    let vorher = fs::read_to_string(&soll).map_err(io)?;
    assert!(vorher.contains("S4 2026-01-12 "));
    assert!(vorher.contains("lokale-ki/s4-2026-01-09.txt"));
    assert!(!vorher.contains("kein-kauf"));
    fs::remove_file(&p.quelle).map_err(io)?;
    fs::remove_file(p.quelle.with_extension("start")).map_err(io)?;
    fs::remove_file(p.datei("fix")).map_err(io)?;
    p.tick(p.mo, 8, 50)?;
    p.tick(p.di, 8, 0)?;
    assert!(!p.datei("fix").exists());
    assert!(!p.datei("netto").exists());
    assert_eq!(fs::read_to_string(&soll).map_err(io)?, vorher);
    let bericht = super::super::bericht(&p.basis, p.j.stand(), p.j.eintraege(), p.mo);
    assert!(bericht.contains("S4") && bericht.contains("lokale-ki/s4-2026-01-09.start"));
    depot_journal::lernstand::pruefe(&p.basis, "S2")?;
    p.ende()
}

#[test]
fn identischer_fremdplan_darf_quellen_nicht_ersetzen() -> Test {
    let mut p = Probe::neu(BAR, SAP)?;
    p.tick(p.fr, 8, 0)?;
    p.j.schliesse_ab(p.fr, Cent(100_000), &p.j.bestaetigt().1)
        .map_err(io)?;
    p.tick(p.fr, 19, 0)?;
    let soll = p.basis.join(depot_journal::lernstand::DATEI);
    let vorher = fs::read(&soll).map_err(io)?;
    p.tick(p.mo, 8, 20)?;
    let plan = fs::read(p.datei("plan")).map_err(io)?;
    assert!(p.datei("fix").exists());
    // Nur den inhaltsgleichen Plan vorfinden, ohne dessen Bindung und ohne Fixierung.
    fs::remove_file(p.datei("fix")).map_err(io)?;
    fs::write(&soll, &vorher).map_err(io)?;
    p.tick(p.mo, 8, 30)?;
    assert!(!p.datei("fix").exists());
    assert_eq!(fs::read(&soll).map_err(io)?, vorher);
    assert_eq!(fs::read(p.datei("plan")).map_err(io)?, plan);
    fs::remove_file(p.datei("plan")).map_err(io)?;
    p.tick(p.mo, 8, 40)?;
    assert!(p.datei("fix").exists());
    let neu = fs::read_to_string(&soll).map_err(io)?;
    assert_eq!(neu.matches("lokale-ki/s4-").count(), 2);
    p.ende()
}
