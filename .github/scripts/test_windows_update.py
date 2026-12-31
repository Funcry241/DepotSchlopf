"""Gegenproben zu #150 V5."""
import unittest
from unittest.mock import patch

from windows_update import main, update_noetig, windows_gruen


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

    def test_filter_plant_nur_die_pflichtpruefung(self):
        basis, merge = "a" * 40, "c" * 40
        for fall, pfade, erwartet in (
            ("Oberfläche", b"crates/depot_dienst/src/seiten.rs\0kodex/aenderungen/anzeige.txt\0", "false"),
            ("Updater", b"crates/depot_lauf/src/update.rs\0", "true"),
        ):
            with (
                self.subTest(fall=fall),
                patch("sys.argv", ["filter.py", "filter", "pull_request", basis, merge]),
                patch("windows_update.subprocess.check_output", return_value=pfade),
                patch("builtins.print") as ausgabe,
            ):
                self.assertEqual(main(), 0)
                # Keine mitlaufende Zusatzprüfung mehr: main prüft nach dem Merge selbst.
                ausgabe.assert_called_once_with("update=" + erwartet)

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
