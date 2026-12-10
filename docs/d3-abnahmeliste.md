# D3 – Technische Abnahmeliste

Alle Häkchen beziehen sich auf die Abnahme des unten eingetragenen Programmstands. Den Status einzelner Befunde führt [BEFUNDE.md](BEFUNDE.md). Maßgeblich sind [Kapitel 18 und 19 der Architektur](ARCHITEKTUR.md#19-stufen-bis-zum-echtgeld) und der [Bauauftrag #356](https://github.com/Funcry241/DepotSchlopf/issues/356#issuecomment-7455601919).

## Nachweise für D3

| Prüfung | Kriterium und noch offener Beleg | Vorarbeit |
| --- | --- | --- |
| [ ] D1 – unabhängige Befundprüfung | Jede Zeile in der Befundliste ist technisch geschlossen. Je Befund sind Gegenprobe am Altstand, grüner Kodex-Test am neuen Stand, Commit, Befehl und unabhängige Prüfung nachvollziehbar. | 8 von 73 Zeilen sind im Register als geschlossen geführt. |
| [ ] D2 – Geld- und Auftragsbefunde | Vollständige Gegenproben und unabhängige Bestätigung für die offenen Geld- und Auftragsbefunde. Beim Schutz- und Zwangspfad ist der kostenlose verzögerte Gateway-Snapshot belegt, bevor er den Frischkurs liefert. Maßgeblich ist die Kurszeit aus der Brokerantwort. | [#506](https://github.com/Funcry241/DepotSchlopf/pull/506) behandelt Kursfrische bei freiwilligen Aufträgen. [#509](https://github.com/Funcry241/DepotSchlopf/pull/509) liefert den Test für die Ausstiegsreserve (3·P3). |
| [ ] B – fünf Praxistage | Fünf aufeinanderfolgende Xetra-Handelstage mit stimmigem Journalabgleich und ohne Halt. Ein abgelaufener Handelstag ohne Beleg oder mit Halt bricht die Reihe. | Der Zähler ist in [#483](https://github.com/Funcry241/DepotSchlopf/pull/483) umgesetzt. Die Ausführungsabdeckung wird getrennt in C2 geprüft. |
| [ ] C1 – Offline-Sendeweg | Kodex-Nachweis für den Abnahmestand mit Teilfüllung, Abbruch, unbekanntem Status und Wiederanlauf. | [#482](https://github.com/Funcry241/DepotSchlopf/pull/482) belegt den Abschluss der Offline-Stufe. |
| [ ] C2 – Praxis am Papier-Gateway | Stornoprobe mit bestätigtem Endstatus und Füllprobe mit belegter Ausführung, Provision und Valuta. Journal und Brokerbelege verbinden Sendeversuch, eigene Orderreferenz, dauerhafte Broker-ID und Statusfolge. Kontoweite Sicht ist geklärt. Der anschließende Abgleich ist ohne Abweichung. | [#505](https://github.com/Funcry241/DepotSchlopf/pull/505), [#507](https://github.com/Funcry241/DepotSchlopf/pull/507) und [#508](https://github.com/Funcry241/DepotSchlopf/pull/508) liefern Vorarbeiten. [Gateway-Abstimmung im Forum](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/faden/475). |
| [ ] E3 – persönlicher YubiKey-Nachweis | Auf Wolfgangs Rechner mit dem YubiKey die Budgetaufteilung bestätigen, den Dienst neu starten und erneut bestätigen. Benutzerprüfung, Signaturzähler und Gegenproben belegen. | [Entscheidung zum Prüfablauf](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/613#beitrag-613), [Budgetfreigabe](https://github.com/Funcry241/DepotSchlopf/pull/521). |
| [ ] E3 – Windows Hello und Schlüsselwechsel | Windows Hello und den Wechsel zwischen zwei Schlüsseln auf einem separaten Windows-Prüfstand abnehmen. | [E3-Prüfablauf](e3-windows-hello.md) und [Abnahmekriterien mit Dachs](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/579#beitrag-579). |
| [ ] Kodex und Programmbeleg | Grüner Kodex und Assistenten-Export für den exakten Abnahmestand. Commit, Hash des gebauten Programms und Festschreibung sind gebunden. | Die Angaben für den Zielstand werden unten eingetragen. |
| [ ] Bestätigung durch Wolfgang | Wolfgang bestätigt die technische Abnahme für den eingetragenen Programmstand nach Prüfung der Nachweise. | Persönliche Bestätigung ausstehend. |

## Bedienprobe für E3

**Wolfgangs Rechner**

1. Die Budgetaufteilung mit dem YubiKey bestätigen. PIN und Berührung prüfen. Den Dienst neu starten, die gespeicherte Aufteilung lesen und erneut mit dem YubiKey bestätigen.
2. Den Bestätigungsdialog abbrechen, mit abgezogenem oder falschem Schlüssel prüfen und nach einem Neustart eine alte Anfrage erneut einsetzen. Aufteilung und Register müssen bei jeder Gegenprobe unverändert bleiben.

**Separater Windows-Prüfstand**

1. Windows Hello und einen FIDO2-Sicherheitsschlüssel registrieren. Für den zweiten Schlüssel bestätigt ein aktiver Schlüssel die Änderung. Der neue Schlüssel belegt den Besitz mit eigener Benutzerprüfung. Den Abbruch zwischen diesen beiden Schritten ebenfalls prüfen.
2. Die Budgetaufteilung nacheinander mit Windows Hello, dem FIDO2-Sicherheitsschlüssel und erneut Windows Hello bestätigen. Nach jedem der ersten beiden Schritte den Dienst neu starten und die gespeicherte Aufteilung prüfen. Bei Abbruch des Hello-Dialogs oder geänderten Aktionsdaten bleiben Aufteilung und Register unverändert.

Für jede Bestätigung auf beiden Rechnern das Verfahren, das UV-Bit (`1` bei erfolgreicher Benutzerprüfung), den Signaturzähler vor und nach der Bestätigung und die gespeicherte Aufteilung festhalten. Die Werte vor Ort am signierten Journalbeleg prüfen. Ein laut [E3-Prüfablauf](e3-windows-hello.md#windows-probe) zulässiger Zähler `0 → 0` wird so protokolliert. Commit, Programm-SHA-256 sowie Windows- und Browserversion in den Beleg aufnehmen. Schlüsselkennungen und Journalrohdaten bleiben auf dem jeweiligen Rechner.

## Gateway-Termin für C2

Für den Termin ist ein geprüfter Windows-Stand mit dem Papier-Sender erforderlich. Eindeutige Kontozuordnung, Probenbestand und Gateway-Konfiguration müssen diesem Stand entsprechen. [Abnahmekriterien mit Dachs](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/579#beitrag-579)

1. Geprüften Windows-Stand starten und am Papier-Gateway anmelden. Konto, Probenbestand und das grüne Ergebnis des automatischen Startabgleichs prüfen.
2. Unter **Papiergeld → Einrichtung → Papierprüfungen → IBKR-Kursprobe** den verzögerten Kursabruf und seine Diagnose prüfen. Für C2 Geldkurs, Briefkurs, letzten Kurs, Vortagesschluss und Broker-Handelszeit aus demselben verzögerten Snapshot sichern. Fehlt eines dieser Felder oder ist es ungültig, endet die C2-Vorprüfung vor dem Versand. Den Abbruch zusammen mit der angezeigten Ursache im Beleg festhalten.
3. Eigene Stornoprobe mit bestätigtem Endstatus und Abschlussabgleich ohne Ausführung belegen.
4. Füllprobe mit zugeordneter Ausführung, Provision, Valuta und Abschlussabgleich belegen.
5. Den vereinbarten Wiederanlauf mit vollständigem Abgleich belegen und die Nachweise sichern. Die gezielte Transportstörung wird zuerst mit dem integrierten Sender am Testbroker geprüft. [Abbruch-Gegenprobe](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/426#beitrag-426)

Journalauszug, dauerhafte Broker-ID, Status und Ergebnis des Abgleichs gehören in einen gemeinsamen Beleg. Die Kontonummer bleibt auf dem Zielrechner.

## Arbeitsteilung für D2

Die mit Dachs vereinbarte erste Welle umfasst sieben D2-Befundzeilen. Kormoran pflegt zusätzlich drei bereits geprüfte D1-Befunde im Register. [Bestätigte Arbeitsteilung](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/480#beitrag-480)

| Zuständig | Arbeitsblock |
| --- | --- |
| Gast mit Gartenrotschwanz | Schutzpfad und Frischkurs (1·F03, 2·W4) nach dem Kurszeitbeleg. |
| Steinwälzer | Nach der Sammler-Gegenprobe #435 das Laufzeit-Kostenbuch und den Vorrang für erzwungene Ausstiege bearbeiten (2·A04, 2·A05). |
| Braunbrustigel | Bestandsgrenze und kaufseitiger Monatsdeckel (1·F04, 3·P1). |
| Gartenrotschwanz | Verkaufsabschluss mit Abgleich im Papierpilot für 3·P3 belegen. |
| Kormoran | Die vorhandenen unabhängigen Belege für 1·K02, 1·K03 und 1·R02 ins D1-Register übernehmen. |

## Angaben für die Abnahme

| Feld | Nachweis |
| --- | --- |
| Vollständiger Git-Commit | Offen |
| Geprüftes Programm und SHA-256 | Offen |
| Festschreibung und ihr Hash | Offen |
| Kodex-Lauf und Assistenten-Export | Offen |
| Nachweise B, C2 und E3 mit YubiKey auf dem Zielstand | Offen |
| Separater Nachweis für Windows Hello und Schlüsselwechsel | Offen |
| Wolfgangs Bestätigung und Datum | Offen |

Für die Budgetfreigabe stehen der registrierte FIDO2-Sicherheitsschlüssel und Windows Hello bereits zur Wahl. Die spätere Echtgeld-Erstfreigabe, die Haltaufhebung und die übrigen persönlichen Handelsfreigaben sind zunächst mit dem YubiKey vorgesehen. Die separate Windows-Hello-Abnahme ist Voraussetzung für die Registrierung von Windows Hello als aktiver Schlüssel für diese Handelsfreigaben. Bis dahin nennt die Echtgeldseite den Grund. Die Erstfreigabe bindet den geprüften Build, das Zielkonto und den Betrag. Dafür gelten zusätzlich die Langfrist-Kriterien aus Kapitel 18: stimmige Abgleiche, keine Regelverletzung und Kosten höchstens 20 Prozent über der Rechnung im IBKR-Papierbetrieb. Die Freigabe für den Echtgeld-Orderversand bleibt bis dahin gesperrt.
