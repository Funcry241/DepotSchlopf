"""Synthetische Prüfungen ohne Netzwerk und ohne echte Registereinträge."""
from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import pruefpaket as pp


class Probe(unittest.TestCase):
    def setUp(self):
        ort = tempfile.TemporaryDirectory()
        self.addCleanup(ort.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(ort.name)
        pp.git("init", "-q")
        self.b = self.commit("fn alt() {}")
        self.k = self.commit("fn journal() {}")
        self.n = self.commit("fn journal() {}\nfn neu() {}")

    def commit(self, inhalt):
        Path("mod.rs").write_text(inhalt + "\n", encoding="utf-8")
        pp.git("add", "mod.rs")
        pp.git("-c", "user.name=Probe", "-c", "user.email=probe@example.invalid",
               "-c", "commit.gpgsign=false", "commit", "-qm", "Probe")
        return pp.git("rev-parse", "HEAD").strip()

    def lauf(self, *args):
        ausgabe = io.StringIO()
        with patch.object(Path, "home", return_value=Path.cwd()), redirect_stdout(ausgabe), \
                patch("sys.argv", ["probe", "1", "--lokal", self.b, self.k, *args]):
            pp.main()
        return ausgabe.getvalue()

    def test_register(self):
        self.assertIn("Erstprüfung", self.lauf("--forum"))
        self.assertIn("Erstprüfung", self.lauf("--forum"))
        self.lauf("--geprueft", self.b, self.k)
        self.assertEqual(self.lauf("--forum"), "")
        self.k = self.n
        self.assertIn("Nachtrag", self.lauf("--forum"))
        self.assertNotIn("+fn journal", self.lauf("--diff"))
        self.assertIn("journal", json.loads(self.lauf())["hinweise"])

    def test_basiswechsel_und_ruecksprung(self):
        alt = dict(schema=1, basis=self.b, kopf=self.n)
        self.assertEqual(pp.vergleich(self.b, self.k, alt)[1], "Erstprüfung")
        self.assertEqual(pp.vergleich(self.k, self.n, alt)[1], "Erstprüfung")

    def test_entfernte_grenze(self):
        self.assertIn("Opus", pp.einstufung(["a.css"], "-IBKR Auftrag")[0])
        self.assertIn("offen", pp.einstufung(["neu.rs"], "")[0])
        self.assertIn("Sammel", pp.einstufung(["a.md"], "Titel")[0])

    def test_ci(self):
        pr = dict(number=1, head=dict(sha=self.k), base=dict(sha=self.b))
        r = dict(head_sha=self.k, pull_requests=[pr], id=7, run_attempt=2,
                 status="completed", conclusion="failure")
        jobs = [dict(name="Windows", conclusion="failure")] * 2
        with patch.object(pp, "api", side_effect=[dict(workflow_runs=[r]),
                          dict(jobs=jobs, total_count=2), dict(workflow_runs=[r])]):
            self.assertEqual(pp.ci(1, self.b, self.k)["fehler"], ["Windows"])
            self.assertEqual(pp.ci(1, self.n, self.k)["stand"], "unbekannt")

    def test_falsche_bestaetigung(self):
        with patch("sys.stderr", io.StringIO()), self.assertRaises(SystemExit):
            self.lauf("--geprueft", self.b, self.n)
        self.assertIn("Erstprüfung", self.lauf("--forum"))


if __name__ == "__main__":
    unittest.main()
