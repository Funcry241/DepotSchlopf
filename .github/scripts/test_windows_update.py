"""Gegenproben zu #150 V5."""
from os import environ
import unittest
from unittest.mock import patch

from windows_update import main, update_noetig, windows_gruen, zusatzpruefung


class WindowsUpdateTest(unittest.TestCase):
    def test_lagebild_pr_ueberspringt_update_und_bleibt_gruen(self):
        self.assertFalse(update_noetig(
            "pull_request", ["crates/depot_lage/src/lib.rs", "kodex/aenderung.txt"]
        ))
        self.assertTrue(windows_gruen("success", "false", "success", "skipped"))

    def test_aenderungsnotiz_je_pr_loest_kein_update_aus(self):
        for pfade, erwartet in (
            (["crates/depot_dienst/src/seiten.rs", "kodex/aenderungen/anzeige.txt"], False),
            (["kodex/aenderungen/anzeige.txt"], False),
            (["kodex/aenderungen/unter/anzeige.txt"], True),
            (["kodex/aenderungen/anzeige.md"], True),
            (["kodex/aenderungen/anzeige.txt", "kodex/freigaben/anzeige.txt"], True),
            (["kodex/aenderungen/anzeige.txt", "kodex/festschreibung.txt"], True),
        ):
            with self.subTest(pfade=pfade):
                self.assertEqual(update_noetig("pull_request", pfade), erwartet)

    def test_zusatzpruefung_nur_fuer_belegbare_prs(self):
        basis, kopf, merge, baum, anders = (z * 40 for z in "abcde")
        normal = b"crates/depot_dienst/src/seiten.rs\0kodex/aenderungen/anzeige.txt\0"
        pflicht = b"crates/depot_lauf/src/update.rs\0"
        # Die Zusatzprüfung läuft nur mit; Pflicht bleibt allein der Pfadfilter.
        for fall, pfade, repo, ziel, versuch, entwurf, kopfbaum, erwartet, zusatz in (
            ("identisch", normal, 1, "main", "1", False, baum, "false", "true"),
            ("anderer Baum", normal, 1, "main", "1", False, anders, "false", "false"),
            ("Fork", normal, 2, "main", "1", False, baum, "false", "false"),
            ("anderes Ziel", normal, 1, "test", "1", False, baum, "false", "false"),
            ("Wiederholung", normal, 1, "main", "2", False, baum, "false", "false"),
            ("Entwurf", normal, 1, "main", "1", True, baum, "false", "false"),
            ("Pflicht bleibt", pflicht, 2, "main", "2", True, anders, "true", "false"),
            ("Pflicht ersetzt Zusatz", pflicht, 1, "main", "1", False, baum, "true", "false"),
        ):
            ereignis = {"repository": {"id": 1}, "pull_request": {
                "base": {"ref": ziel, "sha": basis}, "draft": entwurf,
                "head": {"repo": {"id": repo}, "sha": kopf},
            }}
            env = {"GITHUB_EVENT_PATH": "probe", "GITHUB_SHA": merge,
                   "GITHUB_RUN_ATTEMPT": versuch}
            with (
                self.subTest(fall=fall),
                patch.dict(environ, env, clear=True),
                patch("sys.argv", ["filter.py", "filter", "pull_request", basis, merge]),
                patch("windows_update.subprocess.check_output", return_value=pfade),
                patch("windows_update.ereignis_daten", return_value=ereignis),
                patch("kodex_nachweis.befehl", return_value=f"{merge} {basis} {kopf}"),
                patch("kodex_nachweis.git_baum", side_effect={
                    merge: baum, kopf: kopfbaum, basis: anders,
                }.__getitem__),
                patch("builtins.print") as ausgabe,
            ):
                self.assertEqual(main(), 0)
                self.assertEqual(
                    [aufruf.args for aufruf in ausgabe.call_args_list],
                    [("update=" + erwartet,), ("zusatz=" + zusatz,)],
                )

    def test_unvollstaendige_daten_planen_keine_zusatzpruefung(self):
        for pr in ({}, {"draft": False, "base": {"ref": "main"}, "head": {"repo": None}}):
            with (
                self.subTest(pr=pr),
                patch.dict(environ, {"GITHUB_EVENT_PATH": "probe"}, clear=True),
                patch("windows_update.ereignis_daten", return_value={
                    "repository": {"id": 1}, "pull_request": pr,
                }),
                patch("builtins.print"),
            ):
                self.assertFalse(zusatzpruefung())

    def test_updater_pr_prueft_update(self):
        self.assertTrue(update_noetig("pull_request", ["crates/depot_lauf/src/update.rs"]))
        self.assertTrue(windows_gruen("success", "true", "success", "success"))
        self.assertFalse(windows_gruen("success", "true", "success", "skipped"))

    def test_push_auf_main_prueft_update_immer(self):
        self.assertTrue(update_noetig("push", []))
        self.assertTrue(update_noetig("push", ["docs/kaltstart.md"]))

    def test_weitere_relevante_pfade(self):
        for pfad in (
            "crates/depot_kodex/src/lib.rs", "kodex/festschreibung.txt",
            "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".github/workflows/kodex.yml",
        ):
            with self.subTest(pfad=pfad):
                self.assertTrue(update_noetig("pull_request", [pfad]))

    def test_windows_starter_und_crate_manifeste_loesen_update_aus(self):
        for pfad, erwartet in (
            ("run.cmd", True),
            ("DepotSchlopf.cmd", True),
            ("crates/depot_dienst/Cargo.toml", True),
            ("crates/depot_dienst/src/seiten.rs", False),
        ):
            with self.subTest(pfad=pfad):
                self.assertEqual(update_noetig("pull_request", [pfad]), erwartet)

    def test_fehler_und_unklare_filterentscheidung_sperren(self):
        for werte in (
            ("failure", "false", "success", "skipped"),
            ("cancelled", "false", "success", "skipped"),
            ("success", "", "success", "skipped"),
            ("success", "true", "success", "failure"),
            ("success", "false", "failure", "skipped"),
        ):
            with self.subTest(werte=werte):
                self.assertFalse(windows_gruen(*werte))


if __name__ == "__main__":
    unittest.main()
