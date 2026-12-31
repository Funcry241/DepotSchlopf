# Wiederkehrende Störungen lokal abschließen

Nach unabhängiger Prüfung der Behebung den Gegenprobentest und den erfolgreichen Kodex-Lauf am selben Commit prüfen. Erst dann im Datenordner des betroffenen Profils in `s5-abschluesse.txt` eine Zeile ergänzen.

```text
<Fingerabdruck>;<letztes behobenes Ereignis UTC>;<Commit>;<Testname>;ci-gruen=<Laufnummer>
```

Den Fingerabdruck aus der S5-Tabelle übernehmen (64 kleine Hexzeichen). Die Zeit sekundengenau als `JJJJ-MM-TTThh:mm:ssZ` angeben. Maßgeblich ist der letzte erfasste Fehler der behobenen Serie. Der Commit hat 40 kleine Hexzeichen. Der Rust-Testname darf ASCII-Buchstaben, Ziffern, Unterstriche und Modultrenner enthalten. Die Laufnummer ist die positive Zahl aus dem GitHub-Actions-Link. Keine Freitexte, Leerzeilen oder Zugangsdaten eintragen.

Die Datei ist eine manuelle Bestätigung. Der lokale Export überprüft das Format und fragt GitHub nicht ab. Wer die Datei bearbeiten kann, kann die Zusammenfassung beeinflussen. Bei ungültigen Daten zählt der Export alle Belege und meldet die Lücke. Ohne Datei zählt er wie bisher.

Pro Fingerabdruck gilt der jüngste bestätigte Zeitpunkt einschließlich. Spätere Ereignisse zählen wieder ab dem ersten Tag. Nach drei verschiedenen Frankfurter Kalendertagen erscheint der Befund erneut. Einzelereignisse und Fehlerampel bleiben erhalten. Die Datei wird beim Export nur gelesen.
