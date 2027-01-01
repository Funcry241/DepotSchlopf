# Qwen 4 für die lokale Papierauswertung vorbereiten

**Stand 1. Januar 2027.** Für den Vergleich mit dem großen Modell ist `qwen4:35b-a3b-q4_K_M` vorgesehen. Die [Ollama-Modellliste](https://ollama.com/library/qwen4/tags) nennt rund 37 GB und die Kurzkennung `2590105c1e3f`. Die Sammelnamen `latest` und `35b-a3b` haben andere Kennungen. [Ollama v0.40.21](https://github.com/ollama/ollama/releases/tag/v0.40.21) führt Unterstützung für Qwen4-35B-A3B auf.

Der Dienst behält `qwen3.6:27b-q4_K_M` und `qwen3:8b-q4_K_M`. Eine gespeicherte Reserve zählt nur, wenn Klasse, Quelle und vollständiger SHA-256-Wert zur aktuellen Vorgabe passen und Ollama den lokalen Alias eindeutig bestätigt. Bei fehlendem großen Modell darf weiterhin das geprüfte kleine einspringen. Ältere oder fremde Modellstände können dadurch als Reserve entfallen. Die Wahl der externen Berater bleibt unverändert.

## Direkt aus der Schaltwarte herunterladen

Unter **Einrichtung → Qwen 4 → Qwen 4 herunterladen** startet der Abruf unter Windows auch tagsüber. Der Klick startet den Download und plant nach erfolgreichem Abschluss einen einmaligen Nachtvergleich. Dafür müssen Dienst und lokale Analyse frei sein. Die Schaltwarte bleibt geöffnet. Der Download benötigt beim ersten Mal mindestens 45 GB freien Platz, eine geeignete lokale Ollama-Installation und die freie P40. Er dauert höchstens drei Stunden. Währenddessen pausieren lokale Analysen.

Der Balken zählt die gemeldeten Bytes aller Paketbestandteile zusammen. Die Restzeit ist eine Schätzung. **Download abbrechen** öffnet die Rückfrage im Browser. Bei Bestätigung schließt der Dienst die Steuerleitung genau dieses Laufs. Während einer laufenden Prüfung kann der Abbruch kurz dauern. Das Schließen des Browserfensters beendet den Download nicht. Mit **Weiterladen** verwendet der Dienst den vorhandenen Eingang mit demselben Manifest weiter.

Ollama ab 0.40.21 ist erforderlich. Bei der Windows-Ablage von 0.40.21 prüft DepotSchlopf das Original unter `manifests-v2/ollama.com/library` und den zugehörigen Manifestblock in `blobs`. Der zusätzliche Eintrag unter `manifests/registry.ollama.ai/library` darf bei Qwen 4 nur das Original oder dessen Kompatibilitätsfassung mit dem passenden Manifestverweis enthalten. Für die Kopie von Qwen 3.6 hat ebenfalls das Original Vorrang. Ein falscher V2-Abdruck beendet den Versuch.

## Sofort vergleichen

Unter **Einrichtung → Qwen 4 → Jetzt testen** lässt sich der Vergleich nach dem Download auch tagsüber starten. Ein erfolgreicher Soforttest erledigt einen bereits eingeplanten Nachtvergleich. Bei Startfehler, Abbruch, Dienstneustart oder fehlendem Ergebnis bleibt der bisherige Nachtauftrag mit derselben Frist und den verbleibenden Versuchen erhalten. Ohne Auftrag entsteht keiner. Eine Änderung am Papierjournal bricht den Test ab. Während des Tests pausiert die lokale Zuarbeit bis zu 25 Minuten. Bei einem beschäftigten Dienst bleibt der Auftrag unverändert.

Der Soforttest hat dieselben Schutzprüfungen, die gleiche Begrenzung auf 25 Minuten und dieselbe Kühlpause von 30 Minuten wie der Nachtvergleich. **Vergleich abbrechen** beendet den laufenden Versuch. Das Ergebnis erscheint in der Einrichtung und unter Lokale Analysen. Qwen 3.6 bleibt aktiv.

## Automatischer Nachtvergleich

**Den PC eingeschaltet und wach lassen. Der Dienst bleibt geöffnet.** Das Browserfenster kann geschlossen werden. Ein erfolgreich abgeschlossener Download in der Schaltwarte hinterlegt den Auftrag in `daten/lokale-ki/nachtvergleich-v1`. Wer das Modell mit einer älteren Version geladen hat, kann unter **Einrichtung → Qwen 4 → Nachtvergleich einplanen** einmalig die vorhandenen Dateien verwenden. Dort lässt sich der Auftrag auch abbrechen.

Der Dienst startet bei Leerlauf ab 01:00 Uhr und vor 04:35 Uhr Frankfurter Zeit. Damit bleiben vor 05:00 Uhr mindestens 25 Minuten. Die Messung läuft in einem getrennten Prozess. Der Dienst bleibt erreichbar. Produktive lokale Analysen warten. Für beide Modelle gelten die Kühlgrenzen, die Kontrolle des Papierjournals und bei aktivem TENTAKEL die GPU-Zusage für den jeweiligen Serverprozess. Ein Abbruch der Steuerleitung beendet den Versuch. Bei einer vorübergehenden Sperre oder Überschreitung der 25 Minuten folgt höchstens ein weiterer Versuch nach mindestens 30 Minuten im nächsten verfügbaren Nachtfenster. Wird der Dienst während der Messung beendet, erscheint der Lauf als unterbrochen.

Der automatische Vergleich prüft das lokale Paket gegen den in [PR #943](https://github.com/Funcry241/DepotSchlopf/pull/943) unabhängig bestätigten Manifestabdruck `2590105c1e3ff8b0af8a47323af2ad954b1d4d547ff93b56ec765f9967d397cd` und die einzelnen Dateien gegen das Manifest. Er übernimmt den vollständigen Eingang ohne erneuten Download und bereitet die Testkopie von Qwen 3.6 vor. Für fehlende Dateien muss zusätzlich zu ihrer Größe eine Reserve von 5 GB frei bleiben.

**Einrichtung → Qwen 4** und **NeuroSchlopf → Lokale Analysen** zeigen das Ergebnis mit dem mittleren Zeitunterschied über beide gleich großen Läufe und einer Empfehlung. In der Einrichtung lassen sich die Einzelwerte und Fehlerdetails aufklappen und kopieren. **Aufgaben** verlinkt nur bei Handlungsbedarf zur Einrichtung. Das Ergebnis bewertet die technische Eignung. Die inhaltliche Richtigkeit muss separat geprüft werden. Der ausführliche Bericht liegt nach erfolgreichem Lauf unter `daten/lokale-ki/qwen4-<Zeit>.txt`. Die produktive Modellwahl bleibt unverändert.

## Optionale manuelle Vorprüfung im Projektordner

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

## Alternative für die manuelle Nachtmessung mit Papierbelegen

Unter Windows meldet `cargo run --locked -p depot_berater -- lokale-ki qwen4-messung` zunächst den freien Platz auf dem Datenlaufwerk. Vor einem **separaten** Download von rund 37 GB müssen mindestens 45 GB frei sein und Otter muss ihn einmalig bestätigen. Die Messung selbst lädt nichts herunter. Qwen 4 muss unter `daten/lokal/qwen4-messung/modelle` bereitstehen. Vor dem ersten Modellstart kopiert die Messung Qwen 3.6 aus `daten/lokal/modelle` selbst. Sie prüft Manifest und Dateien per SHA-256 und benötigt für fehlende Dateien zusätzlich 5 GB Reserve. Bereits vorhandene Dateien werden geprüft und nicht überschrieben. Bei Abbruch können fertig geprüfte Bestandteile im Testordner bleiben. Das Manifest wird zuletzt übernommen. Die aktive Modellwahl bleibt unverändert.

Bei ruhendem Dienst und ruhender GPU zwischen 01 und 05 Uhr Frankfurter Zeit den unabhängig bestätigten vollständigen Abdruck einsetzen.

```text
cargo run --locked -p depot_berater -- lokale-ki qwen4-messung <SHA256>
```

Der Befehl liest einmal eine bis zehn Blindfragen ohne spätere Ergebnisse und ergänzt verschiedene Meldungstitel auf insgesamt 20 Eingaben. Bei einer Blindfrage genügen 19 verschiedene Titel. Ohne beide Arten bricht er ab. Je Modell startet ein eigener lokaler Server auf 127.0.0.1 Port 11436. Lauf eins beginnt mit leerem Modellspeicher, Lauf zwei direkt danach. Die Ladezeit zählt mit. Die Einzelzeiten enthalten die lokale HTTP-Anfrage. Der Speicheranteil stammt aus der Schnittstelle für `ollama ps` und misst keine Rechenlast. Gültig bedeutet eine vollständige Antwort im verlangten Format. Die inhaltliche Qualität wird damit nicht bewertet.

Zum Abbrechen die Datei `daten/lokale-ki/qwen4-abbruch` anlegen. Ein aktiver Dienstport, ein geänderter Journalstand, fehlende Sensorwerte, Kartenwechsel oder die Kühlgrenze stoppen den Versuch. Die Messung hat einschließlich Vorbereitung höchstens 25 Minuten innerhalb des Nachtfensters bis zum Abbruch, danach bleibt Zeit zum Beenden. Zwischen Versuchen liegen mindestens 30 Minuten. Die Zeitmarke bleibt auch bei Abbruch bestehen. Bei manueller Ausführung gibt es keine automatische Wiederholung.

Nur ein vollständiger Durchlauf erzeugt einen neuen Bericht unter `daten/lokale-ki/qwen4-<Zeit>.txt`. Er enthält keine Belegtexte. Qwen 4 muss kalt und warm jeweils mindestens gleich viele gültige Antworten wie Qwen 3.6 liefern und darf pro Beleg höchstens die 1,5-fache Zeit benötigen. Nach dem Beenden von Qwen 4 muss ein falscher Modellabdruck abgewiesen werden, der Start eines absichtlich fehlenden Testmodells lokal mit HTTP 404 scheitern und die erste Antwort des geprüften Qwen 3.6 gültig sein. Diese isolierte Rückfallprobe verändert keine produktiven Aliasnamen. Ohne Nachweis lautet das Ergebnis „verwerfen“. Auch ein bestandener Versuch aktiviert kein Modell.

Die Zeitprobe verwendet simulierte Zeiten für 80 Aufrufe und zwei Vorbereitungen. Die tatsächliche Laufdauer, der Windows-Prozessschutz und die P40 mit CPU-Auslagerung sind noch nicht auf der Zielhardware erprobt. Das Zeitlimit des Dienstes bleibt unverändert.

## Einmaliger Download vor der Nachtmessung

Erst mit der Vorprüfung `qwen4-vorpruefung --manifest` den vollständigen SHA-256 ermitteln und unabhängig bestätigen. Nur mit Otters einmaliger Freigabe für das Testmodell ausführen. Die Platzprüfung gilt für Qwen 4 allein.

```text
cargo run --locked -p depot_berater -- lokale-ki qwen4-download --freigabe <SHA256>
```

Der Befehl läuft unter Windows im selben Nachtfenster mit ruhendem Dienst und denselben Abbruchprüfungen. Für den Transfer ohne Modellstart gelten höchstens drei Stunden bis spätestens 05 Uhr. Beim ersten Abruf müssen mindestens 45 GB frei sein. Bei beiden Downloadwegen muss der SHA-256 der Manifestbytes mit dem vollständig bestätigten Abdruck übereinstimmen. Fehlt der HTTP-Kopf `Docker-Content-Digest`, genügt dieser Vergleich. Ein abweichender oder mehrfach vorhandener Kopf stoppt den Download. Der eigene Ollama-Server lädt ausschließlich den festgelegten Kandidaten in den Ordner `daten/lokal/qwen4-messung/eingang`. Erst nach bestätigtem lokalen Abdruck und Serverende wird daraus `modelle`. Ein vorhandenes Ziel verhindert einen erneuten Abruf.

Bei einem Abbruch denselben Befehl mit demselben vollständigen SHA-256 ohne Präfix erneut ausführen. Die Datei `eingang.sha256` neben dem Eingang bindet ihn an das bestätigte Manifest. Auch die Registry muss weiterhin denselben Abdruck liefern. Bei einem fehlenden oder abweichenden Vermerk, fremden Paketbestandteilen, Verknüpfungen oder einem parallelen Abruf stoppt der Befehl. Es gibt keine automatische Wiederholung oder Bereinigung.

Für die Fortsetzung müssen freier Platz und vorhandene Paketdaten zusammen mindestens 45 GB ergeben. Zusätzlich müssen für die fehlenden Daten und 5 GB Reserve genügend Bytes frei sein. Manifest und Teilvermerke zählen nicht zu den Paketdaten. Ollama erhält denselben Eingangsordner und kann dort Teilstücke wiederverwenden. Sind Manifest und alle Bestandteile vollständig, entfällt der erneute Pull. Die lokale Modellprüfung bleibt verpflichtend.

Anschließend die Nachtmessung wie oben beschrieben aufrufen. Der Befehl lädt keine weiteren Modelle, startet keine Messung und ändert die produktive Auswahl nicht.
