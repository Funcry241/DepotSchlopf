# Manuelle IBKR-Papierprobe

Die C2-Proben laufen über die Auftragsstelle im aktiven, geprüften DepotSchlopf-Stand. Der normale Papiertag löst sie nicht aus. Die Auftragsstelle öffnet ausschließlich `127.0.0.1:4002` und verlangt, dass IB Gateway genau das eingerichtete Papierkonto meldet.

## Voraussetzungen

- IB Gateway im Papiermodus anmelden. API-Socketzugriff auf Port 4002 und Einzelaufträge für das Papierkonto zulassen. Die Auftragsstelle verwendet Client-ID 357.
- In DepotSchlopf das passende Papierkonto und dessen vier Kontomerkmale bestätigen. Derselbe Programmstand braucht einen erfolgreichen, frischen Papierabgleich für den laufenden Dienststart.
- Die Probe findet im fortlaufenden Xetra-Handel statt. Das Gateway muss für den aufgelösten EUR-Kontrakt aktuelle Kurse samt Handelszeiten liefern. Kostenpflichtige regulatorische Snapshots sind abgeschaltet.
- ISIN, Stückzahl und Limit in Cent vor dem Start prüfen. Die Grenze des festgeschriebenen Langfristprofils gilt für beide Käufe.

## Probe und Wiederanlauf

| Aktion | Aufruf | Auswertung |
|---|---|---|
| Einzelstorno | `run.cmd ibkr papier probe storno <ISIN> <Stück> <Limit-Cent> --papier-bestaetigt` | Das Limit liegt unter dem aktuellen Geldkurs. Vor dem Storno wird der eigene Versuch mit Konto, Orderreferenz, permanenter ID, API-Order-ID und Client-ID gesichert. Eine Stornobestätigung zählt aus derselben Sitzung mit passender kompletter Ordersicht. |
| Füllprobe | `run.cmd ibkr papier probe fuellung <ISIN> <Stück> <Limit-Cent> --papier-bestaetigt` | Die Füllprobe setzt ein bestätigtes Storno ohne Ausführung voraus. Ihr Limit erreicht den aktuellen Briefkurs. Ausführungen werden erst mit den zugeordneten Euro-Gebühren gebucht. |
| Wiederanlauf | `run.cmd ibkr papier probe wiederanlauf` | Der bestehende Versuch wird lesend abgeglichen. Der spätere Status `Cancelled` allein bestätigt den früheren eigenen Storno nicht. Ein bereits belegter Versandversuch wird nie wiederholt. |

Anschließend den kontoweiten Abschlussabgleich und die Brokerbelege sichern. Die brokerseitige Valuta und die kontoweite Sicht sind Teil des C2-Praxisnachweises. Eine geschätzte Valuta zählt dafür nicht.
