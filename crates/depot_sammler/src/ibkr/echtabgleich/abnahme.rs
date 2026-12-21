//! Öffentliche Prüfbelege für die nachgerechnete Git-ID des installierten Commits.
//! Die Anfragen enthalten weder Kontodaten noch Token oder Programmdateien.
use crate::{Https, Netz};
use depot_journal::{
    bereich::{Bereich, Echt},
    freigaben::abnahme,
    programmbeleg::ist_baum,
};
use depot_kern::{
    Zeitpunkt,
    json::{self, Json},
    messlatte::ibkr::abnahmevermerk_passt,
};

// GitHub-Konto des Projekteigentümers. Auch ein gleichnamiges neues Konto
// darf einen Vermerk nicht übernehmen.
const PROJEKTKONTO: u64 = 143_520_770;
const REPO: &str = "https://api.github.com/repos/Funcry241/DepotSchlopf";

struct Pruefung<'a> {
    netz: &'a mut dyn Netz,
    wiederholt: bool,
    grund: &'static str,
}

impl<'a> Pruefung<'a> {
    fn neu(netz: &'a mut impl Netz) -> Self {
        Self {
            netz,
            wiederholt: false,
            grund: "Installationsbeleg",
        }
    }

    fn hole(&mut self, pfad: &str, schritt: &'static str) -> Option<Json> {
        let url = format!("{REPO}/{pfad}");
        let mut antwort = self.netz.hole(&url);
        if !self.wiederholt && antwort.as_ref().is_err_and(|e| e.voruebergehend) {
            self.wiederholt = true;
            antwort = self.netz.hole(&url);
        }
        let bytes = antwort
            .map_err(|e| {
                self.grund = if e.voruebergehend {
                    "Netzausfall"
                } else {
                    "HTTPS-Abruf"
                };
            })
            .ok()?;
        self.grund = "Antwortformat";
        let wert = json::lies(std::str::from_utf8(&bytes).ok()?).ok()?;
        if !eindeutig(&wert) {
            return None;
        }
        self.grund = schritt;
        Some(wert)
    }
}

// Auch Listen mit Prüfläufen, Jobs und Vermerken enthalten eigene Objekte.
// Ein mehrdeutiger Beleg darf auf keiner Ebene gelten.
fn eindeutig(wert: &Json) -> bool {
    match wert {
        Json::Liste(werte) => werte.iter().all(eindeutig),
        Json::Objekt(felder) => {
            let mut namen = std::collections::BTreeSet::new();
            felder
                .iter()
                .all(|(name, inhalt)| namen.insert(name) && eindeutig(inhalt))
        }
        _ => true,
    }
}

fn gruen(zeile: &Json) -> bool {
    zeile.feld("status").and_then(Json::text) == Some("completed")
        && zeile.feld("conclusion").and_then(Json::text) == Some("success")
}

fn auf_main(netz: &mut Pruefung<'_>, commit: &str) -> Option<()> {
    // Nur Seite 1 enthält die (unter Umständen sehr große) Dateiliste.
    // Auf Seite 2 darf die Commitliste leer sein, auch bei einem Nachfolger.
    let vergleich = netz.hole(
        &format!("compare/{commit}...main?per_page=1&page=2"),
        "main-Vergleich",
    )?;
    let status = vergleich.feld("status")?.text()?;
    let voraus = vergleich.feld("ahead_by")?.anzahl()?;
    (vergleich.feld("base_commit")?.feld("sha")?.text()? == commit
        && vergleich.feld("merge_base_commit")?.feld("sha")?.text()? == commit
        && vergleich.feld("behind_by")?.anzahl()? == 0
        && matches!((status, voraus), ("identical", 0) | ("ahead", 1..))
        && vergleich.feld("commits")?.liste()?.len() <= 1)
        .then_some(())
}

fn belege(netz: &mut Pruefung<'_>, commit: &str, baum: &str) -> Option<(u64, u64)> {
    if !ist_baum(commit) || !ist_baum(baum) || commit.len() != baum.len() {
        return None;
    }
    let daten = netz.hole(
        &format!(
            "actions/workflows/kodex.yml/runs?branch=main&event=push&head_sha={commit}&per_page=1"
        ),
        "Prüflauf",
    )?;
    let [lauf] = daten.feld("workflow_runs")?.liste()? else {
        return None;
    };
    if !gruen(lauf)
        || lauf.feld("head_sha")?.text()? != commit
        || lauf.feld("head_commit")?.feld("tree_id")?.text()? != baum
        || lauf.feld("head_branch")?.text()? != "main"
        || lauf.feld("event")?.text()? != "push"
        || lauf.feld("path")?.text()? != ".github/workflows/kodex.yml"
        || lauf.feld("head_commit")?.feld("id")?.text()? != commit
    {
        return None;
    }
    let id = lauf.feld("id")?.anzahl()?;
    if id == 0 {
        return None;
    }
    let resultate = netz.hole(&format!("actions/runs/{id}/jobs?per_page=100"), "Prüfjobs")?;
    let jobs = resultate.feld("jobs")?.liste()?;
    if resultate.feld("total_count")?.anzahl()? != u64::try_from(jobs.len()).ok()? {
        return None;
    }
    for name in ["kodex", "kodex-windows"] {
        let mut passende = jobs
            .iter()
            .filter(|j| j.feld("name").and_then(Json::text) == Some(name));
        let j = passende.next()?;
        if passende.next().is_some()
            || !gruen(j)
            || j.feld("head_sha")?.text()? != commit
            || j.feld("run_id")?.anzahl()? != id
        {
            return None;
        }
    }
    let antwort = netz.hole(
        &format!("commits/{commit}/comments?per_page=100"),
        "Abnahmevermerk",
    )?;
    let kommentare = antwort.liste()?;
    if kommentare.len() >= 100 {
        return None;
    }
    // Auch ein alter oder unbekannter Vermerk neben v2 ist mehrdeutig.
    let mut bestaetigungen = kommentare.iter().filter(|k| {
        k.feld("user")
            .and_then(|u| u.feld("login"))
            .and_then(Json::text)
            == Some("Funcry241")
            && k.feld("body")
                .and_then(Json::text)
                .is_some_and(|s| s.trim_start().starts_with("DepotSchlopf-Abnahme-"))
    });
    let beleg = bestaetigungen.next()?;
    if bestaetigungen.next().is_some()
        || beleg.feld("user")?.feld("id")?.anzahl()? != PROJEKTKONTO
        || beleg.feld("commit_id")?.text()? != commit
        || !abnahmevermerk_passt(beleg.feld("body")?.text()?, commit)
    {
        return None;
    }
    let kommentar = beleg.feld("id")?.anzahl()?;
    if kommentar == 0 {
        return None;
    }
    auf_main(netz, commit)?;
    netz.grund = "Standwechsel";
    Some((id, kommentar))
}

pub(super) fn aktualisiere(b: &Bereich<Echt>, zeit: Zeitpunkt) -> Result<(), String> {
    let mut netz = Https::mit_zeitgrenze(std::time::Duration::from_secs(8));
    aktualisiere_mit(b, zeit, &mut netz)
}

fn aktualisiere_mit(
    b: &Bereich<Echt>,
    zeit: Zeitpunkt,
    netz: &mut impl Netz,
) -> Result<(), String> {
    let mut pruefung = Pruefung::neu(netz);
    if let Some((commit, baum)) = abnahme::installierter_stand(b)
        && let Some((lauf, kommentar)) = belege(&mut pruefung, &commit, &baum)
        && abnahme::installierter_stand(b)
            .is_some_and(|(id, baum_neu)| id == commit && baum_neu == baum)
    {
        abnahme::vermerke(b, zeit, Some((&commit, &baum, lauf, kommentar)))
    } else {
        println!(
            "[IBKR-Echt] Technische Abnahme offen. {} · Der Handel bleibt gesperrt.",
            pruefung.grund
        );
        abnahme::vermerke(b, zeit, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const COMMIT: &str = "d94190a5d032e72b6ea56111e290637833c3952b";
    const BAUM: &str = "08f0a95d75f77263fbad1d6776643822dc224e8a";

    struct Probe {
        vergleich: String,
        ausfall: Option<&'static str>,
        ersatz: Option<(&'static str, &'static str)>,
        windows: bool,
        fremd: bool,
        doppelt: bool,
        kommentar_commit: String,
        text: String,
    }
    impl Netz for Probe {
        fn hole(&mut self, adresse: &str) -> Result<Vec<u8>, crate::NetzFehler> {
            let c = COMMIT;
            let b = BAUM;
            if self.ausfall.is_some_and(|pfad| adresse.contains(pfad)) {
                return Err(crate::NetzFehler::voruebergehend("Abruf fehlgeschlagen"));
            }
            let text = if adresse.contains("/workflows/") {
                assert_eq!(
                    adresse,
                    format!(
                        "{REPO}/actions/workflows/kodex.yml/runs?branch=main&event=push&head_sha={c}&per_page=1"
                    )
                );
                format!(
                    r#"{{"workflow_runs":[{{"id":15,"event":"push","head_branch":"main","path":".github/workflows/kodex.yml","head_sha":"{c}","head_commit":{{"tree_id":"{b}","id":"{c}"}},"status":"completed","conclusion":"success"}}]}}"#
                )
            } else if adresse.contains("/jobs?") {
                assert_eq!(adresse, format!("{REPO}/actions/runs/15/jobs?per_page=100"));
                let w = if self.windows { "success" } else { "skipped" };
                format!(
                    r#"{{"total_count":2,"jobs":[{{"name":"kodex","run_id":15,"head_sha":"{c}","status":"completed","conclusion":"success"}},{{"name":"kodex-windows","run_id":15,"head_sha":"{c}","status":"completed","conclusion":"{w}"}}]}}"#
                )
            } else if adresse.contains("/compare/") {
                assert_eq!(
                    adresse,
                    format!("{REPO}/compare/{c}...main?per_page=1&page=2")
                );
                self.vergleich.clone()
            } else {
                assert_eq!(adresse, format!("{REPO}/commits/{c}/comments?per_page=100"));
                let login = if self.fremd { "unbekannt" } else { "Funcry241" };
                let text = self.text.replace('\n', "\\n");
                let commit = &self.kommentar_commit;
                let k = format!(
                    r#"{{"id":25,"commit_id":"{commit}","user":{{"login":"{login}","id":143520770}},"body":"{text}"}}"#
                );
                if self.doppelt {
                    format!("[{k},{k}]")
                } else {
                    format!("[{k}]")
                }
            };
            if let Some((alt, neu)) = self.ersatz {
                return Ok(text.replace(alt, neu).into_bytes());
            }
            Ok(text.into_bytes())
        }
    }

    fn vergleich(status: &str, voraus: u64, zurueck: u64, basis: &str) -> String {
        format!(
            r#"{{"base_commit":{{"sha":"{COMMIT}"}},"merge_base_commit":{{"sha":"{basis}"}},"status":"{status}","ahead_by":{voraus},"behind_by":{zurueck},"commits":[]}}"#
        )
    }

    #[test]
    fn nur_ein_zusatzabruf_und_nur_bei_netzausfall() {
        struct Netzprobe(Probe, usize, bool);
        impl Netz for Netzprobe {
            fn hole(&mut self, url: &str) -> Result<Vec<u8>, crate::NetzFehler> {
                self.1 += 1;
                if self.1 == 1 || self.1 == 3 && self.2 {
                    return Err(crate::NetzFehler::voruebergehend("Zeitgrenze"));
                }
                self.0.hole(url)
            }
        }
        let mut n = Netzprobe(probe(), 0, false);
        assert!(belege(&mut Pruefung::neu(&mut n), COMMIT, BAUM).is_some());
        assert_eq!(n.1, 5);
        let mut n = Netzprobe(probe(), 0, true);
        let mut p = Pruefung::neu(&mut n);
        assert!(belege(&mut p, COMMIT, BAUM).is_none());
        assert_eq!(p.grund, "Netzausfall");
        assert_eq!(n.1, 3);
        let mut n = probe();
        n.windows = false;
        let mut p = Pruefung::neu(&mut n);
        assert!(belege(&mut p, COMMIT, BAUM).is_none());
        assert!(!p.wiederholt);
        assert_eq!(p.grund, "Prüfjobs");
    }

    fn pruefe(p: &mut Probe) -> Option<(u64, u64)> {
        belege(&mut Pruefung::neu(p), COMMIT, BAUM)
    }

    fn probe() -> Probe {
        let commit = COMMIT.to_string();
        Probe {
            vergleich: vergleich("identical", 0, 0, COMMIT),
            ausfall: None,
            ersatz: None,
            windows: true,
            fremd: false,
            doppelt: false,
            text: format!(
                "DepotSchlopf-Abnahme-v2 | Autor: Maus | Prüfer: Dachs | unabhängig ohne Einwand | {commit}"
            ),
            kommentar_commit: commit,
        }
    }

    #[test]
    fn nur_beide_plattformen_und_ein_eindeutiger_vermerk_des_eigentuemers() {
        let mut p = probe();
        assert_eq!(pruefe(&mut p), Some((15, 25)));
        p.windows = false;
        assert!(pruefe(&mut p).is_none());
        p.windows = true;
        p.fremd = true;
        assert!(pruefe(&mut p).is_none());
        p.fremd = false;
        p.doppelt = true;
        assert!(pruefe(&mut p).is_none());
    }

    #[test]
    fn projektkonto_bestaetigt_unabhaengige_pruefer_fuer_genau_einen_stand() {
        let mut p = probe();
        for name in [
            "Dachs",
            "Hermelin",
            "Europäische Haubenmeise 2",
            "Anne-Marie",
        ] {
            p.text = probe().text.replace("Dachs", name);
            assert_eq!(pruefe(&mut p), Some((15, 25)), "{name}");
        }
        p.ersatz = Some(("143520770", "143520771"));
        assert!(pruefe(&mut p).is_none());
        p.ersatz = None;
        p.fremd = true;
        assert!(pruefe(&mut p).is_none());
        p.fremd = false;
        p.doppelt = true;
        assert!(pruefe(&mut p).is_none());
    }

    #[test]
    fn gleiche_rollen_leere_namen_und_zusatzfelder_sperren() {
        let mut p = probe();
        for (autor, pruefer) in [
            ("Maus", "Maus"),
            ("Maus", "mAuS"),
            ("Maus", "M- aus"),
            ("Ähren-Maus", "AEHREN MAUS"),
            ("Weiß", "WEISS"),
            ("", "Dachs"),
            ("Maus", ""),
            ("Maus", " Dachs"),
            ("Maus", "Dachs "),
            ("Maus", "Dachs | Prüfer: Hermelin"),
            ("Maus", "Dachs\nEinwand"),
            ("Maus", "Ma\u{200b}us"),
            ("Maus", "123"),
            ("Maus", "M-a-u-s"),
        ] {
            p.text = format!(
                "DepotSchlopf-Abnahme-v2 | Autor: {autor} | Prüfer: {pruefer} | unabhängig ohne Einwand | {COMMIT}"
            );
            assert!(pruefe(&mut p).is_none(), "{autor} / {pruefer}");
        }
        p.text = format!("DepotSchlopf-Abnahme-v1 Dachs ohne Einwand {COMMIT}");
        assert!(pruefe(&mut p).is_none());
        p.text = probe()
            .text
            .replace("unabhängig ohne Einwand", "mit Einwand");
        assert!(pruefe(&mut p).is_none());
        p.text = probe().text.replace("Dachs", &"A".repeat(81));
        assert!(pruefe(&mut p).is_none());
    }

    #[test]
    fn alte_und_neue_vermerke_zusammen_sind_nicht_eindeutig() {
        let mut p = probe();
        p.ersatz = Some((
            r#"[{"id":25,"#,
            r#"[{"id":24,"user":{"login":"Funcry241","id":143520770},"body":"DepotSchlopf-Abnahme-v1 Dachs ohne Einwand alt"},{"id":25,"#,
        ));
        assert!(pruefe(&mut p).is_none());
    }

    #[test]
    fn doppelte_schluessel_in_allen_vier_antworten_sperren() {
        // Das erste Feld ist jeweils gültig. Einfach den ersten Wert zu lesen
        // würde den Widerspruch in einem untergeordneten Objekt übersehen.
        for tausch in [
            (
                r#""event":"push""#,
                r#""event":"push","event":"pull_request""#,
            ),
            (r#""run_id":15"#, r#""run_id":15,"run_id":16"#),
            (
                r#""login":"Funcry241""#,
                r#""login":"Funcry241","login":"fremd""#,
            ),
        ] {
            let mut p = probe();
            p.ersatz = Some(tausch);
            assert!(pruefe(&mut p).is_none(), "{tausch:?}");
        }
        let mut p = probe();
        p.vergleich = p.vergleich.replace(
            &format!(r#""sha":"{COMMIT}""#),
            &format!(r#""sha":"{COMMIT}","sha":"fremd""#),
        );
        assert!(pruefe(&mut p).is_none());
    }

    const FUSSZEILE: &str = "\n\n---\n_Generated by [Claude Code](https://claude.ai/code)_";

    #[test]
    fn exakte_fusszeile_mit_oder_ohne_abschliessenden_zeilenumbruch() {
        let mut p = probe();
        let soll = pruefe(&mut p);
        assert!(soll.is_some());
        p.text.push_str(FUSSZEILE);
        assert_eq!(pruefe(&mut p), soll);
        p.text.push('\n');
        assert_eq!(pruefe(&mut p), soll);
        p.doppelt = true;
        assert!(pruefe(&mut p).is_none());
    }

    #[test]
    fn zusaetze_falsche_commits_und_abgewandelte_fusszeilen_sperren() {
        let mut p = probe();
        let kopf = p.text.clone();
        for text in [
            format!("{kopf} "),
            format!("{kopf}\n"),
            format!("{kopf} {FUSSZEILE}"),
            format!("{kopf}{FUSSZEILE}\nEinspruch"),
            format!("{kopf}{FUSSZEILE}\n\n"),
            format!("{kopf}{FUSSZEILE}{FUSSZEILE}"),
            format!("{kopf}{}", FUSSZEILE.replace("claude.ai", "example.org")),
            format!(
                "DepotSchlopf-Abnahme-v2 | Autor: Maus | Prüfer: Dachs | unabhängig ohne Einwand | {}{FUSSZEILE}",
                "b".repeat(40)
            ),
        ] {
            p.text = text;
            assert!(pruefe(&mut p).is_none(), "{:?}", p.text);
        }
        p.text = format!("{kopf}{FUSSZEILE}");
        p.kommentar_commit = "b".repeat(40);
        assert!(pruefe(&mut p).is_none());
    }

    #[test]
    fn spitze_und_vorfahr_brauchen_jeweils_eigenen_lauf_und_vermerk() {
        let mut p = probe();
        assert_eq!(pruefe(&mut p), Some((15, 25)));
        p.vergleich = vergleich("ahead", 1, 0, COMMIT);
        assert_eq!(pruefe(&mut p), Some((15, 25)));
        let fremd = "a".repeat(40);
        assert!(belege(&mut Pruefung::neu(&mut p), COMMIT, &fremd).is_none());
        for v in [
            vergleich("diverged", 1, 1, &fremd),
            vergleich("behind", 0, 1, &fremd),
            vergleich("ahead", 1, 0, &fremd),
            vergleich("ahead", 1, 1, COMMIT),
            vergleich("ahead", 0, 0, COMMIT),
            vergleich("identical", 1, 0, COMMIT),
            vergleich("identical", 0, 0, COMMIT).replace("base_commit", "andere_basis"),
        ] {
            p.vergleich = v;
            assert!(pruefe(&mut p).is_none());
        }
        p.vergleich = vergleich("ahead", 1, 0, COMMIT);
        for tausch in [
            ("main", "nebenzweig"),
            ("push", "pull_request"),
            ("kodex.yml", "anderer.yml"),
            ("kodex\"", "anderer\""),
            ("run_id\":15", "run_id\":16"),
            ("id\":25", "id\":0"),
            ("DepotSchlopf-Abnahme-v2", "Hinweis"),
            (COMMIT, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        ] {
            p.ersatz = Some(tausch);
            assert!(pruefe(&mut p).is_none(), "{tausch:?}");
        }
    }

    #[test]
    fn ausfall_jedes_abrufs_entwertet_den_bisherigen_beleg() -> Result<(), String> {
        use depot_journal::programmbeleg::geldstand;
        use std::fs;
        let daten = std::env::temp_dir().join(format!("abnahme-sammler-{}", std::process::id()));
        let programm = daten.join("programm");
        let name = BAUM.get(..16).ok_or("Name")?;
        let aktiv = programm.join(name);
        fs::create_dir_all(&aktiv).map_err(|e| e.to_string())?;
        let schreiben = |pfad, daten: &[u8]| fs::write(pfad, daten).map_err(|e| e.to_string());
        schreiben(programm.join("aktuell.txt"), format!("{name}\n").as_bytes())?;
        let hash = "0".repeat(64);
        schreiben(aktiv.join("stand.txt"),format!(
            "programm-v2\nbaum={BAUM}\ndepot_waechter={hash}\ndepot_dienst={hash}\ndepot_sammler={hash}\ndepot_berater={hash}\ndepot_auftrag={hash}\n"
        ).as_bytes())?;
        let beleg = geldstand::beleg(
            COMMIT,
            BAUM,
            format!("tree {BAUM}\n\nProbe\n").as_bytes(),
            b"100644 blob 8b7c362149892ab72701c6e237242ba87a47328b\tCargo.lock\0",
        )
        .ok_or("Beleg")?;
        schreiben(aktiv.join(geldstand::DATEI), &beleg)?;
        let b = Bereich::<Echt>::einrichten(&daten, "U12345").map_err(|e| e.to_string())?;
        let zeit = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
        for pfad in ["/workflows/", "/jobs?", "/comments?", "/compare/"] {
            let mut p = probe();
            aktualisiere_mit(&b, zeit, &mut p)?;
            assert!(abnahme::technik_belegt(&b, zeit, COMMIT));
            p.ausfall = Some(pfad);
            aktualisiere_mit(&b, zeit, &mut p)?;
            assert!(!abnahme::technik_belegt(&b, zeit, COMMIT), "{pfad}");
        }
        fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }
}
