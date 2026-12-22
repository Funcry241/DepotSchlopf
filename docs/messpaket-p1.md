# Messpaket P1 im Papiervergleich

Anzeige und Analyseexport verwenden dieselben Zeilen. Der letzte feste Xetra-Tag begrenzt die Auswertung, im Export zusätzlich das Berichtsende. Auch bei einem kürzeren Export beginnt die Rechnung am Start von v2. Der laufende Tag bleibt vorläufig. Bei einem Bruch des Protokolls entfällt P1. Die Nebenrechnung schreibt keine Dateien, startet keine Beratung und erteilt keine Handelsfreigabe.

## Kosten und Vorsprung

Für jeden Steuerbeleg werden Stückzahl, Schlusskurs, Papierausführung und Gebühr abgeglichen. Der Verkauf löst den ganzen Bestand auf. Der Spread entspricht dem Unterschied zwischen dem ausgeführten Volumen und dem Schlusswert derselben Stückzahl. Beim Zurückrechnen wird der Vorteil auf volle Cent abgerundet. Fehlende Kurse, widersprüchliche Gebühren oder ein unpassender Bargeldstand lassen das Ergebnis offen. Die mittlere Haltedauer zählt Xetra-Tage nach Einstieg bis einschließlich Verkauf für abgeschlossene Positionen.

Der Vorsprung in Euro addiert jeder Reihe ihre eigenen Kosten zurück, bei R2 auch die abgerechneten Papier-KI-Kosten. Stückzahlen und Zeitpunkte bleiben gleich. Die Hochrechnung multipliziert den Kostenanteil am Startkapital mit 250 geteilt durch die Zahl der festen Xetra-Tage. Kurz nach dem Start fallen einmalige Käufe dabei besonders stark ins Gewicht.

## Trennschärfe und Ideen

Ab 20 Tagen zeigt P1 die rechnerische Schwelle für die bisherigen logarithmischen Tagesdifferenzen ab Startkapital. Wie in der Hauptprüfung gelten Bartlett-Gewichte bis Lag 5. Aus der täglichen Newey-West-Streuung ergibt sich 1,75 × σ × 250 / √n. Das ist eine Orientierung bei beobachteter Streuung. Die Hauptprüfung und ihre Stoppregeln bleiben allein maßgeblich.

Die Ideenbilanz folgt gemeinsamen R2-Vorschlägen. Sie verwendet die Platz- und Limitprüfung des Papierdepots und gleicht jeden Tag mit den R2-Belegen ab. Ab belegtem Kauf wird die Kursrendite nach 5 und 20 Xetra-Tagen mit EUNL verglichen, auch nach einem früheren Verkauf. Am geschlossenen Handelsplatz gilt der letzte reguläre Schluss. Fehlende Endkurse und fehlende Modellkosten können die jeweilige Stichprobe verkleinern. Die Nettozeile zieht die vorab belegten Modellkosten in Basispunkten ab. Die tatsächlichen Beratungskosten stehen separat bei R2.

Jeder Einstiegstag erhält dasselbe Gewicht. Das näherungsweise 95-%-Band verwendet den Mittelwert der Tagesmittel plus/minus 1,96 Standardfehler. Bei nur einem Tag bleibt das Band offen. Überlappende Horizonte können auch verschiedene Tage voneinander abhängig machen.

## R2-E im Echtprofil-Takt

Eine eigene Papierrechnung setzt die EUNL-Regel von R1 mit dem 60-%-Deckel des Papierprofils ein. Aktienkäufe sind auf die zehn Profilwerte und zusammen 30 % beschränkt. Kursgewinne erzwingen keinen Verkauf. Es gelten ganze Stücke, mindestens 220 Euro beim Kauf, bis zu drei Positionen und die Wertstellung der Verkaufserlöse. Der Erstaufbau umfasst Käufe am ersten Kauftag, höchstens drei. Danach gelten 24 Orders pro Kalenderjahr einschließlich Verkäufen. Offene Aktien reservieren jeweils einen Verkaufsplatz.

Je Kalenderwoche zählt der erste belegte Papier-Erstaufruf nach Buchungsreihenfolge, zusätzlich der erste an einem fälligen Ausstiegstag. Eine belegte leere Antwort zählt mit. Fristen laufen ab Kauf mindestens 20 Xetra-Tage, ohne Plan 60. Ein am Schluss festgestellter Stopp oder ein erreichtes Ziel wirkt frühestens zum folgenden Schluss. So kann der spätere Schlusskurs keine frühere Auswahl auslösen.

Beide Varianten verwenden genau dieselben Orders. Vom Schlusswert werden einmal die belegten Erstmeinungskosten abgezogen, einmal 1,50 Euro je angefangenem Kalendermonat. Beide Abstände beziehen sich auf R0 nach dessen Kosten und vor Steuern. Die Nebenrechnung prüft den Takt anhand historischer Papierideen. Sie simuliert keine neuen KI-Antworten und liefert kein Urteil.
