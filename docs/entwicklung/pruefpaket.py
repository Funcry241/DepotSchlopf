"""Lokale Prüfhilfe. Liest Git-Objekte, führt keinen Code des Prüflings aus."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

REPO = "Funcry241/DepotSchlopf"
KRITISCH = re.compile(
    r"ibkr|journal|jahresrahmen|buchung|broker|order|auftrag|echtgeld|echtversand|"
    r"freigabe|kontostand|regelwerk|sperre|budget|schluessel|geheim|kauf|verkauf|"
    r"zahlung|authent|(?:\b|_)halt\b|limitpreis|handelsgrenze|depot_kodex|\.github/|cargo\.",
    re.I,
)
FUNKTION = re.compile(r"\b(?:fn|function)\s+(\w+)")


def befehl(*args):
    return subprocess.check_output(args, timeout=60).decode("utf-8", "strict")


def git(*args):
    return befehl("git", *args)


def sha(wert):
    if not re.fullmatch("[a-f0-9]{40}", wert):
        raise ValueError("Vollständige Commit-ID erforderlich")
    if git("rev-parse", "--verify", wert + "^{commit}").strip() != wert:
        raise ValueError("Kein Commit")
    return wert


def api(pfad):
    return json.loads(befehl("gh", "api", "--hostname", "github.com", "repos/" + REPO + "/" + pfad))


def ci(nr, basis, kopf):
    daten = api("actions/workflows/kodex.yml/runs?event=pull_request&head_sha=" + kopf)
    laeufe = [r for r in daten["workflow_runs"] if r["head_sha"] == kopf
              and any(pr["number"] == nr and pr["base"]["sha"] == basis
                      and pr["head"]["sha"] == kopf for pr in r.get("pull_requests", []))]
    if not laeufe:
        return {"stand": "unbekannt"}
    lauf = max(laeufe, key=lambda r: r["id"])
    stand = lauf["conclusion"] if lauf["status"] == "completed" else lauf["status"]
    bericht = {"lauf": lauf["id"], "versuch": lauf["run_attempt"], "stand": stand}
    if stand == "failure":
        jobs = api(f"actions/runs/{lauf['id']}/attempts/{lauf['run_attempt']}/jobs?per_page=100")
        bericht["fehler"] = sorted({j["name"] for j in jobs["jobs"]
                                     if j["conclusion"] not in ("success", "skipped")})
        bericht["weitere"] = max(0, jobs["total_count"] - len(jobs["jobs"]))
    return bericht


def vergleich(basis, kopf, alt):
    start = git("merge-base", "--all", basis, kopf).splitlines()
    if len(start) != 1:
        raise ValueError("Keine eindeutige gemeinsame Basis")
    if alt and alt.get("basis") == basis and alt.get("schema") == 1:
        vorher = alt["kopf"]
        if vorher == kopf:
            return kopf, "unverändert"
        if re.fullmatch("[a-f0-9]{40}", vorher) and subprocess.run(
            ["git", "merge-base", "--is-ancestor", vorher, kopf],
            stderr=subprocess.DEVNULL, timeout=15
        ).returncode == 0 and git("merge-base", "--all", basis, vorher).splitlines() == start:
            return vorher, "Nachtrag"
    return start[0], "Erstprüfung"


def diff(von, bis, pfade=()):
    return git("--literal-pathspecs", "diff", "--no-ext-diff", "--no-textconv",
               "--no-renames", "--no-color", "-U0", von, bis, "--", *pfade)


def einstufung(pfade, text):
    # Auch entfernte Zeilen und die gesamte PR vor einem Nachtrag betrachten.
    treffer = sorted({m[0].lower() for m in KRITISCH.finditer(text + "\n" + "\n".join(pfade))})
    if treffer:
        return "Einzelprüfung / Opus", treffer
    if pfade and all(p.endswith((".md", ".css")) or p.startswith("kodex/aenderungen/")
                     for p in pfade):
        return "Sammelprüfung möglich", []
    return "Einzelprüfung / Einstufung offen", []


def aufrufer(kopf, name):
    if not re.fullmatch(r"[a-zA-Z_]\w*", name):
        raise ValueError("Ungültiger Funktionsname")
    treffer = subprocess.run(
        ["git", "grep", "-n", "-I", "-w", "-F", "-e", name, kopf, "--", "crates"],
        capture_output=True, timeout=30
    )
    if treffer.returncode not in (0, 1):
        raise ValueError("Verweissuche fehlgeschlagen")
    zeilen = treffer.stdout.decode().splitlines()
    return [z[len(kopf)+1:][:200] for z in zeilen[:12]], max(0, len(zeilen)-12)


def paket(nr, basis, kopf, alt, pruefung):
    von, art = vergleich(basis, kopf, alt)
    start = git("merge-base", basis, kopf).strip()
    pfade = git("diff", "--no-renames", "--name-only", "-z", start, kopf, "--").split("\0")[:-1]
    gesamt = diff(start, kopf)
    risiko, gruende = einstufung(pfade, gesamt)
    delta = gesamt if start == von else diff(von, kopf)
    namen = sorted({m[1] for z in delta.splitlines() if z.startswith(("@@", "+", "-"))
                    for m in FUNKTION.finditer(z)})
    dateien = git("diff", "--no-renames", "--numstat", "-z", von, kopf, "--").split("\0")[:-1]
    return {"pr": nr, "basis": basis, "kopf": kopf, "von": von, "umfang": art,
            "risiko": risiko, "hinweise": gruende, "ci": pruefung,
            "dateien": dateien[:30], "weitere_dateien": max(0, len(dateien)-30),
            "funktionen": namen[:25], "weitere_funktionen": max(0, len(namen)-25)}


def kurz(p):
    return (f"#{p['pr']} {p['kopf'][:10]} auf {p['basis'][:10]} · {p['umfang']} · "
            f"{p['risiko']} · Kodex {p['ci']['stand']} · keine Freigabe")


def speichern(datei, p):
    datei.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", dir=datei.parent, delete=False,
                                     encoding="utf-8") as f:
        json.dump(dict(schema=1, **{k: p[k] for k in ("pr", "basis", "kopf", "ci")}), f)
    Path(f.name).replace(datei)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pr", type=int)
    parser.add_argument("--lokal", nargs=2, metavar=("BASIS", "KOPF"))
    modus = parser.add_mutually_exclusive_group()
    modus.add_argument("--forum", action="store_true")
    modus.add_argument("--geprueft", nargs=2, metavar=("BASIS", "KOPF"))
    modus.add_argument("--diff", nargs="*", metavar="PFAD")
    modus.add_argument("--verweise")
    args = parser.parse_args()
    if git("rev-parse", "--show-prefix").strip():
        parser.error("Bitte im Projektstamm starten")
    if args.pr < 1:
        parser.error("Ungültige PR-Nummer")
    datei = Path.home() / ".depotschlopf-pruefung" / f"{args.pr}.json"
    alt = json.loads(datei.read_text(encoding="utf-8")) if datei.exists() else None
    if alt and alt["pr"] != args.pr:
        raise ValueError("Falsches Prüfregister")
    if args.lokal:
        basis, kopf = map(sha, args.lokal)
        stand = {"stand": "unbekannt"}
    else:
        pr = api(f"pulls/{args.pr}")
        basis, kopf = sha(pr["base"]["sha"]), sha(pr["head"]["sha"])
        try:
            stand = ci(args.pr, basis, kopf)
        except (OSError, subprocess.SubprocessError, KeyError, ValueError):
            stand = {"stand": "unbekannt"}
    p = paket(args.pr, basis, kopf, alt, stand)
    if args.geprueft:
        if [basis, kopf] != args.geprueft:
            parser.error("Stand geändert, nichts gespeichert")
        speichern(datei, p)
        print("Prüfstand lokal vermerkt. Keine Freigabe.")
    elif args.forum:
        if p["umfang"] != "unverändert" or alt["ci"] != stand:
            print(kurz(p))
    elif args.diff is not None:
        sys.stdout.write(diff(p["von"], kopf, args.diff))
    elif args.verweise:
        print(json.dumps(aufrufer(kopf, args.verweise), ensure_ascii=False))
    else:
        print(json.dumps(p, ensure_ascii=False, separators=(",", ":")))


if __name__ == "__main__":
    main()
