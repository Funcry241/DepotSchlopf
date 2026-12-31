# T2 · Wiederholungen bei wechselndem main vermeiden

## Vorschlag für die nächste Sammelrunde

Für die Dauer einer Runde koordiniert genau eine Person die Merges. Für die
Tempo-Runde ist das Gitmaus, ersatzweise die Maus mit T1. Dachs prüft weiter.
Die Zuständigkeit für den Merge bleibt bei der dafür freigegebenen Person.

1. Vor dem Öffnen im Forum die volle main-SHA, die geprüften Zweigspitzen,
   den vorgesehenen Sammelzweig und die Zuständigkeit festhalten. Alle Beteiligten
   bestätigen, dass sie während der Runde keinen anderen Merge nach main auslösen.
   Bei laufendem Auto-Merge zuerst dessen Ergebnis abwarten. Bei bereits
   angelegten Einzel-PRs deren Auto-Merge ausschließen. Ohne Abstimmung kein Start.
2. Beiträge zunächst als Zweige ablegen. Auch ein Entwurfs-PR kann CI starten.
   Nur unabhängig geprüfte, zusammen passende Beiträge mit derselben Basis bündeln.
   Keine widersprüchlichen Änderungen auflösen und dabei die alte Abnahme übernehmen.
   Ohne gemeinsame Basis oder bei gebundenen Freigaben einzeln nacheinander arbeiten.
   Den nächsten Zweig erst nach dem vorigen Merge auf das neue main bringen.
3. Vor dem einzigen PR die Inhalte gegen die geprüften Beiträge vergleichen,
   die gemeinsame Kodex-Deklaration prüfen und das lokale Gate ausführen.
   Dachs prüft auch den Gesamtstand. Vor dem Start main erneut abgleichen.
   Während der Prüfung weitere fertige Beiträge für die nächste Runde sammeln.
4. Vor dem Merge Basis, Kopf, erforderliche Freigaben und alle Pflichtprüfungen
   am aktuellen Stand kontrollieren. GitHubs strikte Basisbindung bleibt aktiv.
   Bei fremdem Merge, dringender Korrektur oder geändertem Kopf die Runde anhalten,
   neu abgleichen und regulär prüfen. Keine Statusübernahme, auch bei gleichem Baum.
5. Erst nach bestätigtem Merge und Inhaltsabgleich abgedeckte Einzel-PRs mit
   Verweis schließen und die nächste Runde freigeben. Keine Betriebsnachweise
   allein wegen eines Merges schließen.

Das ist eine Arbeitsabsprache. Sie verhindert parallele Merges nur bei Einhaltung.
Keine Änderung an Workflows, Tests, Kosten, Schutzregeln oder GitHub-Einstellungen.
Kein Warten auf zusätzliche Kandidaten, wenn bereits ein einzelner PR fertig ist.

## Nachrechnung vom 31.12.2026 (UTC)

[PR #931](https://github.com/Funcry241/DepotSchlopf/pull/931) enthielt #927
und #928. Er öffnete um 19:38:25 auf `3af0064`. 15 Sekunden später kam
#927 einzeln auf main (`30787ef`). #931 schloss um 19:39:06 ohne Merge.
Sein Lauf erreichte trotzdem Grün auf der alten Basis. #928 brauchte nach
dem Nachzug einen neuen Lauf und kam um 20:01:58 auf main (`48771ed`).
Die drei Rust-Dateien und das Dokument sind in #931 und diesem main jeweils
bytegleich (vier Git-Blob-IDs verglichen). Die Kodex-Deklarationen unterscheiden sich.

| PR und Lauf | Letztes Ende von kodex und kodex-windows |
| --- | --- |
| [#927](https://github.com/Funcry241/DepotSchlopf/actions/runs/53022201580) | 19:17:47,752 |
| [#928 vor Nachzug](https://github.com/Funcry241/DepotSchlopf/actions/runs/53022362076) | 19:16:53,950 |
| [#931 zusammen](https://github.com/Funcry241/DepotSchlopf/actions/runs/53026780598) | 19:53:38,458 |
| [#928 nach Nachzug](https://github.com/Funcry241/DepotSchlopf/actions/runs/53026874629) | 20:01:53,687 |

Ab Öffnung von #928 um 19:06:05 bis zur letzten Pflichtprüfung beider Beiträge
vergingen einzeln 55:49 min. Mit dem gemessenen Ende des Sammellaufs wären es
47:33 min gewesen. Ab Öffnung des Bündels sind es 23:29 gegenüber 15:13 min.
Die Differenz aus ungerundeten Logzeiten beträgt 495,229 s (8:15 min).
Die Basisprüfung war jeweils vorher grün. Keine Jobzeiten addiert.

Das ist ein einzelner historischer Vergleich mit gemeinsamem Startpunkt,
kein garantierter Gewinn. Der Sammellauf war nach dem Basiswechsel nicht
mehr mergefähig. Runner-Wartezeit, ein wiederholtes Starttor bei #928 und
die Last parallel laufender Jobs beeinflussen den Abstand. #927 allein wäre
später integriert worden. Ob die Gesamtdauer dauerhaft mindestens eine Minute
sinkt, bleibt an weiteren vergleichbaren Runden zu prüfen. Für die nächste
Runde Öffnung, Ende aller Pflichtprüfungen, Merge und Basiswechsel festhalten.

## Lokale Gegenprobe

Mit temporärem Git-Repository und der unveränderten Funktion
`pr_basis` aus [.github/scripts/kodex_nachweis.py](../.github/scripts/kodex_nachweis.py)
auf `48771ed` vier Fälle mit identischem Dateibaum geprüft. Dazu Basis A,
PR-Kopf B und konkurrierenden Nachfolger C von A sowie Testmerge M mit Eltern
A und B erzeugen und HEAD auf M setzen. Nur (M,B,A) wird akzeptiert.
(M,B,C), (M,C,A) und (C,B,A) werden abgewiesen. Die Zeitwerte oben wurden
lokal aus den letzten UTC-Zeitstempeln beider Abschlussjobs nachgerechnet.
Kein eigener Actions-Lauf.
