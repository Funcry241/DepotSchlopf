# T1 · Was PR-Prüfungen aufhält

Stand 31.12.2026. Die zwölf erfolgreichen Kodex-Läufe dauerten im Median **18:13 min** (10:48–28:37). Für sechs Abbrüche lag der Median bei 6:19. Zwei Läufe waren rot. Über alle 20 ergibt sich 13:55,5. Abbrüche drücken diesen Wert.

## Rangliste nach Häufigkeit

Welcher Prüfjob endete zuletzt vor der abschließenden Auswertung? 13 Läufe erreichten einen regulären Prüfabschluss, darunter ein roter Lauf. In einem weiteren roten Lauf ging es nach dem Starttor direkt zur Schlussprüfung. Sechs Abbrüche haben keinen belastbaren letzten Prüfjob.

| Prüfjob | Zuletzt fertig | Reine Laufzeit, Median (Spanne) in s |
|---|---:|---:|
| Windows Teil 3 | 5 | 635,5 (426–814) |
| Windows-Update | 4 | 1174 (708–1348) |
| Früherer Windows-Zusatzjob | 2 | 1080 (947–1213) |
| Linux-Update | 1 | 479,5 (340–628) |
| Windows Teil 2 | 1 | 450 (371–583) |

Die Laufzeitspalte umfasst alle erfolgreichen Ausführungen des jeweiligen Jobs. Der Zusatzjob entfiel mit #920. Die Stichprobe liegt vor dem Einsatz des Compiler-Caches aus #930.

**Priorität für den nächsten Vergleich:** In den vier Läufen, in denen das reguläre Windows-Update zuletzt fertig war, betrug der Abstand zur zweitletzten parallelen Prüfung 170–907 s. Bei Windows Teil 3 waren es 39–192 s. Das sind Zeitabstände, keine gemessenen Einsparungen. Eine Änderung zählt erst ab 60 s weniger Gesamtdauer. Wartezeiten der Folgejobs können das Ergebnis ändern.

## Wartezeit und Messgrenzen

266 gestartete Jobs mit Schritten. Von der Anlage bis zum Start vergingen im Median 6 s (1–423), vom Start bis zum Ende 219,5 s (3–1348). Die jeweils längste Wartezeit pro Lauf betrug im Median 141,5 s. Das ist eine Näherung für die Rechnerwarteschlange einschließlich GitHub-Disposition. Parallele Zeiten werden nicht addiert.

Die 20 zuletzt angelegten abgeschlossenen GitHub-Actions-Läufe von Kodex für pull_request beim Abruf. Gesamt von created_at bis updated_at, einschließlich Abschlussjobs und Wiederholung. Jobdaten jeweils letzter Versuch. Damit wird ein PR-Lauf gemessen, nicht die Zeit bis zum Merge. Keine neue CI gestartet.

| Lauf | Status | Gesamt s | Max. Warten s | Letzter Prüfjob | Warten s | Dauer s |
|---|---|---:|---:|---|---:|---:|
| [53026874629](https://github.com/Funcry241/DepotSchlopf/actions/runs/53026874629) | success | 1362 | 195 | kodex-windows-gate (3) | 177 | 814 |
| [53026780598](https://github.com/Funcry241/DepotSchlopf/actions/runs/53026780598) | success | 912 | 329 | kodex-linux-update | 242 | 628 |
| [53025879181](https://github.com/Funcry241/DepotSchlopf/actions/runs/53025879181) | failure | 1237 | 97 | kodex-windows-update | 2 | 1174 |
| [53024933563](https://github.com/Funcry241/DepotSchlopf/actions/runs/53024933563) | success | 1425 | 138 | kodex-windows-update | 2 | 1210 |
| [53024444413](https://github.com/Funcry241/DepotSchlopf/actions/runs/53024444413) | cancelled | 225 | 17 | – | – | – |
| [53024239038](https://github.com/Funcry241/DepotSchlopf/actions/runs/53024239038) | cancelled | 102 | 18 | – | – | – |
| [53022625139](https://github.com/Funcry241/DepotSchlopf/actions/runs/53022625139) | success | 908 | 130 | kodex-windows-gate (3) | 2 | 757 |
| [53022362076](https://github.com/Funcry241/DepotSchlopf/actions/runs/53022362076) | success | 648 | 19 | kodex-windows-gate (3) | 3 | 604 |
| [53022201580](https://github.com/Funcry241/DepotSchlopf/actions/runs/53022201580) | success | 768 | 26 | kodex-windows-gate (3) | 1 | 719 |
| [53019616488](https://github.com/Funcry241/DepotSchlopf/actions/runs/53019616488) | success | 844 | 7 | kodex-windows-gate (3) | 2 | 787 |
| [53018790375](https://github.com/Funcry241/DepotSchlopf/actions/runs/53018790375) | cancelled | 393 | 11 | – | – | – |
| [53017195385](https://github.com/Funcry241/DepotSchlopf/actions/runs/53017195385) | failure | 402 | 270 | – | – | – |
| [53016906142](https://github.com/Funcry241/DepotSchlopf/actions/runs/53016906142) | cancelled | 827 | 314 | – | – | – |
| [53016007912](https://github.com/Funcry241/DepotSchlopf/actions/runs/53016007912) | success | 1274 | 352 | kodex-windows-update | 105 | 708 |
| [53014957229](https://github.com/Funcry241/DepotSchlopf/actions/runs/53014957229) | success | 1438 | 423 | kodex-windows-update-zusatz | 306 | 947 |
| [53014883835](https://github.com/Funcry241/DepotSchlopf/actions/runs/53014883835) | success | 1717 | 299 | kodex-windows-update | 236 | 1348 |
| [53014829193](https://github.com/Funcry241/DepotSchlopf/actions/runs/53014829193) | success | 741 | 145 | kodex-windows-gate (2) | 13 | 545 |
| [53013869123](https://github.com/Funcry241/DepotSchlopf/actions/runs/53013869123) | success | 1466 | 242 | kodex-windows-update-zusatz | 2 | 1213 |
| [53012924680](https://github.com/Funcry241/DepotSchlopf/actions/runs/53012924680) | cancelled | 413 | 223 | – | – | – |
| [53012219883](https://github.com/Funcry241/DepotSchlopf/actions/runs/53012219883) | cancelled | 365 | 113 | – | – | – |
