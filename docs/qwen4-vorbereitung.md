# Qwen 4 für die lokale Papierauswertung vorbereiten

**Stand 29. Dezember 2026.** Für den Vergleich mit dem großen Modell ist `qwen4:35b-a3b-q4_K_M` vorgesehen. Die [Ollama-Modellliste](https://ollama.com/library/qwen4/tags) nennt rund 37 GB und die Kurzkennung `2590105c1e3f`. Die Sammelnamen `latest` und `35b-a3b` haben andere Kennungen. [Ollama v0.40.21](https://github.com/ollama/ollama/releases/tag/v0.40.21) führt Unterstützung für Qwen4-35B-A3B auf.

Der Dienst behält `qwen3.6:27b-q4_K_M` und `qwen3:8b-q4_K_M`. Eine gespeicherte Reserve zählt nur, wenn Klasse, Quelle und vollständiger SHA-256-Wert zur aktuellen Vorgabe passen und Ollama den lokalen Alias eindeutig bestätigt. Bei fehlendem großen Modell darf weiterhin das geprüfte kleine einspringen. Ältere oder fremde Modellstände können dadurch als Reserve entfallen. Die Wahl der externen Berater bleibt unverändert.

## Vorprüfung im Projektordner

```text
cargo run --locked -p depot_berater -- lokale-ki qwen4-vorpruefung
```

Der Befehl liest die gespeicherte Modellwahl und die hinterlegte Version. Unter Windows verwendet er die GPU-Abfrage des Dienstes. Er startet keinen Ollama-Server, lädt keine Gewichte und schreibt keine Laufzeitdaten. Für den ersten Bau kann Cargo die regulären Projektabhängigkeiten benötigen. Die Laufzeitangabe belegt weder einen laufenden Prozess noch die Integrität der Programmdatei.

Für den vollständigen Manifestabdruck kann derselbe Befehl genau eine HTTPS-Anfrage an die Ollama-Registry stellen.

```text
cargo run --locked -p depot_berater -- lokale-ki qwen4-vorpruefung --manifest
```

Die Anfrage enthält nur den fest vorgegebenen Modellpfad und technische HTTP-Angaben. Der Abruf bleibt auf 64 KiB und zwölf Sekunden begrenzt. Die Vorprüfung folgt keiner Weiterleitung. Sie berechnet SHA-256 über die empfangenen Originalbytes und vergleicht, soweit vorhanden, den Digest im HTTP-Kopf. Fehler oder eine geänderte Kurzkennung führen zu einem Fehlerstatus. Ein erfolgreicher Aufruf belegt nur die ausgeführte Abfrage. Vor einem Modellversuch den vollständigen Wert unabhängig bestätigen und für den Test fest vorgeben. Die Kurzkennung erteilt keine Freigabe.

## Getrennter Versuch vor dem Wechsel

1. **Speicher prüfen.** Bei genau einer Tesla P40 verwendet DepotSchlopf diese Karte allein. Der große Lauf reserviert derzeit 20.480 MiB. Das 37-GB-Paket übersteigt den Gesamtspeicher der P40 mit 24 GiB. Freien Plattenplatz, verfügbaren Arbeitsspeicher, tatsächliche CPU-Auslagerung und Spitzenverbrauch auf der Karte getrennt messen. Aus der Paketgröße lässt sich keine sichere GPU-Reservierung ableiten.
2. **Versuch isolieren.** Eine eigene Modellablage und leere Testdaten verwenden. Die produktiven Alias A und B, `aktives-modell`, das Papierjournal und die bisherigen Lernbelege unverändert lassen. Für den Kandidaten eine eigene TENTAKEL-Modellkennung vorsehen. Derzeit hängt die Kennung von der reservierten Speichergröße ab. Die [Kühlung und Zeitfenster](lokale-ki-kuehlung.md) gelten auch im Versuch.
3. **Gleiche synthetische Eingaben vergleichen.** Jeweils Kaltstart und Folgelauf mit ausgeschaltetem Denken und JSON-Ausgabe messen. Die Kurzprobe mit 2.048 Token, ein Paket aus zehn Meldungen mit 4.096 Token und die S4-Probe mit 32.768 Token getrennt beurteilen. Vollständigkeit, korrekte Belegnummern, Antwortzeiten und Belege je Laufminute protokollieren. Die Kurzprobe allein reicht für S4 nicht aus.
4. **Rückkehr erproben.** Bei falschem Abdruck, fehlender GPU-Zusage, Zeitüberschreitung, Speicherfehler oder ungültiger Antwort bleibt der Versuch offen. Entladung und Prozessende bestätigen, anschließend den bisherigen Modellstand erneut prüfen. Eine Antwort der Reserve zählt nie als Qwen-4-Erfolg. Die [Papierprüfung](qwen-papierlernen.md) trennt Modellabdrücke und sperrt bei gemischten Stichproben den Bestätigungshinweis.

Die Vorprüfung endet vor diesem Versuch. Ein späterer Wechsel braucht einen geprüften Modellabdruck sowie Messwerte für die konkrete Hardware. Aus dem Versuch entstehen keine Orders und keine bezahlten Ersatzanfragen.
