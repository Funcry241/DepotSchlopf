# Wie vollständig ist der gesicherte Lernstand?

In der Einrichtung stehen zwei Ergebnisse. **Technisch** bezeichnet den Kopiervorgang
und nennt die letzte vollständige Sicherung. **Lernstand** bezieht sich auf den letzten
abgeschlossenen Versuch, auch wenn dieser eine Teilsicherung war.

- **Vollständig** nennt für jedes erfasste Verfahren den letzten gebundenen Tag.
  Das ist kein Urteil über den Lernerfolg oder eine Handelsfreigabe.
- **Unvollständig** nennt die erste festgestellte Lücke oder Abweichung. Auch bei einer
  technisch vollständigen Kopie bleibt der Hinweis offen. Die Rücksicherungsprobe
  prüft erneut und meldet eine solche Kopie als fachlich unvollständig.
- **Unbekannt** bedeutet, dass es keinen unabhängigen Sollbestand gibt oder kein
  aktueller Versuch beurteilt werden kann. Einzelne fehlende Gegenstücke lassen
  sich auch ohne Soll erkennen.

## Bindung und Wiederanlauf

Der Schreiber legt im Datenstamm `lernstand-soll.txt` an. Die externe Sicherung
nimmt diese Datei vor den optionalen Ordnern auf. Jede Verfahrenszeile nennt
Stichtag, Anzahl und SHA-256 der sortierten Folge aus Pfad, Inhaltsabdruck und
Bindungstag. Der Vergleich benutzt die Originalbytes einschließlich Zeilenenden.
Die Datei enthält keine Modellantworten, Zugangsdaten oder Freitexte.

Der Schreiber prüft frühere Bindungen desselben Verfahrens und die gelesenen
Quellen. Er veröffentlicht zuerst das neue Soll über eine synchronisierte
Zwischendatei und atomaren Dateiersatz. Dann legt er den zugehörigen Beleg
exklusiv neu an. Bei einem Abbruch zwischen beiden Schritten fehlt der Beleg
erkennbar. Ein fehlender S4-Abendbeleg bedeutet keinen Ruhetag.
Ein alter Start ohne Soll wird nicht automatisch nachträglich bestätigt.

Bei einer Abweichung die Originale und das passende Soll aus demselben
nachgewiesenen Stand in einer getrennten Kopie prüfen. Keine Zeilen nachtragen
und keine Sperr- oder Zwischendateien zur Freigabe löschen. Einen erkannten
Abbruch zuerst klären. Der technische Kopiererfolg bleibt davon unabhängig.

## Grenzen

Erfasst sind die gebundenen S1–S4-Papierbelege und die lokale S4-Dreierprobe.
Für Papierdateien wird die externe Auswahl aus #880 benötigt. Noch ungebundene
Eingaben sind keine bestätigte Historie. Die Bestandsfortführung mit zusätzlichen
B6.4-Quellen liegt auf einem eigenen Folgeast und ist hier nicht abgedeckt.
Die lokale Prüfsumme ist keine Signatur. Werden Soll und Dateien gemeinsam auf
einen früheren konsistenten Stand zurückgesetzt, kann nur ein unabhängiger
späterer Beleg den Verlust nachweisen. Auch Änderungen nach dem letzten
Lesen bleiben möglich.
