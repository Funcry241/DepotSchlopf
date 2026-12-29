"""Synthetische Git-Zeitmarken für den festgelegten Alt-Updater."""
import contextlib
from io import StringIO
import json
from pathlib import Path
import tempfile
import unittest

from pruefe_update_alt import phasen, phasenmessung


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
        return aufruf(t, "cat-file", "blob", "a") + aufruf(t + 1, "cat-file", "blob", "b")

    return (aufruf(0, "rev-parse", "--verify", "neu^{tree}") +
            aufruf(1, "reset", "-q", sid="1/kind") + durchgang(2) + aufruf(4, "reset", "-q") +
            durchgang(20) + durchgang(30))


class UpdatePhasenTest(unittest.TestCase):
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
                             ["4.500 s", "15.500 s", "1.500 s", "8.500 s", "1.500 s"])

    def test_unvollstaendige_oder_widerspruechliche_spur(self):
        daten = spur()
        for fall in (daten[:-1], daten[:-2], daten + daten[-2:], daten + ["{"],
                     daten[:-1] + [daten[-1].replace('"code": 0', '"code": 1')],
                     daten[:-2] + [daten[-2].replace('"b"', '"fremd"'), daten[-1]],
                     [z.replace("10:00:20", "10:00:03") for z in daten]):
            with self.assertRaises(ValueError):
                phasen(fall, "neu")

    def test_fehlende_spur_verdeckt_keinen_fehler(self):
        with tempfile.TemporaryDirectory() as ordner, contextlib.redirect_stdout(StringIO()) as job:
            with self.assertRaisesRegex(RuntimeError, "Prüffehler"):
                with phasenmessung({}, Path(ordner) / "gegenprobe.log", "neu"):
                    raise RuntimeError("Prüffehler")
            self.assertIn("nicht verfügbar", job.getvalue())
