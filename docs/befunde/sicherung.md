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
Bei Überschreitung bleibt die vorherige Sicherung bestehen. Beende bei einem belegten Journal den laufenden Vorgang regulär und sichere erneut.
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
   Registerstand und die Budgetbelege unabhängig prüfen. Bei Unklarheit keine Freigabe erteilen.
4. Erst danach mit `DepotSchlopf.cmd` starten und die Journalprüfung beachten.
