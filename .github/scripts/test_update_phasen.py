"""Git-Zeitmarken für den festgelegten Alt-Updater (seit #856 gebündelt)."""
import contextlib
from io import StringIO
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from pruefe_update_alt import innen, phasen, phasenmessung


def spur():
    def aufruf(sekunde, *args, sid=None):
        kennung = sid or str(sekunde)
        zeit = f"2026-01-01T10:00:{sekunde:02d}"
        return [
            json.dumps(dict(event="start", sid=kennung, time=zeit + ".000000Z",
                            argv=["git.exe", "-C", "privat", *args])),
            json.dumps(dict(event="exit", sid=kennung, time=zeit + ".500000Z", code=0)),
        ]

    def durchgang(t):
        return aufruf(t, "cat-file", "--batch")

    return (aufruf(0, "rev-parse", "--verify", "neu^{tree}") +
            aufruf(1, "ls-tree", "-r", "-z", "--full-tree", "baum") +
            aufruf(2, "worktree", "add", "-q", "--no-checkout", "--detach", "kopie", "neu") +
            aufruf(2, "reset", "-q", sid="2/kind") + durchgang(3) + aufruf(4, "reset", "-q") +
            durchgang(20) + durchgang(30))


class UpdatePhasenTest(unittest.TestCase):
    def test_zeitmarken_aus_lokaler_git_spur(self):
        # Trace2 vom 31.12.2026, reduzierte Aufrufe ohne Pfade und echte Sitzungskennungen.
        spurwerte = [
            ("25.895029", "25.897910", ["rev-parse", "--verify", "neu^{tree}"]),
            ("25.947914", "26.206699", ["cat-file", "--batch"]),
            ("26.208799", "26.255360", ["reset", "-q"]),
            ("26.260007", "26.422899", ["cat-file", "--batch"]),
            ("26.426919", "26.570741", ["cat-file", "--batch"]),
        ]
        zeilen = []
        for i, (start, ende, args) in enumerate(spurwerte):
            zeilen.append(json.dumps(dict(event="start", sid=str(i), time=f"2026-12-31T17:28:{start}Z",
                                          argv=["git", "-C", "kopie", *args])))
            zeilen.append(json.dumps(dict(event="exit", sid=str(i), time=f"2026-12-31T17:28:{ende}Z", code=0)))
        self.assertEqual([z.split(" | ")[-1] for z in phasen(zeilen, "neu").splitlines()],
                         ["0.360 s", "0.005 s", "0.163 s", "0.004 s", "0.144 s"])

    def test_zeitfenster_in_beiden_protokollen_ohne_rohdaten(self):
        with tempfile.TemporaryDirectory() as ordner, contextlib.redirect_stdout(StringIO()) as job:
            log = Path(ordner) / "gegenprobe.log"
            log.write_text("vorher\n", encoding="utf-8")
            env = {}
            with phasenmessung(env, log, "neu"):
                datei = Path(env["GIT_TRACE2_EVENT"])
                datei.write_text("\n".join(spur()), encoding="utf-8")
            self.assertFalse(datei.exists())
            text = job.getvalue()
            self.assertEqual(log.read_text(encoding="utf-8"), "vorher\n" + text)
            self.assertNotIn("privat", text)
            self.assertIn("10:00:00.000Z bis 2026-01-01T10:00:04.500Z", text)
            self.assertEqual([z.split(" | ")[-1] for z in text.splitlines()],
                             ["4.500 s", "15.500 s", "0.500 s", "9.500 s", "0.500 s"])

    def test_unvollstaendige_oder_widerspruechliche_spur(self):
        daten = spur()
        for fall in (daten[:-1], daten[:-2], daten + daten[-2:], daten + ["{"],
                     daten[:-1] + [daten[-1].replace('"code": 0', '"code": 1')],
                     daten[:-2] + [daten[-2].replace('"--batch"', '"--batch-check"'), daten[-1]],
                     [z.replace("10:00:20", "10:00:03") for z in daten]):
            with self.assertRaises(ValueError):
                phasen(fall, "neu")

    def test_fehlende_spur_verdeckt_keinen_fehler(self):
        with tempfile.TemporaryDirectory() as ordner, contextlib.redirect_stdout(StringIO()) as job:
            with self.assertRaisesRegex(RuntimeError, "Prüffehler"):
                with phasenmessung({}, Path(ordner) / "gegenprobe.log", "neu"):
                    raise RuntimeError("Prüffehler")
            self.assertIn("nicht verfügbar", job.getvalue())

    def test_defekte_auswertung_aendert_das_pruefergebnis_nicht(self):
        for fehler in (None, RuntimeError("Update fehlgeschlagen")):
            with self.subTest(fehler=fehler), tempfile.TemporaryDirectory() as ordner:
                log = Path(ordner) / "gegenprobe.log"
                env = {}
                with contextlib.redirect_stdout(StringIO()) as job, \
                        patch("pruefe_update_alt.phasen", side_effect=IndexError("privat")) as auswertung:
                    with self.assertRaises(RuntimeError) if fehler else contextlib.nullcontext() as ergebnis:
                        with phasenmessung(env, log, "neu"):
                            datei = Path(env["GIT_TRACE2_EVENT"])
                            datei.touch()
                            if fehler:
                                raise fehler
                    if fehler:
                        self.assertIs(ergebnis.exception, fehler)
                auswertung.assert_called_once()
                self.assertFalse(datei.exists())
                self.assertIn("nicht verfügbar", job.getvalue())
                self.assertNotIn("privat", job.getvalue())
                self.assertEqual(log.read_text(encoding="utf-8"), job.getvalue())

    def test_defekte_ausgabe_verdeckt_keinen_prueffehler(self):
        with tempfile.TemporaryDirectory() as ordner, contextlib.redirect_stdout(StringIO()) as job:
            job.close()
            with self.assertRaisesRegex(RuntimeError, "Prüffehler"):
                with phasenmessung({}, Path(ordner) / "gegenprobe.log", "neu"):
                    raise RuntimeError("Prüffehler")

    def test_abbruch_der_auswertung_bleibt_sichtbar(self):
        with tempfile.TemporaryDirectory() as ordner, \
                patch("pruefe_update_alt.phasen", side_effect=KeyboardInterrupt):
            env = {}
            with self.assertRaises(KeyboardInterrupt):
                with phasenmessung(env, Path(ordner) / "gegenprobe.log", "neu"):
                    Path(env["GIT_TRACE2_EVENT"]).touch()
            self.assertFalse(Path(env["GIT_TRACE2_EVENT"]).exists())

    def test_defekte_vorbereitung_laesst_pruefung_genau_einmal_laufen(self):
        with tempfile.TemporaryDirectory() as ordner, contextlib.redirect_stdout(StringIO()) as job:
            env = {}
            aufrufe = []
            with patch.object(Path, "resolve", side_effect=RuntimeError("privat")):
                with phasenmessung(env, Path(ordner) / "gegenprobe.log", "neu"):
                    aufrufe.append(1)
            self.assertEqual(aufrufe, [1])
            self.assertNotIn("GIT_TRACE2_EVENT", env)
            self.assertIn("nicht verfügbar", job.getvalue())


class InnereZeitenTest(unittest.TestCase):
    LOG = """Privater Text darf nicht erscheinen.
[Kodex] cargo fmt --all --check · Dauer: 12 ms
[Kodex] cargo clippy --workspace --all-targets -- -D warnings · Dauer: 30 ms
[Kodex] Testprogramm crates/a/src/lib.rs · Exit 0 · 87 ms
[Kodex] Testprogramm crates/b/tests/test.rs · Exit 0 · 97 ms
[Kodex] Vollmessung Bau 240 ms Programme 100 ms Vorzeiten 1/2 gespeichert true
[Kodex] Testprogramm Doc-tests · Exit 0 · 21 ms
[Kodex] cargo test --workspace --no-fail-fast · Dauer: 370 ms
"""

    def test_keine_doppelzaehlung_oder_rohdaten(self):
        bericht = innen(self.LOG)
        self.assertIn("zusammen 412 ms", bericht)
        self.assertIn("Programme parallel 100 ms | Doc-tests 21 ms | Rest 9 ms", bericht)
        self.assertIn("Vorzeiten 1/2", bericht)
        self.assertLess(bericht.index("test.rs"), bericht.index("lib.rs"))
        self.assertNotIn("Privater", bericht)
        self.assertIn("gespeichert: nein", innen(self.LOG.replace("true", "false")))

    def test_fehlerhafte_messungen(self):
        for alt, neu in [("370 ms", "350 ms"), ("1/2", "3/2"), ("1/2", "1/3"),
                         ("97 ms", "110 ms"), ("crates/a/src/lib.rs", "crates/b/tests/test.rs"),
                         ("lib.rs", "../privat.rs"), ("lib.rs", "x::warning::x.rs"),
                         ("Exit 0", "Exit 1"), ("Vollmessung", "unbekannt")]:
            with self.subTest(neu=neu), self.assertRaises(ValueError):
                innen(self.LOG.replace(alt, neu))
        with self.assertRaises(ValueError):
            innen(self.LOG * 2)
