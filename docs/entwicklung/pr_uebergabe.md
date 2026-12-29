# Prüfübergabe nach einem Basiswechsel

Maus kann die Übergabe an Dachs vorbereiten, sobald der PR-Kopf feststeht.
Während die CI läuft, prüft Dachs unabhängig. Ein kompakter Eintrag im
bestehenden PR-Gespräch genügt zur Zuordnung.

`PR … · Basis … · Kopf … · vorgeprüft … · Commits seit der Vorprüfung … · Testlauf … · offen bei …`

## Lokaler Vergleich

Welche Änderungen bleiben übrig, wenn Git den vorgeprüften Commit mit der
neuen Basis zusammenführt? Die Prüfhilfe vergleicht diesen Probe-Merge mit
dem tatsächlichen PR-Kopf. Sie ergänzt das [Prüfpaket](pruefpaket.py) und
ändert weder dessen Register noch die [Prüfregeln](../kaltstart.md).

Im Projektstamm das Skript aus einem vertrauten Stand ausführen. Benötigt
werden Python 3.10 oder neuer und Git ab 2.45. Vor dem ersten Projektzugriff
prüft das Werkzeug mit `git --no-lazy-fetch --version`, ob sich das Nachladen
fehlender Objekte abschalten lässt. Fehlt diese Option, bricht es mit
Rückgabewert 2 ab. Auch `merge-tree --write-tree --merge-base` muss
verfügbar sein. Die Commits und ihre gemeinsame
Geschichte müssen lokal verfügbar sein. Die Reihenfolge der Argumente ist
Vorprüfung, Basis, Kopf. Eindeutige Kurz-IDs ab sieben Zeichen sind möglich.
Für die Übergabe die ausgegebenen vollständigen IDs übernehmen.

```text
python -B docs/entwicklung/pr_uebergabe.py 8d11c21 aa56749 5014672
python -B docs/entwicklung/pr_uebergabe.py 8d11c21 aa56749 5014672 --details
python -B docs/entwicklung/pr_uebergabe.py 7d15636 33424dc
python -B docs/entwicklung/test_pr_uebergabe.py
```

Der erste Aufruf zeigt für PR #843 sieben zusätzliche Pfade. Der zweite
zeigt die einzelnen Änderungen. Der dritte prüft ohne Kopf vorab, wo ein
Konflikt zu erwarten ist. Die Tests erzeugen ihre eigenen Git-Historien.

- `--repo PFAD` wählt das lokale Repository.
- `--probe COMMIT` vergleicht zusätzlich den vollständigen Git-Baum eines
  lokalen Teststands mit dem Kopf. Gleiche Bäume belegen gleiche versionierte
  Inhalte. Commit-IDs, CI-Ergebnisse und Freigaben bleiben getrennt.
- Bei Konflikten enthält der Vergleichsbaum die von Git erzeugten
  Konfliktmarken. Die aufgeführten Konfliktstellen und die tatsächliche
  Auflösung immer fachlich prüfen. Auch ein leerer Diff kann
  Wechselwirkungen zwischen übernommenen Änderungen enthalten.

Das Werkzeug liest Git-Objekte ohne Netzabruf. Ein temporäres Repository
isoliert den Merge vom geprüften Arbeitsverzeichnis. Bei einer eindeutigen
gemeinsamen Basis reichen drei Dateistände. Bei mehreren gemeinsamen
Vorfahren kann die Historie beider Seiten vorübergehend Platz beanspruchen.
Es gelten die Standardverfahren von Git ohne externe Merge-Treiber.

Rückgabewert 0 bedeutet, dass der Vergleich abgeschlossen wurde, auch wenn
Konflikte vorliegen. Wert 2 meldet einen Eingabe- oder Vergleichsfehler.
Nach einem Basiswechsel bleibt die vollständige Prüfung gemäß Kaltstart
erforderlich. Die Prüfhilfe veröffentlicht nichts und erteilt keine Freigabe.
