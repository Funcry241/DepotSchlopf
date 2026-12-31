# R10 · Beobachtung im Papierexport

Der Prüfbericht liest das bestätigte Papierjournal bis zum gewählten Enddatum. Auch bei einem kurzen Export beginnt die Prüfung am Laufanfang. Die Anzahl der Beratungswahlen aus R08 ist eine Bezugsgröße. Eine Wahl kann mehrere Fragen betreffen und erst an einem späteren Tag aufgelöst werden. Die Zahl der Wahlen ist deshalb kein Ersatz für die Fallzahl eines Verfahrens.

| Verfahren | Vergleich | Zusätzliche Bedingung |
|---|---|---|
| S1 | bisherige und neue Quellenreihenfolge | In den letzten 60 Auflösungstagen mindestens 200 Fälle und positiver mittlerer Tagesunterschied bei nDCG@3 |
| S2 | bisherige und kalibrierte Größe | 30 Fälle |
| S3 | bestehende Ausführung und vorab festgelegte Variante | 40 Fälle, beim vollständigen Raster mindestens 40 Varianten im Schwellenfaktor |
| S4 | bisheriger und geänderter Lernteil | 60 Tage mit je einem Fall |

Das vorhandene Tor verlangt zusätzlich einen e-Wert von mindestens 20 mal Variantenanzahl. Danach prüft es die Gegenrichtung ab einem neuen Ausgangswert. Ein Gegenbeleg ab 20 bleibt während der Sperrzeit vorgemerkt. Der simulierte Rückfall wird frühestens am zehnten folgenden Xetra-Tag angezeigt. Alle Anzeigen bleiben ohne Wirkung. V3 bleibt die Hauptmessung.

## Leseschnittstelle

Der Leser erwartet je Verfahren einen vorab festgelegten Lauf. Ein Beleg vom Typ `Begruendung` mit dem Namen `Bewaehrung-S1` bis `Bewaehrung-S4` gehört vor den Tagesabschluss desselben Tages. Felder sind durch ein Leerzeichen getrennt.

- `Start Laufnummer Varianten Altversion Neuversion Startcent Regelabdruck Folgeabdruck` bindet das gemeinsame Kapital und die Konfiguration. Der Regelabdruck umfasst 32 Byte in Hexdarstellung. Der Folgeabdruck stammt aus `Folge::neu`.
- `Netto Altcent Neucent Fallzahl Rang Folgeabdruck` enthält je folgendem Xetra-Tag beide vollständigen Kapitalstände nach Spread, Gebühren, KI und verpassten Füllungen. Auch Tage ohne neue Fälle brauchen beide Werte. Nur S1 verwendet an Auflösungstagen `alt:neu` in Millionsteln als Rang, sonst steht dort `-`. Der Folgeabdruck gilt nach Buchung dieses Tages.

Der Leser spielt die gespeicherten Paare erneut durch und prüft jeden Abdruck. Lücken, nachträglich eingereichte und doppelte Paare verhindern ein Urteil. Ein Abdruck im selben Journal prüft Konsistenz. Er ersetzt weder die unabhängige Bestätigung des Journals noch die Prüfung der wirtschaftlichen Herkunft der Werte.

Der Entwurf erzeugt keine Start- oder Tagesbelege. Der bisherige Bestand enthält einzelne Prognosen, Rangdaten und Modellrechnungen. Für einen belegten Lauf fehlen die prospektiven Nettostände beider Varianten und die unabhängige Zuordnung der aufgelösten Fälle. Solange diese fehlen, bleibt die Anzeige offen. Keine rückwirkende Erzeugung aus Schlusskursen oder aus den Kapitalständen von V3.
