"""Führt das Blood-Modell und ausgewählte synthetische Rust-Gegenproben aus."""

import json
import os
from pathlib import Path
import subprocess
import sys

PAKET = Path(__file__).resolve().parent
PROJEKT = PAKET.parents[2]
BLOOD = {
    "depot.Alle erreichbaren Versandfolgen",
    "depot.Jede gelockerte Regel faellt auf",
    "depot.Grenze mit Gebuehr und Puffer in Cent",
    "depot.Nach belegter Ablehnung kann B senden",
}

# Die Namen sind absichtlich vollständig. Cargo akzeptiert auch null Treffer.
RUST = {
    ("depot_auftrag", "--test", "loopback"): (
        "echt::signierter_versuch_sendet_einmal_an_loopback_und_verriegelt_nach_abbruch",
        "echt::stopp_nach_deckung_und_vor_uebergabe_verhindert_jeden_sendeaufruf",
        "echt::zweiter_abruf_mit_fuenfzig_euro_weniger_stoppt_kauf",
        "echt::auftragslauf::generalprobe::erstkauf_abbruch_neustart_teilfuellung_und_reststorno",
    ),
    ("depot_journal", "--test", "konto"): (
        "zweiter_versand_in_der_datei_ist_halt",
        "echtversand_reserviert_atomar_und_sperrt_nach_neustart_ohne_brokerbeleg",
        "zustandsmaschine_laesst_nur_erlaubte_schritte_zu",
    ),
    ("depot_journal", "--lib"): (
        "konto::brokerdeckung_tests::brokerdeckung_rechnet_nur_abgerechnetes_geld_und_vorhandene_stueck",
    ),
    ("depot_regelwerk", "--lib"): (
        "echt_nur_etf_mit_puffer_aktien_bleiben_im_papier",
    ),
}


def pruefen():
    umgebung = dict(
        os.environ, BLOOD_OFFLINE="1", BLOOD_NO_VERDICT_CACHE="1", RUSTUP_AUTO_INSTALL="0"
    )
    for schritt in ("check", "lint"):
        subprocess.run(["blood", schritt, "--frozen"], cwd=PAKET, env=umgebung, check=True)
    lauf = subprocess.run(
        ["blood", "test", "--frozen", "--engine", "vm", "--json"],
        cwd=PAKET, env=umgebung, stdout=subprocess.PIPE,
    )
    if lauf.returncode:
        print(lauf.stdout.decode("utf-8", errors="replace"), file=sys.stderr)
        raise SystemExit("Blood fehlgeschlagen. Für die Textausgabe im Paketordner erneut testen.")
    ergebnis = json.loads(lauf.stdout)
    ausgefuehrt = {
        fall["name"] for fall in ergebnis["choices"]
        if fall["observation"]["ran"] and fall["observation"]["stop"] == "Complete"
    }
    if BLOOD - ausgefuehrt:
        raise SystemExit(f"Blood-Tests fehlen: {sorted(BLOOD - ausgefuehrt)}")
    if (not ergebnis["ok"] or ergebnis["executed"] != ergebnis["passed"]
            or ergebnis["skipped"] or ergebnis["refused"]):
        raise SystemExit("Blood hat die Modellprüfung nicht vollständig ausgeführt.")
    print(f'Blood hat {ergebnis["passed"]} Tests bestanden.', flush=True)

    for ziel, tests in RUST.items():
        lauf = subprocess.run(
            ["cargo", "test", "--locked", "--offline", "-p", *ziel,
             "--", "--exact", "--color", "never", *tests],
            cwd=PROJEKT, env=umgebung, stdout=subprocess.PIPE,
        )
        ausgabe = lauf.stdout.decode("utf-8", errors="replace")
        print(ausgabe, end="", flush=True)
        lauf.check_returncode()
        zeilen = set(ausgabe.splitlines())
        for test in tests:
            if f"test {test} ... ok" not in zeilen:
                raise SystemExit(f"Rust-Gegenprobe fehlt oder wurde übersprungen: {test}")
    print(f"{sum(map(len, RUST.values()))} Rust-Gegenproben bestanden.")


if __name__ == "__main__":
    try:
        pruefen()
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError) as fehler:
        sys.exit(f"Prüfung abgebrochen: {fehler}")
