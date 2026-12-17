# D3 – Technische Abnahmeliste

Der folgende historische Prüfplan bleibt als Nachweis erhalten. Für die automatisierte Inbetriebnahme gilt [der Ablauf nach W1 bis W4 und D14/D15](ibkr-erstfreigabe.md). Die Oberfläche zeigt die erforderlichen Nachweise an. Der frühere Fünf-Tage-Zähler entfällt. Eine zusätzliche Papier-Mindestdauer und Windows Hello sind keine Voraussetzungen der persönlichen Erstfreigabe.

Alle Häkchen beziehen sich auf die Abnahme des unten eingetragenen Programmstands. Den Status einzelner Befunde führt [BEFUNDE.md](BEFUNDE.md). Maßgeblich sind [Kapitel 18 und 19 der Architektur](ARCHITEKTUR.md#19-stufen-bis-zum-echtgeld) und der [Bauauftrag #356](https://github.com/Funcry241/DepotSchlopf/issues/356#issuecomment-7455601919).

## Nachweise für D3

| Prüfung | Kriterium und noch offener Beleg | Vorarbeit |
| --- | --- | --- |
| [ ] D1 – unabhängige Befundprüfung | Jede Zeile in der Befundliste ist technisch geschlossen. Je Befund sind Gegenprobe am Altstand, grüner Kodex-Test am neuen Stand, Commit, Befehl und unabhängige Prüfung nachvollziehbar. | 8 von 73 Zeilen sind im Register als geschlossen geführt. |
| [ ] D2 – Geld- und Auftragsbefunde | Vollständige Gegenproben und unabhängige Bestätigung für die offenen Geld- und Auftragsbefunde. Beim Schutz- und Zwangspfad ist der kostenlose verzögerte Gateway-Snapshot belegt, bevor er den Frischkurs liefert. Maßgeblich ist die Kurszeit aus der Brokerantwort. | [#506](https://github.com/Funcry241/DepotSchlopf/pull/506) behandelt Kursfrische bei freiwilligen Aufträgen. [#509](https://github.com/Funcry241/DepotSchlopf/pull/509) liefert den Test für die Ausstiegsreserve (3·P3). |
| [ ] B – fünf Praxistage | Fünf aufeinanderfolgende Xetra-Handelstage mit stimmigem Journalabgleich und ohne Halt. Ein abgelaufener Handelstag ohne Beleg oder mit Halt bricht die Reihe. | Der Zähler ist in [#483](https://github.com/Funcry241/DepotSchlopf/pull/483) umgesetzt. Die Ausführungsabdeckung wird getrennt in C2 geprüft. |
| [ ] C1 – Offline-Sendeweg | Kodex-Nachweis für den Abnahmestand mit Teilfüllung, Abbruch, unbekanntem Status und Wiederanlauf. | [#482](https://github.com/Funcry241/DepotSchlopf/pull/482) belegt den Abschluss der Offline-Stufe. |
| [ ] C2 – Praxis am Papier-Gateway | Stornoprobe mit bestätigtem Endstatus und Füllprobe mit belegter Ausführung, Provision und Valuta. Journal und Brokerbelege verbinden Sendeversuch, eigene Orderreferenz, dauerhafte Broker-ID und Statusfolge. Kontoweite Sicht ist geklärt. Der anschließende Abgleich ist ohne Abweichung. Cash-Deckung und Valuta werden zusätzlich am Testbroker geprüft. | [#505](https://github.com/Funcry241/DepotSchlopf/pull/505), [#507](https://github.com/Funcry241/DepotSchlopf/pull/507) und [#508](https://github.com/Funcry241/DepotSchlopf/pull/508) liefern Vorarbeiten. [Gateway-Abstimmung im Forum](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/faden/475). |
| [ ] E3 – persönlicher YubiKey-Nachweis | Bestätigung nach Neustart und Gegenproben sind bereits belegt. Benutzerprüfung und Signaturzähler aus dem signierten Beleg für den Abnahmestand auslesen. | [Entscheidung zum Prüfablauf](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/613#beitrag-613), [Budgetfreigabe](https://github.com/Funcry241/DepotSchlopf/pull/521). |
| [ ] E3 – Windows Hello und Schlüsselwechsel | Windows Hello und den Wechsel zwischen zwei Schlüsseln auf einem separaten Windows-Prüfstand abnehmen. | [E3-Prüfablauf](e3-windows-hello.md) und [Abnahmekriterien mit Dachs](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/579#beitrag-579). |
| [ ] Kodex und Programmbeleg | Grüner Kodex und Assistenten-Export für den exakten Abnahmestand. Commit, Hash des gebauten Programms und Festschreibung sind gebunden. | Die Angaben für den Zielstand werden unten eingetragen. |
| [ ] Bestätigung durch Wolfgang | Wolfgang bestätigt die technische Abnahme für den eingetragenen Programmstand nach Prüfung der Nachweise. | Persönliche Bestätigung ausstehend. |

## Bedienprobe für E3

**Wolfgangs Rechner**

Die YubiKey-Bestätigung nach Neustart, der Dialogabbruch und der fehlende Schlüssel wurden auf Wolfgangs Rechner geprüft. Die Abweisung der offenen Anfrage nach Neuinitialisierung des Dienstes ist automatisiert belegt. Diese Prüfungen werden für die laufende Abnahme nicht noch einmal von Wolfgang angefordert. Für den endgültigen Abnahmestand stehen der lesende Export von UV-Bit und Signaturzähler aus dem signierten Beleg und der Programmbeleg noch aus. [YubiKey-Beleg](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/863#beitrag-863) · [Gegenproben](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/864#beitrag-864) · [Automatisierte Neustartprobe](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/865#beitrag-865)

**Separater Windows-Prüfstand**

1. Windows Hello und einen FIDO2-Sicherheitsschlüssel registrieren. Für den zweiten Schlüssel bestätigt ein aktiver Schlüssel die Änderung. Der neue Schlüssel belegt den Besitz mit eigener Benutzerprüfung. Den Abbruch zwischen diesen beiden Schritten ebenfalls prüfen.
2. Die Budgetaufteilung nacheinander mit Windows Hello, dem FIDO2-Sicherheitsschlüssel und erneut Windows Hello bestätigen. Nach jedem der ersten beiden Schritte den Dienst neu starten und die gespeicherte Aufteilung prüfen. Bei Abbruch des Hello-Dialogs oder geänderten Aktionsdaten bleiben Aufteilung und Register unverändert.

Der Nachweis erfasst das Verfahren, UV-Bit, Signaturzähler vor und nach der Bestätigung sowie Commit, Programm-SHA-256 und Windows- und Browserversion. Ein laut [E3-Prüfablauf](e3-windows-hello.md#windows-probe) zulässiger Zähler `0 → 0` wird als solcher protokolliert. Schlüsselkennungen und Journalrohdaten bleiben auf dem jeweiligen Rechner.

## Gateway-Termin für C2

Der lesende Abruf des centgenauen EUR-Tageswerts und der automatische Startabgleich wurden am Zielrechner erfolgreich geprüft. Die Nachweise stehen in [#859](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/859#beitrag-859) und [#860](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/860#beitrag-860).

Der mit Dachs abgestimmte Praxisnachweis trennt drei Teile:

- **Papier-Gateway:** Storno, Füllprobe, Wiederanlauf und kontoweiter Abschlussabgleich am konfigurierten IBKR-Papierkonto.
- **Testbroker:** Gedeckte Käufe mit abgerechnetem Bargeld, Ausstiegsreserve und Valuta nachweisen. Beim Papierlauf zusätzlich das Journal auf negativen Saldo und Käufe über dem abgerechneten Bargeld prüfen.
- **Echt-Gateway:** Vor der Erstfreigabe die Kontoart Cash am zugeordneten Echtgeldkonto lesend auf Port 4001 belegen.

Die Papierproben dürfen am vorhandenen Margin-Papierkonto stattfinden. Die Deckungsprüfung verwendet abgerechnetes EUR-Bargeld und verlangt weiterhin einen frischen kontoweiten Abgleich ohne fremde Orders. Der Praxisnachweis am Gateway bleibt offen. [Abstimmung zum getrennten Nachweis](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/954#beitrag-954)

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

## Verkaufsabschluss im Papierpilot (3·P3)

Die Gegenproben in `crates/depot_journal/tests/verkaufsabschluss/mod.rs` verwenden ausschließlich einen Testbroker. `Papierpilot::gleiche_verkaufsabschluss_ab` sucht den bereits ausgeführten Verkauf über die Referenz des Kaufs und die folgende Auftragsnummer. Der erwartete Verkauf muss unabhängig von dieser Antwort durch das Regelwerk genehmigt sein. Der Pilot kann weiterhin keinen Verkauf versenden.

Nur ein endgültiger Auftrag mit gebuchten Ausführungen, Gebühren, passendem Kontoauszug und eindeutiger Zuordnung ergibt einen Abschluss. Ein Teilverkauf lässt die Höchstgebühr des Kaufs als Ausstiegsreserve gebunden. Nach dem vollständigen Ausstieg verfällt der ungenutzte Rest. Mehrkosten belasten das jeweilige Verkaufsjahr. Ein bereits bestehender Halt bleibt erhalten.

Alle Buchungen eines Verkaufs und die Freigabe der Reserve stehen gemeinsam in einem neuen Beleg der Art `ibkr-pilot`. Beim Öffnen prüft das Journal die gesamte Folge erneut. Ab dem ersten solchen Beleg können ältere Programme dieses Journal nicht mehr öffnen. Die Anbindung für einen echten Gateway-Nachweis und die unabhängige Abnahme stehen aus.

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
