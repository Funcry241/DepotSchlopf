# Wann schlägt die KI-Auswahl EUNL im Papiervergleich V3?

**R2 schlägt R0 im Haupttest, wenn nach 125 Xetra-Handelstagen ohne
Risikoabbruch der einseitige Test der täglichen Nettorenditen gegen R0
einen Wert t > 1,75 ergibt.** Ein höherer Depotendwert allein reicht nicht.
Für das gemeinsame Urteil muss R2 dieselbe Prüfung auch gegen R3 bestehen.

## Was zählt?

- **R2** ist die gemeinsame KI-Auswahl. **R0** hält EUNL. **R3** wählt ohne KI
  die drei kursstärksten Titel über 20 Tage. Der Vergleich erfasst Auswahl,
  Limit und Zeitpunkt zusammen. R1 und die Einzelmeinungen entscheiden nicht mit.
- **Ein Fall ist ein Xetra-Handelstag**, unabhängig von der Zahl der Käufe.
  Es zählen die ersten 125 ab dem festen Start. Reine US-Handelstage brauchen
  einen Papierabschluss, erhöhen aber den Zähler nicht. Der laufende Tag bleibt
  bis zum Tageswechsel vorläufig. Das Fenster wird weder verschoben noch verlängert.
- **Netto** bedeutet Schlusswert vor Steuern mit Modellspread und Tiered-Gebühren
  für tatsächlich simulierte Geschäfte. R2 trägt zusätzlich alle gebuchten
  Papier-KI-Kosten, auch an Tagen ohne Kauf. Diese Kosten stehen bereits im
  Nettowert. Die separate Verkaufsprobe fließt nicht ein.

## Wie fällt das Urteil?

Für jeden Maßstab M (R0 und R3 getrennt) berechnet die Messung pro Tag t
die Differenz der logarithmischen Renditen aus den Nettowerten S von R2 und M.

`d_t = ln(S_t / S_(t−1)) − ln(M_t / M_(t−1))`

Vor dem ersten Tag steht für beide das Startkapital, damit die Einstiegskosten
mitzählen. Die Hauptprüfung testet einmalig, ob der Mittelwert von d positiv
ist (Newey-West-Standardfehler, Bartlett-Gewichte, Lag 5, nominal 5 %).
Bei t = 1,75 oder darunter und bei nicht bestimmbarer Streuung ist der Mehrwert
nicht belegt. Fehlt ein Rangbeleg, bleibt R3 lückenhaft. R0 bleibt auswertbar,
ein gemeinsamer Nachweis ist dann ausgeschlossen.

**Abbruch hat Vorrang, auch am Tag 125.** Erreicht der Nachteil-e-Wert gegen
R0 oder gegen das bis dahin vollständig belegte R3 mindestens 20, endet der
Versuch sofort ohne Haupturteil. Der e-Prozess betrachtet den Wachstumsfaktor
des Maßstabs relativ zu R2. Die Schwelle gilt je Vergleich, ohne gemeinsame
5-%-Garantie. Ein positiver Frühbefund ersetzt die Hauptprüfung nicht.

## Welche Folgen sind vorgeschlagen?

[Issue #780, G4](https://github.com/Funcry241/DepotSchlopf/issues/780) nennt
drei Vorschläge für den Satelliten nach dem Versuch. G6 betrifft die Wartezeit.

1. Bei einem Vorsprung vor Kosten von höchstens null soll bezahlte KI nur
   noch im Echtprofil-Takt wachen. Im Papier sollen lokale Modelle arbeiten.
2. Ist der Vorsprung vor Kosten positiv, bleibt aber unter der Hürde, soll
   der Satellit mit günstigen Modellen im Papier bleiben.
3. Übertrifft der Vorsprung nach Kosten die Hürde, entscheidet Otter über
   einen möglichen Echtgeld-Satelliten.

Die Kostenerklärung im Bericht vergleicht R2 mit R3 und enthält auch vor
Ordergebühren und KI-Kosten noch den Spread. Sie liefert keinen Bruttovorsprung
gegen R0. G4 setzt keine zusätzliche Testschwelle fest. Keine dieser Empfehlungen
schaltet automatisch etwas um oder erlaubt einen Verkauf.

Quellen zum [Messauftrag #546](https://github.com/Funcry241/DepotSchlopf/issues/546)
sind das [Kostenmodell](../../crates/depot_dienst/src/papiervergleich.rs)
und die [Urteilsberechnung](../../crates/depot_dienst/src/papiervergleich/urteil.rs).
