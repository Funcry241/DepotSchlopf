"""Zählt die Teilberichte der aufgeteilten Kodex-Tests nach.

Jeder Teil listet alle Fälle selbst. Der Sammeljob prüft, dass alle Teile dieselben
Programme und Listen sahen und jeder Fall genau einmal ausgeführt wurde.
"""
import hashlib
import sys
from pathlib import Path


TEILVARIABLEN = ("DEPOT_KODEX_TEIL", "DEPOT_KODEX_TEILBERICHT")


def ohne_teilauftrag(env):
    """Vollprüfungen wie die Update-Gegenprobe laufen nie als einzelner Teil."""
    return {k: v for k, v in env.items() if k.upper() not in TEILVARIABLEN}


def nur_teillauf(protokoll):
    """Ein Teil meldet sich im Protokoll; dann ist der Lauf keine Vollprüfung."""
    return "[Kodex] Teil " in protokoll or "· im ersten Teil" in protokoll


def lies(text):
    zeilen = text.splitlines()
    if not zeilen or not zeilen[0].startswith("T\t"):
        raise ValueError("Teilbericht ohne Kopfzeile")
    nummer, von = (int(x) for x in zeilen[0][2:].split("/"))
    listen, faelle = {}, []
    for zeile in zeilen[1:]:
        teile = zeile.split("\t")
        if teile[0] == "N" and len(teile) == 4:
            if teile[1] in listen:
                raise ValueError(f"Programm doppelt im Teilbericht: {teile[1]}")
            listen[teile[1]] = (int(teile[2]), teile[3])
        elif teile[0] == "A" and len(teile) == 3:
            if teile[1] not in listen:
                raise ValueError(f"Fall ohne Programmzeile: {teile[1]}")
            faelle.append((teile[1], teile[2]))
        else:
            raise ValueError(f"Unbekannte Zeile im Teilbericht: {zeile!r}")
    return nummer, von, listen, faelle


def pruefe(berichte, von):
    """berichte: Texte aller Teile. Gibt die Zahl der Fälle zurück."""
    gelesen = [lies(t) for t in berichte]
    nummern = sorted(n for n, _, _, _ in gelesen)
    if nummern != list(range(1, von + 1)) or any(v != von for _, v, _, _ in gelesen):
        raise ValueError(f"Teile {nummern} statt 1 bis {von}")
    listen = gelesen[0][2]
    if not listen:
        raise ValueError("Keine Testprogramme")
    if any(l != listen for _, _, l, _ in gelesen):
        raise ValueError("Teile sahen unterschiedliche Programme oder Testlisten")
    je_programm = {p: [] for p in listen}
    for _, _, _, faelle in gelesen:
        for programm, fall in faelle:
            je_programm[programm].append(fall)
    for programm, (anzahl, abdruck) in listen.items():
        faelle = sorted(je_programm[programm])
        if len(faelle) != len(set(faelle)):
            raise ValueError(f"Fall mehrfach ausgeführt in {programm}")
        if len(faelle) != anzahl:
            raise ValueError(f"{programm}: {len(faelle)} von {anzahl} Fällen ausgeführt")
        if hashlib.sha256("\n".join(faelle).encode()).hexdigest() != abdruck:
            raise ValueError(f"{programm}: ausgeführte Fälle passen nicht zur Testliste")
    return sum(a for a, _ in listen.values())


def main():
    ordner, von = Path(sys.argv[1]), int(sys.argv[2])
    berichte = [p.read_text(encoding="utf-8") for p in sorted(ordner.rglob("kodex-teil.txt"))]
    try:
        faelle = pruefe(berichte, von)
    except ValueError as fehler:
        print(f"[Kodex] Nachzählung fehlgeschlagen: {fehler}")
        return 1
    print(f"[Kodex] Nachzählung: {faelle} Testfälle in {von} Teilen, jeder genau einmal.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
