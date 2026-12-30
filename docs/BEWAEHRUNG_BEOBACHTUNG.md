# R10 · Beobachtung im Papierexport

Der Prüfbericht liest das bestätigte Papierjournal bis zum gewählten Enddatum. Auch bei einem kurzen Export beginnt die Prüfung am Laufanfang. Die Anzahl der Beratungswahlen aus R08 ist eine Bezugsgröße. Eine Wahl kann mehrere Fragen betreffen und erst an einem späteren Tag aufgelöst werden. Die Zahl der Wahlen ist deshalb kein Ersatz für die Fallzahl eines Verfahrens.

| Verfahren | Vergleich | Zusätzliche Bedingung |
|---|---|---|
| S1 | bisherige und neue Quellenreihenfolge | In den letzten 60 Auflösungstagen mindestens 200 Fälle und positiver mittlerer Tagesunterschied bei nDCG@3 |
| S2 | bisherige und kalibrierte Größe | 30 Fälle |
| S3 | bestehende Ausführung und vorab festgelegte Variante | 40 Fälle, beim vollständigen Raster mindestens 40 Varianten im Schwellenfaktor |
| S4 | bisheriger und geänderter Lernteil | 60 Tage mit je einem Fall |

Das vorhandene Tor verlangt zusätzlich einen e-Wert von mindestens 20 mal Variantenanzahl. Danach prüft es die Gegenrichtung ab einem neuen Ausgangswert. Ein Gegenbeleg ab 20 bleibt während der Sperrzeit vorgemerkt. Der simulierte Rückfall wird frühestens am zehnten folgenden Xetra-Tag angezeigt. Alle Anzeigen bleiben ohne Wirkung. V3 bleibt die Hauptmessung.

## Leseschnittstelle

Der Leser erwartet je Verfahren einen vorab festgelegten Lauf. Ein Beleg vom Typ `Begruendung` mit dem Namen `Bewaehrung-S1` bis `Bewaehrung-S4` gehört vor den Tagesabschluss desselben Tages. Felder sind durch ein Leerzeichen getrennt.

- `Start Laufnummer Varianten Altversion Neuversion Startcent Regelabdruck Folgeabdruck` bindet das gemeinsame Kapital und die Konfiguration. Der Regelabdruck umfasst 32 Byte in Hexdarstellung. Der Folgeabdruck stammt aus `Folge::neu`.
- `Netto Altcent Neucent Fallzahl Rang Folgeabdruck` enthält je folgendem Xetra-Tag beide vollständigen Kapitalstände nach Spread, Gebühren, KI und verpassten Füllungen. Auch Tage ohne neue Fälle brauchen beide Werte. Nur S1 verwendet an Auflösungstagen `alt:neu` in Millionsteln als Rang, sonst steht dort `-`. Der Folgeabdruck gilt nach Buchung dieses Tages.

Der Leser spielt die gespeicherten Paare erneut durch und prüft jeden Abdruck. Lücken, nachträglich eingereichte und doppelte Paare verhindern ein Urteil. Ein Abdruck im selben Journal prüft Konsistenz. Er ersetzt weder die unabhängige Bestätigung des Journals noch die Prüfung der wirtschaftlichen Herkunft der Werte.

## Täglicher Schreiber im Papierdienst

Je Verfahren gibt es einen getrennten Ordner `daten/papier/bewaehrung/S1` bis `S4`. Ohne Ordner gilt die Journalprüfung oben. Bei zwei Quellen für dasselbe Verfahren bleibt das Ergebnis offen. Der Dienst schreibt nur in bestehende Beobachtungsordner. Der Export liest ausschließlich. Er verknüpft die nachgerechneten Paare im Arbeitsspeicher mit den tatsächlichen Papierabschlüssen.

Für die externe Lieferung gelten die folgenden Eingaben. Für die optionale lokale S4-Abendprobe gilt der gesonderte Ablauf unten. Jede Datei enthält genau eine Zeile mit abschließendem Zeilenumbruch und höchstens 128 KiB.

- `start.in` enthält `Verfahren Datum Start Laufnummer Varianten Altversion Neuversion Startcent Regelabdruck`. Der Dienst bindet die Vorgabe am Xetra-Starttag vor 9 Uhr Frankfurter Zeit in `start.fix`. S3 braucht mindestens 40 Varianten, S4 mindestens zwei. Der Starttag ist der gemeinsame Ausgangsstand zum Abschluss, der erste Ertrag läuft ab dem folgenden Handelstag.
- Ab dem ersten Folgetag enthält `JJJJ-MM-TT.plan` die Felder `Verfahren Datum FolgeabdruckVomVortag Altversion Neuversion PlanAlt PlanNeu Fallliste`. Die beiden unterschiedlichen Planabdrücke binden die jeweiligen Vorentscheidungen. Die gemeinsame Liste der fälligen Fälle umfasst kommagetrennte Kennungen oder `-` für keinen Fall. Der Dienst bindet die Zeile vor 9 Uhr Frankfurter Zeit in `.fix`. Ein nicht aufgelöster fälliger Fall darf nicht weggelassen werden.
- Nach Xetra-Schluss müssen pro Tag zwei getrennte Belege `.alt` und `.neu` vorliegen. Jede Zeile enthält `Planabdruck Belegabdruck Barcent Positionen Kosten Rang`. Plan- und Belegabdrücke sowie Fallkennungen sind eindeutige 64-stellige Hexwerte in Kleinbuchstaben ohne Nullabdruck. Rang ist nur bei S1 mit Fällen der jeweilige nDCG@3-Wert in Millionsteln, sonst `-`.
- Barcent umfasst das Geld des jeweiligen Arms einschließlich gebuchter Bardividenden und tatsächlich ausgeführter Geschäfte, ausgehend vom vorigen Nettostand, vor Abzug der heutigen Kosten. Kein externer Zu- oder Abfluss. Positionen sind eine kommagetrennte Liste `ISIN=Stückzahl` oder ausdrücklich `-`. Nur positive ganze Bestände mit eindeutigen, rechtzeitig abgerufenen Quellen-Schlusskursen im Papierjournal werden bewertet. Ungeklärte Kapitalmaßnahmen, offene Forderungen, nicht belegte Bestände oder Kosten erfordern einen offenen Befund. Keine Lieferung mit geschätztem Ersatzwert.
- Kosten sind `Spread:Gebühren:Weitere:ZusatzKI:Verpasst:Entgangen`. Nur noch nicht im Barbestand enthaltene Beträge in Cent abziehen. Bei Ausführung zu Geld oder Brief steckt der Spread bereits im Kurs. Weitere umfasst auch Steuern und Währungsumrechnung. ZusatzKI umfasst nur Beträge außerhalb des Papierjournals einschließlich eines gegebenenfalls kostenpflichtigen Gemini-Aufrufs. Ohne Preis oder Nachweis der Kostenfreiheit ist keine Lieferung zulässig. Verpasst und Entgangen dokumentieren Anzahl und entgangenes Ergebnis mit Vorzeichen. Der Geldbestand enthält das nicht eingesetzte Kapital bereits.

Pro Fünf-Minuten-Fenster prüft der Dienst höchstens einmal, auch wenn das Journal wächst. Nur bei fälliger Arbeit liest er die Folge. Aus beiden Bewertungen erzeugt er nach Xetra-Schluss noch am selben Tag `.in` und bindet sie mit der Uhrzeit in `.roh`. Der Marktwert beider Arme folgt jeweils aus den eigenen Stückzahlen. Der Schreiber summiert in Zehntausendstel Cent und verlangt ein centgenaues Ergebnis. Er verknüpft die Eingabe mit Plan und beiden Belegen. Eine allein nachgelieferte `.in` genügt nicht.

Nach Mitternacht bis einschließlich zum nächsten Xetra-Tag zieht er je Arm einmal alle Papier-KI-Beträge seit dem vorigen Xetra-Tag ab, auch am Wochenende. Ungeklärte Reservierungen zählen zum Höchstbetrag. Der Nettostand ist Barcent plus Marktwert abzüglich offener Kosten. Der Vergleich zweier vollständig belasteter Alternativen ist keine Summe der Betriebskosten.

Die Datei `.netto` enthält Datum, Start- oder Nettozeile einschließlich Folgeabdruck, gemeinsame KI-Cent und einen verketteten Abdruck über Vorgänger, Papierabschluss, fixierte Eingabe, KI und Ergebnis. Die Sicherung muss den gesamten Ordner einschließlich beider Einzelbelege erhalten. Der Neustart prüft die Folge erneut. Angelegte Dateien werden nie überschrieben. Abweichungen, etwa durch eine nachträgliche Abrechnung, lassen das Urteil offen. Nach simuliertem Rückfall endet die Folge.

## Beweisgrenzen

Die lokalen Abdrücke prüfen Konsistenz. Gegen vollständigen Austausch des Ordners braucht es eine getrennte Verwahrung der bestätigten Abdrücke. Der Schreiber kann weder die Herkunft der Eingabedaten noch die Unabhängigkeit der Fallauflösung allein anhand von Kennungen belegen. Im Bestand fehlen die vorab getrennt geführten Variantenbestände, vollständige Ausführungs- und Kostenbelege sowie deren unabhängige Bestätigung. Ohne diese Daten bleibt der Befund offen. Keine Rückrechnung aus späteren Kursen oder V3. Auch ein belegter Vorteil einer Variante im Paarvergleich würde für sich allein keinen Vorsprung gegenüber EUNL nachweisen.

## S4 · Vorab gebundene Auswahl aus der lokalen Abendprobe

Optional kann ausschließlich bei S4 an die Startzeile ein Leerzeichen und `S4-v1:Termine:Modellabdruck` oder `S4-v1:Gewinnwarnungen:Modellabdruck` angehängt werden. Der Modellabdruck umfasst 64 kleine Hexzeichen. Der Start bindet damit vor dem ersten Vergleich einen der beiden Herausforderer und das Modell. Die Zahl der geprüften Alternativen bleibt mindestens zwei. Es wird kein Lauf eingerichtet und keine Abendprobe ausgelöst.

Vor 9 Uhr am nächsten Xetra-Tag vergleicht der Dienst die vorhandenen Dateien `lokale-ki/s4-Datum.start` und `lokale-ki/s4-Datum.txt` des unmittelbar vorherigen Xetra-Tags. Er verlangt dieselbe Fragebindung, das vorgegebene Modell, eine Frage nach Laufbeginn vor Xetra-Schluss und alle drei Auswahlen. Die Abenddatei enthält keine unabhängige Empfangszeit. Die Bindung belegt nur, dass die Auswahl am Folgetag vor der Eröffnung vorlag. Ohne diese Bindung wird später nichts nachgetragen.

Die Fallkennung ist der SHA-256-Abdruck der vollständigen Ergebniszeile ohne Zeilenende. Die beiden Planabdrücke beziehen sich auf `Fallkennung|Bestand|Auswahl` und `Fallkennung|Lernteil|Auswahl` mit der jeweiligen ISIN oder `kein-kauf`. Der Leser prüft die Originale beim Wiederanlauf erneut. Fehlen sie in einer Teilsicherung, bleibt die Auswertung offen.

### Gemeinsamer S4-Abschluss aus Barbestand

Der Regelabdruck ist SHA-256 über die UTF-8-Zeichenfolge `S4-Xetra-v2|Schluss|Brief|Modellgebuehr|Vollinvest|Barstart|vor09` ohne Zeilenumbruch. Bei abweichendem Abdruck gibt es keinen Start. Auch nach dem Start muss `start.in` zum gebundenen Original passen. Ohne positiven dauerhaften Nachweis für eine ausgefallene Probe gibt es keinen Ruheplan. Ein solcher Nachweis wird bislang nicht erzeugt. Ein ausdrücklich belegtes `kein-kauf` ist dagegen eine Entscheidung.

Jede Seite verwendet nur ihre vorab gewählte ISIN und ihr eigenes Nettokapital. Die Modellrechnung aus Bargeld kauft die größte bezahlbare ganze Stückzahl zum Papierbrief einschließlich Modellgebühr. Beispiel bei 1.000 Euro und 100 Euro Schlusskurs ergeben neun Stück mit 45 Cent Aufschlag und 150 Cent Gebühr einen Stand von 998,05 Euro vor gemeinsamen Papier-KI-Kosten. Mit ungeklärter Ausführung, unzureichendem Kapital oder ungeeignetem Markt bleibt die Beobachtung offen. Es gibt keinen Verpasst-Eintrag aufgrund eines fehlenden Kurses.

Die lokale Variante schreibt nach Xetra-Schluss bis vor 9 Uhr am nächsten Xetra-Handelstag beide Berechnungen in eine einzige neue `.roh`-Zeile. Sie enthält Stichtag, Plankopf, gemeinsamen Abdruck, Fall, Rangplatzhalter und beide Kostenrechnungen. Der Abdruck bindet auch die Planfixierung, je Wahl den Quellenbeleg samt Abrufzeit und Preis, Stückzahl, Kauf- und Marktwert bzw. die Barentscheidung. Der Leser rekonstruiert beide Seiten zum gespeicherten Zeitpunkt. Ein späterer gleichlautender Beleg ersetzt den ursprünglichen nicht. Ein abweichender Schlusskurs sperrt auch ein bereits vorhandenes Paar. Der Abzug der Papier-KI und die Verkettung in `.netto` bleiben gleich.

Einzeldateien `.alt`, `.neu` oder `.in` sind bei diesem Verfahren unzulässig. Eine Teilzeile wird weder ausgewertet noch ergänzt. Für die Rücksicherung gehören die gemeinsame Rohzeile, Start, Plan, Fixierungen, Nettokette, das Papierjournal und beide Originale der lokalen Probe zusammen.

**Grenze von S4-Xetra-v2.** Sobald ein Arm eine Position in einen weiteren Tag mitnimmt, fehlt bisher eine gemeinsam gebundene, zeitgerechte Bestätigung über Dividenden, Splits und zugehörige Kosten. Die Folge bleibt dann offen. Ein Kurs oder Nachrichtentext allein reicht dafür nicht. Damit gibt es noch keinen durchgängigen S4-Bewährungsnachweis. Die Fristen und Lieferwege von S1 bis S3 bleiben unverändert.

### S4-Xetra-v3 · Fortführung als eigener Vergleich

Nur ein neuer Lauf mit dem Regelabdruck über `S4-Xetra-v3|Schluss|Brief/Geld|Modellgebuehr|Vollinvest|HaltenBeiNull|ExBruttoOhneWiederanlage|vor09` verwendet diese Modellregel. Der Anhang `S4-v1` bezeichnet weiterhin das Format der Abendprobe. Die Hauptmessung V3 ist davon unabhängig. Der Dienst beginnt keinen Lauf selbst. Alte Regelabdrücke behalten ihre bisherige Bedeutung.

Je Arm werden ISIN, Stückzahl, Schlusswert und kumulierte Bruttoansprüche aus der unveränderten Folge rekonstruiert. Bei derselben Wahl oder explizitem `kein-kauf` bleibt die Position stehen. Ohne Position bleibt bei `kein-kauf` das Geld liegen. Ein Titelwechsel verkauft zum Modellgeldkurs und kauft aus dem danach verfügbaren Geld zum Modellbriefkurs. Jede Ausführung trägt einmal die Modellgebühr und den Abstand zum Schlusskurs. Bei Halten fallen diese Handelskosten vollständig weg. Gemeinsame Papier-KI-Kosten werden weiter je Alternative einmal im Nettoschritt berücksichtigt. Reicht das Bargeld nicht, bleibt das Urteil offen.

Die Tagesänderung vor Kosten ist der heutige Schlusswert der alten Stückzahl minus deren vorheriger Schlusswert plus heutiger Dividendenanspruch. Der Anspruch entsteht nur auf über Nacht gehaltene Stücke, auch bei Wechsel am Ex-Tag. Die Zahlung bringt keine weitere Rendite. Bruttoansprüche bleiben vollständig außerhalb des Kaufbudgets, auch nach Titelwechsel. Es gibt keine Wiederanlage und keine Aussage über persönliche Steuern.

Erforderlich sind die im Datenstamm gespeicherten B6.4-Originale `b64-ISIN-Sekunden.json` für die betreffende EUR-Xetra-Aktie. Abruf frühestens zum Schluss des Bewertungstags und spätestens zum gemeinsamen Rohstichtag. Die Reihe muss den Vortag und den Bewertungstag abdecken. Für beide Varianten gilt pro ISIN derselbe Bestand an Quellen. Der gemeinsame Abdruck bindet Abrufzeiten und Inhalte. Fehlende, beschädigte oder widersprüchliche Belege im Fenster, bekannte Splits und Splitverdacht sperren das Paar. Keine nachträgliche Ergänzung aus jüngeren Reihen. Zur Rücksicherung gehören auch diese Originale.

Die vorhandene Abfrage deckt je nach freiem Kontingent nur einen Teil der Werte ab. Der Vergleich löst keinen Abruf aus. Fehlende Tagesabdeckung, nicht erfasste Quellenereignisse und ausbleibende Abendproben begrenzen die Aussagekraft. Die Modellrechnung ist keine Freigabe und kein Betriebsnachweis.
