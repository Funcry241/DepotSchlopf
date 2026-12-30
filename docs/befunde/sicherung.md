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
Danach kommen `ibkr-papier/`, `gespraeche/`, `lokale-ki/` und `roh/ki/` an die Reihe. Passt ein Ordner nicht mehr,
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

Bei erkannten Änderungen im Kern oder in den übrigen Ordnern sowie bei der Rücksicherungsprobe
bricht der Versuch ab. Die Anzeige zählt wiederholte
Schreibabbrüche in Folge. Beende bei einem belegten Journal den laufenden Vorgang regulär und sichere erneut.
Für eine ruhende Kopie aller Dateien beende den Dienst vor der manuellen Sicherung.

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
