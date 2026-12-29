#!/usr/bin/env python3
"""Lokale Prüfhilfe für Maus und Dachs. Keine Freigabe und kein Zugriff auf GitHub.

Beispiel im DepotSchlopf-Checkout mit den genannten Commits
    python -B docs/entwicklung/pr_uebergabe.py 8d11c21 aa56749 5014672
Reihenfolge: vorgeprüfter Commit, Basis, zu prüfender Kopf.
Ohne Kopf wird nur der testweise Zusammenbau auf Konflikte geprüft.
"""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


def git_pruefen():
    # Die Option selbst testen, damit auch Rückportierungen funktionieren.
    try:
        probe = subprocess.run(["git", "--no-lazy-fetch", "--version"],
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
    except FileNotFoundError as exc:
        raise ValueError("Git fehlt. Bitte Git ab Version 2.45 installieren.") from exc
    if probe.returncode:
        raise ValueError("Git mit --no-lazy-fetch erforderlich (ab Git 2.45). "
                         "Bitte die Installation mit git --version prüfen.")


def git(ort, *args, codes=(0,), eingabe=b""):
    # Im Zielprojekt nur Metadaten lesen. Insbesondere keine fehlenden Objekte laden.
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_OPTIONAL_LOCKS="0", GIT_NO_LAZY_FETCH="1", GIT_NO_REPLACE_OBJECTS="1",
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_TERMINAL_PROMPT="0")
    result = subprocess.run(["git", "--no-lazy-fetch", "-C", str(ort), *args],
                            env=env, input=eingabe, capture_output=True, timeout=120)
    if result.returncode not in codes:
        grund = result.stderr.decode("utf-8", "replace").strip()
        raise ValueError(grund or "Git konnte den Vergleich nicht ausführen.")
    return result.returncode, result.stdout


def zeile(ort, *args):
    return git(ort, *args)[1].decode("utf-8").rstrip("\r\n")


def commit(ort, kennung):
    if not re.fullmatch(r"[a-fA-F0-9]{7,64}", kennung):
        raise ValueError("Eine eindeutige Commit-ID mit mindestens sieben Hex-Zeichen angeben.")
    # Keine gleichnamigen Zweige verwenden.
    treffer = zeile(ort, "rev-parse", "--disambiguate=" + kennung.lower()).splitlines()
    if len(treffer) != 1 or zeile(ort, "cat-file", "-t", treffer[0]) != "commit":
        raise ValueError(f"{kennung} fehlt lokal, ist mehrdeutig oder ist kein Commit.")
    return treffer[0]


def vorbereiten(repo, ort):
    # Der temporäre Objektspeicher nimmt sämtliche Ergebnisse von merge-tree auf.
    fmt = zeile(repo, "rev-parse", "--show-object-format")
    objekte = zeile(repo, "rev-parse", "--path-format=absolute", "--git-path", "objects")
    grenze = Path(zeile(repo, "rev-parse", "--path-format=absolute", "--git-path", "shallow"))
    git(ort, "init", "--quiet", "--bare", "--template=", "--object-format=" + fmt)
    if "\n" in objekte or "\r" in objekte:
        raise ValueError("Objektpfad enthält einen Zeilenumbruch.")
    (ort / "objects" / "info" / "alternates").write_bytes(
        (Path(objekte).as_posix() + "\n").encode("utf-8"))
    if grenze.is_file():
        shutil.copyfile(grenze, ort / "shallow")


def diff(ort, links, rechts, details):
    args = ["diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color"]
    pfade = git(ort, *args, "--name-only", "-z", links, rechts, "--")[1].split(b"\0")
    anzahl = sum(bool(pfad) for pfad in pfade)
    print("1 abweichender Pfad" if anzahl == 1 else f"{anzahl} abweichende Pfade")
    if anzahl:
        print(zeile(ort, *args, "--stat", "--stat-width=110", links, rechts, "--"))
        if details:
            print(zeile(ort, *args, "--patch", links, rechts, "--"))


def probe_merge(ort, alt, basis):
    """Trenne den Objektspeicher vor Schreibzugriffen, auch zum Schutz der Pack-Zeiten."""
    code, ausgabe = git(ort, "merge-base", "--all", alt, basis, codes=(0, 1))
    if code or not ausgabe.strip():
        raise ValueError("Gemeinsame Geschichte fehlt oder die Historie ist verkürzt.")
    vorfahren = ausgabe.decode("ascii").splitlines()
    optionen = []
    pack = ["pack-objects", "--quiet", "--threads=2"]
    if len(vorfahren) == 1:
        # Für den Normalfall genügen die drei Schnappschüsse, auch bei langer Historie.
        optionen.append("--merge-base=" + vorfahren[0])
        objekte = git(ort, "rev-list", "--objects", "--no-object-names", "--no-walk",
                      alt, basis, vorfahren[0])[1]
    else:
        # Git braucht bei mehreren besten Vorfahren die Vorgeschichte zur Zusammenführung.
        pack.append("--revs")
        objekte = f"{alt}\n{basis}\n".encode("ascii")
    git(ort, *pack, "objects/pack/pack", eingabe=objekte)
    verweis = ort / "objects" / "info" / "alternates"
    pfad = verweis.read_bytes()
    verweis.unlink()
    status, ausgabe = git(ort, "merge-tree", "--write-tree", "--name-only", "-z",
                           "--no-messages", *optionen, alt, basis, codes=(0, 1))
    verweis.write_bytes(pfad)  # Ab hier nur noch Vergleiche mit dem Kopf und dem Teststand.
    baum, *pfade = ausgabe.decode("utf-8", "replace").rstrip("\0").split("\0")
    if not re.fullmatch(r"[a-f0-9]{40}|[a-f0-9]{64}", baum) or bool(status) != bool(pfade):
        raise ValueError("Kein auswertbarer Versuchsbaum.")
    return baum, pfade


def vergleichen(ort, a):
    alt, basis = (commit(ort, x) for x in (a.vorpruefung, a.basis))
    kopf = commit(ort, a.kopf) if a.kopf else None
    probe = commit(ort, a.probe) if a.probe else None
    if kopf and git(ort, "merge-base", "--is-ancestor", basis, kopf, codes=(0, 1))[0]:
        raise ValueError("Der Kopf enthält die Basis nicht. Basisstand oder Historie prüfen.")
    baum, konflikte = probe_merge(ort, alt, basis)
    print(f"Vorprüfung {alt}\nBasis      {basis}")
    if kopf:
        print("Kopf      ", kopf)
        print("Git-Baum  ", zeile(ort, "rev-parse", kopf + "^{tree}"))
        if git(ort, "merge-base", "--is-ancestor", alt, kopf, codes=(0, 1))[0]:
            print("Vorprüfung ist kein Vorfahr. Vollständigen PR prüfen.")
    if konflikte:
        print("Konflikte im Probe-Merge, Auflösung fachlich prüfen")
        for pfad in konflikte:
            print("  ", repr(pfad))
    else:
        print("Probe-Merge konfliktfrei.")
    if kopf:
        print("Kopf gegenüber Probe-Merge" + (" mit Konfliktmarken" if konflikte else ""))
        diff(ort, baum, kopf, a.details)
    if probe:
        print("Lokaler Teststand", probe)
        if zeile(ort, "rev-parse", probe + "^{tree}") == zeile(ort, "rev-parse", kopf + "^{tree}"):
            print("Teststand und Kopf haben denselben Git-Baum.")
        else:
            print("Kopf gegenüber Teststand")
            diff(ort, probe, kopf, a.details)
    print("Nur Dateivergleich. Wechselwirkungen, CI und unabhängiges Urteil am Kopf separat prüfen.")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("vorpruefung", help="Commit-ID der Vorprüfung")
    parser.add_argument("basis", help="Commit-ID der tatsächlichen oder geplanten Basis")
    parser.add_argument("kopf", nargs="?", help="Commit-ID des PR-Kopfs")
    parser.add_argument("--probe", help="zusätzliche Commit-ID eines lokalen Teststands")
    parser.add_argument("--repo", type=Path, default=Path.cwd(), help="lokales Git-Repository")
    parser.add_argument("--details", action="store_true", help="vollständige Änderungen anzeigen")
    a = parser.parse_args()
    if a.probe and not a.kopf:
        parser.error("--probe braucht einen Kopf.")
    try:
        git_pruefen()
        with tempfile.TemporaryDirectory(prefix="depot-pruefung-") as temp:
            ort = Path(temp)
            vorbereiten(a.repo, ort)
            vergleichen(ort, a)
    except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
        print("Vergleich unvollständig.", exc, file=sys.stderr)
        return 2
    return 0  # Auswertung erfolgt. Kein Urteil über Merge oder Freigabe.


if __name__ == "__main__":
    sys.exit(main())
