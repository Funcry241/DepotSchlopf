"""Erzeugt kleine Git-Historien für die Übergabe, ohne Projekt- oder Netzwerkzugriff."""
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

if __package__:
    from . import pr_uebergabe
else:
    import pr_uebergabe


class Voraussetzung(unittest.TestCase):
    def test_fehlende_option(self):
        with patch.object(sys, "argv", ["probe", "1234567", "7654321"]), \
                patch.object(subprocess, "run") as befehl, \
                patch.object(tempfile, "TemporaryDirectory") as temp, \
                patch.object(sys, "stderr", new_callable=io.StringIO) as fehler:
            befehl.return_value.returncode = 129
            self.assertEqual(pr_uebergabe.main(), 2)
            self.assertIn("Git 2.45", fehler.getvalue())
            self.assertIn("--no-lazy-fetch", fehler.getvalue())
            self.assertEqual(befehl.call_args.args[0], ["git", "--no-lazy-fetch", "--version"])
            temp.assert_not_called()


class Uebergabe(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        pr_uebergabe.git_pruefen()
        temp = tempfile.TemporaryDirectory(prefix="Probe mit Leerzeichen ")
        cls.addClassCleanup(temp.cleanup)
        cls.ort = Path(temp.name)
        cls.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        cls.env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
                       GIT_AUTHOR_NAME="Probe", GIT_COMMITTER_NAME="Probe",
                       GIT_AUTHOR_EMAIL="a@example.invalid", GIT_COMMITTER_EMAIL="b@example.invalid",
                       PYTHONIOENCODING="utf-8")
        cls.git("init", "--quiet", "--template=")
        cls.start = cls.commit("A", "B")
        cls.alt = cls.commit("Änderung", "B", cls.start)
        cls.basis = cls.commit("A", "neu", cls.start)
        cls.kopf = cls.commit("Änderung", "neu", cls.alt, cls.basis)
        cls.zusatz = cls.commit("Zusatz", "neu", cls.kopf)
        cls.anders = cls.commit("fremd", "B", cls.start)
        cls.geloest = cls.commit("gemeinsam", "B", cls.alt, cls.anders)
        cls.probe = cls.commit("Änderung", "neu", cls.basis)
        cls.kreuz = cls.commit("Änderung", "neu", cls.basis, cls.alt)
        cls.git("update-ref", "HEAD", cls.kopf)
        (cls.ort / "lokal").write_bytes(b"lokal")
        cls.git("add", "lokal")
        (cls.ort / "lokal").write_bytes(b"noch offen")

    @classmethod
    def git(cls, *args, daten=b""):
        return subprocess.check_output(["git", *args], input=daten, cwd=cls.ort,
                                       env=cls.env, timeout=30).decode().strip()

    @classmethod
    def commit(cls, a, b, *eltern):
        liste = ""
        for name, text in (("a", a), ("b", b)):
            blob = cls.git("hash-object", "-w", "--stdin", daten=(text + "\n").encode())
            liste += f"100644 blob {blob}\t{name}\n"
        baum = cls.git("mktree", daten=liste.encode())
        args = [wert for elternteil in eltern for wert in ("-p", elternteil)]
        return cls.git("commit-tree", baum, *args, "-m", "Probe")

    def lauf(self, *args, code=0):
        skript = Path(__file__).resolve().with_name("pr_uebergabe.py")
        r = subprocess.run([sys.executable, "-B", str(skript), "--repo", str(self.ort), *args],
                           env=self.env, encoding="utf-8", capture_output=True, timeout=45)
        self.assertEqual(r.returncode, code, r.stdout + r.stderr)
        return r.stdout + r.stderr

    def test_nur_basis(self):
        text = self.lauf(self.alt[:9], self.basis, self.kopf)
        self.assertIn("0 abweichende Pfade", text)
        self.assertIn(self.alt, text)

    def test_zusatz(self):
        text = self.lauf(self.alt, self.basis, self.zusatz, "--details")
        self.assertIn("1 abweichender Pfad", text)
        self.assertIn("+Zusatz", text)
        self.assertNotIn("+neu", text)

    def test_vorschau(self):
        self.assertIn("Konflikte im Probe-Merge", self.lauf(self.alt, self.anders))

    def test_aufloesung(self):
        text = self.lauf(self.alt, self.anders, self.geloest, "--details")
        self.assertIn("Konfliktmarken", text)
        self.assertIn("+gemeinsam", text)

    def test_mehrere_vorfahren(self):
        self.assertEqual(len(self.git("merge-base", "--all", self.kopf, self.kreuz).splitlines()), 2)
        self.assertIn("konfliktfrei", self.lauf(self.kopf, self.kreuz))

    def test_probe_baumgleich(self):
        self.assertNotEqual(self.kopf, self.probe)
        text = self.lauf(self.alt, self.basis, self.kopf, "--probe", self.probe)
        self.assertIn("denselben Git-Baum", text)

    def test_probe_abweichend(self):
        text = self.lauf(self.alt, self.basis, self.kopf, "--probe", self.zusatz)
        self.assertIn("Kopf gegenüber Teststand", text)
        self.assertIn("1 abweichender Pfad", text)

    def test_neue_historie(self):
        self.assertIn("kein Vorfahr", self.lauf(self.alt, self.basis, self.probe))

    def test_falsche_basis(self):
        self.assertIn("enthält die Basis nicht", self.lauf(self.alt, self.anders, self.kopf, code=2))

    def test_ungesicherte_eingaben(self):
        for wert in ("HEAD", "123", "0" * 40, self.git("rev-parse", "HEAD^{tree}")):
            with self.subTest(wert=wert):
                self.assertIn("unvollständig", self.lauf(wert, self.basis, code=2))

    def test_probe_braucht_kopf(self):
        self.assertIn("braucht einen Kopf", self.lauf(self.alt, self.basis, "--probe", self.probe, code=2))

    def test_repository_unveraendert(self):
        def abbild():
            return {p: (p.stat().st_mtime_ns, p.read_bytes())
                    for p in self.ort.rglob("*") if p.is_file()}
        vorher = abbild()
        self.lauf(self.alt, self.anders, self.geloest)
        self.assertEqual(vorher, abbild())


if __name__ == "__main__":
    unittest.main()
