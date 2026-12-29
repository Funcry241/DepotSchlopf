"""Gegenproben zur Nachzählung der aufgeteilten Kodex-Tests."""
import hashlib
import unittest

from kodex_teile import nur_teillauf, ohne_teilauftrag, pruefe


def bericht(nummer, von, listen, auswahl):
    text = f"T\t{nummer}/{von}\n"
    for programm, faelle in listen.items():
        abdruck = hashlib.sha256("\n".join(sorted(faelle)).encode()).hexdigest()
        text += f"N\t{programm}\t{len(faelle)}\t{abdruck}\n"
        text += "".join(f"A\t{programm}\t{f}\n" for f in auswahl.get(programm, []))
    return text


LISTEN = {"a/tests/x.rs": ["f1", "f2", "f3"], "b/src/lib.rs": ["g"]}


class KodexTeileTest(unittest.TestCase):
    def test_vollstaendige_teilung_besteht(self):
        teile = [
            bericht(1, 2, LISTEN, {"a/tests/x.rs": ["f1", "f3"]}),
            bericht(2, 2, LISTEN, {"a/tests/x.rs": ["f2"], "b/src/lib.rs": ["g"]}),
        ]
        self.assertEqual(pruefe(teile, 2), 4)

    def test_fehlender_fall_teil_oder_doppelung_sperrt(self):
        faelle = (
            ([bericht(1, 2, LISTEN, {"a/tests/x.rs": ["f1"]}),
              bericht(2, 2, LISTEN, {"a/tests/x.rs": ["f2"], "b/src/lib.rs": ["g"]})], 2),
            ([bericht(1, 2, LISTEN, {"a/tests/x.rs": ["f1", "f2", "f3"], "b/src/lib.rs": ["g"]})], 2),
            ([bericht(1, 2, LISTEN, {"a/tests/x.rs": ["f1", "f2", "f3"]}),
              bericht(2, 2, LISTEN, {"a/tests/x.rs": ["f3"], "b/src/lib.rs": ["g"]})], 2),
            ([bericht(1, 2, LISTEN, {"a/tests/x.rs": ["f1", "f2", "f3"]}),
              bericht(1, 2, LISTEN, {"b/src/lib.rs": ["g"]})], 2),
            ([bericht(1, 2, LISTEN, {"a/tests/x.rs": ["f1", "f2", "f3"]}),
              bericht(2, 2, {"a/tests/x.rs": LISTEN["a/tests/x.rs"]}, {})], 2),
            ([bericht(1, 1, LISTEN, {"a/tests/x.rs": ["f1", "f2", "fremd"], "b/src/lib.rs": ["g"]})], 1),
            ([], 1),
            (["kaputt"], 1),
        )
        for teile, von in faelle:
            with self.subTest(teile=teile):
                with self.assertRaises(ValueError):
                    pruefe(teile, von)

    def test_vollpruefung_ohne_teilauftrag(self):
        env = {"PATH": "x", "DEPOT_KODEX_TEIL": "1/4", "depot_kodex_teilbericht": "y"}
        self.assertEqual(ohne_teilauftrag(env), {"PATH": "x"})
        self.assertTrue(nur_teillauf("[Kodex] Teil 2/4: Teilbericht x geschrieben."))
        self.assertTrue(nur_teillauf("[Kodex] cargo fmt --all --check · im ersten Teil"))
        self.assertFalse(nur_teillauf("[Kodex] Gate offen.\n"))


if __name__ == "__main__":
    unittest.main()
