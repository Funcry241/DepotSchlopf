# T4 · Gemeinsamer Windows-Bau im PR

**Vier parallele Teile beibehalten.** Im lokalen Modell spart ein gemeinsamer Bau in Teil 1 durchschnittlich 36,5 s pro PR (18:45,3 → 18:08,8), bei sofortiger Übergabe. Der Median der paarweisen Gewinne ist 0 s. Nur zwei von zwölf PRs gewinnen mindestens 60 s, zwei werden langsamer. Selbst wenn man im Nachhinein immer den frühesten Bau wählen könnte, wären es im Mittel 51,2 s und drei Treffer. Damit verfehlt die Idee die Minutengrenze.

## Grundlage vom 31.12.2026

Zwölf grüne Kodex-PR-Läufe aus T1 (Forum #2743, Commit 30f082eb07af2d7336f39ce13dd7baba31f1c79f). In jedem Lauf nennen alle vier Windows-Gates jeweils 13 übereinstimmende depot_-Pakete in Compiling-Zeilen und 84 Testprogramme. Das belegt wiederholte Arbeit, keine Bytegleichheit. Der erste Cargo-Testbau dauert 84–305 s (Median 195,5 s), der erste Cache umfasst im Median 3528 MB. Die vier Bauzeiten überlappen. Formatierung und Clippy bleiben in Teil 1, jeder Teil behält seine eigenen Prüfungen.

## Nachrechnung aus den Joblogs

Cargo-Ausgaben werden gesammelt ausgegeben. Deshalb schätzen wir die Baugrenze R pro Teil durch den Zeitstempel von Running depotschlopf.exe alles plus die von Cargo gemeldete Dauer des ersten Finished test profile. Alle übrigen Zeiten einschließlich Clippy bleiben im Rest des jeweiligen Jobs. Das ist eine Näherung. E ist die letzte Logzeit. O ist das späteste Ende der übrigen parallelen Gates und Update-Jobs. Die Schlussphase bleibt konstant.

Für Bau in Teil 1 verschiebt sich jedes Ende um R1 − Ri, für die optimistische Gegenprobe um min(R) − Ri. Frühestens ab eigenem Jobstart, in diesen Daten liegt selbst die früheste Baugrenze nach allen vier Starts. Die Differenz zwischen bisherigem und neuem Maximum über die vier Enden und O ist der PR-Gewinn. Alle Zeiten in Sekunden, R relativ zu R1, Enden relativ zum bisherigen Maximum. Positive Werte bedeuten Zeitgewinn. Gerundet erst nach der Rechnung.

| Lauf | PR | R1 / R2 / R3 / R4 | E1 / E2 / E3 / E4 / O | Gewinn Teil 1 | Gewinn frühester |
|---|---:|---|---|---:|---:|
| 53026874629 | 1362 | 0.0 / 269.2 / 386.1 / 254.5 | -563.9 / -238.1 / 0.0 / -191.9 / -609.0 | 386.1 | 386.1 |
| 53026780598 | 912 | 0.0 / -29.0 / -179.1 / 93.0 | -215.2 / -275.0 / -237.4 / -49.1 / 0.0 | 0.0 | 0.0 |
| 53024933563 | 1425 | 0.0 / 76.8 / -0.6 / 26.5 | -679.5 / -637.4 / -520.0 / -589.7 / 0.0 | 0.0 | 0.0 |
| 53022625139 | 908 | 0.0 / -154.0 / -90.7 / -142.1 | -67.8 / -290.0 / 0.0 / -166.8 / -249.7 | -90.7 | 63.3 |
| 53022362076 | 648 | 0.0 / 26.8 / -22.7 / -10.8 | -101.8 / -61.3 / 0.0 / -97.2 / -71.6 | -22.7 | 0.0 |
| 53022201580 | 768 | 0.0 / 77.3 / 98.0 / 104.9 | -293.0 / -220.1 / 0.0 / -173.0 / -311.1 | 98.0 | 98.0 |
| 53019616488 | 844 | 0.0 / -48.9 / 103.6 / 56.3 | -223.2 / -381.2 / 0.0 / -177.1 / -38.9 | 38.9 | 38.9 |
| 53016007912 | 1274 | 0.0 / 129.9 / 116.6 / -181.3 | -349.1 / -321.6 / -170.9 / -523.0 / 0.0 | 0.0 | 0.0 |
| 53014957229 | 1438 | 0.0 / -76.5 / 58.3 / -12.0 | -556.2 / -650.6 / -367.3 / -476.8 / 0.0 | 0.0 | 0.0 |
| 53014883835 | 1717 | 0.0 / -158.7 / -185.5 / 3.8 | -1007.3 / -1226.2 / -1155.2 / -905.6 / 0.0 | 0.0 | 0.0 |
| 53014829193 | 741 | 0.0 / 66.7 / 16.2 / 9.2 | -162.2 / 0.0 / -56.8 / -70.6 / -28.2 | 28.2 | 28.2 |
| 53013869123 | 1466 | 0.0 / 22.2 / 4.1 / 28.9 | -791.0 / -797.1 / -667.4 / -689.4 / 0.0 | 0.0 | 0.0 |

Die Mediane der PR-Dauern selbst liegen bei 18:13 und modelliert 16:27,3. Dieser Unterschied entsteht durch die geänderte Rangfolge und ist kein typischer Gewinn je PR.

Der größte Gewinn hängt an Lauf 53026874629, in dem Teil 1 fast drei Minuten früher startete. Bei sechs Läufen begrenzt ein anderer Job die Dauer bereits heute. Mit beispielhaft 60 s Übergabezeit an die drei Empfänger sinkt der mittlere Gewinn auf 14,6 s. Das ist eine Sensitivitätsrechnung, keine gemessene Übertragungszeit.

Die Stichprobe liegt vor #930. Andere Warteschlangen, weniger Konkurrenz um Rechner sowie Verpackung, Prüfung und Übertragung der Artefakte können das Ergebnis ändern. Kein neuer GitHub-Lauf, keine Änderung an Tests, Cache oder Schutzregeln.
