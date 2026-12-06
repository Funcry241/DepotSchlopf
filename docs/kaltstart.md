# Kaltstart – hier beginnen

Diese Datei zuerst lesen, wenn ein neuer Bearbeiter (Mensch oder KI) ohne Vorgeschichte an DepotSchlopf arbeitet.

## Ein Befehl

`run.cmd` (ohne Argument) prüft alles und schreibt danach `assistant_export_latest.zip` in den Projektordner, auch wenn etwas scheitert. Für eine neue KI-Sitzung genügt diese eine Datei: hochladen und `assistant_handoff_latest.txt` darin lesen lassen. Laufzeitdaten und Zugangsdaten sind nie enthalten.

## Reihenfolge

1. `README.md` – Zweck, Crates, Leitsatz.
2. `docs/essenz.md` – Erfahrungsregeln D00 bis D17. Beratend (advisory only), nicht normativ.
3. `kodex/festschreibung.txt` – was ohne Freigabe des Eigentümers nie geändert wird.
4. `kodex/aenderung.txt` – die Deklaration der aktuellen Änderung.
5. `docs/MATHEMATIK.md` – Verfahren, Invarianten und ihre Grenzen.
6. Für die konkrete Aufgabe den zuständigen Code und seine Tests lesen.

## Arbeitsablauf je Änderung

1. Vorher: passende Essenz-Regeln lesen („Vor der Änderung prüfen“).
2. `kodex/aenderung.txt` neu schreiben: Klasse, Zweck, Pfade.
3. Ändern.
4. `run.cmd` ausführen. Nur ein offenes Gate darf zusammengeführt werden.
5. Ist eine Festschreibung betroffen: `run.cmd festschreibung`, Klasse `FestschreibungAenderung`. Zuletzt erteilt Wolfgang Mair die Grenzfreigabe `kodex/freigabe.txt`, gebunden an Diff und neue Festschreibung; die Vorlage zeigt `cargo run -p depot_kodex -- freigabe --basis origin/main`. Jede spätere Änderung macht die Freigabe ungültig.

## Klassen

| Klasse | darf ändern |
|---|---|
| `Gruendung` | alles, nur solange die Basis noch keinen Kodex hat |
| `DokuOnly` | Dokumentation |
| `TestOnly` | Dokumentation, Tests |
| `RefactorOnly` | Dokumentation, Tests, Produktivcode (ohne Verhaltensänderung) |
| `Funktion` | Dokumentation, Tests, Produktivcode, Werkzeug-Dateien |
| `KodexAenderung` | Gate (`crates/depot_kodex/`, `kodex/`, `.github/`), Dokumentation, die Berechnung der Festschreibung mit Grenzfreigabe – nie Produktivcode |
| `FestschreibungAenderung` | Festschreibung mit Grenzfreigabe, Produktivcode, Tests, Werkzeug, Dokumentation – nie das Gate |

Die Festschreibung gilt in jeder Klasse: Weicht der Baum davon ab, ist das Gate geschlossen. Die Essenz-Regeln D00 bis D17 stehen im festen Register `kodex/essenz_register.txt`.

### Lesender IBKR-Papierabruf

Öffne in DepotSchlopf **Einrichtung → IBKR-Papierkonto einrichten und testen**. Der Abschnitt zeigt den Weg zum Papierzugang im Client Portal und die Einstellungen für das lokale IB Gateway. Speichere die Papierkontonummer mit `DU` oder `DUR` in DepotSchlopf und klicke auf **Papierabruf testen**. DepotSchlopf speichert die Nummer lokal in `daten/ibkr-papierkonto.txt`. Die aufklappbare Gateway-Diagnose zeigt die Struktur der Antwort ohne Beträge oder Kontonummern.

`run.cmd ibkr papier` zeigt Gesamtbargeld, abgerechnetes Bargeld, verfügbare Mittel, Positionen und offene Orders in der Konsole. Für fehlendes abgerechnetes Bargeld und fehlende verfügbare Mittel zeigt der Befehl „nicht geliefert“. Gesamtbargeld und vollständige Positions- und Orderlisten sind erforderlich. Ein anderes Konto oder nicht erlaubte Währungsbestände führen zu einem Fehler. Die Prüfung von Kontoart und Handelsrechten gehört zum späteren Praxisnachweis.

Klicke nach einem passenden Papierabruf auf **IBKR-Papierjournal einrichten** oder verwende `run.cmd ibkr journal-einrichten`. Beim ersten Start prüft DepotSchlopf das angemeldete Papierkonto erneut. Positionen und offene Orders müssen leer sein. Der vollständige EUR-Bargeldbestand muss mindestens 1.000 € betragen und verfügbar sein. DepotSchlopf schreibt den Eröffnungsbestand einmalig ins Journal und setzt das Handelsbudget auf 1.000 €. Darüber hinausgehendes Bargeld bleibt als fester Papierüberschuss außerhalb des Handelsbudgets. Bereits eingerichtete Journale behalten ihre bisherige Grundlage.

`run.cmd ibkr abgleichen` vergleicht Gesamtbargeld, Positionen und offene Orders und protokolliert das Ergebnis im IBKR-Papierjournal. Das erwartete Gesamtbargeld ist die Summe aus Journalbargeld und festem Papierüberschuss. Abgerechnetes Bargeld, verfügbare Mittel und die von IBKR gelieferte Kontostruktur hält DepotSchlopf als Brokerangaben fest. Für Positionen und offene Orders braucht der Vergleich die lokal verifizierte Zuordnung in `daten/ibkr-papier/<Papierkontonummer>/kontrakte.txt` mit einer Zeile `Kontrakt-ID ISIN` je Wert. Eine Abweichung bei Gesamtbargeld, Positionen oder Orders liefert einen Fehlerstatus. Die Einrichtung zeigt den Papierüberschuss, fehlgeschlagene Läufe und den letzten Halt aus dem Journal auch nach einem Neustart.

Für den Praxisnachweis zählt die Einrichtung fünf aufeinanderfolgende Xetra-Handelstage mit erfolgreichem Journalabgleich. Ein protokollierter Halt setzt die Reihe sofort zurück. Die nächste Reihe beginnt frühestens am nächsten Xetra-Handelstag, auch wenn am Tag des Halts später ein Abgleich gelingt. Ein versäumter vergangener Handelstag unterbricht die Reihe ebenfalls. Tage ohne Xetra-Handel überspringt der Zähler. Der Abgleich für heute kann bis zum Frankfurter Tageswechsel eingehen. Die Einrichtung zeigt den Beginn der laufenden Reihe und Datum und Grund ihres letzten Abbruchs.

Lege den automatischen Abgleich auf eine Zeit nach Xetra-Schluss, etwa 18:00 Uhr Frankfurter Ortszeit. Ein früherer Termin erlaubt den Kontenabgleich und lässt den Ausführungsbeleg offen. Nach Schluss ruft DepotSchlopf die für seinen API-Client sichtbaren Ausführungsmeldungen des laufenden Handelstages ab. Der Tagesbeleg verlangt eine vollständige Antwort, passende Frankfurter und Gateway-Tagesgrenzen und die Abrufzeit vor Mitternacht. Er unterscheidet null sichtbare Meldungen bis zur angegebenen Uhrzeit von einem fehlenden Abruf. Die kontoweite Abdeckung, der Cash-/Margin-Modus, die Handelsrechte, Kosten und Valuta brauchen eigene Belege.

### Vergleichsmaßstäbe im Analyse-Export

Der Analyse-Export zeigt EUNL und den verzinsten €STR-Vergleich zwischen dem ersten und letzten belegten Depotabschluss im gewählten Zeitraum. EUNL nutzt die vorhandenen Journal-Kursbelege. Öffne für €STR **Einrichtung → €STR für den Analyse-Export**. Lade dort die EZB-Indexreihe als CSV herunter, wähle die Datei aus und klicke auf **€STR-CSV importieren**. DepotSchlopf prüft die Indexreihe, speichert sie lokal und zeigt den verfügbaren Zeitraum. Für den Vergleich braucht der Export an beiden Stichtagen einen Indexstand.
