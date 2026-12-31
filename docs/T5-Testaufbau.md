# T5 · Testaufbau von depot_sim

**Verwerfen.** Für den gesamten PR ist keine Minute Gewinn belegt. Der Zweig enthält nur die Auswertung.

## Fertige Läufe

T1 (30f082eb07af2d7336f39ce13dd7baba31f1c79f, Forum #2743) zählt 20 Kodex-PR-Läufe vor #930. Die zwölf grünen dauerten im Median 18 min 13 s. Unter den 13 regulären Abschlüssen endete Windows-Teil 4 keinmal zuletzt. Bei unveränderten übrigen Jobs und Startzeiten spart allein ein früheres Ende dieses Teils dort 0 s. Das gilt nur für den direkten Effekt. Das innere Gate des Windows-Updates und die Rechnerbelegung sind separat zu betrachten.

Gitmaus ordnete beide Programme in #2716 Teil 4 zu (Mediane 165 und 68 s aus sechs Läufen). Die Zuordnung ist keine Einzelmessung aller 20 Läufe. Für das innere Gate gibt es keinen gemessenen Vorher-nachher-Wert. Die Zeiten paralleler Programme lassen sich nicht zum PR-Gewinn addieren.

## Lokale Gegenprobe

Basis 48771ed2185f149f81fc11aa914175d3155ffe33. Linux, Rust 1.98.0, Testprofil, isolierte Kopie mit depot_sim und seinen vier internen Abhängigkeiten. Alle aufgelösten Pakete stimmen in Name, Version und Prüfsumme mit Cargo.lock überein. Beide Programme einzeln mit `--test-threads=1`. Die 220 Abstimmungsfolgen laufen intern unter Linux mit vier Arbeitern, unter Windows mit einem.

- A entspricht dem unveränderten Testcode.
- B hält in `invarianten::pruefe` Universum und Starttöpfe einmal pro Prozess in einer OnceLock. Die Kursvorlage existiert bereits in A. Jede Folge erhält weiterhin ihr eigenes Journal und Konto.
- B erzeugt in `papiertag` die Verlaufsdaten einmal für die vollständigen 21 Kurse und einmal für die 20 Kurse ohne den ältesten. Je zwei Tests verwenden die vorhandene Vorlage mit separaten Dateien, sync_all, Wiederöffnen und Standvergleich. Die abweichende Dreitageslücke bleibt separat. Das spart 41 wiederholte Kursbuchungen im Aufbau. Alle Prüfungen und die produktiven Schreibpfade bleiben gleich.

| Programm | A in s | B in s | Median A → B |
|---|---|---|---|
| invarianten | 13,49 / 13,65 / 13,45 | 15,96 / 12,69 / 11,51 | 13,49 → 12,69 s |
| papiertag | 6,29 / 4,61 / 4,96 | 5,67 / 5,18 / 4,85 | 4,96 → 5,18 s |

Die ersten A- und B-Durchgänge überlappten teilweise mit Build bzw. anderem Durchgang. Danach liefen B, A, A, B nacheinander. Die Schwankungen erlauben keine belastbare Hochrechnung auf Windows. Separat mit Prozessstart gemessen lagen die vier Verlaufstests zusammen bei 23,8 → 17,7 ms (je fünf Durchgänge, Median), die Abstimmungsprobe bei 3,298 → 3,154 s (je zwei Durchgänge).

Beide Testlisten waren identisch. Je Durchgang bestanden 6 + 114 reguläre Tests. Die bereits als ignoriert markierte P7-Hilfsprobe lief zusätzlich einmal je Variante in einem eigenen Verzeichnis erfolgreich. Alle drei erzeugten Dateien waren bytegleich. Kein neuer GitHub-Lauf, kein PR. Der PR-Median von 18 min 13 s bleibt der Ausgangswert. Ein Nachherwert für GitHub fehlt.
