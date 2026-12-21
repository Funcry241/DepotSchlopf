"""Lokale Kontextprobe für den Assistentenexport, ohne Entpacken oder Netz."""
import argparse
import io
import json
import re
import subprocess
import unittest
from zipfile import ZipFile

QUELLE = re.compile(r"crates/\w+/(?:src|tests)/[\w./-]+\.(?:rs|js|cjs|css|html)$")
FUNKTION = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:fn|function)\s+(\w+)")
FELDER = ("git_commit", "lokal_veraendert", "quellstand_geprueft", "gate",
          "tests_bestanden", "tests_fehlgeschlagen", "diff_geprueft")


def lesen(zipdatei, name, grenze=8_000_000):
    if zipdatei.getinfo(name).file_size > grenze:
        raise ValueError("Größenlimit überschritten")
    return zipdatei.read(name)


def export(pfad):
    with ZipFile(pfad) as paket:
        info = json.loads(lesen(paket, "assistant_context.json"))
        name, = [n for n in paket.namelist()
                 if n.startswith("source_snapshot/") and n.endswith("_quelle.zip")]
        stand = {k: info.get(k) for k in FELDER}
        stand["quelle"] = name
        return stand, lesen(paket, name, 128_000_000)


def git(*args):
    return subprocess.check_output(["git", *args])


def bereiche(zeilen, wort, radius):
    # Benachbarte Treffer nur einmal zeigen. Zeilennummern beginnen bei eins.
    teile = []
    for i, zeile in enumerate(zeilen):
        if wort.casefold() not in zeile.casefold():
            continue
        start, ende = max(0, i - radius), min(len(zeilen), i + radius + 1)
        if teile and start <= teile[-1][1]:
            teile[-1][1] = ende
        else:
            teile.append([start, ende])
    return teile


def funktionen(zeilen, name):
    # Nur freie Rust-Funktionen im üblichen rustfmt-Layout. Kein Parser.
    for i, z in enumerate(zeilen):
        m = FUNKTION.match(z)
        if z.startswith((" ", "\t")) or not m or m[1] != name:
            continue
        for j in range(i, min(i + 300, len(zeilen))):
            if zeilen[j] == "}" or (i == j and z.endswith("}")):
                yield i, j + 1
                break
        else:
            raise ValueError("Funktionsende unklar, bitte --wort verwenden")


def suche(quelle, wort, radius, pfad, limit, ab=1, funktion=None):
    daten, rest, anzahl = [], limit, 0
    for name in sorted(quelle.namelist()):
        if not QUELLE.fullmatch(name) or (pfad and name != pfad):
            continue
        zeilen = lesen(quelle, name).decode().splitlines()
        if funktion:
            if not name.endswith(".rs"):
                continue
            treffer = funktionen(zeilen, funktion)
        elif wort:
            treffer = bereiche(zeilen, wort, radius)
        else:
            treffer = [(i, i + 1) for i, z in enumerate(zeilen) if FUNKTION.match(z)]
        for a, b in treffer:
            if anzahl + 1 < ab:
                anzahl += 1
                continue
            anzahl += 1
            if len(daten) < anzahl - ab:
                continue
            block = [name, a + 1, b, "\n".join(zeilen[a:b])]
            kosten = len(kurz(block)) + 1
            if kosten <= rest:
                daten.append(block)
                rest -= kosten
    return {"bereiche": daten, "ausgelassen": max(0, anzahl - ab + 1 - len(daten))}


def kurz(objekt):
    return json.dumps(objekt, ensure_ascii=False, separators=(",", ":"))


def abfrage(args):
    if args.export:
        stand, daten = export(args.export)
    else:
        sha = git("rev-parse", "--verify", "HEAD").decode().strip()
        stand = {"git_commit": sha, "quelle": "HEAD"}
        if args.wort or args.index or args.funktion:
            daten = git("archive", "--format=zip", sha, "crates")
        if args.basis:
            basis = git("rev-parse", "--verify", "--end-of-options",
                        args.basis + "^{commit}").decode().strip()
            stand["basis"] = basis
            namen = git("diff", "--no-renames", "--name-only", "-z", basis, sha,
                        "--", "crates", "docs", "kodex").decode().split("\0")[:-1]
            stand["delta"] = namen[:30]
            stand["weitere_pfade"] = max(0, len(namen) - 30)
    if args.wort or args.index or args.funktion:
        with ZipFile(io.BytesIO(daten)) as quelle:
            stand.update(suche(quelle, args.wort, args.radius, args.pfad, args.limit, args.ab, args.funktion))
    return stand


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    quelle = parser.add_mutually_exclusive_group()
    quelle.add_argument("--export")
    quelle.add_argument("--basis")
    art = parser.add_mutually_exclusive_group()
    art.add_argument("--wort")
    art.add_argument("--funktion")
    art.add_argument("--index", action="store_true")
    parser.add_argument("--pfad")
    parser.add_argument("--radius", type=int, default=3)
    parser.add_argument("--ab", type=int, default=1)
    parser.add_argument("--limit", type=int, default=6000)
    args = parser.parse_args()
    if args.ab < 1 or args.radius < 0 or args.limit < 1 or args.wort == "":
        parser.error("Radius ab null, Start und Limit ab eins, Suchwort nicht leer")
    print(kurz(abfrage(args)))


class Kontextprobe(unittest.TestCase):
    def test_funktionen(self):
        z = ["fn a_alt() {}", "pub(crate) fn a(", ") {", "    if b {", "    }", "}"]
        self.assertEqual(list(funktionen(z, "a")), [(1, 6)])
        with self.assertRaises(ValueError):
            list(funktionen(z[:-1], "a"))

    def test_bereiche(self):
        self.assertEqual(bereiche(["a", "A", "b", "c", "d", "a"], "a", 1),
                         [[0, 3], [4, 6]])

    def test_export(self):
        innen, aussen = io.BytesIO(), io.BytesIO()
        with ZipFile(innen, "w") as z:
            z.writestr("daten/journal.txt", "fn intern()")
            z.writestr("crates/x/src/lib.rs", "fn eins() {}\nfn zwei() {}")
        with ZipFile(aussen, "w") as z:
            z.writestr("assistant_context.json", '{"gate":"zu","tests_fehlgeschlagen":2}')
            z.writestr("source_snapshot/test_quelle.zip", innen.getvalue())
        stand, daten = export(aussen)
        self.assertEqual(stand["gate"], "zu")
        self.assertEqual(stand["tests_fehlgeschlagen"], 2)
        self.assertIsNone(stand["quellstand_geprueft"])
        with ZipFile(io.BytesIO(daten)) as z:
            self.assertEqual(suche(z, None, 0, None, 1)["ausgelassen"], 2)
            self.assertEqual(suche(z, None, 0, None, 200, 2)["bereiche"][0][1], 2)
            self.assertEqual(suche(z, "Zwei", 0, None, 200)["bereiche"],
                             [["crates/x/src/lib.rs", 2, 2, "fn zwei() {}"]])
            self.assertEqual(suche(z, "fn", 0, "daten/journal.txt", 200)["bereiche"], [])


if __name__ == "__main__":
    main()
