"""Entscheidung und Sammelprüfung für die Windows-Update-Gegenprobe."""
import argparse
from fnmatch import fnmatchcase
import os
import subprocess
import sys

from kodex_nachweis import ereignis_daten, pr_belegname


def reine_aenderungsnotiz(pfad):
    # Die Notiz je PR erklärt nur den Zweck. Freigaben und Festschreibung bleiben relevant.
    return pfad == "kodex/aenderung.txt" or (
        pfad.count("/") == 2 and fnmatchcase(pfad, "kodex/aenderungen/*.txt")
    )


def update_noetig(ereignis, pfade):
    if ereignis == "push":
        return True
    if ereignis != "pull_request":
        raise ValueError(f"Unbekanntes Ereignis: {ereignis}")
    return any(
        not reine_aenderungsnotiz(pfad)
        and (
            pfad in {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "run.cmd", "DepotSchlopf.cmd"}
            or (pfad.count("/") == 2 and fnmatchcase(pfad, "crates/*/Cargo.toml"))
            or pfad.startswith(("crates/depot_lauf/", "crates/depot_kodex/", "kodex/", ".github/"))
        )
        for pfad in pfade
    )


def zusatzpruefung():
    """Eine zusätzliche Gegenprobe lohnt nur für einen möglichen PR-Nachweis."""
    if not os.environ.get("GITHUB_EVENT_PATH"):
        return False
    try:
        ereignis = ereignis_daten()
        return ereignis["pull_request"]["draft"] is False and pr_belegname(ereignis) is not None
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as fehler:
        # Nur die Zusatzprüfung entfällt. Basisprüfung und Pflichtpfade stehen davor.
        print(f"Kein PR-Nachweis planbar ({type(fehler).__name__}).", file=sys.stderr)
        return False


def windows_gruen(filter_ergebnis, noetig, gate, update):
    return filter_ergebnis == gate == "success" and (
        (noetig == "true" and update == "success")
        or (noetig == "false" and update == "skipped")
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    aktionen = parser.add_subparsers(dest="aktion", required=True)
    filter_parser = aktionen.add_parser("filter")
    filter_parser.add_argument("ereignis", choices=("pull_request", "push"))
    filter_parser.add_argument("basis", nargs="?", default="")
    filter_parser.add_argument("head", nargs="?", default="")
    aktionen.add_parser("sammelcheck")
    args = parser.parse_args()
    if args.aktion == "filter":
        pfade = []
        if args.ereignis == "pull_request":
            if not (args.basis and args.head):
                parser.error("Für einen PR sind Basis und Head erforderlich.")
            diff = subprocess.check_output(
                ["git", "diff", "--name-only", "--no-renames", "-z", f"{args.basis}...{args.head}", "--"]
            )
            pfade = [os.fsdecode(pfad) for pfad in diff.split(b"\0") if pfad]
        noetig = update_noetig(args.ereignis, pfade)
        # Nur mit erfolgreicher Gegenprobe kann main den ganzen PR-Lauf übernehmen.
        # Ohne Update-relevanten Pfad läuft sie dafür nur mit; der PR wartet nicht.
        zusatz = not noetig and zusatzpruefung()
        print("update=" + ("true" if noetig else "false"))
        print("zusatz=" + ("true" if zusatz else "false"))
        return 0

    filter_ergebnis = os.environ["FILTER"]
    noetig = os.environ["UPDATE_NOETIG"]
    gate = os.environ["GATE"]
    update = os.environ["UPDATE"]
    print(f"Windows-Filter: {filter_ergebnis} (Update nötig: {noetig})")
    print(f"Windows-Gate: {gate}\nWindows-Update: {update}")
    return 0 if windows_gruen(filter_ergebnis, noetig, gate, update) else 1


if __name__ == "__main__":
    raise SystemExit(main())
