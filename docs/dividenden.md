# Historische Xetra-Dividenden im Analyseexport

## B6.4 nachladen

Im Projektordner am besten vor dem ersten Alpha-Vantage-Abruf des Tages ausführen.

```powershell
cargo run --locked -p depot_sammler -- dividenden
```

Der Sammler nutzt das vorhandene Windows-Geheimnis für Alpha Vantage und die zehn Xetra-Symbole des Papierprofils. Bei 20 möglichen Tagesabrufen und 14 reservierten Plätzen bleiben höchstens sechs Abrufe mit 15 Sekunden Abstand. Fehlende oder beschädigte Reihen zuerst, danach die älteste. Vor jedem Versuch wird die Reserve unter Sperre erneut geprüft. Er lässt im gemeinsamen Tageskontingent Platz für einen vollständigen Xetra-Lauf und den Ergebniskalender. Bei aktiver Kurssperre, unzureichendem Kontingent oder nicht verwertbarer Antwort hält er an. Die Verfügbarkeit von [DIVIDENDS](https://www.alphavantage.co/documentation/#dividends) hängt von Symbol und Zugang ab.

Anschließend den Analyseexport öffnen. Der Abschnitt B6.4 führt je ISIN den ersten erfassten Ex-Tag und den Abruf auf. Weitere Läufe an Folgetagen vervollständigen die Historie. Eine Antwort mit Zugangsdaten wird vor der Ablage verworfen und der Lauf beendet. Dieser isolierte Abruf erzeugt keine Handelskurse und hebt keine Sperren auf. Kein Abruf beim Export, keine automatische Wiederholung. Lokale Rohbelege liegen unter `daten/b64-<ISIN>-<Sekunden>.json`. Pro Aktie zählt der jüngste Abruf bis zum Exportzeitpunkt. Ist er beschädigt, bleibt die Reihe offen. Die Rohdateien bleiben lokal.

## Auswertung

- Der Kursvergleich bleibt separat. B6.4 nutzt dieselben unbereinigten Kurse, Limits, Stückzahlen und Kosten. EUNL bekommt keine weitere Ausschüttung.
- Anspruch je Position bei Kauf vor und Verkauf frühestens am Ex-Tag. Bewertung zum Bruttobetrag, je Ausschüttung und Position auf Cent abgerundet. Bis zum Zahlungstag ist der Anspruch eine Forderung. Fehlt der Zahlungstag, bleibt er eine Forderung. Kein Zins, keine Steuer und keine Wiederanlage.
- Das Momentum verwendet die Kursänderung plus Ansprüche innerhalb des Rangfensters, geteilt durch den ursprünglichen Kurs. Der Trend vergleicht den Kurs zuzüglich aufgelaufener Ansprüche mit dem Mittel derselben Reihe. Der Ausführungskurs bleibt unverändert.
- Ab 2015, frühestens ab dem ersten erfassten Ex-Tag je Wert. Fehlende Reihen, uneindeutige Ex-Tage, Kursbrüche und lückenhafte Fenster schränken den Vergleich ein. Ein vollständiges vergangenes Jahr ohne Ausschüttungsbeleg bleibt für die Ertragsrechnung offen, auch wenn tatsächlich nichts ausgeschüttet wurde. Einzelne fehlende oder nachträglich korrigierte Ausschüttungen sind nicht sicher erkennbar. Bei fehlender Währungsangabe wird für die festgelegten deutschen Xetra-Aktien EUR angenommen.
- Rückblick mit der heutigen Auswahlliste und dem jeweils letzten Datenstand. Die überlappenden Fenster sind keine unabhängigen Versuche. Kein Nachweis historischer Informationsverfügbarkeit oder einer Überrendite und keine Handelsfreigabe.

## Datenprüfung für B6.5 und B6.6

[STOXX](https://www.stoxx.com/document/Indices/Common/Indexguide/Historical_Index_Compositions.pdf) nennt im DAX-Änderungsprotokoll Ankündigungs- und Wirksamkeitstage. Zur Rekonstruktion ab 2015 braucht es außerdem einen geprüften Anfangsbestand und die Zuordnung der historischen Aktiengattungen, ISIN und Symbolwechsel. Die Erweiterung auf 40 Werte ist zu berücksichtigen.

Beispiel Wirecard, DE0007472060. Aufnahme am 24.09.2018 und Austritt am 24.08.2020. Die [Börsenbekanntmachung](https://www.cashmarket.deutsche-boerse.com/resource/blob/2398170/3530bf77147d95237abbfa00a56b0c00/data/Del_Announcement.pdf) zur Einstellung auf XETR nennt erst den 07.01.2021. Indexaustritt, letzte Ausführung und wirtschaftliches Ende getrennt belegen.

Alpha Vantage beschreibt LISTING_STATUS für US-Papiere. [EODHD](https://eodhd.com/financial-academy/financial-faq/historical-stock-prices-for-delisted-companies) weist für ausländische Werte eine kürzere typische Historie aus. Eine geschlossene Xetra-Historie seit 2015 einschließlich Delistings und Abfindungen ist damit nicht belegt. Vor der Berechnung je Titel Kurse, Umtausch, Barausgleich und offene Restansprüche prüfen. Ungeklärte Abgänge gesondert ausweisen und keine Ersatzwerte nachrücken lassen.
