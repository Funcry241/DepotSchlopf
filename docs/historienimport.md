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

## Schaltwarte · Historie prüfen

Unter Papiergeld → Einrichtung → Technische Details · Papierprüfungen prüft **Historie prüfen** einmalig EUNL und Adidas. Das Papier-Gateway muss auf Port 4002 laufen und genau das eingerichtete Papierkonto melden. Keine freie ISIN-Eingabe, kein Automatismus, keine Bestellung eines Abos, keine Orders und keine Übernahme ins Journal. Die reguläre Kurssperre gilt. Bei einem falschen Konto bricht diese Leseprobe ohne Änderung ab.

Als vorsichtige Sperrzeit gilt Montag bis Freitag 07:59 bis vor 22:00 Uhr in Frankfurt, auch an Feiertagen. Die Minute vor 08:00 Uhr deckt die Laufzeitgrenze von 60 Sekunden ab. Der Sammler prüft das Zeitfenster nach dem Warten erneut.

Je Wert werden Xetra-Tageskurse vom 6. bis 12. Januar 2014, die jüngsten sieben Kalendertage und der gemeldete Historienbeginn unabhängig abgefragt. „Nicht verfügbar“ gilt nur für die jeweilige Abfrage. Ein IBKR-Code steht dabei, soweit die Schnittstelle ihn liefert. Ein offener Beginn widerlegt keine erfolgreiche Wochenprobe. Auch ein Treffer zeigt weder eine vollständige Reihe noch die Gebühren deines Kontos.

Vor einem künftigen Import die Preisbasis an Splits mit einer unabhängigen zweiten Quelle abgleichen. Keine potenziell splitbereinigten TRADES-Reihen als unbereinigte CSV importieren. Fehlende ausgeschiedene DAX-Mitglieder können die Rückschau verzerren. Diese Auswahlverzerrung und die Abdeckung sind bei einer späteren Auswertung ausdrücklich auszuweisen.
