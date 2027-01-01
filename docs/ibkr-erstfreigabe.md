# Automatischer Langfristhandel mit EUNL

Die Installation allein erteilt keine Handelsfreigabe. Unter **Aufgaben → Echtgeld-Erstfreigabe** stehen der Prüfgegenstand, fehlende Belege und offene Versandversuche. Die Kontonummer bleibt in der Anzeige maskiert.

## Vom Login zur persönlichen Freigabe

Unter **Deine Aufgaben → Weg zum Echtgeld** zeigt DepotSchlopf den nächsten Schritt an. Papierproben und technische Nachweise prüft der Dienst selbst.

1. Melde dich im Echtgeld-Gateway auf Port 4001 an. Wähle bei aktivem Zeitplan **Echtkonto prüfen und automatisch abgleichen**. Damit erlaubst du die regelmäßigen Kontoabrufe. Bei ausgeschaltetem Zeitplan steht ein einmaliger Abgleich zur Verfügung. Er lässt beide Zeitpläne unverändert.
2. Während der Prüfung brauchst du nichts zu tun. Der Abgleich vergleicht Kontoart, Guthaben, Bestände, Aufträge und Ausführungen. Ein Klick auf eine Statusanzeige öffnet nur die zugehörige Ansicht.
3. Vor dem ersten Echtkauf erstellen Maus und Dachs den [ETF-Kostenvergleich](#etf-kostenvergleich). Für Otter ist auf `/aufgaben` eine Ergebniszeile mit Link zum Beleg vorgesehen.
4. Sobald die Nachweise und ein externer Sicherheitsschlüssel vorliegen, führt die Otter-Lampe zum Freigabedialog. Kontrolliere Konto, Betrag und Grenzen vor der Bestätigung. Der Kontoabgleich allein gibt keinen Handel frei.

## ETF-Kostenvergleich

Maus und Dachs recherchieren und dokumentieren vor der persönlichen Erstfreigabe zwei bis drei MSCI-World-ETFs einschließlich EUNL (IE00B4L5Y983). Sie legen den Beleg mit Datum, Quellen und geplantem Anlagevolumen im Repository ab. Für jede ISIN erfassen sie TER, Tracking-Differenz über dieselben drei Jahre, Xetra-Spread für das geplante Volumen zum vergleichbaren Zeitpunkt, Fondsgröße, Replikationsart und das Ergebnis der lesenden IBKR-Kontraktprüfung.

Maus berechnet den jährlichen Nettovorteil gegenüber EUNL für denselben Index und dieselbe Währung. Dachs prüft den Rechenweg unabhängig. Die Tracking-Differenz entspricht hier der Fondsrendite abzüglich Indexrendite. Bereits darin enthaltene Kosten wie die TER zählen nur einmal. Unterschiede bei Spread und Ordergebühren verteilen beide über die im Beleg angegebene Haltedauer.

**Ab 8 Basispunkten (0,08 Prozentpunkten) Nettovorteil pro Jahr dürfen Maus und Dachs einen Wechsel vorschlagen.** Genau 8 Basispunkte erfüllen die Schwelle. Maßgeblich ist der ungerundete Wert. Jeder Wechsel braucht Otters gesonderte Freigabe für die konkrete ISIN-Änderung (R30). Unter der Schwelle bleibt EUNL ohne zusätzliche Entscheidung. Der Papiervergleich v3 bleibt bei EUNL.

Für `/aufgaben` ist nur eine Zeile mit Ergebnis, jährlichem Nettovorteil der besten Alternative und Link zum Beleg vorgesehen. Fehlen vergleichbare Daten, melden Maus und Dachs „ETF-Vergleich offen“ und klären die Lücke vor dem ersten Echtkauf. Die Anleitung allein sperrt den Versand nicht technisch.

## Kontrakt und Kontoart

Nach erfolgreichem Echtabgleich fragt der Sammler in derselben Sitzung die EUNL-Kontraktdetails ab. Die Meldung **EUNL-Kontrakt** im Tätigkeitsprotokoll ist eine Auskunft ohne Order. „Offen“ lässt den Kontoabgleich bestehen. Papierprobe und Echtgeldversand prüfen den Kontrakt in ihrer eigenen Sitzung erneut.

**Primärbörse und Handelsplatz.** Bei IBIS oder IBIS2 als Primärbörse gilt die bisherige Prüfung. Die Auskunft verlangt die eingerichtete conId, mindestens eine gemeldete ISIN, ausschließlich IE00B4L5Y983, Wertpapierart STK und EUR. Fehlt nur die Primärbörse, fragt der Sammler für die Diagnose einmal mit derselben conId über SMART nach. Eine Bestätigung erst nach Rückfrage reicht für den Versand nicht aus.

**Sonderfall AEB.** Nur für die bereits lokal zugeordnete EUNL-conId `100292038` mit Primärbörse AEB fordert der Sammler einen zweiten Nachweis an. Er fragt die ISIN ohne Vorgabe von conId oder Primärbörse direkt für einen von SMART gemeldeten Xetra-Platz ab (IBIS2 vor IBIS). Bei Fehlern gibt es keinen Ausweichversuch. Beide Antworten müssen eindeutig sein und dieselbe conId, die ISIN, STK, EUR, AEB, den jeweiligen Handelsplatz, Limitorders und dieselbe gültige Handelsgruppe belegen. Die direkte Antwort muss den angefragten Platz ausdrücklich zurückmelden. Fehlende Angaben oder Widersprüche sperren den Auftrag. Die Kontozuordnung bleibt unverändert.

Der Betriebsstand zeigt bei Erfolg „Primärbörse AEB · Xetra-Zuordnung IBIS2 bestätigt · Routing SMART“ oder die entsprechende Meldung für IBIS. Vor einem Auftrag müssen beide Handelszeitpläne und der Xetra-Kalender passen. Für Kurse und Aufträge gilt weiterhin das genehmigte SmartRouting. Der Xetra-Nachweis belegt keine ausschließliche Ausführung auf Xetra. Den tatsächlichen Ausführungsplatz meldet der Broker erst bei der Ausführung.

**Andere abweichende Primärbörsen bleiben gesperrt.** Für diese Fälle sucht der Sammler über SMART mit ISIN und EUR ohne vorgegebene conId oder Primärbörse. Nur ein eindeutiger anderer EUNL-Treffer mit Xetra-Primärbörse, passendem Handelsplatz, SMART, Limitorder und Handelsgruppe kommt als Hinweis infrage. Die zweite Abfrage mit der gefundenen conId muss dieselben Kriterien und dieselbe Primärbörse bestätigen. Prüfe den Vorschlag im lokalen Tätigkeitsprotokoll gegen deine Brokerunterlagen. Die Zuordnung in `kontrakte.txt` bleibt unverändert. Auch ein passender Vorschlag gibt keinen Handel frei.

**Cash im Wertpapierbereich.** Meldet das Gateway beim aktuellen Abgleich im Feld [TradingType-S](https://www.interactivebrokers.com/docs/tws-api/doc/accounts/updates) genau `STKCASH`, akzeptiert DepotSchlopf das als Cash für den Wertpapierbereich. Der Wert muss zum frischen Beleg für das zugeordnete Echtkonto passen. Ein alter Eintrag genügt nicht. Die Einstufung sagt nichts über die Marginfähigkeit anderer Kontosegmente aus.

**Wenn die Kontoart unklar bleibt**, prüfe im IBKR Client Portal unter [Profilmenü → Einstellungen → Kontokonfiguration → Kontoart](https://www.ibkrguides.com/clientportal/accounttype.htm) den Eintrag für das zugeordnete Konto. Ändere dort nichts. Bei Margin bleibt der Handel gesperrt. Steht dort Cash, führt die Aufgabe zum technischen Befund für den IBKR-Support.

Ein bewusst ausgeschalteter automatischer Abgleich bleibt aus. Du findest die Einstellung unter **Echtgeld → Einrichtung → Prüfen, welches Konto angemeldet ist**. Nach dem Ausschalten ist für den Handel wieder eine persönliche Freigabe nötig.

## Reihenfolge

1. **Papierkonto auf Port 4002.** Bei eingeschalteter Zeitplanung und aktivem Papierabgleich prüft der Dienst das bestätigte Papierkonto und den Abschluss seit dem Dienststart. Ab 09:20 Uhr und bis zehn Minuten vor Xetra-Schluss kann je ein Schritt laufen. Zuerst kommt der Storno unter dem Geldkurs, danach die Füllung zum aufgerundeten Briefkurs. Das zweite Volumen darf das erste nicht übersteigen. Nach einem erfolgreichen Schritt folgt der Abgleich. Der Dienst wartet zwischen Probenläufen mindestens 20 Minuten. Ein offener Versuch führt nur zum lesenden Wiederanlauf. Eine ausgebliebene oder unvollständige Füllung ist kein positiver Nachweis.
2. **Cash-Konto auf Port 4001.** Das gesondert zugeordnete Konto muss in der aktuellen Sitzung eindeutig als Cash-Konto bestätigt sein. Bei der Eröffnung müssen zwei identische Auszüge, mindestens 1.000 € vollständig abgerechnetes und verfügbares EUR-Guthaben sowie leere Bestands-, Auftrags- und Ausführungslisten vorliegen. Der erste Abgleich eröffnet Topf A mit 1.000 €. Zusätzliches Geld bleibt als fester Überschuss außerhalb des Budgets. Bestehende Journale werden nie ersetzt. Bei einem älteren Journal ohne kontogebundenen Startbeleg bleibt der Handel gesperrt.
3. **Technische Abnahme.** Der Dienst wertet den Storno, die vollständige Füllung und den nachfolgenden erfolgreichen Abschluss aus dem bestätigten Papierjournal aus. Bei aktivem Leseplan prüft der Sammler nach einem vollständigen Echtabgleich öffentlich verfügbare Projektbelege. Der Zeitplan stößt den Abgleich beim Dienststart, an Xetra-Handelstagen ab 09:20 Uhr und nach Handelsschluss an. Ein Start im jeweiligen Fenster zählt bereits. Zu Beginn des Abgleichs wird der bisherige technische Nachweis zurückgesetzt. Erst ein erfolgreicher Abgleich mit den passenden Projektbelegen stellt ihn wieder her.
4. **Persönliche Erstfreigabe.** Der Dialog auf localhost fordert einen aktiv registrierten externen FIDO2-Schlüssel mit Benutzerprüfung an. Die Einmalanfrage gilt 120 Sekunden. Sie bindet das Konto, 1.000 €, den Abdruck der geschützten Programmteile, die Festschreibung, die Praxisbelege und die aktuelle Aktivierung des Leseplans. Während des Dialogs müssen auch Commit, Programmmanifest und technische Abnahme gleich bleiben. Der Server prüft die Signatur erneut beim Lesen. Der Browser belegt das registrierte Verfahren und die Schlüsselkennung. Eine Markenprüfung des Herstellers findet nicht statt.

Für den automatischen EUNL-Handel können die Echtgeld-KI-Budgets von Dachs und Maus bei 0 € bleiben. Unter **Deine Aufgaben → Jederzeit** kannst du das Budget später ändern. Jede Änderung braucht eine Bestätigung. Den externen Sicherheitsschlüssel richtest du unabhängig davon ein.

## Öffentliche Nachweise

Der Sammler ermittelt die Git-ID des installierten Commits aus dem gespeicherten Commit-Objekt und prüft den vollständigen Quellbaum. Über HTTPS fragt er bei GitHub mit dieser ID den zugehörigen Push-Lauf von `kodex.yml` auf `main` in `Funcry241/DepotSchlopf` ab. Er sendet weder Kontodaten noch Zugangsdaten oder den Geldabdruck. Der Lauf und seine beiden Jobs `kodex` und `kodex-windows` müssen für genau diesen Commit erfolgreich sein.

Bei einem vorübergehenden Netzfehler erhält höchstens ein GitHub-Abruf pro Prüfung einen zweiten Versuch. Eine Ablehnung oder ein ungültiger Beleg wird nicht wiederholt. Bleibt die Prüfung offen, zeigt der Betriebsstand den Fehlerbereich. Der bisherige Nachweis wird bei einer gescheiterten Prüfung entwertet.

Der installierte Commit muss die Spitze von `main` oder ein Vorgänger in dessen Historie sein. Ein anderer Commit mit identischen Dateien reicht nicht aus. Ein neuerer Stand auf `main` und das Alter des Nachweises allein machen die Abnahme nicht ungültig. Fehlende, widersprüchliche oder in der Zukunft liegende Abrufbelege sperren den Versand.

### Vier-Augen-Prüfung

Dachs oder ein anderer unabhängiger Prüfer kann die technische Prüfung übernehmen. Wer an der Umsetzung mitgearbeitet hat, darf diese Fassung nicht selbst abnehmen, auch nicht unter einem anderen Namen. Bei mehreren Mitwirkenden muss der Prüfer von allen unabhängig sein. Das Projektkonto prüft diese Trennung und das Ergebnis anhand der tatsächlichen Gegenprüfung. Bei offenen Einwänden bleibt die Abnahme aus.

Nach der Prüfung bestätigt das Projektkonto `Funcry241` das Ergebnis mit genau einem Kommentar direkt am installierten Commit. Verwende die folgende Vorlage und ersetze alle Platzhalter. Als Autor gilt die für die Umsetzung verantwortliche Person oder KI. Als Prüfer wird der tatsächlich unabhängige Prüfer genannt. Ein zweites GitHub-Konto ist nicht erforderlich.

```text
DepotSchlopf-Abnahme-v2 | Autor: <Name> | Prüfer: <Name> | unabhängig ohne Einwand | <vollständige Commit-SHA>
```

Verwende die im Projekt bekannten Namen. Erlaubt sind je Name bis zu 80 UTF-8-Bytes mit lateinischen Buchstaben A bis Z, deutschen Umlauten, ß, Ziffern und einzelnen Leerzeichen oder Bindestrichen zwischen Namensteilen. Beginne mit einem Buchstaben. Großschreibung, Leerzeichen, Bindestriche und die üblichen Umschreibungen von Umlauten und ß machen aus einem Namen keinen zweiten Prüfer.

Der Sammler prüft das GitHub-Konto anhand von Login und numerischer ID, die Commit-Zuordnung, die vollständige SHA und die beiden Namen. Die tatsächliche Unabhängigkeit hinter den Namen kann er nicht feststellen. Er schreibt keinen Kommentar. Zulässig bleibt die exakte automatische Fußzeile von Claude Code, optional mit einem abschließenden Zeilenumbruch. Weitere Zusätze oder mehrere Abnahmevermerke des Projektkontos sperren die Abnahme. Eine Korrektur erfordert einen eindeutigen gültigen Vermerk.

**Umstellung auf v2.** Auch für Dachs gilt die neue Vorlage. Alte v1-Vermerke enthalten keinen Autor und gelten für den neuen Programmstand nicht. Frühere Commits bleiben unverändert. Nach jeder Änderung des geprüften Stands ist eine erneute technische Prüfung erforderlich. Die Papiernachweise und die persönliche Erstfreigabe bleiben eigenständige Voraussetzungen.

## Wann du nach einem Update wieder bestätigen musst

DepotSchlopf prüft jede neue Version technisch. Warte nach der Installation auf das Ergebnis. Sobald du etwas tun musst, zeigt dir die Otter-Lampe den nächsten Schritt.

| Was sich geändert hat | Was du tun musst |
| --- | --- |
| Nur Dateien außerhalb der unten genannten Bereiche, etwa die Navigation, das Aussehen oder die Dokumentation. Alle übrigen Voraussetzungen sind unverändert. | Deine bisherige Freigabe kann weitergelten. Ist sie gültig, brauchst du nichts zu tun. |
| Ein Eintrag im Geldabdruck, die Festschreibung oder eine Voraussetzung deiner Freigabe | Prüfe Konto, Betrag und Grenzen und bestätige erneut mit deinem Sicherheitsschlüssel. |
| Du hast die Automatik gestoppt und wieder eingeschaltet. | Bestätige erneut, wenn du den automatischen Handel fortsetzen möchtest. |
| Der technische Nachweis fehlt oder ist beschädigt. | Folge dem Hinweis unter **Deine Aufgaben**. Die persönliche Bestätigung ersetzt die technische Prüfung nicht. |

Der Geldabdruck umfasst alle Dateien in `crates/depot_auftrag/`, `crates/depot_journal/`, `crates/depot_regelwerk/`, `crates/depot_kern/` und `crates/depot_sammler/src/ibkr/`. Hinzu kommen `crates/depot_sammler/src/ibkr.rs`, `crates/depot_dienst/src/werkbank.rs`, `crates/depot_dienst/src/werkbank/restschutz.rs`, `Cargo.lock` im Projektstamm, jede `Cargo.toml` und `kodex/festschreibung.txt`. Inhalt, Pfad und Git-Dateimodus zählen. Auch das Hinzufügen, Umbenennen und Löschen solcher Dateien verändert den Abdruck.

Ältere Bestätigungen im Format v1 gelten ausschließlich für ihren ursprünglichen Stand. Bei der Umstellung auf v2 ist deshalb einmalig eine neue Bestätigung nötig.

Beim Sichern schreibt der Dienst den Commit und die Baumliste in den Programmordner. Die Auftragsstelle rechnet die Git-Objekte gegen den aktuell abgenommenen Commit und Baum nach. Sie bildet den SHA-256-Abdruck der geschützten Dateien aus Pfaden, Dateimodi und Objektkennungen. Ein ausgetauschter Abdruck oder ein kopierter Nachweis eines anderen Stands genügt nicht.

## Betrieb und Stopp

- Der Zeitplan bewertet EUNL (IE00B4L5Y983) im Xetra-Fenster höchstens alle 15 Minuten. Der Broker muss den konfigurierten Kontrakt, Handelszeit, Kurse, Kontowerte und aktuelle Cash-Deckung bestätigen. Als Ziel gelten 97 % des freigegebenen Startkapitals abzüglich Ordergebühr. Das Regelwerk rundet auf ganze Stücke, hält mindestens 30 € zurück und berücksichtigt die Mindestorder von 220 €. Das Ziel begrenzt Erst- und Nachkäufe. Steigt der Bestandswert durch Kursgewinne darüber, bleiben die Anteile im Depot. DAX-Aktien bleiben im Papierprofil.
- Tagesverlust ab 5 % oder Rückgang ab 20 % vom beobachteten Höchststand halten neue Aufträge an. Die Messung erfolgt bei den Dienstläufen. Sie bietet keinen laufenden Schutz zwischen zwei Kursabrufen. Eine Notbremsenveräußerung erfordert eine gesonderte Bestätigung. Der aktuelle Jahresrahmen wird vor der Reservierung geprüft. Ein Versandversuch belegt das Tagesfenster auch nach einem Abbruch.
- Das Journal sichert die Versandabsicht vor dem Senden. Der manuelle Befehl `ibkr echt wiederanlauf` bleibt lesend beim Broker. Bei aktiver Automatik verwendet der Dienst für offene Absichten `ibkr echt schutzabgleich`. Er darf keinen Kauf oder Verkauf aufgeben. Bei Halt oder ungewisser Bewertung versucht er, ausschließlich den eindeutig zugeordneten eigenen Kaufrest zu stornieren. Dafür müssen Konto, Kontrakt, Referenz, Kaufdaten, dauerhafte Kennung, Client und aktuelle Ordernummer passen. Ohne Verbindung oder eindeutige Zuordnung kann die Order weiter ausgeführt werden. Prüfe sie im Gateway.
- Der Bereich ist während der Verlustprüfung vorsorglich gesperrt. Ein Abbruch lässt ihn gesperrt. Ein Stornoversuch gibt kein Geld frei. Maßgeblich sind der erneute Order-, Ausführungs- und Kontoabruf mit stimmiger Menge und Provision. Bei unvollständiger Provision bleiben alle Ausführungen des Abrufs gemeinsam vorgemerkt. Pro Ausführung ist ein bestätigter Nullbetrag von einer offenen Provision zu unterscheiden. Alte Vormerkungen ohne Gebühren belegen nur die Ausführungsdaten. Eine bekannte Teilsumme über dem Rahmen sperrt sofort. Abweichende Gebühren vor der Erstbuchung bleiben bis zur Klärung ungebucht. Ein unterbrochener Journalanhang bei offener Echtorder sperrt auch bei leerem Anhang. Journal, Vermerk und Brokerbelege vor einer Wiederherstellung sichern und prüfen. Übersteigt die bestätigte Provision den Rahmen, bleibt der Bereich auch nach Buchung gesperrt. Widersprüche zu schon gebuchten Gebühren erfordern eine Klärung. Der Beleg `ref=` bezeichnet die über die zurückgemeldete Referenz gebundene lokale Anlagezeit. Für die Ausführungen gelten die Brokerzeiten. Fehlende, mehrdeutige oder korrigierte Belege lösen keinen erneuten Versand aus.
- Nach IBKR-Fehler 201 darf die Reservierung nur frei werden, wenn die Auftragsnummer zur Ablehnung passt, keine weiteren Orderdaten vorliegen und die neue Abfrage in derselben Sitzung leere Order- und Ausführungslisten sowie unveränderte Bestände und Geldbeträge bestätigt. Der Beleg im Journal lautet dann `NichtGesendet`. Das Tagesfenster bleibt verbraucht. Bei Verbindungsabbruch, Zeitüberschreitung oder Widerspruch bleibt der Versuch ungeklärt und der Bereich gesperrt.
- **Automatik stoppen und Freigabe verwerfen** schaltet den Echt-Leseplan ab. Der Stopp und die letzte Übergabe an den Broker verwenden dieselbe Sperre. Ist der Stopp zuerst bestätigt, verfällt auch ein bereits reservierter, noch nicht übergebener Auftrag. Beim Wiedereinschalten ist eine neue persönliche Freigabe erforderlich. Bereits versandte Aufträge können beim Broker weiter bestehen. Nach einem Schlüsselwiderruf bleiben neue Aufträge gesperrt, bis du mit einem aktiven Schlüssel erneut bestätigst.

## Automatische technische Bestätigung

Für künftige geprüfte Sammelstände siehe [Technische v2-Abnahme nach dem Merge](abnahme-automatik.md). Der manuelle Vermerk bleibt für Ausnahmefälle verfügbar.


### Offene Kaufreste im Dienst

Zeitplan und Leseautomatik müssen aktiv sein. Vor dem Ausschalten offene Aufträge direkt bei IBKR kontrollieren. Die Abschaltung storniert keine Order. Ein laufender Auftrag kann weiter füllen. Der manuelle Abgleich liest nur. Der Dienst kann bei Halt den eindeutig eigenen Kaufrest stornieren. Weder ein Versuch noch eine ausbleibende Antwort bestätigen den Abschluss. Der Dienst garantiert keine Höchstfrist. Bei Ausfall oder unklarem Status sofort direkt bei IBKR prüfen. Keine ältere Programmversion auf ein Journal mit offenem Echtauftrag zurücksetzen.

#### Ergänzungen zur Abnahmetabelle für #922 (Forum #2831 und #2836)

Ein belegter Widerspruch führt sofort zum Halt, auch wenn der Abruf danach abbricht. Bei Wiederholung bleiben Auftrag und Reserve gebunden. Es gibt keinen erneuten Versand und keine Stornoerlaubnis aus einem abgebrochenen Abruf.

| Quelle | Fehlender Beleg (F) oder Störung (T) ohne Widerspruch | Grenze und Gegenprobe |
|---|---|---|
| Kontenliste | Leer vor oder nach dem Kontoabo oder Abriss → wiederholen | Nichtleer falsch oder mehrdeutig → Halt. `schutzcash_unterscheidet_luecke_und_widerspruch` |
| Kontoart | Keine Meldung → wiederholen | Andere Kontoart als CASH oder STKCASH → Halt, auch vor Abriss. Dieselbe Gegenprobe prüft die Entwertung des alten Belegs. |
| Kasse | Kein EUR-Gesamtwert oder kein Streamende → wiederholen | Unter Reserve oder widersprüchliche Summen → Halt. `kasse_braucht_gesamtwert_und_streamende` |
| Position | Ohne Ende wiederholen. Vollständig leere Liste bedeutet Bestand null. | Auch null gegen Grenzen und bisherigen Bestand prüfen. Sinkender Bestand → Halt. `leere_position_nach_ende_prueft_null`, `bestand_vor_zweitem_orderabruf` |
| Offener Auftrag | Leere Auftragsliste trotz offenem Auftrag oder noch unterschiedliche, einzeln plausible Abrufe → wiederholen | Falsche Referenz → Halt. `schutzsaldo_stabil_falsche_referenz_ist_kein_abrufausfall` |
| OrderStatus | Vollständig passende OrderData genügen auch ohne eigene Statusmeldung. | Widersprechender Status → Halt. `orderdaten_auch_ohne_status`, `folgeabruf_bindet_auch_status_vor_orderdaten` |
| Kontrakt L3 | Null Antworten → wiederholen | Abweichendes agg_group oder primary_exchange genügt einzeln zum Halt. `keine_kontraktantwort_ist_ausfall`, `widerspruch_vor_xetra_streamende` |
| Kurs | F nach vollständigem Abruf umfasst fehlendes Geld, Brief oder Vortagesschluss sowie veraltete Kurse. Nur dann greift der Kursfall aus R5. Bei T wiederholen. | Gekreuzter Kurs → Halt. `abrufausfall_ist_kein_verlust_und_kursausfall_schuetzt_den_rest`, `gekreuzte_kurse_sperren_statt_storno_ohne_halt` |
| Zeit und Verbindung | Verbindungsabbruch, fehlende Uhr, falscher Gateway-Tag oder Tageswechsel → wiederholen | Rückläufige Zeit oder Ausführung nach der Endzeit → Halt. `zeit_und_verbindung_ohne_und_mit_widerspruch` |
| Vollbeleg unter Halt (V) | Nur vollständige, widerspruchsfreie Buchung zulässig. Halt bleibt bestehen. | Separater Schutzstorno nur nach R5 bei eindeutig erneut belegtem Ziel und fehlendem Kurs oder Bereichshalt. `spur_vor_halt_bei_gebuehrenueberschreitung`, `offener_rest_storno_erst_nach_halt_und_abbruch_bleibt_gesperrt` |
| Journalabriss | Unterbrochener Anhang bei offener Echtorder sperrt auch bei leerem Anhang. | `schutzabriss_im_prozess_bleibt_erkennbar` |
| Dienstfrist | Warnung nach 5 Minuten ab Fälligkeit ohne Start, nach 3 Fehlern oder 15 Minuten seit dem ersten Fehler. | `faelligkeit_zaehlt_bis_zum_echten_start`, `ausfaelle_warten_und_melden_halt_weckt_sofort` |
