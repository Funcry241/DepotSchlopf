"""Gegenprobe nur für isolierte Prüfmaschinen, niemals im Benutzerbetrieb starten."""
import argparse
import contextlib
from datetime import datetime
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile

from kodex_teile import nur_teillauf, ohne_teilauftrag

ALT = "b40490952c6ad49db7cac18f56c27b97adcbcdb4"


def phasen(zeilen, neu):
    """Git-Zeitmarken des Alt-Updaters. Die inneren Cargo-Aufrufe erben die Spur nicht."""
    baum = ["rev-parse", "--verify", neu + "^{tree}"]
    reset = ["reset", "-q"]
    offen = {}
    aufrufe = []
    for zeile in zeilen:
        eintrag = json.loads(zeile)
        sid = eintrag["sid"]
        if "/" in sid:  # Git-Unterprozesse, etwa beim Holen des Updates
            continue
        if eintrag["event"] == "start":
            # Der Alt-Updater ruft git -C <Ordner> <Befehl> auf.
            if eintrag["argv"][1:2] != ["-C"]:
                continue
            args = eintrag["argv"][3:]
            if args in (baum, reset) or args[:2] == ["cat-file", "blob"]:
                offen[sid] = (args, eintrag["time"])
        elif eintrag["event"] == "exit" and sid in offen:
            args, start = offen.pop(sid)
            if eintrag["code"] != 0:
                raise ValueError
            von, bis = (datetime.strptime(t, "%Y-%m-%dT%H:%M:%S.%fZ")
                        for t in (start, eintrag["time"]))
            if bis < von or (aufrufe and von < aufrufe[-1][2]):
                raise ValueError
            aufrufe.append((args, von, bis))

    # b404909 liest dieselben Blobs beim Kopieren und bei beiden Nachvergleichen.
    # Zwischen den Durchgängen liegen Gate bzw. Datenprobe samt Vor- und Nacharbeit.
    befehle = [args for args, _, _ in aufrufe]
    trennung = befehle.index(reset)
    blobs = befehle[1:trennung]
    if (offen or not blobs or any(len(b) != 3 or b[:2] != ["cat-file", "blob"] for b in blobs)
            or befehle != [baum] + blobs + [reset] + blobs * 2):
        raise ValueError
    vergleiche = aufrufe[trennung + 1:]
    erster, zweiter = vergleiche[:len(blobs)], vergleiche[len(blobs):]
    grenzen = [aufrufe[0][1], aufrufe[trennung][2], erster[0][1], erster[-1][2],
               zweiter[0][1], zweiter[-1][2]]
    namen = ["Kopie", "Inneres Gate inkl. Nebenzeiten", "Nachvergleich nach Gate",
             "Datenprobe inkl. Nebenzeiten", "Nachvergleich nach Datenprobe"]
    return "\n".join(
        f"[Gegenprobe] {name} | {von.isoformat(timespec='milliseconds')}Z bis "
        f"{bis.isoformat(timespec='milliseconds')}Z | {(bis - von).total_seconds():.3f} s"
        for name, von, bis in zip(namen, grenzen, grenzen[1:])
    )


@contextlib.contextmanager
def phasenmessung(env, protokoll, neu):
    # Nur die optionale Diagnose abfangen. Der Prüfaufruf selbst bleibt außerhalb
    # aller except-Blöcke, Abbrüche wie KeyboardInterrupt bleiben sichtbar.
    spur = None
    with contextlib.suppress(Exception):
        ziel = protokoll.with_name("git-zeiten.jsonl")
        env["GIT_TRACE2_EVENT"] = ziel.resolve().as_posix()
        spur = ziel
    try:
        yield
    finally:
        bericht = "[Gegenprobe] Phasenmessung nicht verfügbar."
        if spur is not None:
            try:
                with spur.open(encoding="utf-8") as datei:
                    bericht = phasen(datei, neu)
            except Exception:
                # Keine Rohdaten oder Fehlermeldungen aus der Git-Spur veröffentlichen.
                pass
            finally:
                with contextlib.suppress(Exception):
                    spur.unlink(missing_ok=True)
        with contextlib.suppress(Exception):
            with protokoll.open("a", encoding="utf-8") as log:
                print(bericht, file=log)
        with contextlib.suppress(Exception):
            print(bericht, flush=True)


def innen(text):
    """Nur strukturierte Zeitangaben ausgeben. Parallele Einzelzeiten überlappen."""
    def einmal(muster):
        treffer = re.findall(r"^\[Kodex\] " + muster + "$", text, re.MULTILINE)
        if len(treffer) != 1:
            raise ValueError
        return treffer[0]

    def cargo(befehl):
        return int(einmal("cargo " + re.escape(befehl) + r" · Dauer: ([0-9]{1,9}) ms"))

    fmt = cargo("fmt --all --check")
    clippy = cargo("clippy --workspace --all-targets -- -D warnings")
    tests = cargo("test --workspace --no-fail-fast")
    docs = int(einmal(r"Testprogramm Doc-tests · Exit 0 · ([0-9]{1,9}) ms"))
    messung = einmal(r"Vollmessung Bau ([0-9]{1,9}) ms Programme ([0-9]{1,9}) ms "
                     r"Vorzeiten ([0-9]{1,5})/([0-9]{1,5}) gespeichert (true|false)")
    bau, lauf, bekannt, anzahl = map(int, messung[:4])
    gespeichert = "ja" if messung[4] == "true" else "nein"
    programme = re.findall(
        r"^\[Kodex\] Testprogramm (crates/[a-zA-Z0-9_/-]{1,160}\.rs) · Exit 0 · ([0-9]{1,9}) ms$",
        text, re.MULTILINE)
    zeiten = {name: int(ms) for name, ms in programme}
    rest = tests - bau - lauf - docs
    if (not anzahl or len(zeiten) != anzahl or len(programme) != anzahl or bekannt > anzahl
            or rest < 0 or max(zeiten.values()) > lauf):
        raise ValueError
    top = sorted(zeiten, key=zeiten.get, reverse=True)[:5]
    return "\n".join([
        f"[Gegenprobe] fmt {fmt} ms | Clippy {clippy} ms | cargo test {tests} ms "
        f"| zusammen {fmt + clippy + tests} ms",
        f"[Gegenprobe] In cargo test: Bau inkl. Start {bau} ms | Programme parallel {lauf} ms "
        f"| Doc-tests {docs} ms | Rest {rest} ms",
        f"[Gegenprobe] Vorzeiten {bekannt}/{anzahl} | neue Zeiten gespeichert: {gespeichert}",
        "[Gegenprobe] Längste Programme (überlappend): "
        + ", ".join(f"{name} {zeiten[name]} ms" for name in top),
    ])


def lauf(args, cwd, protokoll, env=None):
    with protokoll.open("a", encoding="utf-8") as log:
        ergebnis = subprocess.run(args, cwd=cwd, env=env, stdout=log,
                                  stderr=subprocess.STDOUT, timeout=1800, check=False)
    if ergebnis.returncode:
        zeilen = protokoll.read_text(encoding="utf-8", errors="replace").splitlines()
        raise RuntimeError(f"Prüfbefehl fehlgeschlagen: {args[0]}\n" + "\n".join(zeilen[-100:]))


def git(args, cwd, env):
    return subprocess.check_output(["git", *args], cwd=cwd, env=env,
                                   stderr=subprocess.STDOUT, text=True).strip()


def sperren(datei):
    datei.seek(0)
    if os.name == "nt":
        import msvcrt
        msvcrt.locking(datei.fileno(), msvcrt.LK_NBLCK, 1)
    else:
        import fcntl
        fcntl.flock(datei.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)


def entsperren(datei):
    datei.seek(0)
    if os.name == "nt":
        import msvcrt
        msvcrt.locking(datei.fileno(), msvcrt.LK_UNLCK, 1)
    else:
        import fcntl
        fcntl.flock(datei.fileno(), fcntl.LOCK_UN)


@contextlib.contextmanager
def laufender_dienst():
    # Nicht übernehmen oder löschen, falls hier bereits ein echter Wächter läuft.
    pfad = Path(tempfile.gettempdir()) / "depotschlopf-waechter-47410.lock"
    with pfad.open("a+b") as sperre:
        sperren(sperre)
        try:
            with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as port:
                port.bind(("127.0.0.1", 47410))
                port.listen(1)
                yield pfad
        finally:
            entsperren(sperre)


def pruefe(wurzel, arbeit, alt_bau, cache_treffer):
    # Die Gegenprobe ist eine Vollprüfung und nimmt nie einen Testteil an.
    env = {k: v for k, v in ohne_teilauftrag(os.environ).items() if not k.upper().startswith("GIT_")}
    env.update(GIT_CONFIG_GLOBAL="NUL" if os.name == "nt" else "/dev/null",
               GIT_CONFIG_NOSYSTEM="1", GIT_ALLOW_PROTOCOL="file")
    protokoll = arbeit / "gegenprobe.log"
    neu = git(["rev-parse", "HEAD"], wurzel, env)
    print(f"[Gegenprobe] Installierter Alt-Commit: {ALT}", flush=True)
    altquelle, ursprung, projekt = (arbeit / p for p in ("alt", "ursprung.git", "projekt"))
    altprogramm = alt_bau / "debug" / ("depotschlopf.exe" if os.name == "nt" else "depotschlopf")
    if cache_treffer:
        if not altprogramm.is_file():
            raise RuntimeError("Im Cache fehlt das Programm des alten Updaters.")
        print("[Gegenprobe] Verwende den bereits gebauten alten Updater.", flush=True)
    else:
        git(["clone", "--local", "--no-hardlinks", "--no-checkout", str(wurzel), str(altquelle)], arbeit, env)
        git(["checkout", "--detach", ALT], altquelle, env)
        bau_env = dict(env, CARGO_TARGET_DIR=str(alt_bau))
        print("[Gegenprobe] Baue den installierten alten Updater.", flush=True)
        lauf(["cargo", "build", "--locked", "-p", "depot_lauf"], altquelle, protokoll, bau_env)
    git(["clone", "--bare", "--local", "--no-hardlinks", str(wurzel), str(ursprung)], arbeit, env)
    git(["update-ref", "refs/heads/main", neu], ursprung, env)
    git(["clone", "--local", "--no-hardlinks", "--branch", "main", str(ursprung), str(projekt)], arbeit, env)
    git(["reset", "--hard", ALT], projekt, env)
    daten = projekt / "daten"
    daten.mkdir(exist_ok=True)
    beleg = daten / "gegenprobe.txt"
    beleg.write_bytes(b"Papierdaten unveraendert\n")

    # Die alte Gate-Umgebung übernimmt XDG_CONFIG_HOME, entfernt aber GIT_CONFIG_*.
    # So wäre im inneren Testlauf wieder die störende persönliche Git-Config sichtbar.
    xdg = arbeit / "nutzer"
    (xdg / "git").mkdir(parents=True)
    (xdg / "git/config").write_text('[protocol "file"]\nallow = never\n', encoding="utf-8")
    update_env = dict(ohne_teilauftrag(os.environ), XDG_CONFIG_HOME=str(xdg))
    for k in list(update_env):
        if k.upper().startswith("GIT_"):
            del update_env[k]
    # Nur der äußere lokale Ersatz für GitHub darf die lokale Quelle abrufen.
    update_env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow",
                      GIT_CONFIG_VALUE_0="always")
    print("[Gegenprobe] Halte Dienst-Port und Wächtersperre während des alten Updates.", flush=True)
    with phasenmessung(update_env, protokoll, neu), laufender_dienst() as pfad:
        lauf([str(altprogramm), "update", neu], projekt, protokoll, update_env)
        with pfad.open("r+b") as zweite:
            try:
                sperren(zweite)
            except (OSError, BlockingIOError):
                pass
            else:
                entsperren(zweite)
                raise RuntimeError("Bestehende Wächtersperre wurde verloren.")
    text = protokoll.read_text(encoding="utf-8", errors="replace")
    # Diagnose bleibt vom Prüfergebnis getrennt. Keine Rohdaten ins Jobprotokoll.
    with contextlib.suppress(Exception):
        try:
            bericht = innen(text)
        except Exception:
            bericht = "[Gegenprobe] Innere Zeitmessung nicht verfügbar."
        print(bericht, flush=True)
    if nur_teillauf(text):
        raise RuntimeError("Der alte Updater hat nur einen Testteil statt des ganzen Gates geprüft.")
    if "[Kodex] Gate offen." not in text or "Tests laufen mit eigenen temporären Dateien" not in text:
        raise RuntimeError("Der alte Updater hat das neue isolierte Gate nicht vollständig durchlaufen.")
    if git(["rev-parse", "HEAD"], projekt, env) != neu:
        raise RuntimeError("Der geprüfte Stand wurde nicht eingespielt.")
    if not (daten / "update_offen.txt").is_file() or beleg.read_bytes() != b"Papierdaten unveraendert\n":
        raise RuntimeError("Update-Nachweis fehlt oder Papierdaten wurden verändert.")
    print("[Gegenprobe] Alter Updater erfolgreich: Dienst-Port und Sperre blieben belegt; Daten blieben unverändert.", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--isolierte-pruefmaschine", action="store_true")
    parser.add_argument("--arbeit", type=Path,
                        help="Neuer leerer Arbeitsordner; bleibt für die Diagnose erhalten.")
    parser.add_argument("--alt-commit", action="store_true", help="Commit des alten Updaters ausgeben")
    parser.add_argument("--alt-bau", type=Path, help="Bauordner des alten Updaters")
    parser.add_argument("--cache-treffer", action="store_true", help="Das vorhandene alte Programm verwenden")
    args = parser.parse_args()
    if args.alt_commit:
        print(ALT)
    else:
        if not args.isolierte_pruefmaschine or args.arbeit is None:
            parser.error("--isolierte-pruefmaschine und --arbeit sind für die Gegenprobe erforderlich")
        if args.cache_treffer and args.alt_bau is None:
            parser.error("--cache-treffer benötigt --alt-bau")
        arbeit = args.arbeit.resolve()
        alt_bau = args.alt_bau.resolve() if args.alt_bau is not None else arbeit / "bau-alt"
        arbeit.mkdir(parents=True, exist_ok=False)
        pruefe(Path.cwd().resolve(), arbeit, alt_bau, args.cache_treffer)
