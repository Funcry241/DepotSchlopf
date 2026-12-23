# 10.000 Euro im Papiervergleich und als Entwurf für Echtgeld

## M · Neue Hauptprüfung

Der erste Papiertag mit dem Vermerk V3 bestimmt den Start. An einem Xetra-Feiertag zählt der nächste Xetra-Tag. Ohne Vermerk beginnt keine Messung. Der Dienst schreibt nur in `papier/vergleich-v3.tsv`. Er zeigt die gespeicherten vollständigen Zeilen von v1 und v2 nach Belegabgleich als Archiv an. Die alte Rechnung verwendet weiterhin 1.000 Euro. Weder fehlende Zeilen noch fehlende Ideen werden nachgetragen.

Nur v3 liefert das laufende Urteil. Es gelten weiterhin 125 Xetra-Tage, Newey-West mit Verzögerung 5, t über 1,75 gegen beide Maßstäbe und Stopp bei einem e-Wert für Nachteil ab 20. Die Änderung der KI-Frage, ihre Kostenhürde und die Berücksichtigung bereits gehaltener Titel fallen mit dem Wechsel zusammen. Positive Anlageziele ohne Zukauf erhalten einen eigenen Beleg. Die bisherigen Kaufkandidaten bleiben getrennt.

R0 hält EUNL. R1 modelliert bis zu 97 Prozent EUNL mit Modellkosten. R2 und R3 beginnen mit je 10.000 Euro und verwenden weiterhin je 33,33 Prozent pro Platz. R2-E ist eine Nebenrechnung ohne Urteil. Der EUNL-Kern von bis zu 6.000 Euro benötigt bei höchstens 2,18 Euro je Order zwei Käufe von höchstens 3.860 Euro an verschiedenen Tagen. Damit sind bei Aufbau im selben Startmonat beide Käufe dieses Monats verbraucht. Aktien nur aus der Liste der zehn Profilwerte, zusammen höchstens 30 Prozent beim Kauf. Einzelheiten stehen in [Messpaket P1](messpaket-p1.md).

### Was sich am Stichtag gegenüber v2 ändert

- Kapital, Stückelung, Kostenhürde in der KI-Frage und Modellkosten je Idee wechseln gemeinsam.
- Auch gehaltene Ziele ohne Zukauf zählen. Pro Beratung entscheidet zuerst das höchste Zielgewicht, dann die höchste erwartete Rendite nach Modellkosten, zuletzt die ISIN. Fehlende Nettoerwartungen stehen bei gleichem Gewicht hinten. Vor der Zusammenführung gleicher ISINs wird jeder Beleg geprüft. Fehlt etwa das Limit im ersten Topf, bleibt ein gültiger Vorschlag aus dem zweiten Topf erhalten. Pro ISIN gilt der bestplatzierte gültige Beleg mit seinem eigenen Limit, Zeitpunkt und Plan. Die beiden Erstmeinungen werden getrennt ausgewertet.
- R2, R2-D und R2-M erneuern die Frist nur für die ersten drei verschiedenen gültigen Ziele der jeweiligen Beratung. Weitere Ziele können freie Plätze füllen. Sie verlängern keine Frist, auch wenn ein höher platziertes Limit verfehlt wird. Die Ideenbilanz verwendet dieselbe Rangfolge und Fristregel wie R2. R3 erneuert sie bei erneuter Platzierung unter den ersten drei. Es zählen fünf weitere Börsentage ab dem ersten erreichbaren Schluss. Ein neues Kauflimit begrenzt nur den Einstieg. Ohne Bestätigung läuft die Frist weiter. Ein ausgelöster Schutzstopp bleibt bindend. Am Verkaufsschluss ist kein Rückkauf möglich.
- R1 verwendet die 97-Prozent-Grenze. R2-E übernimmt die neue Reihenfolge und die beiden Kernkäufe. Seine eigenen Ausstiegspläne gelten weiter. Die Einzelproben und die Renditefenster der Ideenbilanz bleiben zeitlich fest.

## E · Separates Echtprofil für 10.000 Euro

Prüfstand vor R30. Die Festschreibung ändert den Geldabdruck. Nach einem Merge braucht main eine neue technische v2-Abnahme. Die persönliche Freigabe am Sicherheitsschlüssel bindet den Betrag ausdrücklich. Der Versand verlangt denselben Betrag im Echtjournal. 1.000 Euro bleiben ein eigenes Profil. Andere Beträge sperren den Versand.

Nur EUNL, höchstens 97 Prozent einschließlich Kosten, mindestens 300 Euro Puffer. Ganze Stücke, mindestens 220 Euro je Order. Nach dem Erstkauf höchstens 24 reguläre Orders und 40 Euro Gebühren pro Jahr. Papiervergleich und IBKR-Papierprobe laufen unverändert weiter. Die internen Papiertöpfe behalten je 400 Basispunkte.

Für 9.700 Euro ergeben sich im Modell 5,10 Euro. Vorgeschlagen sind 6,00 Euro für die erste Kaufkennung über alle Teilfüllungen hinweg, 2,18 Euro für jede weitere Kaufkennung und gesondert 6,00 Euro je Verkauf. Eine nachweislich nie gesendete Reservierung verbraucht die Erstkaufgrenze nicht. Ungeklärte und gesendete Versuche zählen. Ein Neustart erneuert keine Grenze. Die Reserve für den ersten Kauf geht vom möglichen Anlagebetrag ab. Eine höhere gemeldete Gebühr stoppt den Abgleich. Eine bereits ausgeführte Order lässt sich dadurch nicht zurücknehmen.

### Einmaliger Wechsel nach Freigabe

Die Leseautomatik vor der Einzahlung ausschalten. Im belegten orderfreien Altprofil lehnt der Abgleich einen reinen Mehrbetrag ohne dauerhaften Halt ab. Der Nachweis wird entwertet und die Versandprüfung lehnt den Saldo ebenfalls ab. Die Einzahlung erhöht den Einsatz nie. Bestehende Sperren bleiben wirksam. Abweichungen vor einem Wechsel klären.

Unter „Aufgaben“ → „Jederzeit“ den Wechsel bestätigen. Die Schaltfläche bindet die Auswahl an den geprüften Journalinhalt. Der Sammler prüft ihn beim Tausch erneut. Die direkte Auswahl erfolgt mit `cargo run -p depot_sammler -- ibkr echt profil 10000`. Der Abruf verlangt übereinstimmende Brokerstände, mindestens 10.000 Euro abgerechnet und verfügbar, keine Position, Order oder gemeldete Ausführung. Ein alter Stand muss eindeutig orderfrei sein. Journal und Vermerk werden in `daten/echt/profilwechsel-10000` archiviert und geprüft. Ein abgebrochener Wechsel erfordert Prüfung vor jeder Wiederholung. Überschuss bleibt außerhalb des Einsatzes. Erst nach erneutem Abgleich, eingeschalteter Leseautomatik und neuer persönlicher Freigabe kommt ein Versand infrage.

Die Automatik erzeugt keine Verkäufe. Bei einem Orderwert über 11.500 Euro überschreitet die Modellgebühr 6 Euro. Die Vorprüfung sperrt auch einen Schutzverkauf über dieser Grenze. Es gibt keine automatische Aufteilung oder Erhöhung der Grenze. Die Notbremse sperrt neue Käufe und garantiert keine Verlustgrenze. Ein eigener Verkauf erfolgt direkt bei IBKR nach Anhalten der Automatik und Klärung offener Aufträge. Der Fremdverkauf hat keine zugehörige Versandabsicht. Der Abgleich sperrt bei Abweichung, bis der Bestand geklärt ist.

## Historische Prüfliste vor dem Umbau

1. Einsatz und Profilversion aus dem Journal und der signierten Erstfreigabe abgleichen. Nur neue Eröffnungen dürfen einen neuen Standard erhalten. In depot_journal insbesondere `bereich.rs:353`, `freigaben/abnahme.rs:40`, `freigaben/erstfreigabe.rs`, `stand.rs:1121` sowie Topf A und Überschuss in `ibkr_neustart.rs:154,199,312` prüfen. Alte Papier- und Echtjournale müssen wieder einlesbar bleiben.
2. Startgeld und Wiederanlauf in `ibkr_auftrag.rs:1478` und `ibkr_auftrag/beleg/echt.rs:274` prüfen. Die Erstorder anhand ihrer dauerhaften Kennung bis zur letzten Teilfüllung verfolgen. Vorprüfung, Gebührenreserve, Versand und kumulierte Kosten in `ibkr_auftrag/beleg.rs:220` und `ibkr_auftrag/beleg/echt.rs:205` müssen dieselbe Grenze verwenden. Ein Neustart erneuert keine Erstorder.
3. Jahresrahmen, Verlustschutz und Verkaufsreserve getrennt prüfen. Die internen Papiertöpfe brauchen weiterhin 400 Basispunkte bzw. 200 Euro pro Topf in `stand/handelsbudget.rs:208`. Die 40 Basispunkte des neuen Profils würden dort nur 20 Euro ergeben.
4. Brokerabgleich, Überschuss, Auftragserstellung und EUNL-Prüfung mit alten und neuen Belegen testen. Den Betrag in der Oberfläche aus dem gebundenen Profil lesen. In depot_dienst auch `hello/budget/erst.rs:119`, `aufgaben.rs`, `bereichsweb.rs` und `ibkr_papier.rs` prüfen. Historische Vergleiche und die Technikprobe getrennt lassen.

### Fundstellen der Profilbindung

Pfade ab dem jeweiligen src-Verzeichnis auf Basis von P1. Die Liste enthält auch Kontrollfälle und reine Anzeigen. Vor der Aktivierung mit `git grep -n LANGFRIST -- crates` aktualisieren und die Verwendungen einzeln zuordnen.

#### depot_auftrag

- `echtbroker.rs` · 14, 223
- `echtversand.rs` · 121
- `papierautomatik.rs` · 8, 13, 56, 100
- `vorpruefung.rs` · 8, 265, 267, 357, 358, 367

#### depot_journal

- `bereich.rs` · 353
- `datei.rs` · 1390
- `echtversand.rs` · 209, 225
- `freigaben/abnahme.rs` · 12, 40
- `ibkr_auftrag.rs` · 15, 1333, 1478, 1482, 1522, 1523, 1532, 1533, 1542, 1543
- `ibkr_auftrag/beleg.rs` · 6, 220
- `ibkr_auftrag/beleg/echt.rs` · 3, 205, 274
- `ibkr_auftrag/beleg/verkauf.rs` · 5, 77, 89
- `ibkr_kontobestaetigung.rs` · 148
- `ibkr_neustart.rs` · 9, 154, 199, 312
- `jahresrahmen.rs` · 9, 33, 34, 35, 496
- `konto.rs` · 22, 259, 264, 265, 379, 380, 697, 698
- `stand.rs` · 11, 1121
- `stand/ausstiegsreserve.rs` · 219
- `stand/handelsbudget.rs` · 3, 208, 324, 326
- `stand/jahresorders.rs` · 109, 122

#### depot_regelwerk

- `langfrist.rs` · 3
- `lib.rs` · 40, 62, 72
- `papierprobe.rs` · 3, 10, 11, 13, 16, 20, 21, 22, 24, 26

#### depot_sammler

- `ibkr/abgleich.rs` · 18, 64, 97, 135, 136, 672, 757, 843
- `ibkr/abgleich/pilot_tests.rs` · 22, 169, 170, 181, 182, 224
- `ibkr/abgleich/wiederanlauf_tests.rs` · 48, 126, 158, 243, 272, 304, 349
- `ibkr/diagnose.rs` · 192
- `ibkr/echtabgleich.rs` · 393, 394
- `ibkr/echtabgleich/eunl.rs` · 5, 164, 241, 289
- `ibkr/echtabgleich/handel.rs` · 10, 18
- `ibkr/kursprobe/xetra.rs` · 4, 32, 86, 97, 120

#### depot_dienst

- `analyse/auswertung.rs` · 222, 747
- `analyse/ciss.rs` · 9, 128, 130, 132, 133, 136, 156
- `analyse/ciss/tests.rs` · 105
- `analyse/ereignisfolge.rs` · 7, 173
- `analyse/ki_kosten/netto.rs` · 3, 16
- `analyse/massstab.rs` · 8, 87, 264
- `echtstand/auftrag.rs` · 6, 80, 191
- `echtstand/tests.rs` · 3, 239
- `hello/budget/jahresrahmen.rs` · 75, 449
- `ibkr_abgleich.rs` · 897, 956
- `papiervergleich.rs` · 500, 513
