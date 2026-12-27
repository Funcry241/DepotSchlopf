# Kühlpause der lokalen KI

Bei offenen Belegen startet die lokale KI im regulären Betrieb rund um die Uhr standardmäßig alle 30 Minuten für bis zu etwa 4 Minuten und 30 Sekunden, auch am Wochenende. Die Vorbereitung zählt mit. Die letzten 50 Sekunden sind für Statusabfrage, Entladen und Beenden reserviert. Ohne Arbeit bleibt sie in Ruhe. Der Modus „Nur abends prüfen“ bleibt wählbar. Eine vor dem Update gespeicherte Sperrfrist läuft einmalig zu Ende.

Unter **NeuroSchlopf → Lokale Analysen** und im Betriebsstand stehen der letzte GPU-Messwert sowie die höchsten gemessenen Temperaturen, Leistungswerte und Lüftersollwerte des Laufs. Die Anzeige behält diese Werte bis zum nächsten Lauf oder Dienstneustart. Der letzte Ausgang bleibt auf dem Rechner gespeichert. Ein Strich bedeutet, dass der Treiber diesen Wert nicht liefert.

## Wann pausiert die KI?

- Vor der Modellvorbereitung und während des Laufs liest DepotSchlopf unter Windows die NVIDIA-Sensoren mit `nvidia-smi -q -x`. Zwischen zwei Abrufen liegen drei Sekunden. Im Leerlauf, in der Kühlpause und beim Öffnen der Anzeige erfolgen keine Abfragen.
- Die Software pausiert fünf Grad unter der niedrigsten gemeldeten Betriebs- oder Drosselgrenze, spätestens bei 70 °C. Bei relativen Angaben wird der verbleibende Abstand (T.Limit) zur GPU-Temperatur addiert. Ohne bekannte Grenze verwendet die Anwendung 70 °C. Diese Werte sind Vorsichtsentscheidungen von DepotSchlopf.
- Jeder Start verlangt mindestens zehn Grad Abstand zur Pausengrenze. Bei einer Pausengrenze von 70 °C startet die KI also erst bei höchstens 60 °C. Bei mehreren NVIDIA-Karten zählt die knappste Reserve. Die Anzeige führt die Spitzenwerte je Karte getrennt.
- Fehlende oder ungültige Temperaturen, eine geänderte Kartenanzahl während des Laufs oder ein abgebrochener Sensorabruf verhindern die weitere Analyse. Leistung und Lüfterangaben sind optional.
- DepotSchlopf beendet die eigene Modellanfrage und fährt seinen Ollama-Server herunter. Gesicherte Pakete bleiben erhalten. Offene Belege werden beim nächsten regulären Termin nach ausreichender Abkühlung automatisch nachgeholt.

## Frühere Prüfung bei Rückstand

Nur wenn TENTAKEL den Abschluss bestätigt, Belege offen bleiben und die Einstellungen unverändert sind, kann die nächste Prüfung früher stattfinden. Im Abendmodus bleibt es beim Abendtermin. Für die Planung zählt die kleinste Reserve zwischen Pausengrenze und gemessener Spitzentemperatur aller Karten. Beim nächsten Start prüft DepotSchlopf die Temperaturen und die GPU-Zusage erneut.

| Reserve nach einem produktiven Lauf | Beispiel bei 70 °C Pausengrenze | Früheste Prüfung ab Start |
|---|---|---|
| Mindestens 20 °C | bis 50 °C | 10 Minuten |
| Mindestens 15 °C | über 50 bis 55 °C | 15 Minuten |
| Weniger als 15 °C | über 55 °C | 30 Minuten |

Nach einer Unterbrechung durch eine Dienstaufgabe oder einer Budgetpause kann DepotSchlopf bei mindestens 15 °C Reserve auch ohne fertiges Paket nach frühestens zehn Minuten erneut prüfen. Ab dem Abschluss bleiben mindestens fünf Minuten Ruhe. Eine längere gemeldete Budgetpause und bestehende fremde Sperren haben Vorrang. Bei fehlender Messung, ungeklärtem Abschluss oder Kühlpause gibt es keine Beschleunigung.

## Grenzen

Die Werte sind Stichproben. Kurze Spitzen zwischen Messungen, blockierte Lüfter und die Temperatur anderer Komponenten lassen sich damit nicht zuverlässig erkennen. Der [NVIDIA-Treiber](https://docs.nvidia.com/deploy/nvidia-smi/index.html) meldet die vorgesehene Lüfterleistung in Prozent. DepotSchlopf verstellt weder Lüfter noch Leistungsgrenzen. Es übernimmt keine Gerätekennungen aus der Abfrage in den Betriebsstand. Hardware-Schutzfunktionen bleiben erforderlich.

## Modell und Arbeitszeit

Bei genau einer erkannten Tesla P40 verwendet DepotSchlopf ihren freien Speicher zur Modellauswahl und beschränkt die CUDA-Auswahl seines eigenen Ollama-Servers über die Gerätekennung auf diese Karte. Mehrere P40, eine ungültige Kennung oder eine widersprechende CUDA-Vorgabe verhindern diesen Start. Ohne P40 bleibt die bisherige Auswahl erhalten. Die Zuweisung belegt keine tatsächliche GPU-Auslastung. Der externe P40-Lüfter wird weder gemessen noch verstellt.

Die Paketgröße sinkt ab 45 Sekunden auf die Hälfte der verarbeiteten Anzahl, mindestens einen Beleg. Nach einem vollen Paket in höchstens 15 Sekunden wächst sie um einen Beleg bis auf zehn, im Sparbetrieb bis auf drei. Die Größen- und Zeitgrenzen gelten weiterhin.

Ab Sekunde 128 kann DepotSchlopf für das geladene Modell kurze Folgepakete anfragen. Die beiden vorigen Folgepakete müssen jeweils innerhalb von zwölf Sekunden erfolgreich gespeichert worden sein. Das letzte darf weniger als fünf Sekunden zurückliegen. Ein kurzes Paket hat höchstens drei Belege und überschreitet weder Belegzahl noch Eingabegröße der beiden Vergleichspakete. TENTAKEL muss genau 20 Sekunden zusagen. Eine Sekunde bleibt als Reserve. GPUSchlopf entscheidet, ob reguläres oder zusätzliches Budget verfügbar ist. Der letzte Ausgang nennt die Zahl der in kurzen Fenstern ausgewerteten Belege. Ein Fehler beendet die Folge. Die reguläre Abschlussreserve bleibt erhalten.

Im regulären Abendlauf mit offenen Belegen hat die eingeschaltete S4-Probe beim großen Modell Vorrang. Sie erhält bis zu 90 Sekunden nach der Vorbereitung, höchstens bis zur bisherigen Paketstartgrenze. Ungenutzte Zeit bleibt für Belege. Ein unvollständiger Vergleich zählt nicht. Es gibt keinen zweiten Versuch nach Beginn der Tagesprobe.

## Messwerte lesen

- Die geschätzten Wattstunden je Karte umfassen alle Verbraucher auf dieser Karte zwischen erster und letzter Messung. DepotSchlopf mittelt je zwei benachbarte Leistungswerte und berücksichtigt den gemessenen Zeitabstand. Bei fehlenden Leistungsdaten entfällt die Schätzung.
- Die Ollama-Ladezeit summiert die gemeldeten Ladezeiten der beantworteten Analyse- und Lernanfragen. Installation und Download sind darin nicht enthalten.
- Der Rückstand vergleicht die offenen Belege des ältesten und jüngsten der letzten zwei bis drei produktiven Läufe. Neue Meldungen können ihn trotz erfolgreicher Arbeit vergrößern.
