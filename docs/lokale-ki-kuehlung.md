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

### Wenn Windows den Stopp von Ollama nicht bestätigt

Nach einem fehlgeschlagenen Stoppversuch kann der Aufseher den Prozessbaum einmal erneut beenden, solange der eigene Server noch läuft. Beide Versuche teilen sich drei Sekunden. Das Ende des Servers allein belegt nicht, dass auch alle Unterprozesse beendet sind.

Beim regulären Entladen und nach einer Budgetpause kann GPUSchlopf das Ende des registrierten Prozessbaums unabhängig bestätigen. Der Auftrag, die ursprüngliche Sitzung, die Dienstgeneration und der letzte abgeschlossene Rechenschritt müssen zusammenpassen. Die Arbeitsverbindung und die Prozessüberwachung können zeitversetzt schließen. DepotSchlopf fragt bei passenden Übergangsmeldungen innerhalb von drei Sekunden bis zu fünfmal nach. Erst wenn die Ressourcen des Auftrags nachweislich frei sind, meldet es einen Abbruch nach und prüft die Antwort. Gespeicherte Auswertungen bleiben erhalten.

Wenn das Modell entladen wurde, Ergebnisse gespeichert sind und GPUSchlopf den Abbruch und die freien Ressourcen bei betriebsbereiter GPU bestätigt, gilt wieder die Planung für den ursprünglichen Anlass. Beim regulären Entladen sind für zehn Minuten mindestens 20 °C Reserve notwendig. Die Schaltwarte zeigt die unabhängige Bestätigung im technischen Laufabschluss. Ohne diesen Nachweis oder bei einer Zeitüberschreitung des Aufsehers bleibt die längere Pause bestehen.

## Grenzen

Die Werte sind Stichproben. Kurze Spitzen zwischen Messungen, blockierte Lüfter und die Temperatur anderer Komponenten lassen sich damit nicht zuverlässig erkennen. Der [NVIDIA-Treiber](https://docs.nvidia.com/deploy/nvidia-smi/index.html) meldet die vorgesehene Lüfterleistung in Prozent. DepotSchlopf verstellt weder Lüfter noch Leistungsgrenzen. Es übernimmt keine Gerätekennungen aus der Abfrage in den Betriebsstand. Hardware-Schutzfunktionen bleiben erforderlich.

## Modell und Arbeitszeit

Bei genau einer erkannten Tesla P40 verwendet DepotSchlopf ihren freien Speicher zur Modellauswahl und beschränkt die CUDA-Auswahl seines eigenen Ollama-Servers über die Gerätekennung auf diese Karte. Mehrere P40, eine ungültige Kennung oder eine widersprechende CUDA-Vorgabe verhindern diesen Start. Ohne P40 bleibt die bisherige Auswahl erhalten. Die Zuweisung belegt keine tatsächliche GPU-Auslastung. Der externe P40-Lüfter wird weder gemessen noch verstellt.

Bei einem vollen regulären Paket halbiert DepotSchlopf die Paketgröße ab 45 Sekunden Bearbeitungszeit, mindestens auf einen Beleg. Dafür zieht das Programm eine plausible Ladezeit ab. Für das GPU-Fenster zählt immer die volle Dauer. Braucht ein volles Paket einschließlich Laden höchstens 15 Sekunden, wächst die Größe um einen Beleg bis auf zehn, im Sparbetrieb bis auf drei.

Ein kleiner Restbestand, die Begrenzung der Eingabegröße und die Zeitmessung in späten Folgefenstern ändern die reguläre Paketgröße nicht. Bei einer GPU-Pause oder einem Abbruch bleibt die zuletzt ermittelte Größe erhalten. Format-, Kontext- und Speicherprobleme können weiterhin kleinere Pakete auslösen.

Ab Sekunde 128 kann DepotSchlopf für das geladene Modell kurze Folgepakete anfragen. Die beiden vorigen Folgepakete müssen jeweils innerhalb von zwölf Sekunden erfolgreich gespeichert worden sein. Das letzte darf weniger als fünf Sekunden zurückliegen. Ein kurzes Paket hat höchstens drei Belege und überschreitet weder Belegzahl noch Eingabegröße der beiden Vergleichspakete. TENTAKEL muss genau 20 Sekunden zusagen. Eine Sekunde bleibt als Reserve. GpuSchlopf entscheidet, ob reguläres oder zusätzliches Budget verfügbar ist. Der letzte Ausgang nennt die Zahl der in kurzen Fenstern ausgewerteten Belege. Ein Fehler beendet die Folge. Die reguläre Abschlussreserve bleibt erhalten.

Wenn eine lokale Tagesnotiz fällig ist, liegt ihr Zeitfenster vor der S4-Probe. Im Speichersparmodus verwendet die Notiz bis zu 1.500 Byte für Aufgabe und vollständige Belege sowie ein Kontextfenster von 2.048 Token. Bei Überlänge entfällt die Anfrage. Es gibt keinen Wechsel zu einem größeren Kontext oder zu einem externen Berater. Im regulären Abendlauf hat die eingeschaltete S4-Probe beim großen Modell Vorrang vor den Belegpaketen. Sie erhält bis zu 90 Sekunden nach der Vorbereitung, höchstens bis zur bisherigen Paketstartgrenze. Ungenutzte Zeit bleibt für Belege. Ein unvollständiger Vergleich zählt nicht. Es gibt keinen zweiten Versuch nach Beginn der Tagesprobe.

## Messwerte lesen

- Die geschätzten Wattstunden je Karte umfassen alle Verbraucher auf dieser Karte zwischen erster und letzter Messung. DepotSchlopf mittelt je zwei benachbarte Leistungswerte und berücksichtigt den gemessenen Zeitabstand. Bei fehlenden Leistungsdaten entfällt die Schätzung.
- Die Ollama-Ladezeit summiert die gemeldeten Ladezeiten der beantworteten Analyse- und Lernanfragen. Installation und Download sind darin nicht enthalten.
- Der Rückstand vergleicht die offenen Belege des ältesten und jüngsten der letzten zwei bis drei produktiven Läufe. Neue Meldungen können ihn trotz erfolgreicher Arbeit vergrößern.

## Durchsatz und Stromkosten

Bei zwei bis zehn reinen Meldungen verwendet Ollama kurze Zeilen für Nummer, Art, ISIN und Richtung. Der Berater stellt die normale Antwortstruktur vor der Prüfung im Dienst wieder her. Fehlen Nummern oder kommen sie doppelt vor, greift die vorhandene Paketverkleinerung. Einzelbelege und gemischte Pakete behalten ihre ausführliche Bearbeitung. Kurze Papierprüfungen mit höchstens 3.000 Eingabebytes nutzen dasselbe Kontextfenster wie normale Belegpakete. Die große S4-Abendprobe behält ihren eigenen Kontext.

Der Betriebsstand und **NeuroSchlopf → Lokale Analysen** unterscheiden drei Messungen.

- Die zwölf jüngsten Versuche mit offenen Belegen zeigen die Veränderung des Rückstands einschließlich Zugängen und Pausen. Auch übersprungene Belege können den Rückstand mindern. Eine Restzeit erscheint nur, wenn für jeden Lauf nach dem Ausgangspunkt null Auslassungen belegt sind und die gespeicherten Auswertungen den jeweiligen Abbau erklären.
- Die drei jüngsten produktiven Läufe zeigen die Geschwindigkeit der gespeicherten Auswertungen ohne Leerläufe.
- Die Aufwandsmessung summiert bis zu zwölf lokale Laufversuche seit dem Update, einschließlich Leerläufen, Vorbereitungen und Unterbrechungen. Sie nennt gespeicherte und übersprungene Belege getrennt. Belege je Laufminute beziehen sich nur auf gespeicherte Auswertungen und die gesamte gemessene Laufzeit. Pausen zwischen Läufen zählen hier nicht.

Der GPU-Verbrauch ist die Summe der über die Messintervalle integrierten Leistungen aller überwachten Karten. Andere GPU-Aufgaben und Grundlast sind darin enthalten. CPU, übriger Rechner und Zeiten außerhalb der Sensorintervalle fehlen. Bei Messlücken zeigt DepotSchlopf die Zahl der messbaren Läufe und gegebenenfalls deren Teilsumme. Der Gesamtpreis bleibt dann offen. Sind alle Läufe messbar, ein Tarif hinterlegt und mindestens ein Beleg ausgewertet, zeigt der Bericht zusätzlich die geschätzten GPU-Stromkosten je 100 ausgewertete Belege. Darin stecken auch die gemessenen Kosten der Versuche ohne Ergebnis. Ein optionaler Tarif unter **Deine Aufgaben → Jederzeit → Lokale KI → GPU-Stromkosten schätzen** gilt für das gesamte Fenster. Ein leeres Feld löscht ihn. Die Schätzung verändert weder Journal noch Budget.

Pro börsenfreiem Tag ist höchstens eine lokale Modellfrage für die Tagesnotiz vorgesehen. Verweigert die GPU-Verwaltung die Anfrage eindeutig vor dem Start, kann die nächste reguläre Prüfung sie nachholen. Nach einem gestarteten oder unklaren Versuch bleibt auch bei einem Planwechsel die externe Automatik für diesen Tag gesperrt. Eine vollständige Notiz setzt einen gültigen Belegbezug und eine geprüfte lokale Ablage voraus. Manuell bestätigte externe Anfragen sind davon ausgenommen. Die Kostenübersicht der Vorbereitung zählt separat die letzten 30 Kalendertage bis zur letzten Journalprüfung. Manuelle externe Vorbereitungen sind mitgezählt. Eine lokale Notiz belegt keinen bestimmten eingesparten Betrag. Für einen Vergleich die Zahl der lokalen Tage, abgerechneten Aufrufe und offenen Reservierungen sowie die Zeiträume prüfen.
