# Versand mit Blood prüfen

Das Modell prüft zwei erfundene Kaufaufträge. Mit dem folgenden Befehl laufen
erst die Blood-Tests und dann neun bestehende Rust-Tests im selben Projektstand.
Der normale Start, Cargo und die GitHub-Prüfung rufen Blood nie auf.

## Ausführen

Im Projektstamm mit Python ab 3.10, der Rust-Version aus
[rust-toolchain.toml](../../../rust-toolchain.toml) und [Blood 0.0.26](https://github.com/anomalyco/blood/releases/tag/v0.0.26)
im Suchpfad ausführen. Für Windows das passende Archiv samt `std-store`
entpacken. Die Modellprüfung läuft in der Blood-VM.

```text
python -B docs/entwicklung/blood/pruefen.py
```

Der Befehl erwartet bereits vorhandene Abhängigkeiten. Bei einer frischen
Installation einmal im Projektstamm `cargo fetch --locked` und in
`docs/entwicklung/blood` den Befehl `blood pkg fetch` für das festgelegte
Testpaket `verify` ausführen. Die Versionsbindung steht in [package.lock](package.lock).
Für das Modell allein genügt im Paketordner `blood test --frozen --engine vm`.

Blood hat keine freigegebenen Systemzugriffe. Die Rust-Tests arbeiten mit
temporären Journalen und lokalen Testbrokern. Sie brauchen weder ein Depot
noch ein laufendes Gateway. Fehlende oder übersprungene Pflichtfälle lassen
den gemeinsamen Lauf scheitern.

## Was wird geprüft?

| Regel | Beispiel im [Modell](versand_tests.blood) | Gegenprobe in Rust |
|---|---|---|
| Höchstens eine Übergabe je Kennung | Nach endgültiger Ablehnung darf B beginnen. A bleibt verbraucht. | [Zustandswechsel und zweiter Versand](../../../crates/depot_journal/tests/konto.rs) |
| Kein Versand bei Halt | Not-Halt zwischen Absicht und Übergabe. Nach verlorener Antwort bleibt der Halt auch nach einem Beleg bestehen. | [Sperren vor Übergabe und nach Abbruch](../../../crates/depot_auftrag/tests/echt/mod.rs) |
| Keine Ersatzorder bei offenem Status | Absturz direkt nach dem Journaleintrag. Weder ein Neustart noch ein leerer Abruf gibt A oder B frei. | [Neustart ohne Brokerbeleg](../../../crates/depot_journal/tests/konto.rs) und [Teilfüllung mit Reststorno](../../../crates/depot_auftrag/tests/echt/auftragslauf/generalprobe.rs) |
| Kaufbudget und frische Deckung | Von 100.000 Cent bleiben nach 3.000 Cent Puffer und 218 Cent Höchstgebühr 96.782 Cent für einen Kauf. Ein Cent mehr sperrt ihn. | [Kaufgrenze](../../../crates/depot_regelwerk/src/lib.rs) und [abgerechnetes Geld](../../../crates/depot_journal/src/konto.rs) |

Für A und B setzt der Test 48.282 und 48.283 Cent an. Beide passen einzeln.
Nach einem belegten Kauf von A bleiben bei voller Gebühr 51.500 Cent.
B bräuchte mit Gebühr und Puffer 51.501 Cent. So fällt auch eine vergessene
Gebühr auf. Die Zahlen sind Testdaten für das 1.000-Euro-Profil.

## Aussagegrenze

`verify` untersucht alle 80 erreichbaren Zustände und 127 zustandsändernden
Übergänge dieses Modells. Abgewiesene Schritte ohne Änderung zählen nicht mit.
Neun gezielt fehlerhafte Varianten müssen jeweils mit dem erwarteten Verstoß
und einer Schrittfolge scheitern. Bei einem geänderten Modell zuerst die
erreichbaren Abläufe prüfen, bevor die Zählwerte angepasst werden.

Das Modell fasst offene Brokerzustände zusammen und setzt einen seriellen
Versand, vollständige Abschlussbelege und bereits bereinigte Geldbeträge
voraus. Es kennt keine manuelle Wiederfreigabe. Teilfüllungen, echte Zeit,
Netzprotokoll und parallele Prozesse bildet es nicht einzeln ab. Die Rust-Tests
prüfen ausgewählte Abläufe separat. Es gibt keinen Beweis für alle Rust-Pfade
und keine Handelsfreigabe. Einen neuen Gegenfall zuerst mit einem synthetischen
Rust-Test am betroffenen Pfad nachvollziehen.
