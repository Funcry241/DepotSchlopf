# Externe Datensicherung

Trage unter **Einrichtung → Sicherung** einen vorhandenen absoluten Zielordner außerhalb des
Projektordners ein. Ein leeres Feld schaltet die automatische Sicherung aus. Unter
`<Ziel>/DepotSchlopf` bleiben die jüngsten 30 geprüften Sicherungen. Wähle einen zweiten
Datenträger, um deine Daten bei einem Plattenausfall zu schützen. Ein synchronisierter Ordner
überträgt auch Echtgeldbelege, Freigaberegister und KI-Gespräche zum Cloud-Anbieter.
Prüfe auch ein bereits eingerichtetes Ziel. Die Dateien werden unverschlüsselt abgelegt.

**Jetzt sichern** und `run.cmd sichern` starten denselben Ablauf. Bei gesetztem Ziel startet die automatische Sicherung täglich ab 23:30 Frankfurter Zeit. Hat der
Dienst zu dieser Zeit pausiert, prüft er beim nächsten Start, ob eine Sicherung nachzuholen ist.

## Umfang

Die externe Sicherung enthält neben Journal, Vermerk, Papierkonto, Kassenbüchern und ausgewählten Einstellungen
auch die Belegurteile, den NeuroSchlopf-Schalter, den Vergleichsstand und den Modellbericht.
Sie übernimmt die Dateien unter `echt/`, `ibkr-papier/`, `gespraeche/`, `roh/ki/` und `lokale-ki/` mit ihren Unterordnern.
Dazu gehören die Register für Windows Hello und Sicherheitsschlüssel, die Budgetbelege und die vorab gespeicherten Mustervorhersagen.
Andere Rohdaten, die Windows-Anmeldeinformationsverwaltung und installierte Modelle gehören nicht dazu.
Die interne Updateprobe verwendet weiterhin ihre eigene kleinere Auswahl.

Die Sicherung bricht bei Verzeichnisumleitungen, symbolischen Links und nicht regulären Dateien ab.
Unter Unix werden auch Dateien mit mehreren harten Links abgewiesen.
Es gelten 128 MiB je Datei, 512 MiB insgesamt, 50.000 Einträge und höchstens 16 Pfadebenen für die zusätzlichen Ordner.
Die Stammdateien mit Hauptjournal und Papierkonto sowie `echt/` haben Vorrang. Überschreitet bereits dieser Kern
eine Grenze, bricht die Sicherung ab. Der letzte vollständige Stand bleibt erhalten.
Danach folgen die unten genannten Papierdaten, dann `ibkr-papier/`, `gespraeche/`, `lokale-ki/` und `roh/ki/`. Passt ein Ordner nicht mehr,
entfällt er ganz. Die Sicherung versucht die übrigen Ordner weiterhin.

**Nur Teilsicherung** bedeutet, dass der neue Stand unter `<Ziel>/DepotSchlopf-Teil` liegt.
Dort bleiben separat bis zu 30 Stände erhalten. Die Anzeige nennt die ausgelassenen Ordner mit Grund.
Die Zeit des letzten vollständigen Erfolgs bleibt unverändert. `TEILSICHERUNG.txt` gehört zur Gesamtprüfsumme.
Sicherung und Probe melden einen Fehlerstatus, selbst wenn die enthaltenen Dateien die Prüfung bestehen.
Eine solche Kopie dient nur zur Bergung. Fehlende Daten separat klären und eine vollständige Sicherung nachholen.

Ändert sich beim Lesen eine Datei oder ein Verzeichnis unter `gespraeche/` oder `lokale-ki/`,
entfällt der betroffene Ordner vollständig. Das gilt auch bei erkannten Windows-Dateisperren in diesen Ordnern.
Die Meldung und `TEILSICHERUNG.txt` nennen jeden ausgelassenen Ordner mit Grund. Nach Schreibende erneut sichern.
Ein laufender Dienst erlaubt keine Garantie für einen gemeinsamen Zeitpunkt aller Dateien.

Bei erkannten Änderungen im Kern, in `ibkr-papier/`, in `roh/ki/` sowie bei der Rücksicherungsprobe
bricht der Versuch ab. Die Anzeige zählt wiederholte
Schreibabbrüche in Folge. Beende bei einem belegten Journal den laufenden Vorgang regulär und sichere erneut.
Für eine ruhende Kopie aller Dateien beende den Dienst vor der manuellen Sicherung.

## Lernhistorie des Papierdepots

Unter `papier/` gehören folgende Daten zur externen Sicherung, soweit sie vorhanden sind.

- `vergleich-v3.tsv` sowie die unveränderten Archive `vergleich-v1.tsv` und `vergleich-v2.tsv`
- `bewaehrung/` einschließlich leerer Verfahrensordner, `start.in`, `start.fix` und allen Tagesdateien (`.plan`, `.fix`, `.alt`, `.neu`, `.in`, `.roh`, `.netto`)
- Das EZB-Vergleichsjournal `ezb-ciss.txt` zusammen mit `ezb-ciss.vermerk`

Lege keine fremden Daten in `bewaehrung/` ab. Der gesamte Ordner wird unverschlüsselt kopiert.
Andere Dateien direkt unter `papier/` bleiben außen vor. Die Vergleichsdateien und das EZB-Journal
werden mit einer gemeinsamen Lesesperre je Datei gelesen. Bei einer Sperre, einer erkannten Änderung,
einem erkannten Formatfehler oder einer Größenüberschreitung wird die betroffene Vergleichsdatei,
der gesamte Bewährungsordner oder das EZB-Journal samt Vermerk ausgelassen und der Teilstand gekennzeichnet.
Für die TSV-Dateien gelten 16 MiB, für einzelne Beobachtungszeilen 128 KiB und für das EZB-Journal 4 MiB.

Die V3-Lesesperre gilt nur beim Einlesen und Prüfen dieser Datei. Sie endet vor dem Lesen der
Bewährungsordner und vor dem Schreiben ins Sicherungsziel. Ihre Dauer hängt von Dateigröße und
Datenträger ab. Trifft der reguläre V3-Schreiber auf die Sperre, bleibt sein Versuch offen.
Beim nächsten geeigneten Lagelauf mit offenem Journal versucht er es erneut. Er hängt nur den
durch das Journal belegten Rest an, wenn der bisherige Inhalt exakt zum Anfang der Berechnung passt.
Das ist keine Reparatur einer fehlenden Bewährungsfolge. Die Sicherungsprobe ruft den Schreiber nie auf.

Die Probe kontrolliert Kopierintegrität, grundlegendes Dateiformat und EZB-Journal. Sie bewertet keine
Messungen und kann schon vor der Sicherung fehlende Tage nicht aus einer Prüfsumme ableiten.
Fehlt V3 oder fehlt ein bestätigter Start, meldet sie das auch bei alten Sicherungen.
Vor dem Dienststart mit dem zuletzt belegten Stand abgleichen. Der reguläre Vergleich kann beim Start
Daten aus dem Journal ergänzen. Bei ungeklärten Lücken den Dienst nicht auf der Kopie starten.
Keine Tage, Starts oder Nettowerte nachtragen. Fehlende Folgen bleiben offen.

## Wiederherstellung an einer Kopie prüfen

1. Wähle einen fertigen Ordner unter `DepotSchlopf`, dessen Name mit `utc-` beginnt. Führe im Projektordner
   `run.cmd sicherungsprobe "Pfad zum gewählten Ordner"` aus.
2. Die Probe vergleicht die ausgewählten Pfade und Inhalte mit `sicherung.sha256`. Dieser Prüfwert erkennt
   Kopierfehler und ist keine Signatur. Bei alten flachen Sicherungen fehlt er. Deren Vollständigkeit bleibt offen.
3. Das Programm legt eine neue temporäre Kopie an, prüft die kopierten Dateien, vorhandene aktive Bereichsjournale,
   das Hauptjournal und das Papierkonto und entfernt die Probe anschließend. Bei Fehlern den Stand nicht verwenden.
   Die Probe startet keinen Handel und überschreibt weder die Sicherung noch die laufenden Daten.

## Daten wiederherstellen

1. DepotSchlopf beenden. Den vorhandenen Datenordner vollständig beiseitelegen. Keine Stände vermischen.
2. Die geprüften Daten einschließlich Unterordnern in einen leeren Ordner `daten/` kopieren. Die Datei
   `sicherung.sha256` bleibt beim Sicherungssatz. Vor einem Start Zeitplan, offene Aufträge und seit der Sicherung
   bereits erfolgte Läufe mit dem aktuellen Stand abgleichen. Keinen Auftrag erneut versenden.
3. Ein älteres Hello- oder YubiKey-Register kann veraltete Zähler enthalten. Vor einer Freigabe den aktuellen
   Registerstand und die Budgetbelege unabhängig prüfen. Spätere Senkungen können im alten Journal fehlen.
   **Nach jeder Rücksicherung vor dem ersten Echtversand das Echt-Budget und den Jahresrahmen erneut bestätigen.**
   Die Probe setzt alte Belege nicht automatisch zurück. Bei Unklarheit keine Freigabe erteilen.
4. Erst danach mit `DepotSchlopf.cmd` starten und die Journalprüfung beachten.

## Echtgeld nach einer Rücksicherung

Ein fehlerfrei kopierter Stand kann älter als eine Ausführung, eine Gebührenkorrektur, ein Halt
oder ein Storno sein. Offene Orders können während der Sperre weiterlaufen. Prüfe sie sofort
unabhängig im Gateway. Die Sperre führt selbst keinen Storno aus.

* Die externe Sicherung übernimmt gemeinsame Haltbelege mit Zählern und Zwischenständen.
  Vor der Veröffentlichung prüft sie Konto, Echtjournal, Vermerk und Haltgenerationen und liest
  die Schutzdateien erneut. Ein erkannter Wechsel verwirft den Versuch. Änderungen nach dem
  letzten Lesen und vollständig fehlende Ereignisse lassen sich so nicht ausschließen.
* Nur die Kopie erhält `echt/ruecksicherung.halt` und bei Bedarf den E3-Halt. Leseplan,
  Schalter, Abnahme, Erstfreigaben und ausstehende JSON-Meldungen liegen unter `echt/ruhend/`.
  Versandbelege bleiben am ursprünglichen Ort. Keine alten Meldungen ungeprüft erneut zustellen.
  Die Sperre bleibt über Neustarts erhalten. Die Schaltwarte bleibt für die Klärung erreichbar.
* Alte Echtarchive ohne Sperre nur getrennt zur Bergung verwenden. Keine ältere Programmversion
  zur Fortschreibung verwenden. Sie kann neuere Vormerkungen übersehen. Ein eingerichteter
  Echtbestand ohne vollständiges Journalpaar verhindert eine Vollmeldung.
* Vor einer neuen Freigabe Programmstand, Kontozuordnung, Bestände, offene und beendete Orders,
  Ausführungen, Gebühren, Stornobelege, Haltverlauf und Meldungen unabhängig abgleichen.
  Lokale Dateien allein belegen keine Aktualität. Die Sicherung bietet keine Entsperrung.
  Sperrdateien und Belegordner weder entfernen noch über einen laufenden Bestand kopieren.
