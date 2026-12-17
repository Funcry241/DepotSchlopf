//! Öffentliche Prüfbelege aus dem Projekt. Keine Kontodaten, Token oder lokalen
//! Prüfsummen in den Anfragen. Die erste Adresse ist für alle Nutzer gleich.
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

const REPO: &str = "https://api.github.com/repos/Funcry241/DepotSchlopf";

fn hole(netz: &mut impl Netz, pfad: &str) -> Option<Json> {
    let bytes = netz.hole(&format!("{REPO}/{pfad}")).ok()?;
    let wert = json::lies(std::str::from_utf8(&bytes).ok()?).ok()?;
    (!wert.doppelte_felder()).then_some(wert)
}

fn gruen(zeile: &Json) -> bool {
    zeile.feld("status").and_then(Json::text) == Some("completed")
        && zeile.feld("conclusion").and_then(Json::text) == Some("success")
}

fn belege(netz: &mut impl Netz) -> Option<(String, String, u64, u64)> {
    let daten = hole(
        netz,
        "actions/workflows/kodex.yml/runs?branch=main&event=push&per_page=1",
    )?;
    let [lauf] = daten.feld("workflow_runs")?.liste()? else {
        return None;
    };
    let commit = lauf.feld("head_sha")?.text()?;
    let baum = lauf.feld("head_commit")?.feld("tree_id")?.text()?;
    if !gruen(lauf)
        || !ist_baum(commit)
        || !ist_baum(baum)
        || lauf.feld("head_branch")?.text()? != "main"
        || lauf.feld("event")?.text()? != "push"
        || lauf.feld("path")?.text()? != ".github/workflows/kodex.yml"
        || lauf.feld("head_commit")?.feld("id")?.text()? != commit
    {
        return None;
    }
    let id = lauf.feld("id")?.anzahl()?;
    let resultate = hole(netz, &format!("actions/runs/{id}/jobs?per_page=100"))?;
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
    let antwort = hole(netz, &format!("commits/{commit}/comments?per_page=100"))?;
    let kommentare = antwort.liste()?;
    if kommentare.len() >= 100 {
        return None;
    }
    let mut bestaetigungen = kommentare.iter().filter(|k| {
        k.feld("user")
            .and_then(|u| u.feld("login"))
            .and_then(Json::text)
            == Some("Funcry241")
            && k.feld("body")
                .and_then(Json::text)
                .is_some_and(|s| s.starts_with("DepotSchlopf-Abnahme-v1"))
    });
    let beleg = bestaetigungen.next()?;
    if bestaetigungen.next().is_some()
        || beleg.feld("commit_id")?.text()? != commit
        || !abnahmevermerk_passt(beleg.feld("body")?.text()?, commit)
    {
        return None;
    }
    Some((commit.into(), baum.into(), id, beleg.feld("id")?.anzahl()?))
}

pub(super) fn aktualisiere(b: &Bereich<Echt>, zeit: Zeitpunkt) -> Result<(), String> {
    let mut netz = Https::mit_zeitgrenze(std::time::Duration::from_secs(8));
    if let Some((commit, baum, lauf, kommentar)) = belege(&mut netz) {
        abnahme::vermerke(b, zeit, Some((&commit, &baum, lauf, kommentar)))?;
    } else {
        println!("[IBKR-Echt] Technische Abnahme offen. Der Handel bleibt gesperrt.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Probe {
        windows: bool,
        fremd: bool,
        doppelt: bool,
        kommentar_commit: String,
        text: String,
    }
    impl Netz for Probe {
        fn hole(&mut self, adresse: &str) -> Result<Vec<u8>, crate::NetzFehler> {
            let c = "a".repeat(40);
            let b = "b".repeat(40);
            let text = if adresse.contains("/workflows/") {
                format!(
                    r#"{{"workflow_runs":[{{"id":15,"event":"push","head_branch":"main","path":".github/workflows/kodex.yml","head_sha":"{c}","head_commit":{{"tree_id":"{b}","id":"{c}"}},"status":"completed","conclusion":"success"}}]}}"#
                )
            } else if adresse.contains("/jobs?") {
                let w = if self.windows { "success" } else { "skipped" };
                format!(
                    r#"{{"total_count":2,"jobs":[{{"name":"kodex","run_id":15,"head_sha":"{c}","status":"completed","conclusion":"success"}},{{"name":"kodex-windows","run_id":15,"head_sha":"{c}","status":"completed","conclusion":"{w}"}}]}}"#
                )
            } else {
                let login = if self.fremd { "unbekannt" } else { "Funcry241" };
                let text = self.text.replace('\n', "\\n");
                let commit = &self.kommentar_commit;
                let k = format!(
                    r#"{{"id":25,"commit_id":"{commit}","user":{{"login":"{login}"}},"body":"{text}"}}"#
                );
                if self.doppelt {
                    format!("[{k},{k}]")
                } else {
                    format!("[{k}]")
                }
            };
            Ok(text.into_bytes())
        }
    }

    fn probe() -> Probe {
        let commit = "a".repeat(40);
        Probe {
            windows: true,
            fremd: false,
            doppelt: false,
            text: format!("DepotSchlopf-Abnahme-v1 Dachs ohne Einwand {commit}"),
            kommentar_commit: commit,
        }
    }

    #[test]
    fn nur_beide_plattformen_und_ein_eindeutiger_vermerk_des_eigentuemers() {
        let mut p = probe();
        assert_eq!(
            belege(&mut p),
            Some(("a".repeat(40), "b".repeat(40), 15, 25))
        );
        p.windows = false;
        assert!(belege(&mut p).is_none());
        p.windows = true;
        p.fremd = true;
        assert!(belege(&mut p).is_none());
        p.fremd = false;
        p.doppelt = true;
        assert!(belege(&mut p).is_none());
    }

    const FUSSZEILE: &str = "\n\n---\n_Generated by [Claude Code](https://claude.ai/code)_";

    #[test]
    fn exakte_fusszeile_mit_oder_ohne_abschliessenden_zeilenumbruch() {
        let mut p = probe();
        let soll = belege(&mut p);
        assert!(soll.is_some());
        p.text.push_str(FUSSZEILE);
        assert_eq!(belege(&mut p), soll);
        p.text.push('\n');
        assert_eq!(belege(&mut p), soll);
        p.doppelt = true;
        assert!(belege(&mut p).is_none());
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
                "DepotSchlopf-Abnahme-v1 Dachs ohne Einwand {}{FUSSZEILE}",
                "b".repeat(40)
            ),
        ] {
            p.text = text;
            assert!(belege(&mut p).is_none(), "{:?}", p.text);
        }
        p.text = format!("{kopf}{FUSSZEILE}");
        p.kommentar_commit = "b".repeat(40);
        assert!(belege(&mut p).is_none());
    }
}
