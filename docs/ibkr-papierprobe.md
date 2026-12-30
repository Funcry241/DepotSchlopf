# IBKR-Papierprobe

Bei aktiver Zeitplanung und eingeschaltetem IBKR-Papierabgleich übernimmt der Dienst beide Proben selbst. Die folgenden Einzelaufrufe dokumentieren den manuellen Diagnoseweg. Ein offener oder abgeschlossener Versuch darf nicht erneut gesendet werden. Die [Inbetriebnahme des Langfristprofils](ibkr-erstfreigabe.md) beschreibt die Voraussetzungen und die Reihenfolge.

Die C2-Proben laufen über die Auftragsstelle im aktiven, geprüften DepotSchlopf-Stand. Der normale Papiertag löst sie nicht aus. Für die Papierprobe öffnet die Auftragsstelle ausschließlich `127.0.0.1:4002` und verlangt, dass IB Gateway genau das eingerichtete Papierkonto meldet.

## Voraussetzungen

- IB Gateway im Papiermodus anmelden. API-Socketzugriff auf Port 4002 und Einzelaufträge für das Papierkonto zulassen. Die Auftragsstelle verwendet Client-ID 357.
- In DepotSchlopf das passende Papierkonto auswählen und die offenen Angaben im Abschnitt „IBKR-Kontoangaben für Papierproben“ prüfen. Derselbe Programmstand braucht einen erfolgreichen, frischen Papierabgleich für den laufenden Dienststart.
- Die Probe findet im fortlaufenden Xetra-Handel statt. Der verzögerte Snapshot muss für den aufgelösten EUR-Kontrakt Geldkurs, Briefkurs, letzten Handel, Vortagesschluss und Zeitstempel dieses Handels liefern. Der letzte Handel darf höchstens 1.200 Sekunden zurückliegen. Fehlt der Vortagesschluss, stoppt die Vorprüfung. Die lesende Kursprobe liefert den Rohbeleg vor dem ersten Versand.
- ISIN, Stückzahl und Limit in Cent vor dem Start prüfen. Die Grenze des festgeschriebenen Langfristprofils gilt für beide Käufe.

## Welche Angaben kann das Papier-Gateway belegen?

Meldet der gesonderte Basisabruf ausschließlich denselben centgenauen Saldo mehrfach als `BASE`, läuft der Papierabgleich auch beim Dienststart ohne automatische Bestätigung der Basiswährung weiter. Der Sammler verwendet für das Bargeld den getrennt geprüften EUR-Auszug. Nach Handelsschluss prüft er weiterhin die Ausführungen. Ein früherer EUR-Beleg ersetzt den fehlenden aktuellen Nachweis nicht.

Vor einer Papierorder gilt ein ausschließlich als `BASE` gemeldeter, centgenau identischer Mehrfachsaldo wie eine einzelne `BASE`-Zeile. Er belegt keine Währung und liefert kein Bargeld für die Order. Nur mit manuell bestätigter EUR-Basis für genau dieses Papierkonto und einem unabhängig geprüften EUR-Auszug geht die Prüfung weiter. Bei automatischer Bestätigung braucht die Probe weiterhin einen eindeutigen aktuellen EUR-Basissaldo. Widersprüche, gemischte Salden und mehrfache EUR-Basissalden stoppen die Probe. Für Geldbewegungen bleibt jede Mehrfachmeldung ein Halt.

Für den automatischen Vorschlag prüft DepotSchlopf Konto, Kontrakt, Kurs, Positionen und offene Orders. Die Auftragsstelle wiederholt diese Prüfungen vor der Reservierung. Erst dort fragt sie die EUR-Kontosummen und die Basiswährung ab. So braucht die gesamte Sitzung nur zwei Summenanfragen.

Fehlt `SettledCash`, muss das Konto-Abo den datierten EUR-Saldo für den Frankfurter Handelstag liefern. Aus derselben vollständigen Antwort prüft DepotSchlopf die EUR-Währungszeile und vergleicht Gesamtbargeld und verfügbare Mittel mit der ersten Summenantwort. Es gibt keinen dritten, zeitlich versetzten Summenabruf. Bei fehlenden Pflichtwerten, Widersprüchen oder abweichendem Konto stoppt die Probe.

Die automatische Leerstandsprüfung nennt den konkreten Abbruchgrund im Protokoll. Die frühere Meldung „Papierkonto oder Leerstand nicht bestätigt.“ lässt keine Unterscheidung zu.

- **Basiswährung.** Beim Papierabgleich fragt der Sammler in derselben Sitzung separat [`$LEDGER`](https://www.interactivebrokers.com/docs/tws-api/doc/accounts/summary) ab. Ein EUR-Guthaben allein genügt nicht. Bei eindeutigem Basissaldo in EUR entfällt das Häkchen nach einem erfolgreichen Abgleich. Der Dienst prüft beim Speichern erneut Konto, Frankfurter Kalendertag und Dienstgeneration. Vor einer Probe muss das Gateway die automatisch übernommene Währung erneut belegen. Meldet es nur `BASE`, bleibt die manuelle Bestätigung möglich. Widersprüche oder Abruffehler blockieren den Abgleich.
- **Tarif.** [Tiered ist die Voreinstellung neuer Papierkonten](https://www.interactivebrokers.com/support/faq/content/change-commission-structure-paper-trading-51685899). Nur für Papierproben übernimmt DepotSchlopf diesen Standard ohne Häkchen und speichert ihn als `tiered-annahme`. Das Gateway bestätigt den individuellen Tarif damit nicht. Bei abweichendem Tarif keine Papierproben starten. Der Preisplan des Echtgeldkontos oder eine einzelne Provision belegen ihn nicht. Die Gebührengrenze bleibt bei 2,18 € je Order.
- **Aktien und ETFs.** Die [Handelsberechtigungen des zugehörigen Echtgeldkontos](https://www.interactivebrokers.com/support/faq/content/have-different-trading-permissions-paper-23298988) gelten auch im Papierkonto. Im Client Portal unter Einstellungen → Handel → Handelsberechtigungen prüfen. Nur bestätigte Rechte für die benötigten Produkte und Märkte angeben. Kurs und Börsenzuordnung reichen dafür nicht.

DepotSchlopf startet dafür weder eine zweite Handelssitzung noch eine Testorder. Die Handelsrechte bleiben kontogebunden zu bestätigen. Bei Änderungen das Profil vor weiteren Proben neu prüfen. Ein Kontowechsel entwertet die Bestätigung. Keine dieser Angaben erteilt eine persönliche Echtgeldfreigabe.

## Probe und Wiederanlauf

| Aktion | Aufruf | Auswertung |
|---|---|---|
| Einzelstorno | `run.cmd ibkr papier probe storno <ISIN> <Stück> <Limit-Cent> --papier-bestaetigt` | Das Limit liegt unter dem verzögerten Geldkurs. Vor dem Storno wird der eigene Versuch mit Konto, Orderreferenz, permanenter ID, API-Order-ID und Client-ID gesichert. Die Stornobestätigung braucht dieselbe Sitzung und eine vollständige Ordersicht. |
| Füllprobe | `run.cmd ibkr papier probe fuellung <ISIN> <Stück> <Limit-Cent> --papier-bestaetigt` | Voraussetzung ist ein bestätigtes Storno ohne Ausführung. Das Limit erreicht den verzögerten Briefkurs und liegt innerhalb des festgeschriebenen Korridors um den letzten Kurs. Ab dem Sendeaufruf hat die Probe 15 Sekunden bis zur Stornoentscheidung. |
| Wiederanlauf | `run.cmd ibkr papier probe wiederanlauf` | Der bestehende Versuch wird ausschließlich lesend abgeglichen. Ein später belegtes Storno klärt den Auftrag im Wiederanlauf. Die Aufhebung des Halts erfolgt über den geführten Weg. |

Eine Vollfüllung beendet das Füllfenster. Steht der Auftrag bei Fristende eindeutig fest, storniert dieselbe Sitzung ihn einmalig. Für die Stornobestätigung gelten weitere 15 Sekunden. Ein belegter Storno ohne Ausführung ergibt „Nicht gefüllt“.

Liegt der verzögerte Briefkurs außerhalb des festgeschriebenen Korridors um den letzten Kurs, stoppt die Füllprobe in der Vorprüfung.

Bei Teilfüllung storniert dieselbe Sitzung die eindeutig zugeordnete Restmenge einmalig. Danach folgt Halt. Fehlt die Bestätigung, prüfe die möglicherweise offene Restorder im IBKR Client Portal. Fehlt schon die eindeutige Auftragsidentität, folgen Halt und lesender Abgleich. Ausführungen werden mit den zugeordneten Euro-Gebühren gebucht.

Fehlt beim regulären Papierabgleich die dauerhafte Broker-ID des aktuellen Versandversuchs, fragt der Dienst nach dem fehlgeschlagenen Vollabgleich einmal automatisch lesend nach. Er bindet Konto, Referenz, Kontrakt, Stückzahl, Limit und Orderart an die bestehende Journalreservierung, prüft die vollständige Ordersicht und Ausführungen und übernimmt nur den vollständigen Brokerbeleg. Danach ist ein neuer vollständiger Papierabgleich nötig. Bei fehlender oder mehrdeutiger Antwort, einem veralteten Versuch oder nicht nachgewiesenem Storno bleibt die Sperre. Es wird keine Order gesendet oder storniert. Der Geldbewegungsabgleich führt diese Nachsuche nicht aus.

Ist das Sendeecho samt dauerhafter Broker-ID bereits eindeutig bestätigt, bleibt die ID auch bei einem anschließenden fehlgeschlagenen Abruf im Journal erhalten. Der fehlende Abgleich bleibt ein Halt. Eine bereits vor dieser Änderung fehlende ID kann nur aus einem tatsächlichen Brokerbeleg wiedergewonnen werden. Ein fehlender oder veralteter Abruf darf nicht als Nachweis eines Stornos oder einer Nichtausführung gelten. Die lesende Wiederaufnahme muss die Zeitgrenzen einhalten. Bei einem älteren Versuch sind zunächst die zugehörigen Brokerbelege aus dem Client Portal zu sichern.

Anschließend den kontoweiten Abschlussabgleich und die Brokerbelege sichern. Die brokerseitige Valuta und die kontoweite Sicht sind Teil des C2-Praxisnachweises. Eine geschätzte Valuta zählt dafür nicht.

### Vortagsabgleich ohne Verlaufsbeleg (Otter #2074, Dachs #2079)

Nur beim ungeklärten ersten Papierkauf (LMT/DAY) aus einem früheren Frankfurter Tag prüft Client 357 lesend den heutigen Stand. Beide Bestands- und Orderabrufe müssen leer sein. EUR-Bargeld und Nettowert müssen dem Journal inklusive Überschuss centgenau entsprechen. Eine lokale Geldbewegung ab Versuchstag sperrt. Bei Abweichung bleibt der Halt. Im Client Portal den täglichen Papierkontoauszug für den Versuchstag unter Trades prüfen. Keine Wiederholung des Altauftrags.

Der Journaleintrag ibkr-vortag-unbelegt verwirft ausschließlich die lokale Reservierung. Der Verlauf bleibt unbelegt, auch nach Neustart. Keine erfundene Broker-ID, kein C2-Beleg, keine Praxisanrechnung. Erst nach neuem vollständigem Abgleich kann der normale Probenweg eine eigene Nummer und Referenz erhalten.
