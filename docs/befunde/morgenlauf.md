# Papiertag am Morgen

An Tagen mit mindestens einer geöffneten Börse startet der Standardzeitplan die Termine um 07:20 Uhr und die Kursabrufe um 07:30 Uhr Frankfurter Zeit. Die Kursläufe für Xetra und NYSE folgen nacheinander. Der Zeitplan startet danach bis zum ersten tatsächlichen Handelsschluss der geöffneten Börsen den Papiertag, sofern mindestens ein Kurslauf erfolgreich war. Die Einstellungen 17:45 und 17:52 werden beim ersten Dienststart auf 07:30 Uhr umgestellt. Beginnt der Dienst erst nach dem Schluss, vermerkt er den ausgelassenen Papiertag einmal im Verlauf und meldet ihn per Windows-Hinweis. Individuelle Abendzeiten außerhalb dieser beiden Vorgaben behalten ihren Ablauf.

Der Bezugstag ist je Börse ihr letzter Handelstag vor dem Starttag. DepotSchlopf prüft den belegten Schlusskurs dieses Tages und misst das Höchstalter von 20 Minuten ab dem Abruf am Starttag. Fehlt ein gültiger Kurs bei einem gehaltenen Wert, hält der Morgenlauf an. Kandidaten ohne gültigen Kurs fallen aus der Auswahl. Wenn kein Wert übrig bleibt, beginnt kein Papiertag. Das Lagebild zeigt Bezugstage und Abrufzeit.

Neue Papierorders werden am Starttag versendet und gelten nur an Börsen, die an diesem Tag geöffnet sind. Die Simulation verwendet weiterhin einen passenden, geprüften Schlusskurs nach dem Versand. Liegt dieser erst am nächsten Morgen vor, kann das Papierkonto die Ausführung zum ursprünglichen Börsentag nachweisen und verbuchen. Die Buchung verwendet die Valuta des Ausführungstags. Eine Simulation zum Eröffnungskurs wäre eine eigene Änderung des Ausführungsmodells.

Die Montagprobe startet mit Freitagskursen, legt die Order für Montag an, verbucht sie nach Abruf des Montagskurses und prüft den Kontoabgleich. Eine Gegenprobe mit Donnerstagskursen schließt keinen Papiertag ab.

## Weltprognosen im Morgenlauf

Eine am Montagmorgen abgegebene Prognose hat das Entscheidungsdatum Montag. Bei einem regulären Börsenwochenende ist ihr Bezugskurs der Freitagsschluss. Für einen Horizont von einem Handelstag ist der Zieltag Dienstag. Ein Treffer misst die Richtung seit dem angegebenen Bezugskurs. Ein zwischenzeitlicher Kurssprung vor einer möglichen Ausführung ist kein Handelsgewinn.

Der Berater sieht das Datum des Schlusskurses, bei unterschiedlichen Bezugstagen direkt am jeweiligen Wert. Das Journal prüft den Preis gegen die ausgewählte Kursgrundlage vor der Beratung. Eine spätere Korrektur mit derselben Abrufsekunde gehört nicht dazu. Auch ein älterer Kurs mit abweichendem Preis, eine falsche Sitzung oder eine fehlende Kursgrundlage genügen nicht. Abendläufe behalten die bisherige Prüfung. Verwerfungen in alten Journalen werden nicht nachträglich als Prognosen gewertet.

Unmittelbar nach einer angenommenen Prognose hält der Papierlauf die Uhrzeit als Begründung `Weltprognosezeit` mit Version, Berater, ISIN und Ereignisnummer fest. Diese Zeit liegt frühestens beim Wissensstichtag. Fehlt der Zeitbeleg, bleibt ein späterer Vergleich ab der ersten Eröffnung offen.

Bei der nächsten Prüfung erhält jeder Berater höchstens eine eigene, noch laufende These. Ist die jüngste bereits zurückgezogen oder mit dem vorhandenen Belegstand geprüft, kommt die nächste offene These infrage. Eine Präzisierung ersetzt weder das ursprüngliche Ziel noch die Frist.

Die Änderung liegt im geschützten Journalcode und ändert den Geldabdruck. Ein älterer Programmstand kann die neu akzeptierten Morgenprognosen ablehnen. Nach dem ersten solchen Eintrag das Papierjournal mit einem Stand öffnen, der die Morgenprüfung unterstützt.
