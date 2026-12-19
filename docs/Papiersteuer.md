# Steuerschätzung im Papiervergleich

Jede Reihe hat eine eigene Jahresrechnung. Die Anzeige zieht die geschätzte Steuer vom Schlusswert ab. Bargeld, Stückzahlen, Verlauf im Protokoll und Urteil bleiben unverändert. Die Schätzung ersetzt keine Steuerberatung.

- Verkäufe zählen nach beiden Ordergebühren. Die Modellkurse enthalten den Spread. KI-Kosten mindern nur das Depot. Es gibt keine Kirchensteuer, Ausschüttungen, Quellensteuern oder zusätzlichen Erträge in dieser Rechnung.
- Aktienverluste mindern nur Aktiengewinne. Sonstige Verluste können auch verbleibende Aktiengewinne mindern. Beide Verluststände gehen ins Folgejahr über. Auf die positive Jahresbasis nach Freibetrag entfallen 25 % zuzüglich 5,5 % Solidaritätszuschlag auf die Steuer. Das Modell rundet die Summe je Jahr auf volle Cent auf.
- Die drei ETFs der Beobachtungsliste gelten im Modell als Aktienfonds mit 30 % Teilfreistellung. Beim ersten ausgewiesenen Handelstag im neuen Jahr berücksichtigt das Modell die Vorabpauschale je Kauf. Es verwendet 70 % des Basiszinses, begrenzt auf den positiven Wertzuwachs, im Kaufjahr zeitanteilig einschließlich Kaufmonat. Als Näherung dienen Kaufwert bzw. letzter Vorjahresschluss und der letzte Jahresschluss im Vergleich. Die auf Cent aufgerundete Pauschale mindert später den Veräußerungsgewinn vor Teilfreistellung.

## Lokale Einstellungen

Der Dienst liest optionale Umgebungsvariablen mit vierstelliger Jahreszahl anstelle von JJJJ.

- `DEPOTSCHLOPF_FREIBETRAG_CENT_JJJJ` gilt für das Zuflussjahr. Ohne Angabe gilt null. Nur die lokale Ansicht berücksichtigt den privaten Betrag. Der Export rechnet unabhängig davon immer ohne Freibetrag.
- `DEPOTSCHLOPF_BASISZINS_BP_JJJJ` gilt für das abgelaufene Fondsjahr in ganzen Basispunkten. Für 2026 sind 320 hinterlegt. Bei einem fehlenden erforderlichen Zins für spätere Jahre oder einer ungültigen Einstellung bleibt die betroffene Schätzung offen.

## Grundlagen

[BMF zum Basiszins 2026](https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Investmentsteuer/2026-01-13-basiszins-berechnung-vorabpauschale.pdf?__blob=publicationFile&v=4),
[InvStG §§ 18–20](https://www.gesetze-im-internet.de/invstg_2018/__18.html),
[EStG § 20](https://www.gesetze-im-internet.de/estg/__20.html) und [§ 32d](https://www.gesetze-im-internet.de/estg/__32d.html),
[SolzG § 4](https://www.gesetze-im-internet.de/solzg_1995/__4.html).
