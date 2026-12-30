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

Eine begonnene Abendprobe ohne Ergebnis bleibt in der Sicherungsanzeige
unvollständig. Sie darf am selben Tag nicht erneut starten. Der nächste
Tag bleibt möglich, sofern kein bereits gebundener Beleg fehlt. Pläne ohne
Sollbindung werden nicht nachgetragen. Beim Wechsel von einem Altbestand
ohne nachweisbare Bindungen bleiben die alten Läufe offen. Für die weitere
Bewährung ist dann ein neuer Lauf erforderlich.

## Dividenden und S4-v3

Die externe Sicherung sammelt B6.4 nach den übrigen Gruppen. Sie berücksichtigt
gebundene Originale und Abrufe im noch offenen Fenster vom Xetra-Schluss bis
vor 9 Uhr am nächsten Handelstag. Maßgeblich sind die Rechneruhr und die
Abrufsekunden im kanonischen Dateinamen. Die Probe liest die damalige Auswahl
auch nach Ende dieses Fensters. Ungebundene Abrufe dienen nur der Bergung.
Sie verlängern den nachgewiesenen Lernstand nicht.

Der Schreiber bindet mit der Rohzeile jedes tatsächlich ausgewertete Original
einmal, auch bei gleicher Aktie in beiden Armen. Zwei Abrufe mit identischem
Inhalt und unterschiedlicher Zeit bleiben zwei Belege. Ein späterer Abruf
ersetzt keinen davon. Ein zusätzlicher Abruf derselben Aktie im gebundenen
Zeitfenster ist eine Abweichung. Nach dem Stichtag bleibt der Abschluss fest.

Zulässig sind reguläre Dateien der Xetra-Papierliste bis einschließlich
256 KiB mit bekanntem Dividendenformat. Fremde Felder, unlesbare Inhalte
oder ein Größenüberlauf führen bei der Erstellung zur sichtbaren Teilkopie
ohne die ganze Gruppe. In der Probe gelten die strengen Leseregeln.
Bei fehlenden gebundenen Dateien nennt die Lernprüfung den ersten Fehlpfad.
Bei fehlenden ungebundenen Abrufen gibt es noch keinen unabhängigen Sollbeleg.

## Gegenprobe mit künstlichen Daten

- `cargo test --locked -p depot_dienst --lib -- s4probe` prüft unter anderem
  zwei SAP-Abrufe vom 13. Januar 2026 um 18 Uhr und 18.01 Uhr, Neustart vor
  der Rohbindung um 18.05 Uhr, Verlust, Ersatzversuch und Folgemorgen.
- `cargo test --locked -p depot_lauf --bin depotschlopf -- lernprobe`
  prüft externe Sicherung und getrennte Probekopie einschließlich 256 KiB.
- `cargo test --locked -p depot_journal --lib -- offenes_fenster` prüft den
  Stichtag, eine zusätzliche Quelle und fehlende Originale.
- Für die gemeinsame Probe mit #880 den künstlichen Datenordner aus
  `mit_alt(SAP, SAP)` nach den zwei Abrufen einmal vor der Rohbindung
  (Prüfuhr 1768323900) und einmal nach dem Nettoabschluss sichern. Das
  Journal jeweils schließen. Die zurückgelesenen Dateien der Probekopie in
  einem neuen leeren Ordner öffnen. Im ersten Fall die Takte 18.05 Uhr und
  8.46 Uhr am Folgetag nachholen. Beide Male müssen nach erneutem Öffnen
  99805 Cent je Arm und dasselbe Urteil mit zwei Tagespaaren vorliegen.
  In einer weiteren Kopie nach Abschluss beide Abrufe entfernen und den
  technischen Prüfwert neu bilden. Die Probe muss „fehlt b64-“ melden.

## Grenzen

Erfasst sind die gebundenen S1–S4-Papierbelege und die lokale S4-Dreierprobe.
Für Papierdateien wird die externe Auswahl aus #880 benötigt. Noch ungebundene
Eingaben sind keine bestätigte Historie. Eine nachträgliche Änderung der Papierliste oder des Anbieterformats
kann die strenge Belegprüfung scheitern lassen.
Die lokale Prüfsumme ist keine Signatur. Werden Soll und Dateien gemeinsam auf
einen früheren konsistenten Stand zurückgesetzt, kann nur ein unabhängiger
späterer Beleg den Verlust nachweisen. Auch Änderungen nach dem letzten
Lesen bleiben möglich.
