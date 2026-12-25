# B6.6 · Xetra-Historien für die Rückschau

Beide Befehle laufen nur auf ausdrücklichen Aufruf im Projektordner. Kein automatischer Abruf, kein Abo, keine Änderung an Journal, Beobachtungsliste oder Aufträgen.

## Verfügbarkeit prüfen

```powershell
cargo run --locked -p depot_sammler -- ibkr papier historie DE000A1EWWW0
```

Je Aufruf eine ISIN. Vorhandenes Papier-Gateway auf Port 4002 und das konfigurierte Papierkonto erforderlich. Die reguläre Kurssperre gilt. Die bestehende Kontoprüfung kann bei einer Verwechslung einen Not-Halt auslösen. Keine Kontoangaben oder Brokerantworten ausgeben.

Erforderlich sind eine eindeutige Aktie mit bestätigter ISIN, EUR und dem Handelsplatz IBIS sowie ein Historienbeginn und eine Stichprobe regulärer Tageskurse aus sieben Kalendertagen. Die Zeitgrenze für den Einzelbefehl beträgt 60 Sekunden. Nur einzeln und mit Abstand aufrufen. Bei fehlendem Zugriff bleibt die Probe offen. Keine automatische Wiederholung oder kostenpflichtige Freischaltung. Ein Fehlschlag beweist keinen Datenmangel. Insbesondere ehemalige Notierungen können trotz vorhandener Archivkurse scheitern.

Der gemeldete Beginn und die Zahl der Tageskurse belegen weder lückenlose Abdeckung noch die Preisbasis. IBKR-Kurse gelangen deshalb nicht automatisch in die Rückschau.

## Lokalen Beleg importieren

Je Gattung eine vollständige Fassung als UTF-8 unter `daten/import-DE000A1EWWW0.csv` vorbereiten. Das Beispiel ist synthetisch. Das normierte Format setzt die Prüfung der Originalquelle voraus.

```csv
ISIN;MIC;Waehrung;Tag;Schluss_unbereinigt;Brutto_ex;Zahltag;Bruch;Quelle
DE000A1EWWW0;XETR;EUR;2025-01-02;100.23;;;nein;Test1
DE000A1EWWW0;XETR;EUR;2025-01-03;99.25;1.25;2025-01-07;nein;Test1
DE000A1EWWW0;XETR;EUR;2025-01-06;99.45;0;;nein;Test1
```

- Nur unbereinigte Xetra-Schlüsse nach Handelsschluss, Beträge in Euro je Stück mit Dezimalpunkt. Keine bereinigten Reihen, Platzhalter oder Verkettung von ISIN. Einmal je Handelstag.
- Brutto am Ex-Tag. Leer bedeutet unbekannt, 0 bedeutet nachweislich keine Ausschüttung. Zahltag nur zu positivem Betrag, leer bei unbekanntem Zahlungstermin.
- Bruch markiert mit ja einen gesperrten Übergang zum angegebenen Tag, etwa bei einem Split. Bei Unklarheit sperren. Quelle ist eine lokale Belegkennung mit bis zu 80 ASCII-Buchstaben, Ziffern, Punkt, Unterstrich oder Bindestrich, beginnend mit Buchstabe oder Ziffer. Originalbeleg separat lokal aufbewahren.
- Höchstens 1 MiB pro Fassung. Fehlermeldungen nennen keine Rohdaten. Auch bei einer einzelnen ungültigen Zeile wird keine Teilfassung angenommen.

```powershell
cargo run --locked -p depot_sammler -- historie importieren DE000A1EWWW0
```

Ablage als `daten/b66-<ISIN>-<Unixsekunden>.csv`. Die Veröffentlichung über einen zusätzlichen Dateilink erfordert ein Dateisystem mit Hardlinks, etwa NTFS. Kein Überschreiben. Der Import ist eine lokale Archivierung. Die Anbindung an die historische DAX-Auswertung folgt auf Grundlage von #793 und #794. Die zehn regulären Papieraktien und EUNL behalten ihre bisherigen Quellen.
