# DepotSchlopf · TENTAKEL 1.1.0 r21 · P9

## Entscheidung

Der Laborclient meldet bei Anfrage 21 nach bestätigter Belegung durch andere den nächsten Abstand korrekt an. Nach jeder eindeutigen Absage mit Code 2 wächst er von 10 über 20 und 30 auf höchstens 40 ms. Nach Erfolg geht er auf 10 ms zurück. Jeder neue Versuch erhält eine neue Kennung. Keine Verlängerung der eigenen Belegung als Belohnung fürs Warten. Diese Regel ist ein Versuchskandidat. Wegen der längeren Spitzenzeiten noch nicht als Standard übernehmen.

Bei sechs Paketen für A und vier für B mit je 6000 MiB pro Modell sinken As Platzanfragen im Median von 23 auf 11, die Absagen beider Seiten von 40 auf 28. B erhält sein erstes Fenster nach 145,33 statt 145,04 ms und ist im Median nach 420,70 statt 422,69 ms fertig. Die gemeinsame Medianzeit sinkt um 1,18 ms, das 95. Perzentil steigt um 33,60 ms. Bei nur zwei Paketen für B steigt das gemeinsame p95 ebenfalls, von 463,30 auf 497,03 ms. Bei je 3000 MiB treten keine Absagen auf. Die wenigen Millisekunden Differenz im Median sind kein belastbarer Geschwindigkeitsgewinn. Weniger Platzanfragen sparen hier weitere Ablehnungen im dauerhaften Auftragsbuch. CPU und Energie wurden nicht gemessen.

## Statusleitung ab 1.1.0

Dienst zuerst auf r21 umstellen. Transport 5 mit 64 Byte bleibt bestehen. Der Client verlangt 1.1.0 und den passenden Leitungsmodus. Kein Rückfall auf 1.0.0. Der Rust-Versuch baut pro Client beim ersten Abgleich eine getrennte Statusleitung auf und nutzt sie erneut. Statusabfragen verwenden ausschließlich 20. Die ursprüngliche Arbeitssitzung bleibt für 26 erhalten. Der Versuch prüft gleiche Generation, getrennte Sitzungen, Ergebnis und Speicherfreigabe. Beide Wartevarianten verwenden dieselbe Statuslogik. Daraus lässt sich kein Geschwindigkeitsgewinn gegenüber r20 ableiten.

Das separate Modell statusleitung.py prüft Versions- und Modusfehler, die Gültigkeit sowie den Wechsel der Dienstgeneration. Alte Anzeigen verwerfen und offene Kennungen gezielt klären. Ein allgemeines Grün erteilt kein Startrecht. Bei Timeout oder ungültiger Meldung die Verbindung verwerfen und erst bei neuem Bedarf aufbauen. Je Anlass eine Antwort für alle Anzeigen, ohne zusätzlichen Zeittakt.

## Fehlerbehandlung mit r21

Die Rohantwort prüft der r21-Adapter. Die Entscheidungsmodelle nutzen dafür das Signal adapter_ok. Erst nach gültiger Antwort darf der Client einen Rückgabecode auswerten. Auch eine scheinbare Zusage oder Platzabsage mit widersprüchlicher UUID, Auswahl, Dauer oder ungültigen Restfeldern lässt den Ausgang offen. Leitung verwerfen, übrige Arbeit sperren, bereits laufende Arbeit kontrolliert stoppen und die ursprüngliche Zuordnung gezielt klären. Keine zusätzliche Abfrage im Erfolgsfall.

Das Auftragsbuch bleibt Sache des Dienstes. Bei fehlender Einzeldatei oder beschädigter Folge keine eigene Reparatur, keine Ersatzkennung und kein automatischer Neustart der Arbeit. Nach Verlust beider Dateien kann der Dienst den Fall nicht von einer Ersteinrichtung unterscheiden. Darum muss eine lokal offene Kennung auch dann gesperrt bleiben, wenn der neue Dienst allgemein bereit meldet.

## Grenzen für den späteren Adapter

- Nur 21 mit eindeutiger Platzabsage darf die Staffelung auslösen. Keine Übertragung auf Schritt 23. Dort gelten das gewährte Fenster, die Warteangabe und die Regeln für Schrittnummern. Code 4 stoppt neue Arbeit. Eine unklare Annahme wird gezielt abgeglichen.
- Die vorhandene Ablaufsteuerung erhält eine monotone Fälligkeit. Vor Versand erneut Aus, Abbruch, Frist inklusive Abbaureserve und offene Kennung prüfen. Kein neuer Statustakt und kein Schlafen im UI- oder Handelspfad. Das Rust-Labor nutzt kurze Wartezeiten ausschließlich zur Simulation.
- Identität und lokale Ergebnisbelege sichern. Seit r19 speichert der Dienst die Schrittnummer vor Zusage 23. 24 und 25 ändern den laufenden Auftragszustand im Arbeitsspeicher. Nach Neustart ohne 26 sind Ausgang und Freigabe getrennt zu klären. Weder ein neuer Start noch eine zweite Ausführung aus einer bloßen Schrittnummer. 25 gibt keine Speicherfreigabe. Kein zweites Dienstjournal auf Depotseite.
- Temperatur, Gerätekennung und eigener Prozessabbau bleiben lokal abgesichert. Seit r19 spart der Dienst nur die für den Dienst entbehrlichen Diagnosedaten. Kein Ersatz der lokalen Schutzlogik.
- Vor P10 unter Windows mit realer GPU unterschiedliche Lasten, Startversatz und Wartefristen testen. Engere obere Warteabstände gegen die feste Referenz prüfen. Keine Frist aus Laborwerten ableiten.

## Prüfstand und Wiederholung

r21 54904729cf7fc81f5b5fe2874a1f6474db6e1ffe, Linux Release für den Vergleich, Debug für die 81 Bibliotheks- und Programmtests. Im Prüfprotokoll ist der lokale Quellpfad entfernt. Dienstkern mit simulierten Geräten und anonymen Prozessleitungen. A ist die Depotrolle, B bleibt unverändert bei 10 ms. Karte mit 7000 MiB frei, 40 ms Vorbereitung, 30 ms je Paket. B startet nach der ersten Platzvergabe an A. Zwei Pakete je Belegung in beiden Varianten als Vergleichskontrolle. Die Freigabe wird nur im Labor im 2-ms-Abstand geprüft. Keine echte Modellrechnung. 20 Durchgänge pro Kombination in rotierender Reihenfolge. p95 ist der 19. sortierte Wert. Kein direkter Versionsvergleich mit r18.

Labor.log enthält Variante 0 fest oder 1 gestaffelt, Runde, MiB je Modell, Pakete B, erste Zusage für B, Gesamtzeit, Modellladungen, Platzanfragen A und B, längste Lücke von B zwischen zwei Belegungen und Zeit bis B fertig ist. Zeiten im Log in Mikrosekunden, in den CSV-Dateien in Millisekunden. Bei nur einer Belegung ist die Lücke 0. Differenzen.csv vergleicht dieselbe Runde mit der festen Referenz.

platz.py und entscheidung.py sind eigenständige Entscheidungsmodelle ohne produktive Persistenz. Die Intervallwerte sind Laborparameter. Der Rust-Test vergleich21.rs misst die Staffelung separat. Er prüft die Paketanzahlen und vollständige Freigabe. labor.py arbeitet auf einer temporären Kopie des entpackten r21-Quellordners. Im Verzeichnis docs/neuroschlopf/tentakel-p9 in einer separaten Arbeitskopie mit Python ab 3.10, Rust und Cargo ausführen. Für reine Neuauswertung den vierten Befehl auslassen.

    python entscheidung.py
    python platz.py
    python statusleitung.py
    python labor.py PFAD_ZUM_ORDNER_GPUSchlopf-r21
    python auswertung.py
