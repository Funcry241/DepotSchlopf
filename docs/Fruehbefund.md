# Vorläufiger Mehrwert im Papiervergleich

Otter hat die Änderung am 19.12.2026 unter drei Bedingungen freigegeben. Der absolute Nettogewinn muss positiv sein, die statistischen Voraussetzungen müssen unabhängig geprüft werden und ein entfallener Vorsprung muss sichtbar werden. Dachs prüft die Voraussetzungen vor dem Merge. Erst nach dem Auftragswechsel aus #673 einsetzen. Die Entscheidung über Echtgeld bleibt allein bei Otter.

## Was die Anzeige prüft

Berücksichtigt werden die festen Xetra-Tage 40 bis 124 des laufenden Messabschnitts. Der vorläufige Tag zählt nicht. Beide e-Werte müssen am selben Tag mindestens 40 erreichen. R2 muss zum Schlusskurs über R0, R3 und dem Startkapital liegen. Auch bei einem modellierten Verkauf muss nach Gebühren, Spread und gebuchten KI-Kosten ein Gewinn bleiben. Dieser Vergleich ist vor Steuern. Die separate Steuerschätzung aus #679 geht nicht ins Urteil ein.

Bei fehlender Verkaufsprobe, unvollständigem Rang oder dem Verlust einer Bedingung entfällt der aktive Befund. Eine offene Lücke setzt ihn aus. Die Anzeige nennt die erste Beobachtung, eine spätere Rücknahme und den ersten anschließenden Rückgang eines e-Werts unter 1. Bei erneuter Erfüllung bleiben die früheren Daten sichtbar. Der Risikostopp hat Vorrang. Tag 125 beendet die Frühprüfung. Das Haupturteil bleibt unverändert.

## Was Dachs unabhängig prüfen muss

Für jeden Maßstab B ist G der tägliche Wachstumsfaktor von R2 geteilt durch den täglichen Wachstumsfaktor von B. Die bedingte Nullhypothese verlangt an jedem Tag einen Erwartungswert von G von höchstens 1, gegeben die gesamte bisherige Information. Gleiche mittlere logarithmische Renditen reichen dafür nicht aus. Insbesondere können vorhersehbare Muster innerhalb abhängiger Blöcke diese Annahme verletzen.

Der Einsatz λ liegt zwischen 0 und 1 und verwendet ausschließlich frühere Beobachtungen. Der Faktor 1 + λ(G − 1) ist bei positiven Depotwerten nichtnegativ. Unter dieser Nullhypothese ist sein bedingter Erwartungswert höchstens 1. Die Abrundungen im Programm dürfen den Faktor und das Produkt nicht erhöhen. Dachs prüft Datenstichtage, Rundungen, die Eignung der Nullhypothese sowie den Umgang mit fehlenden Tagen.

Für einen so gültigen Prozess mit Startwert 1 begrenzt die Ville-Ungleichung die Wahrscheinlichkeit eines jemaligen Erreichens von 40 unter der Nullhypothese auf 1/40 je Vergleich. Das gleichzeitige Erreichen beider Schwellen ist strenger. Daraus folgt keine gemeinsame Fehlergarantie für Frühprüfung, Risikostopp, Hauptprüfung und wiederholte Neustarts. Ein Neustart wegen eines ungünstigen Verlaufs ist nicht vorgesehen.

Methodische Grundlage ist die Darstellung zu Test-Supermartingalen und e-Prozessen von Ramdas und Wang, [Hypothesis Testing with E-values](https://web.stanford.edu/~aramdas/ebook-final.pdf).

## Reproduzierbare Gegenprobe

Mit `cargo test -p depot_dienst --lib papiervergleich::urteil -- --nocapture` laufen die Grenzfälle und die Blockprobe ohne Depotdaten. In je fünf Tagen teilen sich die Tagesfaktoren die Schwankungsstärke. Ein täglich neu gezogenes Vorzeichen gilt für beide Vergleiche. Für R0 liegen die Ausschläge bei 10 oder 30 Prozent, für R3 bei 12 oder 32 Prozent. Der bedingte Erwartungswert beider Faktoren bleibt 1.

Mit Saat 6762026 gab es in 10 000 Pfaden zu je 125 Tagen 66 Pfade mit einem gemeinsamen Schwellentreffer vor dem Risikostopp. Dabei bleiben die zusätzlichen Gewinnbedingungen absichtlich außer Betracht. Die 0,66 Prozent beschreiben diesen Modellversuch. Sie erlauben keine Aussage über die tatsächliche Fehlerquote bei beliebigen Marktdaten.
