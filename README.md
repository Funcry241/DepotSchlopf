# DepotSchlopf

[![Kodex](https://github.com/Funcry241/DepotSchlopf/actions/workflows/kodex.yml/badge.svg)](https://github.com/Funcry241/DepotSchlopf/actions/workflows/kodex.yml)
[![Lizenz: MIT](https://img.shields.io/badge/Lizenz-MIT-blue.svg)](LICENSE)
![Rust 1.98](https://img.shields.io/badge/Rust-1.98-orange.svg)
![Status: experimentell](https://img.shields.io/badge/Status-experimentell-red.svg)

Rust-Rahmen, in dem zwei KIs je einen Topf eines echten Aktiendepots beraten: **Dachs** (Claude) und **Maus** (GPT). Die KIs schlagen nur Zielgewichte vor. Ein festes, getestetes Regelwerk entscheidet, was wirklich gehandelt wird. Harte Grenzen gelten für Risiko, Handelskosten und KI-Kosten.

> **Essenz lenkt. KI schlägt vor. Regelwerk entscheidet. Auftragsstelle schreibt. Journal belegt. Abgleich prüft. Kodex wacht.**

> [!WARNING]
> Experimentelles Privatprojekt. **Keine Anlageberatung**, keine Steuerberatung. Totalverlust ist möglich. Siehe [Risiko- und Haftungshinweis](docs/RISIKO.md).

Neu hier? Zuerst [docs/kaltstart.md](docs/kaltstart.md) lesen.

Die Seite [Mathematik in DepotSchlopf](docs/MATHEMATIK.md) erläutert die Berechnungen und ihre Grenzen.

## Schutzregeln im derzeitigen Papierbetrieb (Standardwerte)

| Gefahr | Was im Code dagegen steht |
|---|---|
| KI erfindet Werte oder verlangt Unmögliches | Vorschlag wird ganz verworfen; nur Werte der Positivliste |
| Zu viel in einem Wert | höchstens 40 % je Wert, höchstens 4 Werte |
| Produkte mit Verlust über dem Einsatz | Aktien und freigegebene physische UCITS-ETFs; keine Derivate, kein Hebel, kein Leerverkauf, nur Bargeld |
| Gebühren fressen den Ertrag | Mindestorder 100 € im Papierhandel, Umschichtung erst ab 5 Prozentpunkten, höchstens 4 Orders je Topf und Zyklus, Umschlag höchstens 100 % |
| Absturz des Marktes | Tagesverlust 5 % = Halt; 20 % unter Höchststand = Notbremse, alles verkaufen; Papier-Gesamtverlustsperre bei 30 % unter dem historischen Höchststand, weitere Freigabe nur ausdrücklich in der Einrichtung |
| KI-Kosten laufen aus dem Ruder | Erlaubnis erst nach dauerhafter Buchung der Höchstkosten; je KI höchstens 30 Aufrufe je Tag und 690 im Monat; unverändert 20 € je Monat und 240 € je Jahr, mit Tagesrahmen und bestätigter Tokenabrechnung |
| Grenzen werden heimlich gelockert | Kodex vergleicht jede Änderung mit `kodex/festschreibung.txt` und lehnt ab |
| Neue KI-Sitzung kennt die Vorgeschichte nicht | jeder Lauf schreibt `assistant_export_latest.zip` mit Übergabe und Quellstand |
| Unklare Lage | fail-closed: Halt statt Raten |

Die aktuellen Grenzen kommen technisch aus einem gemeinsamen Paket (`Grenzen::standard()`), einschließlich 100 € Mindestorder. Es gibt noch kein getrenntes Echtgeld-Grenzpaket. Vor einer Echtgeld-Anbindung müssen dessen Grenzen getrennt festgelegt und ausdrücklich freigegeben werden. Die Freigabe der 100-€-Mindestorder aktiviert keinen Echtgeldhandel.

Bei den derzeit angesetzten Mindestkosten von 1,50 € je Order entsprechen 100 € Ordervolumen 1,5 % Kosten je Kauf bzw. Verkauf, zusammen etwa 3 % bei gleichem Volumen. Das ist eine Kostenannahme des Papierkontos, keine Zusage eines Brokertarifs.

## Aufbau

| Crate | Inhalt |
|---|---|
| `depot_kern` | Geld in Cent (geprüfte Rechnung), ISIN mit Prüfziffer, Töpfe, Kurse, Vorschläge, Grenzen mit Fingerabdruck, Positivliste |
| `depot_regelwerk` | Reine Funktion ohne Netz, Dateien oder Uhr: prüft Vorschläge und erzeugt `GenehmigterAuftrag` (nur hier erzeugbar). Dazu Kursprüfung und Wächter |
| `depot_journal` | Das Journal als einzige dauerhafte Datei: Hash-Kette mit Anhangsvermerk, geprüfte Wiederherstellung; Papierdepot, Aufträge mit Zustand, belegte Kurse mit Quelle und Abrufzeit, Beobachtungen und KI-Buchungen. Dazu der Kontowächter: Deckung vor jeder Reservierung, Abgleich mit dem Konto, Halt bei jeder Abweichung |
| `depot_ki` | Regeln des KI-Budgets ohne Datei; das Kassenbuch steht im Journal, eine Erlaubnis gibt es nur nach Buchung der Höchstkosten dort |
| `depot_sim` | Simulierter Lauf mit erfundenen Daten und Papiergeld: Dachs und Maus beobachten, begründen im Journal und entscheiden im Schutzrahmen; ausgeführt wird über ein erfundenes Papierkonto, mit dem der Kontowächter abgleicht; echte Kurse halten den Lauf an |
| `depot_sammler` | Holt Schlusskurse von Alpha Vantage/Tiingo und kostenlose RSS-Schlagzeilen von tagesschau/BBC World und die Termine von EZB und Fed von ihren Seiten, legt jede Antwort roh unter `daten/roh/` ab, belegt jeden Kurs, Termin und jede Nachricht im Journal und prüft die Kurse. Mit Netz |
| `depot_berater` | Dachs (Claude Sonnet 5.5) und Maus (GPT-6.1 Terra) als Berater im Papierhandel: fragt nur mit gebuchter Erlaubnis, rechnet nach jedem Aufruf die Kosten nach und sperrt bei jeder Überschreitung. Mit Netz; `run.cmd papier` |
| `depot_lage` | Das Lagebild ohne Netz: Bereitschaft für den nächsten Papiertag mit Ampel und nächstem Schritt, KI-Budget je KI direkt aus dem Kassenbuch, Papierdepot, Aufträge, Tagesergebnis der letzten Handelstage (gelaufen, ohne Handel oder ausgefallen, mit Grund, und welche KI beigetragen hat), Begründungen von Dachs und Maus, festgeschriebene Grenzen. Rechnet mit denselben Prüfungen wie Papiertag und Kostenschutz |
| `depot_dienst` | Der Dienst mit Oberfläche nur auf 127.0.0.1: gemeinsame Übersicht, Papiergeld und Echtgeld, Einrichtung, Zeitplan, Aufträge als eigene Läufe. Kleiner eigener HTTP-Server aus der Standardbibliothek mit Host-, Herkunfts- und Token-Prüfung |
| `depot_lauf` | Der Ein-Befehl-Einstieg `run.cmd` mit Assistenten-Export nach jedem Lauf |
| `depot_kodex` | Das Gate: Deklaration gegen realen Diff, Pfadrollen, Festschreibung, Quellscan, Essenz, Format, Clippy, Tests |

Geplant: breitere Auswahl, `run.cmd tag`, Backtest, Steuer-Export aus dem Journal, Broker-Adapter (Interactive Brokers, Cash-Konto).

## Essenz und Kodex

- [Essenz](docs/essenz.md): Erfahrungsregeln D00–D17. Beratend, vor jeder Änderung lesen.
- Kodex: entscheidet nach jeder Änderung. Jede Änderung deklariert sich in `kodex/aenderung.txt`. Harte Grenzen, KI-Budget, Produktarten, Abhängigkeiten und Lints stehen in `kodex/festschreibung.txt` und ändern sich nur mit Freigabe des Eigentümers.

## Schnellstart

Voraussetzung: [Rust](https://rustup.rs/) (die Version wird über `rust-toolchain.toml` automatisch gewählt) und Git.

```
git clone https://github.com/Funcry241/DepotSchlopf.git
cd DepotSchlopf
run.cmd
```

Ein Befehl macht alles: Gate prüfen (Struktur, Festschreibung, Quellscan, Essenz, Format, Clippy, Tests) und danach `assistant_export_latest.zip` schreiben. Diese Datei kann man einer neuen KI-Sitzung geben. Unter Linux oder macOS: `cargo run -p depot_lauf`.

Gate und Export nehmen genau denselben Stand: was mit `git add` vorgemerkt ist. Der Lauf prüft ihn in einer eigenen Kopie außerhalb des Projektordners, ohne dessen lokale Cargo-Einstellungen. Nicht vorgemerkte Änderungen werden weder geprüft noch exportiert; die Konsole nennt sie als Hinweis.

### Echte Schlusskurse (nur lesend)

Öffne die lokale Einrichtung und hinterlege dort deinen Alpha-Vantage-Schlüssel. `<DEIN_ALPHA_VANTAGE_SCHLÜSSEL>` steht hier für deinen eigenen Schlüssel. Lege anschließend das Journal an:

```
run.cmd kurse einrichten
```

Danach holt `run.cmd kurse` die Schlusskurse der Beobachtungsliste (ein Abruf je Wert, 15 Sekunden Abstand). Die Liste umfasst 23 Werte. Alpha Vantage liefert 13 Xetra-Werte einschließlich drei ETFs, Tiingo liefert zehn US-Aktien einschließlich NVIDIA, Microsoft, Apple, Amazon und Alphabet. Der volle Kurslauf benötigt bei 15 Sekunden Abstand rund fünfeinhalb Minuten für die Abrufpausen. Der geplante Papiertag wartet auf den Abschluss des Kurslaufs. Der Sammler belegt die Kurse in `daten/journal.txt` und zeigt das Ergebnis der Kursprüfung. Nach einem Kursabruf holt er kostenlose RSS-Schlagzeilen von tagesschau und BBC World, ohne Nachrichtenschlüssel oder Premiumzugang, und belegt insgesamt höchstens 15 Titel mit Link und Veröffentlichungszeit. Je Quelle gilt eine dauerhafte Abrufpause von mindestens 90 Minuten. RSS-Abrufvermerke sind Verwaltung und beginnen keinen Papiertag; frühere solche Vermerke werden ohne Änderung deiner Dateien erkannt. `run.cmd nachrichten` holt nur sie; in der Einrichtung gibt es dafür den Knopf „Schlagzeilen prüfen“. Zusätzliche Abrufe tagsüber lassen sich dort einschalten (empfohlen für das Weltmodell): bei aktivem Zeitplan täglich von 08 bis vor 23 Uhr, frühestens alle 90 Minuten, auch am Wochenende. An börsenfreien Tagen kann nach erfolgreichem Abruf eine Vorbereitung folgen. Nur die Auswahl „Dachs und Maus fragen“ verbraucht dafür externes KI-Budget. Der Abruf und die Vorbereitung erzeugen keine Orders. Artikelseiten werden nicht abgerufen. Bei fehlenden Nachrichten können verwendbare Kurse weiter genutzt werden. Gibt eine Antwort einen Schlüssel zurück, greift die Kurssperre. Es entstehen keine Aufträge und keine KI-Anfragen. Der Schlüssel steht nie im Journal, in einer Meldung oder im Export.

**SEC EDGAR:** Unter „Einrichtung“ kannst du über „SEC: Kontakt eintragen“ Name und E-Mail für den User-Agent hinterlegen oder die Quelle ausschalten. Mit Kontakt prüft `run.cmd termine` die beobachteten US-Unternehmen je einmal am Tag auf 8-K- und 8-K/A-Meldungen. Bis zu fünf neue Meldungen gelangen mit ISIN, Annahmezeit, Abrufzeit und Link zum SEC-Index ins Journal. Sie können bei bereits anstehenden KI-Fragen erscheinen. Die Kontaktdatei `daten/sec_kontakt.txt` ist von Exporten und Sicherungen ausgenommen. Die Originalantworten liegen unter `daten/roh/sec-edgar`. Der Terminlauf meldet Dateizahl und Bytes der neu gespeicherten SEC-Rohantworten.

**Kurssperre untersuchen:** In der Einrichtung erscheint bei einer Sperre der Knopf „Kurssperre sicher untersuchen“ (alternativ `run.cmd kurse diagnose`). Er fragt ausschließlich die bereits freigegebenen Kursquellen ab: je Wert ein Versuch, 15 Sekunden Abstand, bis zu 23 Abrufe. Allein Xetra benötigt 13 Abrufe. Ein voller Xetra-Kurslauf und eine vollständige Xetra-Diagnose am selben Tag überschreiten das interne Alpha-Vantage-Kontingent. Das verbraucht Quellenkontingent und kann mehrere Minuten dauern. Das kopierbare Protokoll unter **Übersicht → Papiergeld → Tätigkeit** nennt nur Quelle, erkannten gespeicherten Zugang und Antwortart; weder Schlüssel noch Antwortinhalte. Es werden keine Rohantworten oder Kurse gespeichert, kein Journal geöffnet und keine KI gefragt. Die manuelle Diagnose ändert die Sperre nicht. Bei zugeordneten Altfällen versucht DepotSchlopf beim nächsten Termin- oder Kurslauf einmal täglich einen automatischen Prüfabruf. Eine saubere Antwort oder ein erkannter Limit-Hinweis hebt diesen Altfall auf. Bestätigte Schlüsselfunde erfordern die Freigabe in der Einrichtung. Ohne Sperre wird nichts abgerufen. Diese Diagnose beweist keine Ursache und keinen Zugriff durch Dritte. Neue Sicherheitsabbrüche schreiben dieselben geheimnisfreien Metadaten auch in den Sperrgrund.


### Termine von EZB und Fed (nur lesend)

`run.cmd termine` holt die Sitzungstermine des EZB-Rats von der Seite der EZB, legt die Seite roh unter `daten/roh/ezb/` ab und belegt jeden Termin mit Quelle und Abrufzeit in `daten/journal.txt`. Ein Schlüssel ist nicht nötig, nur das Journal (`run.cmd kurse einrichten`). Ein unveränderter Termin wird nicht noch einmal geschrieben, ein geänderter fortgeschrieben.

Derselbe Lauf liest ohne Schlüssel den FOMC-Kalender der Federal Reserve für das laufende und das folgende Jahr. DepotSchlopf belegt den Tag des Zinsentscheids und meldet fehlende künftige Termine. Der Fed-Abruf zählt höchstens einmal pro Frankfurter Tag.


**Quartalszahlen:** Ist der Schlüssel von Alpha Vantage hinterlegt, holt `run.cmd termine` danach höchstens einmal am Tag den Ergebniskalender (ein Abruf aus dem Tageskontingent), legt ihn roh unter `daten/roh/alphavantage-ergebnisse/` ab und belegt die Quartalstermine der US-Werte der Liste als „angekündigt“, etwa „JPMorgan Chase: Quartalszahlen (Quartal bis 31.12.2026)“. Für die Xetra-Werte nennt der Kalender keine Termine. Fehlt der Schlüssel oder meldet die Quelle einen Hinweis, bleiben die übrigen Termine gültig.

### Finanzmarktstress im Papiervergleich

Der Terminlauf liest den täglichen **New CISS** der EZB für den [Euroraum](https://data.ecb.europa.eu/data/datasets/CISS/CISS.D.U2.Z0Z.4F.EC.SS_CIN.IDX) und die [USA](https://data.ecb.europa.eu/data/datasets/CISS/CISS.D.US.Z0Z.4F.EC.SS_CIN.IDX). Beide Reihen kommen mit einer Abfrage ohne Schlüssel aus. Pro Frankfurter Tag gibt es höchstens einen Versuch mit fünf Sekunden Zeitlimit. Ein Ausfall lässt den übrigen Lauf weiterarbeiten. Das Original liegt unter `daten/roh/ezb-ciss/`, die eigene Auswertung mit Abrufzeit und SHA-256 im separaten Journal `daten/papier/ezb-ciss.txt` samt Vermerk.

Unter **Papiergeld → Warum?** steht bei jeder Entscheidung, wie viele der 60 vorherigen Werte der jeweilige Index übertraf. Beide Reihen müssen zum selben Beobachtungstag enden. Dieser muss ein bis fünf Kalendertage vor dem Abruf liegen. Für die damalige Entscheidung zählt nur ein Abruf vom selben Frankfurter Tag, der vor dem protokollierten Wissensstichtag abgeschlossen war. Die Abfrage füllt vergangene Papiertage nicht nachträglich auf.

Der **Analyse-Export** prüft eine feste Hypothese. Lagen in beiden Regionen jeweils mindestens 48 von 60 Werten niedriger, hätte Abwarten gegenüber einem EUNL-Kauf für fünf Xetra-Sitzungen geholfen? Die gleiche Rechnung für die übrigen Tage dient als Vergleich. Der Test bestimmt vorab die ganze Stückzahl aus 1.000 € abzüglich Reserve und Gebührenobergrenze, mit einem Limit 1 % über dem letzten belegten Xetra-Schluss. Er verwendet den ersten erreichbaren Schluss nach dem Wissensstichtag und berücksichtigt Modellspread und Gebühren bei Kauf und Verkauf. Nicht erreichte Limits, ausstehende Ergebnisse und fehlende Beobachtungen bleiben getrennt. Zeiträume können sich überschneiden. Der Vergleich beschreibt einzelne Einstiege, keine fortlaufende Anlagestrategie. Die Schwelle ist eine Testannahme. KI-Fragen, Handelsentscheidungen und Echtgeld bleiben unverändert.

### Papierhandel mit Dachs und Maus

`run.cmd papier` führt nach `run.cmd kurse` einen Papiertag mit den heute belegten Schlusskursen: Dachs und Maus schlagen vor und prüfen sich gegenseitig, dann Kontowächter, Regelwerk und Papierkonto `daten/papierkonto.txt`, nur Papiergeld, einmal je Handelstag. Ohne Kurse von heute hält er an. Pflicht sind nur die Kurse der gehaltenen Werte: Ein Kandidat ohne gültigen Kurs ist an dem Tag nicht handelbar und steht so im Lagebild. Jeder Wert gehört zu einer Börse, deren Schluss und Feiertage gelten (Xetra, NYSE). An einem Tag, an dem keine Börse der Liste handelt, läuft nichts, und nichts ist verpasst.

Hinterlege die Schlüssel für Anthropic und OpenAI in der lokalen Einrichtung. `<DEIN_ANTHROPIC_SCHLÜSSEL>` und `<DEIN_OPENAI_SCHLÜSSEL>` stehen für deine eigenen Schlüssel.

Fehlt ein Schlüssel, wird dieser Berater nicht gefragt. Die KI-Kosten sind auf 20 € im Monat je KI begrenzt. Vor jedem Aufruf werden die Höchstkosten dauerhaft reserviert. Plausible Tokenangaben rechnen diesen Aufruf danach zu den festgeschriebenen konservativen Preisen ab, auf volle Cent aufgerundet. Ohne eindeutige Abrechnung bleibt die volle Reservierung gebucht. Unter **Übersicht → Papiergeld → KI-Budget** siehst du Monatsrest, freien Tagesrahmen, verbleibende Handelstage und heutige Aufrufe. Überschreitet ein Aufruf seine Reservierung, liegt danach `daten/ki.halt` mit dem Grund, und keine KI wird mehr gefragt, bis sie nach der Prüfung aufgehoben ist (Einrichtung, Abschnitt „Sperre des Kostenschutzes“). Das Aufheben ändert nichts am Kassenbuch; jeder weitere Aufruf durchläuft wieder die Kostenprüfung.

`run.cmd lage` schreibt das Lagebild nach `daten/lage.html` (im Browser öffnen): was für den nächsten Papiertag bereit ist oder fehlt, KI-Budget, Papierdepot, Begründungen und Grenzen. Es liest nur.

### Lokale KI im Papierbetrieb

[Qwen 4 vorab prüfen](docs/qwen4-vorbereitung.md) liest Modellwahl, Ollama-Version und freien Grafikspeicher aus. Die aktive Modellwahl bleibt erhalten.

Unter **Deine Aufgaben → Jederzeit → Lokale KI** kannst du die lokale Analyse ausschalten, auf den Abend beschränken und optional den Strompreis in Cent je kWh hinterlegen. Ein gespeichertes Aus bleibt erhalten. Aufträge und Updates haben Vorrang.

Für die Tagesnotiz unter **Papiergeld → Einrichtung → Zeitplan** die Schlagzeilen und die Vorbereitung für börsenfreie Tage einschalten, „Nur lokal vorbereiten“ wählen und den Zeitplan aktivieren. Vorhandene externe Pläne behalten ihre Einstellung. Die lokale Notiz nennt einen Beleg, eine mögliche Wirkung und eine Gegenprobe. Ein fehlender oder fehlerhafter Versuch löst keine bezahlte Ersatzfrage aus.

DepotSchlopf prüft das Papierjournal auf neue Meldungen und geänderte Bewertungen von Kauf-, Halte- und Verkaufsideen. Zwei jüngere Belege wechseln sich mit einem älteren ab. Bei derselben Quelle und Adresse wird eine unveränderte Überschrift am selben Tag nur einmal ausgewertet. Das Modell startet bei offenen Belegen oder für eine fällige lokale Vorbereitung. Die erste Prüfung erfolgt frühestens zwei Minuten nach dem Dienststart. Bei Bedarf liegen regulär 30 Minuten zwischen zwei Starts. Bei bestätigter GPU-Freigabe und ausreichend kühlen Karten kann sich dieser Abstand auf zehn Minuten verkürzen. Ein Lauf dauert bis zu etwa vier Minuten und 30 Sekunden zuzüglich Installation und Downloads. [GPU-Grenzen, Pakete und Kostenmessung](docs/lokale-ki-kuehlung.md)

**NeuroSchlopf → Lokale Analysen** zeigt Durchsatz, Rückstand, den lokalen GPU-Aufwand sowie die letzten Papierprüfungen. Die Laufzeit umfasst auch die Modellvorbereitung und das Beenden der eigenen Ollama-Instanz. Die lokale Analyse löst keine externen KI-Fragen oder Orders aus. [Qwens unabhängige Prüfung und Auswertung](docs/qwen-papierlernen.md) und [der private Neuro2026-Modelllauf](docs/neuroschlopf/prueffaelle.md) sind getrennt.

### Oberfläche (Dienst auf 127.0.0.1)

### Windows-Start und Symbol neben der Uhr

Nach dem ersten Wechsel auf diese Version den bisherigen Dienst im Leerlauf beenden und `DepotSchlopf.cmd` einmal aufrufen. Das bisherige schwarze Fenster eines schon laufenden Wächters bleibt bis zu diesem Neustart bestehen. Beim Doppelklick auf eine CMD kann Windows kurz eine Konsole anzeigen. Der Starter übergibt den Betrieb an den unsichtbaren Wächter und schließt die Startkonsole.

Für weitere Starts ohne Aufblitzen gibt es `daten/DepotSchlopf.vbs`. Du kannst dir eine Verknüpfung darauf anlegen. Beim manuellen Start öffnet sich die Schaltwarte unter http://127.0.0.1:47410/. Beim Anmelden an Windows bleibt der Browser geschlossen. Ein zweiter Start öffnet nur die Schaltwarte. Der Dienst lauscht ausschließlich auf diesem Rechner. Er schreibt selbst nie ins Journal. Jede Arbeit ist ein eigener Lauf wie `run.cmd kurse`.

- **Linksklick** öffnet die Schaltwarte. Falls Windows das Symbol ausblendet, öffne den Pfeil neben der Uhr.
- **Rechtsklick → Einstellungen** öffnet ein Untermenü mit **Einrichtung öffnen** und **Mit Windows starten**. Beim ersten Tray-Start wird der Autostart für dieses Windows-Konto eingerichtet. Das Ausschalten erfordert eine Bestätigung und bleibt gespeichert. Ein alter eigener CMD-Eintrag für diesen Projektordner wird ersetzt. Bei einem anderen Projektpfad immer zuerst den Eintrag unter **Einrichtung → Autostart** prüfen.
- **Startprotokoll** öffnet `daten/start.log`. Das Symbol meldet den laufenden Dienst. Die Schaltwarte zeigt, ob Handel möglich ist.
- **Kontrolliert beenden** fragt nach und schließt den Dienst nur im Leerlauf. Während eines Auftrags, einer Sicherung, eines Dialogs, einer Updateprobe oder einer laufenden Modellvorbereitung bitte erst deren Abschluss abwarten. Nach einer Ablehnung ist ein neuer Klick nötig. Bis zum nächsten Dienststart ruhen geplante Aufgaben. Das Schließen des Browsers lässt den Dienst weiterlaufen.

Vorausgesetzt werden Windows PowerShell, Windows Forms und für die VBS-Starter der Windows Script Host. Für die sichere Neuanlage der Starter wird ein Dateisystem mit harten Verknüpfungen benötigt, etwa NTFS. Bei gesperrtem Script Host bleibt der Einstieg über `DepotSchlopf.cmd`. Mit `DepotSchlopf.cmd --konsole` steht ein sichtbares Diagnosefenster zur Verfügung. Beim Update prüft der Wächter den Dienst weiter wie bisher. Das Symbol wird vom neuen Dienst erneut angelegt.

Der Umschalter **Papiergeld | Echtgeld** öffnet den gewählten Bereich im selben Dienst. Das Papierdepot verwendet weiterhin `daten/` und den Papier-Gateway auf Port 4002. Unter `/echt/einrichtung` kannst du ein U-Konto lokal zuordnen. Erst dann entsteht der Bereich in `daten/echt/`. Mit `run.cmd ibkr echt prüfen` prüfst du auf Port 4001, ob am lokalen Gateway genau das zugeordnete Echtkonto angemeldet ist. Der Abruf liest nur die Kontokennung. Die Einrichtung erteilt keine Handelsfreigabe. Unter **Handel im Papierbereich** oder **Handel im Echtgeldbereich** kannst du neue Aufträge im gewählten Bereich stoppen. Der **Not-Halt** sperrt beide Bereiche, auch nach einem Neustart. Meldet einer der Gateways die Kontoart des anderen, verriegelt DepotSchlopf beide Bereiche und zeigt **Not-Halt: Kontoverwechslung**. Ein IBKR-Papierauftrag benötigt nach dem Dienststart einen frischen, vollständigen Abgleich des eigenen Papierkontos.

**Cash-Prüfung für Wertpapiere.** DepotSchlopf akzeptiert neben `CASH` ausschließlich den exakten Wert `STKCASH` aus `TradingType-S` für das zugeordnete Echtkonto. Beim Abgleich und vor dem Versand wird das Gateway erneut gefragt. Alte STKCASH-Belege zählen erst nach einem neuen Abruf. Bei Bedarf unter **Echtgeld → Einrichtung → Prüfen, welches Konto angemeldet ist → Kontoart prüfen** neu lesen. Es sind weder Flex-Bericht noch persönliche Datei erforderlich.

**Grenze der Zuordnung.** IBKR benennt [TradingType-S als Kontoart](https://www.interactivebrokers.com/docs/tws-api/doc/accounts/updates) und trennt [STKCASH und STKMRGN im Risk Navigator](https://ibkrguides.com/traderworkstation/risk-nav-menus.htm). Die [Web-API](https://www.interactivebrokers.com/docs/web-api/api-reference/trading/trading-portfolio/get-all-accounts) beschreibt `tradingType` als Berechtigungskennung. Die Einstufung für das Wertpapiersegment ist eine Regel von DepotSchlopf. Eine ausdrückliche IBKR-Garantie für Marginfreiheit des gesamten Kontos ergibt sich daraus nicht. Bei abweichender Anzeige im Client Portal den Handel anhalten und den Widerspruch mit IBKR klären. Die übrigen Handelsfreigaben bleiben erforderlich.

Öffne **Papiergeld → Handel im Papierbereich → Hebe den Halt auf** und bestätige den Wiederanlauf im Windows-Dialog. Bei **Not-Halt: Kontoverwechslung** prüfe zuerst das Papierkonto mit `run.cmd ibkr papier prüfen`. Ist ein Echtgeldkonto eingerichtet, prüfe auch dieses mit `run.cmd ibkr echt prüfen`. Nach dem Aufheben wähle unter **Einrichtung → IBKR-Papierjournal abgleichen** die Aktion **Jetzt abgleichen**. Erst ein erfolgreicher neuer Abgleich erlaubt Papieraufträge. Für den Wiederanlauf des Echtgeldbereichs ist eine eigene Freigabe mit Windows Hello nötig.

Handy-Meldungen landen zuerst im lokalen Postausgang. Bereits als gesendet abgelegte Meldungen werden dort nicht erneut erstellt. Der Empfangstest am Handy gehört zum ntfy-Versand (WB). Fehlt die Empfangsbestätigung, darf der Sender einmal wiederholen. Dabei kann die Meldung zweimal ankommen.

Unter **Deine Aufgaben** siehst du, ob du das IB Gateway anmelden musst, welche Schritte am Handy anstehen und was erst beim Einrichten des Echtgeldbereichs möglich wird. Die Kopfzeile zeigt die aktuelle Tätigkeit. Nach einem belegten Papierabgleich am Handelsabend legt DepotSchlopf einen Kurzbericht für den Handyversand bereit. Der Bericht enthält nur belegte Angaben. Details findest du auf dem Rechner unter **Heute**.

- **Gesamtstatus** oben auf jeder Seite: vollständig bereit, KI eingeschränkt, pausiert oder Eingriff nötig, jeweils mit Gründen und getrenntem Zeitplanstatus (Schlüssel abgelehnt, Anbieterlimit mit nächstem Versuch, fehlendes Guthaben, Budget, Zeitplan aus).
- Die **Übersicht** öffnet sich beim Start. Sie zeigt die aktuelle Tätigkeit, die nächsten Läufe, offene Aufgaben und den KI-Ausblick für Papiergeld. Die Depotwerte für Papiergeld und Echtgeld stehen getrennt. Unter **Mehr** zeigen die Statuslampen auch bei fehlender Einrichtung den Grund. Öffne eine Lampe, um zum betreffenden Bereich zu gelangen.
- Unter **Übersicht → Papiergeld** findest du die Tätigkeit mit Protokollen, das KI-Budget je KI, das Papierdepot und das Gespräch von Dachs und Maus. Die Seite aktualisiert sich selbst und meldet, wenn der Dienst nicht antwortet. Nach einem Neustart steht unter Tätigkeit, was vorher lief und ob ein Lauf unterbrochen wurde. Doppelklicks und erneutes Absenden starten nichts doppelt. Das **Tagesergebnis** zeigt je Handelstag, ob der Papiertag lief, ohne Handel blieb (etwa weil die Kurse zu alt waren) oder ausfiel, und ob Dachs und Maus tatsächlich beigetragen haben oder warum nicht. Alle Ergebnisse im Papierdepot sind simuliert: Eine Order wird zum ersten geprüften Schlusskurs nach ihrem Versand ausgeführt. Der **Vergleich seit Start** stellt Dachs und Maus, vor und nach KI-Kosten, einem Vergleichsdepot gegenüber, das das Startgeld gleich gewichtet in die 15 ursprünglichen Werte steckt und hält, und reinem Bargeld ([Rechnung](docs/befunde/vergleich.md)).
- **Einrichtung:** die eine Config-Seite. Schlüssel gehen direkt in die Windows-Anmeldeinformationsverwaltung; die Seite zeigt keinen Schlüssel, nur seinen Stand (fehlt, hinterlegt, geprüft, abgelehnt) nach dem letzten echten Aufruf (`daten/anbieter.txt`). Verbindungstest der Quellen, Zeitplan (an Börsentagen, Termine 07:20, Kurse 07:30, danach Papiertag bis 08:30 Uhr Frankfurter Zeit; jeder Lauf höchstens einmal am Tag; **ab Werk aus**, er läuft erst, wenn er hier eingeschaltet und gespeichert ist, und einschalten lässt er sich erst, wenn jeder Schlüssel hinterlegt und kein Eingriff mehr nötig ist; abgelehnte Eingaben bleiben im Formular), Autostart mit Windows, geführte Aufhebung der Sperre des Kostenschutzes. Grenzen und Budgets stehen nur zur Ansicht; sie ändern sich nur über eine Grenzfreigabe.
- **Windows-Hinweis:** Entsteht ein neuer Grund für „Eingriff nötig“ (Notbremse, Kostensperre, Kurssperre und andere) oder ist der jüngste Papiertag ausgefallen, zeigt der Dienst eine Sprechblase im Infobereich mit dem Grund. Er meldet jeden Grund einmal, auch über einen Neustart hinweg (`daten/hinweise.txt`), und bündelt mehrere. Der Schalter steht unter **Einrichtung → Zeitplan** und ist ab Werk an; der Hinweis löst nichts aus. Details: `docs/befunde/hinweis.md`.
- **Vorbereitung** ist ab Werk aus. Unter **Einrichtung → Zeitplan** Schlagzeilen und die Vorbereitung an börsenfreien Tagen aktivieren, den gewünschten Weg wählen und den Zeitplan einschalten. **Nur lokal vorbereiten** benötigt die eingeschaltete lokale KI und einen erfolgreichen aktuellen Schlagzeilenabruf. Die Tagesnotiz mit Beleg, möglicher Wirkung und Gegenprobe bleibt unter **NeuroSchlopf → Lokale Analysen**. Fehlen Zeit, Modell oder Belege, bleibt die Notiz offen. Es folgt kein kostenpflichtiger Ersatzaufruf. **Dachs und Maus fragen** behält die externe Vorbereitung mit höchstens einem Aufruf je Berater und Tag zwischen 08 und 23 Uhr bei. Ihre Einschätzungen stehen unter **Übersicht → Papiergeld → Vorbereitung auf den nächsten Handelstag** und können in späteren Papierfragen berücksichtigt werden. Diese Wahl bleibt für bereits eingeschaltete externe Pläne erhalten. Die manuelle Vorbereitung im Papiergeldbereich und `run.cmd vorbereiten` nutzen weiterhin das KI-Budget. Beide Wege lassen die Ordergrenzen unverändert.


- **Diagnoseprotokolle:** Unter **Übersicht → Papiergeld → Tätigkeit** lässt sich je Lauf das gespeicherte Protokoll öffnen, kopieren oder herunterladen, auch nach einem Neustart. Es enthält Zeitstempel und die gestartete Version. In `daten/protokolle/` bleiben höchstens 20 Dateien mit je bis zu 16 MiB; Kürzungen und ausgelassene überlange Zeilen sind gekennzeichnet. Die Vorschau des laufenden Protokolls zeigt die letzten 500 Zeilen. Zugangsdaten in Adressen, Headern und Fehlermeldungen werden an der Quelle durch `***` ersetzt. Eine zusätzliche Prüfsummenkontrolle entfernt übersehene Schlüsselzeilen und meldet den Fehler in der Oberfläche; bei nicht verfügbarem Schlüsselschutz wird die Ausgabe unterdrückt. Das Geschäfts- und Kostenjournal bleibt die maßgebliche Aufzeichnung.
- **Updatesuche** läuft auch bei ausgeschaltetem Handelszeitplan. DepotSchlopf sucht im Leerlauf alle zehn Minuten auf `origin/main`. Ist ein Auftrag, eine Sicherung oder ein Dialog aktiv, wartet die Automatik. Eine fällige Prüfung holt sie nach. Die letzte Suche zählt über den Dienstneustart hinweg. Bei unbekanntem Programmstand bleibt es bei der Suche.
- **Installation nach dem Handel.** Bei eingeschaltetem Zeitplan startet die automatische Installation an Handelstagen erst nach dem letzten Börsenschluss und allen späteren Terminen einschließlich IBKR-Abgleich und Nachlauf. Vor dem Morgenlauf startet sie auch bei freier Werkbank nicht. An freien Tagen darf sie im Leerlauf starten. Der nächste erste Auftrag muss noch mehr als 60 Minuten entfernt sein. Verkürzte Tage, Feiertage und die Frankfurter Ortszeit zählen. Unklare Zeitpläne, fehlerhafte Laufvermerke und offene oder unklare Echtaufträge verhindern die automatische Installation. Die Suche läuft weiter.
- **Prüfung über Nacht.** Bei aktivem Plan endet die Einspielfrist 30 Minuten vor dem nächsten ersten Auftrag. Bei einem ersten Termin um 07:20 Uhr ist ab 06:50 Uhr kein Versionswechsel mehr möglich. Auch nach dem Ruhezustand prüft der Updater die Uhr. Läuft die Prüfung der Kopie oder die Datenprobe noch, beendet er die zugehörigen Prüfprozesse. Nach bestätigtem Abbruch bleibt das Angebot erhalten. „Update vertagt“ erlaubt nach einer erneuten Suche im nächsten freien Fenster einen weiteren Versuch. Ein unklares Prozessende gilt als Fehler. Nach dem Rückfallvermerk läuft ein begonnener Wechsel kontrolliert zu Ende. Während des Updates kannst du den Zeitplan ausschalten. Zum Einschalten oder Ändern des aktiven Plans warte bitte bis zum Abschluss.
- **Installation und Freigabe.** Nach einer erfolgreichen Hintergrundsuche installiert der Dienst den freigegebenen Stand bei der nächsten passenden Gelegenheit im Leerlauf. Bei geänderten Abhängigkeiten musst du zuerst unter **Einrichtung → Update** die Paketliste für genau diesen Commit und den zugehörigen Stand von `Cargo.lock` im Windows-Dialog freigeben. Die Freigabe hat keine Frist. Die Automatik erteilt keine Handels-, Budget- oder Technikfreigaben. Der Updater prüft das Ziel erneut, führt das vollständige Gate in einer Kopie aus, sichert die Papierdaten und testet die Datenübernahme. Erst danach zieht er den Projektordner vorwärts. Der Wächter startet den Dienst neu und kehrt bei fehlender Bestätigung zum bisherigen Stand zurück.
- **Bei Fehlern** bleibt der bisherige Stand bestehen. Der Dienst speichert vor dem Installationsstart das zuletzt versuchte Ziel in `daten/update_versuch.txt`. Er wiederholt diesen Versuch auch nach einem Neustart nicht automatisch. Eine neue Version wird wieder geprüft. Ein zurückgesetzter Commit bleibt gesperrt. Die manuelle Suche und Installation unter **Einrichtung → Update**, `run.cmd update pruefen` und `run.cmd update` bleiben verfügbar. Die manuelle Suche allein startet keine Installation.

Wenn eine Updatesuche oder ein geplanter Lauf auf ein Update wartet, steht der Grund unter **Übersicht → Papiergeld** und unter **Einrichtung → Update**. Dauert der Neustart länger als drei Minuten, prüfe das Startprotokoll per Rechtsklick auf das Symbol neben der Uhr. Fehlt es auch unter den ausgeblendeten Symbolen, öffne `daten/start.log` direkt im Projektordner.

Diese beiden Befehle in PowerShell im DepotSchlopf-Ordner lesen den Stand:

```powershell
git rev-parse --short HEAD
Test-Path .\daten\update_offen.txt
```

Der erste Befehl zeigt den Commit im Projektordner. Den Commit des laufenden Dienstes zeigt die Oberfläche unter **Einrichtung → Update**. Bei `True` liegt die Update-Markierung vor. DepotSchlopf verwaltet sie und bestätigt den neuen Stand oder setzt auf den bisherigen Stand zurück. Steht der zweite Befehl auf `False` und wartet die Suche weiter, prüfe den Status unter **Übersicht → Papiergeld** und die letzten relevanten Zeilen in `daten/start.log`.

Schutz gegen fremde Webseiten: Jede Anfrage braucht `Host` 127.0.0.1 oder localhost mit dem eigenen Port, jede Änderung zusätzlich die eigene Herkunft und den Zufallswert dieses Dienststarts. Antworten verbieten Einbetten und fremde Skripte.

## Mitmachen

[Beitragsregeln](docs/CONTRIBUTING.md) · [Sicherheit](docs/SECURITY.md) · [Umgang miteinander](docs/CODE_OF_CONDUCT.md) · [Änderungen](CHANGELOG.md)

## Lizenz

[MIT](LICENSE) © 2026 Funcry241

### Update und Browser-Wiederverbindung

Die Oberfläche unterscheidet Einspielen, Neustart zur Probe, bestätigtes Update und Rückfall. Erst nach der Prüfung des neuen Dienstes und der Papierdaten gilt das Update als bestätigt. Höchstens 20 Abschlussbelege mit insgesamt höchstens 128 KiB bleiben unter `daten/update_ergebnisse.txt` erhalten; der vorhandene Verlauf und das kopierbare Protokoll bekommen ebenfalls den endgültigen Ausgang. Bei einem Rückfall stehen Version und Grund in der Einrichtung.

Die Schaltwarte empfängt Änderungen über einen lokalen Ereigniskanal. Er überträgt die Startkennung, den Bereitschafts- und Aktualisierungsstatus und die Versionsnummern der Anzeigen. Die Seite lädt geänderte Inhalte über die bisherigen Adressen nach. Nach einer Bedienhandlung prüft der Dienst den Stand sofort, bei externen Änderungen alle 500 Millisekunden. Bis zu drei sichtbare Seiten teilen sich diese Prüfung. Weitere Seiten oder Browser ohne Ereigniskanal fragen den Stand wie bisher ab. Beim Ausblenden schließt die Seite den Kanal.

Alle Seiten prüfen die Verbindung, auch Bestätigung und Protokoll. Hängende HTTP-Anfragen und Antwortkörper werden nach fünf Sekunden abgebrochen und erneut versucht. Nach einem Dienstwechsel wartet die Seite auf dessen Bestätigung und lädt genau einmal neu. Die Position `#update` sowie notwendige Protokollparameter bleiben erhalten. Vorläufige Meldungen verschwinden. Eine Browser-Seite aus dem Zurück-Speicher nimmt die Verbindungsprüfung wieder auf.

Für die [externe Datensicherung](docs/befunde/sicherung.md) wählst du in der Einrichtung
einen vorhandenen Zielordner. `run.cmd sichern` startet sie von Hand.

Der Wächter baut in getrennten, wiederverwendbaren Bauordnern und überschreibt seine laufende Programmdatei nicht. Beim ersten Einspielen dieser Korrektur läuft noch der alte Wächter: Scheitert schon dieser Übergang an einer gesperrten EXE, muss einmal der alte Dienst beendet und im Projektordner `run.cmd update` ausgeführt werden (mit Gate, Datenprobe und Sicherung), danach `DepotSchlopf.cmd` gestartet werden. Der neue Browser-Code kann ebenfalls erst nach dem Laden der neuen Version wirken. Datenprüfungen und Rückfallschutz bleiben bestehen.

Ein weiterer Doppelklick während Bau, Update oder Rückfall übernimmt den laufenden Start nicht. Eine Betriebssystem-Sperre schützt den Wächter für seine gesamte Laufzeit, auch gegenüber einer anderen Projektkopie desselben Benutzers. Nach Prozessende oder Absturz gibt das Betriebssystem sie frei; die leere Sperrdatei im temporären Ordner bleibt liegen. Nach dem ersten Update mit dieser Korrektur den Dienst einmal über `DepotSchlopf.cmd` neu starten, damit auch der bislang laufende Wächter ersetzt wird.

Dachs und Maus können nach unabhängig festgehaltenen Erstmeinungen und den Zweitmeinungen ihre Vorschläge abstimmen. Jede Runde sieht denselben vorher fixierten Stand; eine Änderung braucht eine nachfolgende ausdrückliche Zustimmung zu genau diesem Vorschlag. Bei unklarer Antwort endet die Abstimmung, bei Einigkeit ebenfalls. Ein geänderter oder zurückgezogener Vorschlag verliert seine Freigabe. Das Regelwerk erhält die weiterhin gültigen und geprüften Vorschläge. Jede Runde, Änderung und Begründung steht getrennt im Journal. Näheres: [KI-Abrechnung und Abstimmung](docs/befunde/ki-dialog.md).

Die Oberfläche und neue Protokollmeldungen verwenden echte Umlaute. Alte Journaltexte und technische Kennungen bleiben unverändert; du musst keine Daten konvertieren.

### Gesicherter Programmstand

Wenn der Wächter den Dienst, sich selbst, Sammler, Berater und Auftragsstelle neu baut, verwendet er das Profil `strict` mit Release-Optimierung und geprüften Ganzzahlüberläufen. Cargo muss dabei die Versionen aus `Cargo.lock` einhalten. Der erste optimierte Bau kann länger dauern. Er steht in `daten/start.log` unter `strict`. Bereits gesicherte Programme starten wie bisher direkt. Beim Wechsel kann der alte Wächter noch einmal mit dem bisherigen Profil bauen. Die Optimierung greift beim nächsten Neubau durch den neuen Wächter.

Beim Start prüft DepotSchlopf den gesicherten Programmstand. Es vergleicht die SHA-256-Prüfsummen der Programmdateien mit `stand.txt` im selben Ordner und prüft den lokalen Beleg `daten/geprueft.txt`. Damit erkennt es beschädigte Dateien. Wer Schreibzugriff auf den Ordner hat, kann jedoch Programme und Prüfwerte zusammen austauschen. Die lokale Prüfung kann die Herkunft der Programme daher nicht bestätigen.

### Was gerade läuft und ob ein Update bereitliegt

Die **Übersicht** zeigt unter **Aktuell**, was gerade läuft. Unter **Papiergeld** zeigt die Betriebsleiste den laufenden Auftrag und seine Wartehinweise. „Fortschritt ansehen“ führt zum Protokoll. Der Balken zeigt Tätigkeit, keinen geschätzten Prozentwert. Nach dem Abschluss steht dort das Ergebnis; ein wartender Auftrag erscheint beim nächsten Start.

Eine gefundene Version erscheint auf jeder Seite oberhalb der Navigation. **Ansehen** führt zu den Änderungen in der Einrichtung. Du bestätigst das Einspielen für genau die gefundene Version. Die Leiste wird getrennt von deinen Eingabefeldern aktualisiert.

### Änderungen speichern und in Ruhe einrichten

Unter **Einrichtung → Zeitplan** bleiben Uhrzeiten, Schalter und Hinweise zum KI-Budget sichtbar. Die Erklärung zu Kursabruf, Vorbereitung und Windows-Hinweisen kannst du darunter aufklappen. Zeitplanänderungen gelten nach dem Speichern. Ist der Zeitplan aus, übernimmt **Speichern und Zeitplan einschalten** die ausgefüllten Werte und aktiviert die automatischen Läufe gemeinsam. **Nur speichern · Zeitplan bleibt aus** richtet alles für später ein. Beim Ausschalten entfernt DepotSchlopf wartende automatische Aufträge. Laufende Aufträge laufen zu Ende, und manuelle Aufträge bleiben in der Warteschlange. Fehlt eine Voraussetzung, steht der Grund beim Zeitplan; dann lassen sich die Einstellungen zunächst nur speichern.

Beim Bearbeiten zeigt das Formular **Noch nicht gespeichert** und hebt die Speicheraktion hervor. Beim Verlassen warnt der Browser; beim Absenden eines anderen Formulars fragt die Seite nach, bevor sie offene Änderungen verwirft. Nach einem Dienstneustart bleibt eine bearbeitete Einrichtung zunächst stehen. Prüfe dann deine Eingaben und nutze **Einrichtung neu laden**; der Browser fragt vor dem Verwerfen nach. Diese Eingaben werden nicht über den Neustart der Seite hinweg gespeichert. Zugangsdaten landen weder in Browser-Speichern noch in Rückmelde-URLs.
