"""Offline-Gegenproben mit simulierten GitHub-Antworten."""

import unittest
from unittest.mock import patch

import abnahme_v2 as v

SHA, BASIS, KOPF, BAUM = (z * 40 for z in "abcd")
USER = {"login": "Funcry241", "id": 143520770}
REPO = {"full_name": "Funcry241/DepotSchlopf"}
OK = {"status": "completed", "conclusion": "success"}
V2 = f"DepotSchlopf-Abnahme-v2 | Autor: Maus | Prüfer: Dachs | unabhängig ohne Einwand | {SHA}"


class Abnahme(unittest.TestCase):
    def setUp(self):
        self.commit = {"sha": SHA, "parents": [{"sha": BASIS}],
                       "commit": {"tree": {"sha": BAUM}}}
        self.run = dict(OK, id=42, head_sha=SHA, event="push", head_branch="main",
                        head_commit={"id": SHA, "tree_id": BAUM}, repository=REPO,
                        head_repository=REPO, path=".github/workflows/kodex.yml")
        self.jobs = [dict(OK, name=n, run_id=42, head_sha=SHA)
                     for n in ("kodex", "kodex-windows")]
        self.pr = {"merge_commit_sha": SHA, "number": 7, "merged_at": "2026-12-22T11:00:00Z",
                   "head": {"repo": REPO, "sha": KOPF}, "base": {"ref": "main", "repo": REPO}}
        self.review = {"user": USER, "state": "COMMENTED", "commit_id": KOPF,
                       "submitted_at": "2026-12-22T10:00:00Z",
                       "body": "Gegenprobe bestanden.\n" + v.vorlage(7, BASIS, KOPF, BAUM) +
                               "Maus | Prüfer: Dachs"}
        self.comments = []
        self.reviews = [self.review]
        self.posts = [self.pr]

    def ausgabe(self):
        daten = {
            "commits/main": self.commit,
            f"actions/workflows/kodex.yml/runs?branch=main&event=push&head_sha={SHA}&per_page=1":
                {"workflow_runs": [self.run]},
            "actions/runs/42/jobs?per_page=100": {"total_count": 2, "jobs": self.jobs},
            f"commits/{SHA}/comments?per_page=100": self.comments,
            f"commits/{SHA}/pulls?per_page=100": self.posts,
            "pulls/7/reviews?per_page=100": self.reviews,
        }
        return v.ergebnis(SHA, 42, daten.__getitem__)

    def test_squash_und_merge(self):
        self.assertEqual(self.ausgabe(), V2)
        self.commit["parents"].append({"sha": KOPF})
        self.review["body"] += v.FUSS + "\n"
        self.assertEqual(self.ausgabe(), V2)

    def test_fusszeile(self):
        for ende in ("\n", "\r\n"):
            for fuss in ("", v.FUSS, "\n" + v.FUSS):
                for schluss in ("", "\n"):
                    text = (self.review["body"] + fuss + schluss).replace("\n", ende)
                    with self.subTest(text=text), patch.dict(self.review, body=text):
                        self.assertEqual(self.ausgabe(), V2)

    def test_ohne_bestaetigung_kein_schreibauftrag(self):
        for text in ("", "Alles grün", "Geprüft.\n" + v.FUSS):
            with patch.dict(self.review, body=text):
                self.assertIsNone(self.ausgabe())
        self.reviews.clear()
        self.assertIsNone(self.ausgabe())

    def test_keine_stille_annahme_bei_widerspruch(self):
        alt = self.review["body"]
        for text in (alt + "\n" + alt, alt + v.FUSS + "!", alt + "\nZusatz" + v.FUSS,
                     alt.replace(v.PREFIX, "DepotSchlopf-Prüfung-v2|"), alt + "\r"):
            with self.subTest(text=text), patch.dict(self.review, body=text):
                self.assertRaises(ValueError, self.ausgabe)
        self.reviews.append(dict(self.review, body="Noch einmal prüfen."))
        self.assertRaises(ValueError, self.ausgabe)

    def test_mehrfach(self):
        self.comments.append({"user": USER, "body": V2, "commit_id": SHA})
        self.assertIsNone(self.ausgabe())
        self.comments *= 2
        self.assertRaises(ValueError, self.ausgabe)

    def test_zwischenstand(self):
        self.commit["sha"] = KOPF
        self.assertIsNone(self.ausgabe())

    def test_keine_stellvertretung(self):
        for text in ["ohne Einwand", "Maus | Prüfer: M-a u s", "Maus | Prüfer: Maus",
                     "Maus | Prüfer: Dachs\nweiter", "Maus | Prüfer: A=1"]:
            self.review["body"] = v.vorlage(7, BASIS, KOPF, BAUM) + text
            self.assertRaises(ValueError, self.ausgabe)

    def test_abdruecke(self):
        for feld in [BASIS, KOPF, BAUM, "PR: 7"]:
            with patch.dict(self.review, body=self.review["body"].replace(feld, SHA)):
                self.assertRaises(ValueError, self.ausgabe)

    def test_unpassende_belege(self):
        for obj, felder in [
            (self.run, {"event": "pull_request"}), (self.run, {"head_branch": "test"}),
            (self.run, {"id": 12}), (self.run, {"conclusion": "failure"}),
            (self.run, {"head_commit": {"id": SHA, "tree_id": KOPF}}),
            (self.jobs[0], {"head_sha": BASIS}), (self.jobs[1], {"status": "queued"}),
            (self.jobs[1], {"conclusion": "skipped"}), (self.jobs[1], {"name": "kodex"}),
            (self.review, {"user": dict(USER, id=1)}), (self.review, {"commit_id": SHA}),
            (self.review, {"state": "DISMISSED"}), (self.review, {"body": v.PREFIX}),
            (self.review, {"submitted_at": "2026-12-22T11:01:00Z"}),
            (self.pr, {"merge_commit_sha": BASIS}), (self.pr, {"merged_at": None}),
            (self.pr, {"head": {"repo": {"full_name": "Fork/test"}, "sha": KOPF}}),
        ]:
            with self.subTest(felder=felder), patch.dict(obj, felder):
                self.assertRaises(ValueError, self.ausgabe)

    def test_widerspruch_auch_ohne_pruefzeile(self):
        for feld in (dict(commit_id=SHA), dict(state="DISMISSED"), dict(user=dict(USER, id=1)),
                     dict(submitted_at="2026-12-22T11:01:00Z")):
            with self.subTest(feld=feld), patch.dict(self.review, body="Geprüft", **feld):
                self.assertRaises(ValueError, self.ausgabe)

    def test_einwand(self):
        self.reviews.insert(0, {"user": {"id": 11}, "state": "CHANGES_REQUESTED"})
        self.assertRaises(ValueError, self.ausgabe)

        self.review["body"] = "Keine Prüfzeile"
        self.assertRaisesRegex(ValueError, "Offener Einwand", self.ausgabe)

    def test_kein_pr_oder_zu_viele(self):
        with patch.object(self, "posts", []):
            self.assertRaises(ValueError, self.ausgabe)
        for liste in [self.reviews, self.posts]:
            alt = liste.copy()
            liste[:] = alt * 100
            self.assertRaises(ValueError, self.ausgabe)
            liste[:] = alt

    def test_veralteter_vermerk(self):
        self.comments.append({"user": USER, "body": V2.replace("v2", "v1"), "commit_id": SHA})
        self.assertRaises(ValueError, self.ausgabe)
