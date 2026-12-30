# Mathematik in DepotSchlopf

**Grundlagen vom 10. Dezember 2026, ergänzt am 30. Dezember 2026.** Diese Seite beschreibt, wo DepotSchlopf Mathematik einsetzt, welche Rolle sie dort hat und wo ihre Grenzen liegen. Sie ändert keine Formel, Grenze oder Festschreibung. Maßgeblich bleiben Code, Tests und `kodex/festschreibung.txt`.

DepotSchlopf benutzt Mathematik nicht, um Kurse vorherzusagen. Sie sichert, dass Geld, Budget, Aufträge und Journal unter allen Abläufen das tun, was die Regeln sagen, und sie misst ehrlich, ob die Beobachtungen der Berater etwas taugen.

## V3 und die Entscheidung über den Satelliten

Festgelegt am 30. Dezember 2026 für [#863](https://github.com/Funcry241/DepotSchlopf/issues/863), R09 und [#780](https://github.com/Funcry241/DepotSchlopf/issues/780), G4. Die Festlegung erfolgt nach dem V3-Startvermerk und vor dem Haupturteil. Sie gilt für die Auswertung dieses einen Versuchs. Die laufende Rechnung, ihre Stopps und die Kostengrenzen bleiben unverändert.

**Die einzige wirtschaftliche Hauptzahl ist der Nettovorsprung von R2 gegenüber R0 in Euro am 125. vollständigen Xetra-Tag.** R2 folgt den gemeinsamen KI-Entscheidungen, R0 kauft und hält EUNL. Beide beginnen mit 10.000 Euro am festgeschriebenen V3-Start. Restgeld zählt mit. Keine V2-Tage, keine nachträgliche Wahl des Starttags oder der besten Variante. Reine US-Handelstage brauchen einen Abschluss und erhöhen den Zähler nicht.

Für jede Reihe zählt der Schlusswert nach Spread und Gebühren einschließlich der zugeordneten KI-Kosten. Bereits im Kurs oder im Journal abgezogene Kosten werden genau einmal berücksichtigt. Weitere tatsächlich angefallene, eindeutig zurechenbare Kosten sind getrennt nachzuweisen und vom jeweiligen Reihenwert abzuziehen. Fehlt für relevante Kosten ein Betrag oder die Zuordnung, bleibt der Vollkostenbefund offen. Ein ungenutztes Budget ist kein Aufwand. Für jeden tatsächlich reservierten KI-Aufruf mit unklarer Abrechnung zählt vorsorglich der volle reservierte Höchstbetrag. Ist er bereits abgezogen, erfolgt kein zweiter Abzug. Bei endgültiger Abrechnung ersetzt der belegte Ist-Betrag den vorläufigen Ansatz. Eine nachweislich kostenfrei aufgehobene Reservierung zählt mit null. Fehlt der Höchstbetrag oder die eindeutige Zuordnung zur Reihe, bleibt der Vollkostenbefund offen. Modellwerte vor Steuern, die gesonderte Steuerschätzung und die Liquidationsprobe getrennt zeigen.

Der [bestehende Test](../crates/depot_dienst/src/papiervergleich/urteil.rs) prüft einmalig die täglichen Differenzen der logarithmischen Wachstumsraten mit Newey-West-Standardfehler, Lag 5, einseitig t > 1,75. Ein positiver Eurobetrag allein reicht nicht. R3 bleibt die vorgeschriebene mechanische Gegenprobe des laufenden V3-Urteils. Ein Widerspruch zu R3 verhindert eine positive Empfehlung. Ein Vorteil gegen R3 ersetzt niemals den Vergleich mit R0. Eine unvollständige oder abweichende Kostenbasis des Tests darf keinen Vollkostenbeleg liefern.

| Befund | Folge für die nächste Entscheidung |
|---|---|
| Positiv | Nur bei positivem Vollkostenvorsprung und bestandenem V3-Urteil den Satelliten Otter zur gesonderten Entscheidung vorlegen. |
| Unklar | Bei positivem Bruttovorsprung unter der Kosten- oder Evidenzhürde bleibt der Satellit im Papierbetrieb. Dort günstige Modelle prüfen. Bei fehlenden Daten, ausstehendem Urteil oder vorzeitigem Risikostopp zunächst die Lücke bzw. den Abbruch dokumentieren. |
| Negativ | Ist der vollständige Vorsprung schon vor Kosten kleiner oder gleich null, als Folgeschritt bezahlte KI nur als Wächter im Echtprofil-Takt und lokale Modelle für Papier vorsehen. |

Für die Zuordnung zuerst Vollständigkeit und Abbruch prüfen, dann den Bruttovorsprung aus dem [Messpaket](../crates/depot_sim/src/papiervergleich/messpaket.rs) und erst danach den positiven Befund. Ein abgebrochener Versuch bekommt kein nachträgliches 125-Tage-Urteil. Frühhinweise sind widerruflich. B-, P-, S- und L-Auswertungen sind erkundend. Sie erklären mögliche Ursachen, dürfen weder addiert noch als Ersatztest verwendet werden. Alle Folgen sind Entscheidungsvorlagen. Kein Befund ändert selbst Modell, Kostenlimit, Auftrag oder Echtgeldfreigabe.

## Wie die Aussagen zu lesen sind

| Rolle | Bedeutung |
|---|---|
| Entscheidet | Das Ergebnis wirkt direkt auf Geld, Aufträge oder Budget. |
| Schützt | Eine Grenze oder Invariante, die nie verletzt werden darf (fail-closed). |
| Misst | Liefert eine Beobachtung oder Kennzahl, erhält dadurch keine Entscheidungsbefugnis. |
| Prüft | Ein Test oder Beweis über den Code. Er gilt nur im geprüften Modell. |
| Geplant | Vereinbart, aber noch nicht im Code. |

Fehlende Information wird nie zu null oder zu einer Erlaubnis. „Kein Kurs“, „kein Budget“ und „keine Zustimmung“ bedeuten jeweils: nichts geschieht.

## Bestand im Quellstand

| # | Aufgabe und Mathematik | Rolle und Grenze | Quellstelle |
|---|---|---|---|
| 1 | Geld als Festkomma: ganze Cent in `i64`, jede Rechnung mit Überlaufprüfung, nie `f64` | Schützt. Ein Überlauf ist ein Fehler, kein Wert. | [geld.rs](../crates/depot_kern/src/geld.rs) |
| 2 | Kurse als Festkomma in Zehntausendstel Cent | Entscheidet. Kurse bleiben exakt, gerundet wird erst am Geld. | [preis.rs](../crates/depot_kern/src/preis.rs) |
| 3 | Gerichtete Rundung: Bewertung ab, Deckung auf, Kauflimit ab, Verkaufslimit auf | Schützt. Jede Rundung fällt zu Lasten des Depots aus, nie zu seinen Gunsten. | [preis.rs](../crates/depot_kern/src/preis.rs), [depot.rs](../crates/depot_kern/src/depot.rs) |
| 4 | Anteile in Basispunkten (1/10.000) mit Ab- und Aufrundung | Entscheidet bei Zielgewichten, Gebühren und Reserven. | [geld.rs](../crates/depot_kern/src/geld.rs) |
| 5 | Devisen: Dollar durch EZB-Referenzkurs desselben Tages, auf sechs Stellen abgeschnitten | Entscheidet. Fehler unter 0,000001 € je Stück; ein anderer Tag ersetzt den Kurs nie. | [devisen.rs](../crates/depot_kern/src/devisen.rs) |
| 6 | Börsenkalender: Ostersonntag nach Meeus/Jones/Butcher, feste und bewegliche Feiertage | Entscheidet, welcher Tag ein Handelstag ist. | [zeit.rs](../crates/depot_kern/src/zeit.rs), [boerse.rs](../crates/depot_kern/src/boerse.rs) |
| 7 | Journal als Hashkette: $h_i = \mathrm{SHA256}(h_{i-1} \,\Vert\, ; \,\Vert\, e_i)$, $h_0 = 0^{64}$ | Schützt. Jede nachträgliche Änderung bricht die Kette. Die Kette beweist Unverändertheit, nicht Richtigkeit. | [datei.rs](../crates/depot_journal/src/datei.rs) |
| 8 | Zustand als Faltung über das Journal: $Z = \mathrm{fold}(\text{anwenden}, Z_0, e_1 \dots e_n)$ | Entscheidet. Nach einem Neustart gilt nur, was aus den Einträgen folgt. | [stand.rs](../crates/depot_journal/src/stand.rs) |
| 9 | Auftrag als endlicher Zustandsautomat (reserviert → gesendet → … → Endzustand) | Schützt. Aus einem Endzustand führt kein Weg heraus; gesendet wird höchstens einmal. | [auftrag.rs](../crates/depot_journal/src/auftrag.rs) |
| 10 | KI-Budget: Vorab-Reservierung zum Höchstbetrag, Abrechnung nach echten Kosten | Schützt. Ungeklärte Reservierungen bleiben voll gebucht. | [depot_ki](../crates/depot_ki/src/lib.rs), [kasse.rs](../crates/depot_journal/src/kasse.rs) |
| 11 | Tagesrahmen: $r(d) = \max\bigl(0,\ \min(\lfloor \max(0, M - V_d) / n_d \rfloor,\ D) - H_d\bigr)$ mit Monatsbudget $M$, Kosten vor dem Tag $V_d$, Resthandelstagen $n_d$, Deckel $D$, heutigen Kosten $H_d$ | Schützt. Die Monatsgrenze hält; die Gleichverteilung an börsenfreien Tagen ist offen (A3 in #100). | [tagesrahmen.rs](../crates/depot_ki/src/tagesrahmen.rs) |
| 12 | Abstimmung Dachs/Maus: Der Autor muss seinen letzten verwertbaren Vorschlag vertreten. Zustimmung des Partners gilt nur für genau den gezeigten Stand. Im Papierhandel darf das Regelwerk eine Verkleinerung ohne Zweitmeinung prüfen, wenn jedes Zielgewicht höchstens dem Ist-Gewicht entspricht und kein neuer Wert ein positives Ziel hat. Diese Freigabe kann nur Verkäufe ergeben. Der separate Ersatzkauf bei belegtem technischem Ausfall folgt R31. | Schützt (Vier-Augen-Prinzip, R31). | [abstimmung.rs](../crates/depot_sim/src/abstimmung.rs) |
| 13 | Weltprognose: Richtung, Horizont 1–20 Handelstage, Ausgangskurs fixiert vor dem Ergebnis | Misst. | [weltprognose.rs](../crates/depot_journal/src/weltprognose.rs) |
| 14 | Auflösung der Prognosen: Zieltag als $h$-ter Handelstag im Kalender der Börse des Werts, Schlusskurs genau dieses Tages, Gleichstand = verfehlt | Misst. Die Auflösung folgt allein aus dem Stand; jede andere ist Halt. | [aufloesung.rs](../crates/depot_journal/src/aufloesung.rs) |
| 15 | Wilson-Intervall 95 % ganzzahlig: $\frac{k + z^2/2 \pm z\sqrt{k(n-k)/n + z^2/4}}{n + z^2}$ mit $z^2 = 3{,}8416$, Wurzel aufgerundet, Untergrenze ab-, Obergrenze aufgerundet; Vergleich mit „steigt immer“ auf denselben Fällen | Misst. „Besser als naiv“ erst, wenn die Untergrenze über der naiven Quote liegt; daraus folgt die Mindestfallzahl. Hinweis, nie Regel. | [aufloesung.rs](../crates/depot_journal/src/aufloesung.rs) |
| 16 | Eigenschaftstests: vollständige Aufzählung kleiner Modelle und Zufallsfolgen mit festem Startwert (xorshift64) | Prüft die Invarianten unten an allen Folgen statt an Einzelfällen. Ohne Abhängigkeit. | [journal](../crates/depot_journal/tests/invarianten.rs), [Abstimmung und Wiederanlauf](../crates/depot_sim/tests/invarianten.rs) |

## Rundung von Geldanteilen und Differenzen

`Cent::anteil_bp_ab` berechnet einen Anteil eines Geldbetrags in ganzen Cent und schneidet den Rest Richtung null ab. DepotSchlopf nutzt die Funktion für nichtnegative Beträge, etwa für das Kaufbudget im Schattendepot, Zielbeträge bei der Topfgewichtung und die Gebührenhürde. Bei einem negativen Produkt liegt das Ergebnis näher an null als der exakte Wert.

Für eine vorzeichenbehaftete Differenz in Basispunkten berechnet `delta.in_bp_von(basis)` den Quotienten $10.000 \cdot \text{delta} / \text{basis}$ mit einer positiven Basis und rundet Richtung null. Eine Änderung von −1 Cent bei einer Basis von 100.000 Cent ergibt so 0 ganze Basispunkte. Die Funktion liefert bei einem Überlauf oder einer nichtpositiven Basis keinen Wert. Der separate Renditevergleich rundet Richtung minus unendlich. Dort ergibt dasselbe Beispiel −1 Basispunkt.

[Geldfunktionen](../crates/depot_kern/src/geld.rs) · [Schattendepot](../crates/depot_sim/src/schatten.rs) · [Topfgewichtung](../crates/depot_sim/src/topfgewichtung.rs) · [Gebührenhürde](../crates/depot_sim/src/kostenhuerde.rs) · [Renditevergleich](befunde/vergleich.md)

## Kursreaktionen im Lernkreis

Die Ereignisfolge misst anhand belegter EUR-Schlusskurse. Für den Wert und EUNL beginnt das Vorwärtsfenster jeweils mit dem ersten eigenen Börsenschluss nach dem gemeinsamen Wissensanker. Jeder Punkt bis +20 zählt die Handelstage der jeweiligen Börse. Die Sofortreaktion reicht je Börse vom letzten Schluss vor dem Wissensanker bis zum ersten Schluss danach. Die Rohdifferenz ist $r- r_\mathrm{EUNL}$, wobei $r = (P_\mathrm{Ende}-P_\mathrm{Start})/P_\mathrm{Start}$ die einfache Rendite bezeichnet.

Das Vorfenster betrachtet bis zu 60 Renditepaare aus aufeinanderfolgenden gemeinsamen Börsensitzungen. Die letzte gemeinsame Sitzung vor dem Wissensanker bleibt als Puffer frei. Beide Schlüsse und die Abrufe der verwendeten Kursbelege liegen strikt vor dem Wissensanker. Ein Paar entfällt, wenn ein Schlusskurs fehlt oder eine zum Anker belegte Kapitalmaßnahme die betreffende Rendite verzerrt. Die Fenstergrenze bleibt auch bei Lücken fest.

Bei mindestens 40 Paaren ist das einfache $\beta$ die zentrierte OLS-Steigung der Rendite des Werts auf die EUNL-Rendite. Für NYSE-Werte schätzt DepotSchlopf zusätzlich die Steigungen $b_0$ und $b_1$ einer Regression auf die taggleiche und die folgende EUNL-Rendite. Das Dimson-Beta $b_0+b_1$ berücksichtigt, dass EUNL früher schließt. Es gilt ab 40 vollständigen Tripeln mit eindeutig lösbarer Regression. Auch die folgende EUNL-Rendite muss vollständig im Vorfenster liegen. Bei fehlender Schätzung gilt das einfache $\beta$, und der Export nennt den Grund.

Für die täglichen Residuen $e_i=x_i-\beta y_i$ aus taggleichen Renditen gilt die Stichprobenstreuung

$$
\sigma=\sqrt{\frac{n\sum_i e_i^2-(\sum_i e_i)^2}{n(n-1)}}.
$$

Mit dem gewählten $\beta$ berechnet das Tagesraster den abnormalen Überschuss $AR=r-\beta r_\mathrm{EUNL}$ und $z_k=AR/(\sigma\sqrt{\max(1,k)})$. +0 und +1 enthalten jeweils eine Schluss-zu-Schluss-Strecke. Die Wurzelskalierung macht die Größenordnung bei verschiedenen Horizonten vergleichbarer. Die Zahl ist eine beschreibende Messgröße, da zeitlich überlappende Kurse und unterschiedlich lange Börsensitzungen Abhängigkeiten verursachen können.

Die Renditen, $AR$ und $\sigma$ stehen intern in Millionsteln einer einfachen Rendite, also in Hundertsteln eines Basispunkts. $\beta$ und $z$ sind dimensionslos und haben ebenfalls sechs Nachkommastellen. Bei vorzeichenbehafteten Quotienten wird Richtung null abgeschnitten. Für $AR$ erfolgt das Abschneiden nach der Subtraktion. Die ganzzahligen Wurzeln für $\sigma$ und den Horizontfaktor runden ab. Die Rechnung verwendet geprüfte `i128`-Zwischenwerte. Unter 40 Paaren, bei fehlender EUNL-Varianz oder bei rechnerischem Überlauf bleiben die betroffenen normierten Werte offen. Bei $\sigma=0$ bleibt $z$ offen. Die rohe Differenz bleibt bei belegten Kursen verfügbar. Der Export markiert, ab welcher Sitzung ein weiteres Ereignis zum selben Wert das Fenster überlagert. Die Quellenübersicht lässt überlagerte +5-Fenster aus dem Median heraus.

[Ereignisfolge](../crates/depot_lage/src/ereignisfolge.rs) · [Festkommarechnung](../crates/depot_lage/src/ereignisfolge/normierung.rs)

## Zentrale Invarianten

Diese Sätze müssen für **jeden** Ablauf gelten, nicht nur für die ausgedachten Testfälle. Sie werden mit Verfahren 16 geprüft (#111, #112); jede Prüfung ist mit einer Gegenprobe belegt, die bei verletztem Satz rot wird.

1. **Geld:** Bargeld und Bestände sind nie negativ. Bewertung ≤ exakter Wert ≤ Deckung. Kauflimit ≤ exakter Kurs ≤ Verkaufslimit.
2. **Budget:** Für jede Folge von Reservierungen und Abrechnungen gilt je KI: Gebuchtes + Reserviertes ≤ Grenze für Tag, Monat und Jahr. Die Summe der Tagesrahmen eines Monats ist ≤ $M$.
3. **Abstimmung:** Ein Vorschlag, den sein Autor geändert oder zurückgezogen hat, wird nie ausgeführt. Ein Abbruch, eine Budgetsperre oder ein Fehler kann keine neue Zustimmung begründen. Ein bereits erklärter Widerruf bleibt wirksam.
4. **Auftrag:** Kein Übergang aus einem Endzustand. Höchstens ein Versand je Auftrag. Summe der Ausführungen ≤ beauftragte Menge. Jede Ausführung hält das Limit.
5. **Journal:** Laden nach Schreiben ergibt denselben Zustand. Ein Abbruch nach einem beliebigen Eintrag führt nach dem Neustart zu einem gültigen Zustand. Ein doppelt eingespielter Beleg ändert nichts. Jeder Beleg lässt sich verlustfrei lesen und wieder schreiben ($\text{lies}(\text{text}(b)) = b$).

## Geplant

| Vorhaben | Mathematik | Rolle |
|---|---|---|
| Rundung als Intervall | Jeder Betrag als $[u, o]$; Grenzen prüfen immer die ungünstige Seite | Prüft |
| Ausfall der Zusatz-KIs | Sicherungsschalter (zu / offen / halboffen) mit verdoppelter Wartezeit; Satz: Ergebnis mit ausgefallener Zusatz-KI = Ergebnis ohne sie | Schützt |
| Wirkungskarte (R41) | Gerichteter Graph Größe → Wert mit Vorzeichen; Relevanz = Erreichbarkeit, Ordnung = Pfadlänge; Kreisfreiheit geprüft | Entscheidet über Relevanz |
| Brier-Wert der Prognosen | Sobald eine Prognose eine Zuversicht nennt | Misst |
| Entdoppeln von Schlagzeilen | Wort-Schindeln und Jaccard-Ähnlichkeit, deterministisch | Misst |

## Bewusst nicht

- **Keine Kursprognose als Formel.** Dachs und Maus entscheiden aus der Beobachtung, mit Begründung im Journal. Die Mathematik misst nur, wie gut das war.
- **Kein TLA+.** Die Abstimmung läuft mit zwei Teilnehmern nacheinander im selben Prozess; Eigenschaftstests reichen.
- **Kani erst später** und nur für kleine reine Funktionen (Cent-Rechnung, Auftragsübergang). Kani läuft nicht unter Windows, nur in der Linux-CI.

## Offene Grenzen

- Der Tagesrahmen verteilt an börsenfreien Tagen und nach dem letzten Handelstag ungleichmäßig (A3 in #100).
- Die Hashkette beweist Unverändertheit, nicht Vollständigkeit gegenüber der Außenwelt. Dafür bleibt der Abgleich mit dem Broker.

## Quellen

- J. Meeus: *Astronomical Algorithms*, Kap. 8 (Osterdatum).
- E. B. Wilson (1927): Probable inference, the law of succession, and statistical inference. *JASA* 22.
- G. W. Brier (1950): Verification of forecasts expressed in terms of probability. *Monthly Weather Review* 78.
- K. Claessen, J. Hughes (2000): QuickCheck. *ICFP* (Grundlage von `proptest`).
- M. Nygard: *Release It!* (Sicherungsschalter).

## Beobachtungsgewicht der Nachrichtenquellen (#546)

Für jeden Horizont (+1, +5 und +20 Handelstage) getrennt zählt je eindeutig zuordenbarer Meldung der Betrag des normierten abnormalen Überschusses |z|. Die Richtung spielt dabei keine Rolle. Das Gewicht beschreibt die beobachtete Stärke, keine Ursache, Gewinnprognose oder Kaufempfehlung. Eine spätere unabhängige Prüfung steht aus.

Ein Fall mit Alter t seit dem Ereignisanker erhält die Masse 2^(-t/120). Der Kalender zählt die Handelstage von DepotSchlopf nach dem Ankertag bis einschließlich Berichtstag. Die Rechnung verwendet zwölf Nachkommastellen für den Tagesfaktor und schneidet die Masse auf Millionstel ab. Unter einem Millionstel entfällt ein Fall für die Schätzung. Die Rohmediane bleiben ungewichtet.

Je Ereignisart bilden die Quellen die Untergruppen. Auf der oberen Stufe bilden die Ereignisarten die Untergruppen des Horizonts. Für jede Untergruppe wird die effektive Fallzahl n_i = (Σ w)² / Σ w² in Millionsteln berechnet. N ist die Summe dieser Fallzahlen über die k Untergruppen. Die Mittelwerte verwenden weiterhin die ursprünglichen Zeitgewichte w und werden auf ganze Millionstel von |z| abgerundet. W summiert die gewichteten mittleren quadratischen Abweichungen je Gruppe multipliziert mit n_i. B ist die Summe der mit n_i gewichteten quadratischen Abstände der Gruppenmittel von ihrem mit n_i gewichteten Mittel. Gemeinsame Skalierung der Gewichte ändert die effektiven Fallzahlen nicht, abgesehen von der Rundung im Kalender.

- v = W / (N − k)
- u = max(0, B − (k − 1) v) / (N − Σ n_i² / N)
- Schätzung = (n_i u Mittel_i + v Ziel) / (n_i u + v)

Bei u = 0 gilt das Ziel. Das Ziel der oberen Stufe ist das Gesamtmittel, das der unteren das geschätzte Mittel der Ereignisart. Ist die obere Stufe mangels Vergleich nicht schätzbar, dient das beobachtete Artmittel als Ziel. Mit weniger als zwei Quellen, N ≤ k oder ohne eigene gewichtete Beobachtung bleibt der Quellenwert offen. Alle Divisionen runden ab. Überläufe ergeben keinen eigenen Schätzwert. Das Verfahren ist deskriptiv und liefert keine Konfidenzintervalle.

### Zeitliche Gegenprobe

Die historische Auswertung verwendet als Trennzeit das Frankfurter Tagesende 60 Kalendertage vor dem Bericht. Sie berechnet die damalige Tabelle mit dem damaligen Abrufstand erneut. Erst später abgerufene und verankerte Ereignisse bilden die Prüfmenge. Je Horizont vergleichen wir auf identischen Fällen den mittleren absoluten Fehler der geschätzten Stärke mit dem Fehler des zeitgewichteten Mittels der Ereignisart. Beide Werte verwenden die gleiche Einheit wie |z|. Die Abdeckung zeigt, für wie viele normierte Prüfereignisse beide Schätzungen verfügbar waren.

Die rollierenden Prüfzeiträume überschneiden sich. Eine bessere Schätzung der Stärke belegt weder eine bessere Sortierung noch einen Nettogewinn. Keine automatische Übernahme in die Belegauswahl.

## Quellen nach realisiertem Papiergewinn (#546)

Die Quellenbilanz beantwortet die Frage, wie viel bei den tatsächlich ausgeführten und wieder verkauften Papierpositionen mit einem zitierten Nachrichtenbeleg übrig blieb. Der Betrag ist ein zugerechnetes Ergebnis gegenüber unverzinstem Bargeld. Ob die Entscheidung ohne die Quelle anders ausgefallen wäre, bleibt offen. Der frühere Vergleich der Reaktionsstärke und die Trefferquote der vorgeschlagenen Kaufideen liefern dafür kein Gewicht.

### Zuordnung und Kosten

1. Maßgeblich ist der Kaufbeleg der versandten Order. Topf, Berater, Zeit, Frageabschnitt und Originalmeldung müssen zusammenpassen. Die Nachricht muss vor der Entscheidung vorgelegen haben und den gekauften Wert nach der strengeren Firmenprüfung bestätigen. Fehlt bei einem der zitierten Belege die Zuordnung, erhält keine Quelle den gesamten Erfolg. Unklare Aktienpositionen werden separat gezählt.
2. Eine Position beginnt mit der ersten Ausführung und endet, wenn der Bestand im selben Topf wieder null ist. Einstand und Erlös kommen aus den Ausführungen inklusive Handelsspanne und gebuchten Gebühren. Teilverkäufe gehen erst nach vollständiger Auflösung in die Summe ein. Zukäufe, nicht getrennt zuordenbare Ausführungen, Kapitalwechsel und offene KI-Rechnungen erzeugen eine Lücke.
3. Die abgerechneten Papierkosten für Erstmeinungen, Zweitmeinungen und Abstimmungen eines Versandtags verteilen sich gleichmäßig auf die versandten freiwilligen Aufträge beider Töpfe. Auch unerfüllte Aufträge behalten ihren Anteil. Käufe und Verkäufe tragen ihren jeweiligen Kostenanteil einmal je Auftrag. Reine Schutzaufträge erhalten keinen Anteil. Andere laufende Kosten, Steuern, Ausschüttungen und Beratungstage ohne Versand sind nicht enthalten.
4. Eine Quelle kann pro Position höchstens einmal beteiligt sein. Bei n verschiedenen bestätigten Quellen verteilen wir Nettoergebnis, Einstand und KI-Kosten zu je 1/n. Restcent gehen in alphabetischer Reihenfolge an die ersten Quellen, bei Aufträgen in der Reihenfolge der Kennungen. Das erhält auch negative Summen centgenau. Über Quellen addierte Fallzahlen sind daher keine Anzahl eindeutiger Geschäfte.

### Kurze und lange Rückschau

Für die letzten 20 und 120 Handelstage vor der Beratung sowie seit Beginn zählt das Datum des vollständigen Ausstiegs. Ein Handelstag ist ein Tag mit mindestens einer geöffneten Börse der Beobachtungsliste. Rendite in Basispunkten ist 10.000 mal die Summe der Nettoergebnisse geteilt durch die Summe der Einstandsbeträge. Die kurzfristige und die langfristige Sicht überlappen sich. Ihre Eurobeträge dürfen nicht addiert werden.

Bei der Prüfung der Verlässlichkeit bilden zeitlich überlappende Positionen je Quelle einen gemeinsamen Block. Das Ranggewicht bleibt neutral, solange eine der folgenden Bedingungen fehlt.

- Mindestens acht getrennte Blöcke enden in der langen Rückschau, davon mindestens zwei in der kurzen.
- Die beiden Nettosummen sind von null verschieden und weisen in dieselbe Richtung. Offene und in den letzten 120 Handelstagen geschlossene Positionen dieser Quelle haben keine Abrechnungslücke. Ältere Lücken bleiben sichtbar, sperren den Rang aber nicht mehr.
- Sowohl in den früheren Blöcken als auch in den letzten drei späteren Blöcken bleibt diese Richtung bestehen, wenn der jeweils stärkste Beitrag in dieser Richtung entfällt.

Je Rückschau dämpfen wir die Rendite mit dem Faktor n/(n+8), wobei n die Zahl der Blöcke ist. Das arithmetische Mittel der beiden gedämpften Renditen ergibt das Ranggewicht in Basispunkten. Die Ganzzahlrechnung rundet zur Null. Die Fenster und Schwellen sind feste Annahmen für das Papierexperiment. Der Vergleich der beiden Zeitabschnitte ist eine Stabilitätsprüfung. Ein zusätzlicher Strategiegewinn durch das Sortieren muss separat gemessen werden.

Der Papiertag speichert die Bilanz vor der Frageliste als versionierte Begründung im Journal. Frühere Tage behalten ihren gespeicherten Stand. Vor Einführung der Bilanz gilt die alte Reihenfolge. Nur die bereits ausgewählten und bestätigten Unternehmensmeldungen innerhalb derselben Bestandspriorität tauschen Plätze. Die Mengenbegrenzung, Meldungen mit Makrobezug, SEC-Zusatzbelege, Anlasserkennung, Gemini-Vorauswahl, das Regelwerk und das Echtgeldprofil bleiben unverändert.

### Was wäre ohne eine Quelle übrig geblieben?

Für jede Nachrichtenquelle berechnet NeuroSchlopf getrennt für 20 Handelstage, 120 Handelstage und seit Beginn zwei Vergleiche. Beide verwenden den Stand vor der nächsten Papierberatung. Der letzte Verkauf bestimmt die Zugehörigkeit zum Fenster. Es zählen nur vollständig geschlossene, eindeutig zugeordnete Aktienpositionen mit belegten Kosten. Offene Positionen, Abrechnungslücken und Fälle ohne eindeutige Quellenzuordnung bleiben außerhalb der Vergleichssumme. Sie ist daher ein Ausschnitt des Papierergebnisses.

**Vergleich mit fester Regel.** Der Ausgangswert ist die Summe der Nettogewinne aller auswertbaren Käufe. Jede Position zählt genau einmal. Wir entfernen gedanklich alle zitierten Meldungen derselben Quelle. Bleibt mindestens eine andere bestätigte zitierte Quelle übrig, bleibt der Kauf gleich. Sonst bleibt der Einsatz in Bargeld. Die Zahl der entfallenen Käufe und die Zahl aller Käufe mit dieser Quelle stehen nebeneinander. Ohne auswertbaren Kauf gibt es keine Zeile. Die Regel kann auch ältere, vollständig belegte Geschäfte einbeziehen.

**Vergleich nach Vorabantwort.** Bei der ersten Papiermeinung kann die KI im selben Aufruf für jede zitierte Nachrichtenquelle angeben, ob sie ohne sämtliche Meldungen dieser Quelle den Kauf unverändert vorgeschlagen oder auf ihn verzichtet hätte. Dazu genügt im Ziel ein Eintrag pro Quelle in `ohne_quelle`, etwa `[{"nr":2,"wahl":"bar"},{"nr":5,"wahl":"gleich"}]`. Die Nummer verweist auf eine sichtbare und im Ziel zitierte Nachricht. Unklare Antworten, andere Alternativen, doppelte Quellenangaben und neue Kaufziele aus der späteren Abstimmung ergeben keine Vergleichspaare. Der optionale Zusatz entfällt, wenn keine Nachricht sichtbar ist oder die vollständige Frage den vorhandenen Eingabedeckel überschreiten würde. Er kann den Tokenverbrauch innerhalb des bestehenden Budgets erhöhen.

Noch vor dem Versand bindet das Journal die Antwort an Tag, Berater, Wert, Zielgewicht, Limit, Stopp, Erwartung, Begründung und Zitate des Vorschlags sowie die Auftragsnummer. Stimmen die Kaufangaben nicht mehr überein, bleibt das Paar offen. Beide Spalten verwenden ausschließlich die Käufe mit einem solchen Vorabvotum für die betrachtete Quelle. Angezeigt werden die Anzahl der Verzichtsvoten, der verwertbaren Antworten und aller Käufe mit einem Zitat dieser Quelle. Die KI hat die Quelle gesehen. Ihre Selbstauskunft erlaubt keine Aussage darüber, wie eine unabhängig befragte KI mit gekürzter Informationslage entschieden hätte.

**Rechnung.** Bei Verzicht entfallen der Kauf, seine Verkäufe und die zugehörigen Handelskosten. Die bereits angefallenen anteiligen KI-Kosten bleiben in beiden Varianten gleich. Frei bleibendes Geld verdient keine Zinsen, sämtliche anderen Geschäfte bleiben unverändert. Es gibt keine Ersatzkäufe, keine Umschichtung und keine Neuberechnung späterer Entscheidungen. Der Beitrag ist das Ergebnis mit Quelle abzüglich des Ergebnisses ohne diese Quelle. Ein positiver Betrag spricht unter den jeweiligen Annahmen für die Quelle. Ein negativer Betrag zeigt, wie viel der Verzicht erspart hätte. Die Zeilen verschiedener Quellen dürfen nicht addiert werden.

Ein Beispiel verdeutlicht den Unterschied zur anteiligen Gewinnzuordnung. Ein Kauf mit zwei bestätigten Quellen erzielt nach Handelskosten 4,10 € Gewinn. Nach 0,11 € KI-Kosten verbleiben 3,99 €. Die Quellenbilanz teilt 2,00 € und 1,99 € zu. Die feste Regel behält den Kauf bei Wegfall jeweils einer Quelle bei, beide Beiträge betragen 0,00 €. Hat die KI für die erste Quelle vorab Bargeld angegeben, ergibt sich für dieses Paar ohne die erste Quelle ein Ergebnis von −0,11 € und damit ein Beitrag von 4,10 €.

Die Vergleiche haben keinen Einfluss auf Rang, Handelsregeln oder Echtgeld. Der versionierte Tagesbeleg steht vor der Frageliste. Ein späterer Verkauf verändert frühere Auswertungen nicht. Für alte Tagesstände ohne Vergleichsbeleg bleiben die Vergleiche offen. Die nächste Papierberatung bezieht die auswertbare Historie in die feste Regel ein.

### Verkaufsszenarien

Der getrennte Modellvergleich berechnet ab dem tatsächlichen Kauf eine hypothetische vollständige Veräußerung nach 1, 5 und 20 Handelstagen der Aktie. Maßgeblich sind der erste belegte Schluss am genauen Zieltag, der Papiergeldkurs, die Verkaufsgebühr und der Einstand inklusive anteiliger Kaufberatung. Fehlende Kurse oder Kapitalwechsel im Fenster geben keinen Modellwert. Der wirkliche Verkaufszeitpunkt spielt im Modell keine Rolle. Die Szenarien verändern die Ranggewichte nicht.

## Selbstlernen bei Papierkäufen

Die lokale Papierstrategie prüft bei jedem geeigneten Aktienerstkauf, ob sie den Kauf auslassen soll. Die bisherige Strategie liefert dafür einen bereits genehmigten und gedeckten Auftrag. Beide Varianten haben dieselbe KI-Beratung und daher dieselben KI-Kosten. Die Lernentscheidung steht vor dem Versand als Begründung „Papierlernen“ im Journal. Sie kann nur die ungesendete Reservierung verwerfen. Ein Kauf unterbleibt dann auch im Papierkonto. Keine zusätzliche KI-Anfrage, keine Änderung an Verkäufen, Schutzstopps, ETFs, Parkwerten, Tauschplänen, Ersatzkäufen, Wiederholungen, IBKR-Proben oder Echtgeld.

### Welche Fälle zählen

- Alle zitierten Meldungen müssen anhand der damaligen Frageliste und des Wissensstichtags derselben Quelle zuzuordnen sein. Ohne Zitat bilden die Anlässe Kursbewegung, Zahlen und Notenbank jeweils eine eigene Gruppe. Bei unklarer Zuordnung gilt die bisherige Strategie. Die deskriptive Stärke einer Marktbewegung spielt hier keine Rolle.
- Jede Gruppe hat eine eigene Reihe. Nur vorab protokollierte Voten derselben Version und mit demselben Grenzenabdruck zählen. Alte Kaufideen und nachträglich vergebene Bewertungen reichen für eine Freigabe nicht aus. Gruppenübergreifend werden keine Treffer addiert.
- Pro Gruppe gilt das erste freie Fenster. Während es offen ist, bei Überschneidungen und für die zweite Gelegenheit am selben Tag bleibt der reguläre Kaufweg erhalten. Das gilt auch bei verschiedenen Aktien oder Töpfen. Nicht erreichte Limits liefern keinen Treffer.
- Der Modellkauf beginnt am ersten erreichbaren Börsenschluss zum Papierbriefkurs, innerhalb des genehmigten Limits. Ein tatsächlich gesendeter Kauf muss mit Stückzahl, Kurs, Kurszeit und Gebühr übereinstimmen. Das Modell bewertet am Ende der vorgeschlagenen Haltedauer, ohne lesbaren Plan nach fünf Handelstagen. Erreicht der Schlusskurs früher Stopp oder Ziel, zählt der nächste Schluss. Der Modellverkauf erfolgt zum Papiergeldkurs. Beide Seiten enthalten die Ordergebühr. Das gesamte Fenster muss belegt sein.
- Bei ausgeführten Käufen wartet die Prüfung zusätzlich auf den vollständigen Verkauf. Sie summiert Teilverkäufe mit gebuchten Kosten. Als Vorteil des Auslassens zählt der kleinere der beiden Beträge gegenüber dem Modellkauf und dem tatsächlich abgerechneten Papierkauf. Ein gewinnbringender Verkauf kann somit keinen Treffer für das Auslassen ergeben. Das Fenster reicht mindestens bis zum Verkauf. Nach einem ausgelassenen Kauf dient der archivierte Auftrag als Grundlage des fortlaufenden Modellvergleichs.
- Ein fälliges Fenster mit Kurslücke, Kapitalmaßnahme, unklarem Zukauf oder Rechenfehler unterbricht die Reihe. Mehr als 90 Kalendertage ohne Anschluss lassen die frühere Reihe verfallen. Der Journalstand entscheidet bei jedem Kauf neu, auch nach einem Neustart.

### Wann ein Kauf ausbleibt

1. **Lernen.** In den letzten acht abgeschlossenen Fenstern müssen mindestens sechs für das Auslassen sprechen. Die Summe des Vorteils muss sowohl in Cent als auch in Basispunkten des jeweiligen Einstands positiv sein. Dann sagt das Modell vor dem nächsten Kauf „auslassen“ voraus. Der reguläre Kauf findet zunächst weiter statt.
2. **Gegenprobe.** Nur solche vorab festgehaltenen Abweichungen zählen. Liegen zwischen dem Ende der letzten Gegenprobe und dem Beginn der nächsten mehr als 90 Kalendertage, beginnt die Zählung der Gegenproben neu. Reguläre Käufe dazwischen zählen weiter zum Lernfenster und überbrücken diese Pause nicht. Mindestens zehn der letzten zwölf müssen besser sein. Der Vorteil muss über alle zwölf Fälle und über die letzten drei jeweils in Cent und in Basispunkten positiv sein. Zusätzlich muss der Centvorteil der zwölf Fälle positiv bleiben, wenn genau der höchste Centbetrag einmal entfällt. Bei Gleichstand entfällt nur einer der gleich hohen Beträge. Der Mittelwert der zwölf Differenzen in Basispunkten muss außerdem drei geschätzte Standardfehler übersteigen. Für die positive Summe S, die Quadratsumme Q und n Fälle prüft der Code ganzzahlig `S²·(n−1) > 9·(n·Q−S²)`.
3. **Rückfall.** Solange sämtliche Bedingungen gelten, darf der nächste passende Kauf ausbleiben. Die Prüfung umfasst auch die Folgen der ausgelassenen Käufe. Unter den zwölf Fällen muss weiterhin mindestens eine Gegenprobe mit tatsächlich ausgeführtem Kauf liegen, deren Fenster höchstens 90 Kalendertage zurückliegt. Verliert der Vergleich seinen Vorsprung, gilt beim nächsten Kauf automatisch die bisherige Strategie.

Die Zahlen sind feste Entscheidungshürden für ein Papierexperiment. Die Summe der Basispunkte beschreibt Einzelentscheidungen. Die Prüfung bildet weder eine vollständige alternative Depotentwicklung mit Wiederanlage noch einen Nachweis künftiger Gewinne ab. Unter NeuroSchlopf erscheinen die letzten Vergleiche abgeschlossener Papiertage.

### Wirtschaftliche Bilanz des Papierlernens

NeuroSchlopf zeigt alle abgeschlossenen Papiertage seit Beginn. Der Prüfbericht im Analyseexport berücksichtigt die Entscheidungen im gewählten Zeitraum. Für beide gilt der Wissensstichtag des letzten abgeschlossenen Papiertags im jeweiligen Zeitraum. Dessen neue Entscheidungen sind noch offen. Spätere Kurse dürfen einen älteren Bericht nicht verbessern.

Zwei getrennte Zeilen zeigen tatsächlich ausgelassene Käufe und im Voraus angekündigte Gegenproben mit regulärem Papierkauf. Die anfänglichen Trainingskäufe zählen in keiner der beiden Zeilen. Die Bilanz verwendet dieselben Einstiegslimits, Ausstiege, Spannen, Gebühren und Vergleichsregeln wie die Lernentscheidung. Sie addiert die vermiedenen Verluste und zieht die entgangenen Gewinne ab. Offene Fälle und verfehlte Einstiege stehen gesondert. Fehlt bei fälligen Vergleichen ein Beleg, bleibt die betroffene Summe offen. Doppelte Auftragsnummern oder abweichende Regelstände verhindern die Berechnung.

Als Belastungsprobe fasst die Anzeige überlappende Bewertungsfenster auch über Quellen und Töpfe hinweg zu zusammenhängenden Zeiträumen zusammen. Bei mindestens zwei solchen Zeiträumen zeigt sie den Saldo ohne den besten Zeitraum. So wird sichtbar, wenn eine einzelne Marktphase das Vorzeichen bestimmt. Daraus folgen keine statistische Sicherheit, keine Aussage zum Gesamtdepot und keine Änderung der Handelsfreigaben.

## Handelsvolumen vor der Entscheidung

Unter **NeuroSchlopf → Selbstlernen im Papierdepot** steht die Handelsaktivität am letzten belegten Wissensstichtag. Der Prüfbericht im Analyse-Export verbindet die historische Aktivität mit den Vorschlägen des gewählten Zeitraums. Die Auswertung läuft lokal und ändert weder die KI-Fragen noch die Ausführung.

Die [Berechnung](../crates/depot_dienst/src/analyse/handelsvolumen.rs) liest das Feld `volume` aus der gespeicherten Tagesantwort von [Alpha Vantage](https://www.alphavantage.co/documentation/#daily) oder [Tiingo](https://www.tiingo.com/documentation/end-of-day). Es gilt ausschließlich die im Papiertag referenzierte Antwort mit passender ISIN, Quelle, Abrufzeit und SHA-256. Der Kurstag ist die letzte regulär abgeschlossene Sitzung der jeweiligen Börse vor dem Papiertag. Spätere Abrufe ersetzen fehlende Originale nicht.

Für jeden Titel vergleichen wir das Stückvolumen des Kurstags mit dem Median der 20 unmittelbar davor liegenden Börsensitzungen. Geordnet heißen die beiden mittleren Werte $V_{10}$ und $V_{11}$. Das Verhältnis ist $2 V_{0} / (V_{10}+V_{11})$. Die Gruppierung prüft $2 V_0 > V_{10}+V_{11}$ vor dem Abschneiden auf Hundertstelprozent. Gleichstand zählt zur unteren Gruppe. Fehlende, mehrdeutige oder nicht positive Volumenangaben lassen die Messung offen. Dasselbe gilt für bekannte Splitmeldungen im Fenster, auch bei bloßem Xetra-Verdacht, sowie für fehlende oder von eins abweichende Tiingo-Splitfaktoren. Unentdeckte Kapitalmaßnahmen können die Rohdaten verzerren.

Die [Gegenprobe](../crates/depot_dienst/src/analyse/leerlauf/kandidatenschatten/volumen.rs) übernimmt nur abgeschlossene Beratungen. Für Käufe gilt die gemeinsame Idee mit dem modellierten Einstiegslimit, Stopp und Haltefrist gegen unverzinstes Bargeld. Für ausdrücklich vorgeschlagenes Halten und Verkaufen gilt der Vorteil der jeweiligen Erstmeinung gegenüber der Gegenentscheidung über fünf Handelstage. Spread und Handelsgebühren sind eingerechnet. Der unveränderte KI-Aufwand steht separat. Für Ergebnisse dürfen spätere Kurse bis zum Exportzeitpunkt vorliegen. Für das Volumen gilt immer der damalige Wissensstand.

Pro Vorschlagsart und ISIN zählt innerhalb des gewählten Zeitraums das erste vollständige Paar aus Messung und Ergebnis, bei gleichem Tag zuerst Topf A, dann B, innerhalb des Topfs die Journalreihenfolge. Weitere Fälle zählen erst nach dem bisherigen Fensterende. Fehlende Daten, nicht erreichte Limits und überlappende Vorschläge bleiben in den Einzelzeilen sichtbar.

Liegen Kaufideen in beiden Gruppen vor, vergleicht der Bericht alle einbezogenen Ideen mit derselben Auswahl bei Verzicht bis einschließlich Median. Bei $n$ gleichgewichteten Ideen mit Modellrenditen $r_i$ beträgt der Unterschied $-\sum_{i\,\text{bis Median}} r_i / n$. Ausgelassene Ideen bleiben mit null im Nenner berücksichtigt. Ein ausgelassener Gewinn verschlechtert die Gegenprobe. Die Mittelwerte werden getrennt aus ganzen Basispunkten berechnet und gegen null gekürzt.

Diese rückblickende Auswahl kann von Marktphase, Titel, Haltedauer und Datenverfügbarkeit abhängen. Sie bildet kein finanziertes Portfolio ab. Ein Vorteil braucht eine getrennte Prüfung auf späteren Papiertagen. Die Volumengruppe löst keine Handelsentscheidung aus.
