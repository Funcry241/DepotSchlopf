# Kaltstart – hier beginnen

Diese Datei zuerst lesen, wenn ein neuer Bearbeiter (Mensch oder KI) ohne Vorgeschichte an DepotSchlopf arbeitet.

## Ein Befehl

`run.cmd` (ohne Argument) prüft alles und schreibt danach `assistant_export_latest.zip` in den Projektordner, auch wenn etwas scheitert. Für eine neue KI-Sitzung genügt diese eine Datei: hochladen und `assistant_handoff_latest.txt` darin lesen lassen. Laufzeitdaten und Zugangsdaten sind nie enthalten.

## Kleine Abfragen für die Entwicklung

Für einen bekannten Stand zuerst den letzten geprüften Commit und die offene Frage nennen.
Bei GitHub direkt den PR-Diff oder einzelne Zeilen am selben Commit lesen.
Lokal gibt es eine optionale Kontextprobe mit Python 3.10+ im Projektordner.

```text
python docs/entwicklung/ki_kontext.py --export assistant_export_latest.zip
python docs/entwicklung/ki_kontext.py --funktion testsumme --pfad crates/depot_lauf/src/export.rs
python docs/entwicklung/ki_kontext.py --wort testsumme --radius 4
python docs/entwicklung/ki_kontext.py --basis HEAD~1
python -m unittest docs/entwicklung/ki_kontext.py
```

Ohne `--export` gilt der lokale Git-Commit HEAD einschließlich seiner archivierten Quellen.
Vorgemerkte und ungespeicherte Änderungen fehlen. `--basis` vergleicht zwei Commits direkt
und nennt bis zu 30 geänderte Pfade aus crates, docs und kodex. Für den geprüften Index
bei der Suche `--export assistant_export_latest.zip` ergänzen. Prüfstatus und Testzahlen
stammen dann aus assistant_context.json. Fehlende Angaben bleiben unbekannt.

`--index` zeigt erkannte Funktionsköpfe. `--funktion` sucht freie Rust-Funktionen
an Spalte eins bis zur ersten einzelnen schließenden Klammer an Spalte eins.
Das ist eine Näherung. Attribute, Kommentare davor und Methoden fehlen, mehrzeilige
Zeichenketten können täuschen. Bei Zweifeln mit `--wort` und größerem Radius nachlesen.
Bereiche enthalten Pfad, erste und letzte Zeile (ab eins, einschließlich) und Text.
`--limit` begrenzt die Bereiche auf zusammen 6000 JSON-Zeichen als Vorgabe.
Bei ausgelassenen Bereichen mit `--ab` ab der nächsten Bereichsnummer fortsetzen.
Passt kein Bereich, Limit erhöhen oder Suche eingrenzen.

Nur bei Bedarf weitere Stellen lesen. Geänderte Regeln, Aufrufer, Tests und die
unabhängige Prüfung bleiben erforderlich, insbesondere vor Änderungen am Echtgeldpfad.
Bei der Übergabe genügen Commit, Befund, Prüfstatus und offene Entscheidung.
Keine zyklischen Statusabfragen.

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

Unter **Weg zum Echtgeld** siehst du die Storno- und Füllprobe. Für den Papiernachweis müssen der Storno, die vollständige Füllung und der erfolgreiche Abgleich danach belegt sein. Im Verlauf bleiben Halte und Lücken im Journalabgleich sichtbar. Die weiteren Schritte stehen unter [Echtgeld-Erstfreigabe](ibkr-erstfreigabe.md).

Lege den automatischen Abgleich auf eine Zeit nach Xetra-Schluss, etwa 18:00 Uhr Frankfurter Ortszeit. Ein früherer Termin erlaubt den Kontenabgleich und lässt den Ausführungsbeleg offen. Nach Schluss ruft DepotSchlopf die für seinen API-Client sichtbaren Ausführungsmeldungen des laufenden Handelstages ab. Der Tagesbeleg verlangt eine vollständige Antwort, passende Frankfurter und Gateway-Tagesgrenzen und die Abrufzeit vor Mitternacht. Er unterscheidet null sichtbare Meldungen bis zur angegebenen Uhrzeit von einem fehlenden Abruf. Die kontoweite Abdeckung, der Cash-/Margin-Modus, die Handelsrechte, Kosten und Valuta brauchen eigene Belege.

### Vergleichsmaßstäbe im Analyse-Export

Der Analyse-Export zeigt EUNL und den verzinsten €STR-Vergleich zwischen dem ersten und letzten belegten Depotabschluss im gewählten Zeitraum. EUNL nutzt die vorhandenen Journal-Kursbelege. Öffne für €STR **Einrichtung → €STR für den Analyse-Export**. Lade dort die EZB-Indexreihe als CSV herunter, wähle die Datei aus und klicke auf **€STR-CSV importieren**. DepotSchlopf prüft die Indexreihe, speichert sie lokal und zeigt den verfügbaren Zeitraum. Für den Vergleich braucht der Export an beiden Stichtagen einen Indexstand.

## Optionale Versandprüfung mit Blood

Das [Versandmodell](entwicklung/blood/README.md) prüft Doppelversand, Halt,
offene Brokerantworten und das Kaufbudget. Ein Aufruf führt das Modell und
neun Rust-Gegenproben aus. Der normale Build und das Gate brauchen kein Blood.

## Unabhängige Prüfung mit wenig Kontext

Die optionale [Prüfhilfe](entwicklung/pruefpaket.py) läuft im Projektstamm mit Python 3.10+
und Git. Das Skript aus einem vertrauten Stand ausführen, während der zu prüfende
Commit nur als Git-Objekt vorliegt. Für die Abfrage auf GitHub braucht es zusätzlich
eine angemeldete GitHub CLI mit Leserecht für Funcry241/DepotSchlopf.
Beide Commit-Objekte und ihre Historie müssen lokal vorhanden sein.
Beispiel für PR 745 in einer vollständigen lokalen Kopie des Projekts mit origin auf GitHub

```text
git fetch origin main refs/pull/745/head
python -B docs/entwicklung/pruefpaket.py 745
python -B docs/entwicklung/pruefpaket.py 745 --diff crates/depot_dienst/src/anzeige.rs
python -B docs/entwicklung/pruefpaket.py 745 --verweise journal_mit_sperre
python -B docs/entwicklung/pruefpaket.py 745 --forum
python -B docs/entwicklung/pruefpaket_test.py
```

Ohne GitHub CLI nach der PR-Nummer `--lokal BASIS KOPF` ergänzen. Beide Platzhalter
durch die vollständigen 40-stelligen Commit-IDs der Ziel- und Quellrevision ersetzen.
Der CI-Stand bleibt dann unbekannt. Die Online-Abfrage meldet nur den letzten
zugeordneten Kodex-Lauf zur PR und beiden IDs. Fehlende Zuordnung ist kein Erfolg.
Bei Fehlern zuerst nur die genannten Jobs lesen. Weitere Jobs und abgeschnittene
Listen sind ausgewiesen. Kein automatischer Abruf weiterer Seiten.

Die Übersicht enthält Zeilenzahlen je Datei und erkannte Funktionsnamen aus dem
Diff. Mit `--diff` ohne Pfad alle Änderungen ohne Kontext abrufen. Bei Bedarf
umgebenden Code, Aufrufer, entfernte Stellen und Tests an beiden Revisionen lesen.
`--verweise` sucht wörtlich im aktuellen PR-Kopf unter crates und zeigt bis zu
zwölf gekürzte Treffer einschließlich Definitionen. Kein vollständiger Aufrufgraph.

Die Risikohinweise durchsuchen den gesamten PR samt entfernten Zeilen. Treffer
sind Hinweise für die Einzelprüfung. Fehlende Treffer beweisen keine Sicherheit.
Geldpfade, Journalintegrität, IBKR und Freigaben immer unabhängig und gründlich
prüfen. Bei unklarer Tragweite ebenfalls einzeln prüfen. Das Werkzeug wählt kein
Modell aus, startet keine Zeitpläne und erteilt keine Freigabe.

Erst nach eigener fachlicher Prüfung `--geprueft BASIS KOPF` mit den tatsächlich
geprüften IDs ergänzen. Dadurch wird nur der lokale Vergleichsstand in
`~/.depotschlopf-pruefung/745.json` ersetzt. Jeder Prüfer braucht sein eigenes
Benutzerverzeichnis. Eine geänderte Basis, eine umgeschriebene Historie ohne
bisherigen Kopf oder ein anderer gemeinsamer Vorfahr lösen eine Erstprüfung aus.
Für eine erneute Vollprüfung den lokalen Registereintrag vorher beiseitelegen.

`--forum` schreibt nur einen Entwurf auf die Konsole. Bei identischem Prüfstand
und identischer CI bleibt die Ausgabe leer. Befund und offene Entscheidung vor
dem Senden ergänzen. Ohne lokale Werkzeuge auf GitHub zuerst PR-Nummer, beide
IDs, Dateiliste und Kodex-Ergebnis vergleichen. Bei stabiler Basis und bestätigter
Abstammung den Nachtrag vom geprüften Kopf bis zum neuen Kopf lesen. Andernfalls
den gesamten PR prüfen.
