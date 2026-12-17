# DepotSchlopf – Befunde und ihr Stand

Diese Liste führt jeden Befund aus den Prüfungen durch Maus vom Befund bis zur Abnahme. Sie ist das Gegenstück zu `docs/ARCHITEKTUR.md`.

**Zwei getrennte Zustände:**

- **Architektur:** „berücksichtigt“ heißt, dass eine allgemeine Regel oder eine Zustandsbeschreibung in `docs/ARCHITEKTUR.md` den Befund abdeckt. Das sagt nichts über den Code.
- **Technisch:** „offen“ bis der Negativtest im Repository steht, im Kodex läuft, den Fehler am alten Stand zeigt und am neuen Stand besteht. „geschlossen“ erst nach erneuter unabhängiger Prüfung. Erst wenn jede Zeile technisch geschlossen ist, ist die technische Abnahme möglich (Architektur, Kapitel 19, Stufe 7).

Die Spalte „Abnahme“ nennt, wer den Befund schließt und wann: in welcher Stufe der Test entsteht und dass eine unabhängige Prüfung ihn bestätigt.

**Zwischenstände von „offen“:** „Test grün“ heißt, dass der Umbau den roten Test grün gemacht hat und der Test ohne `ignore` im Kodex läuft; geschlossen ist der Befund erst nach der unabhängigen Prüfung. Nachweis für den Kodex in `docs/befunde/kodex.md`, für Kontowächter und Auftragszustände in `docs/befunde/konto.md`, für den Kern in `docs/befunde/kern.md`, für die Persistenzbasis in `docs/befunde/journal.md`. „Test rot“ heißt, dass der Negativtest im Repository steht und am alten Stand fehlschlägt; er ist mit `#[ignore = "offen: …"]` markiert, bis der Umbau ihn grün macht. Nachweis und Befehle stehen in `docs/befunde/negativtests.md`. „Teilnachweis fehlt“ heißt, dass ein Teil des Befunds noch keinen Test hat; die Liste dort sagt, welcher und mit welchem Schnitt er entsteht. Ein grüner Test allein schließt nichts: „geschlossen“ setzt erst die unabhängige Prüfung.

Stand: 04.11.2026, Fassung 4.18, Stufe 2: Schritt 1 (Negativtests für Kern, Regelwerk und KI-Budget) abgenommen; Kodex-Schritt umgebaut; Kodex-Schritt von Maus abgenommen (PR #7); Schnitt Kern umgebaut (1·A01, 1·F01, 1·R06, Preisteil von 1·F03); Maus' Gegenprobe K8-01 als Test übernommen und behoben, von Maus abgenommen (PR #8); Schnitt Regelwerk umgebaut (1·F02, 1·F04–F06, 1·F08, 1·F09, 2·A04, 1·T01, Höchstalter aus 1·R06); Maus' Gegenprogramm K9-01 bis K9-03 als Tests übernommen und behoben, von Maus abgenommen und mit Grenzfreigabe gemergt (PR #9); Schnitt Export-Schutz, Teil Gate (2·W3, Gate-Teil von 1·E01) umgebaut; Maus' Gegenproben K10-01 und K10-02 als Tests übernommen und behoben, von Maus abgenommen und gemergt (PR #10); Schnitt Export-Schutz, Teil Export (1·E01, 1·E02, Export-Teil von 2·W3) umgebaut; Maus' Gegenproben K11-01 bis K11-03 als Tests übernommen und behoben (Export liest nur den Git-Index), von Maus abgenommen und gemergt (PR #11); Schnitt KI-Kostenschutz (1·K01–K06, 1·R02) umgebaut; Maus' Gegenproben K12-01 und K12-02 als Tests übernommen und behoben, Teilnachweis Synchronisationsfehler ergänzt, von Maus abgenommen und mit Grenzfreigabe gemergt (PR #12); Schnitt Persistenzbasis (3·P4, 4·B02, 5·B02, 2·A08, Persistenz von 1·F09) umgebaut, Kassenbuch ins Journal verlegt; Maus' Gegenproben K13-01 und K13-02 als Tests übernommen und behoben; Maus' Gegenprobe K13-03 als Test übernommen und behoben (neue KI-Einträge nur über `reserviere`); von Maus abgenommen und mit Grenzfreigabe gemergt (PR #13); Schnitt Export, Teil Snapshot (1·R04) umgebaut; Maus' Gegenprobe K14-01 als Test übernommen und behoben (Gate prüft eine Kopie des festgehaltenen Stands); Maus' Gegenprobe K14-02 als Test übernommen und behoben (Kopie außerhalb des Projekts, keine geerbten Bau-Einstellungen); Prüfung durch Maus ausstehend. Simulierter Lauf (PR #15) von Maus abgenommen und gemergt; Schritt Kontowächter und Auftragszustände am Papierkonto umgebaut (2·A09, 1·F07, Abgleichteil von 6·N01), Prüfung durch Maus ausstehend. Zu diesem Zeitpunkt war kein Befund technisch geschlossen.

## Unabhängige Gegenprüfung vom 06.12.2026

Kormoran prüfte mit Rust 1.98.0. Auf `3f3d0c8` bestanden alle zwölf Kern- und 35 Regelwerk-Gegenproben sowie die gezielten Kassenbuchtests im Journal. Der Kodex führt sie beim Workspace-Test ohne `ignore` aus. Die alten Stände lagen in separaten, unveränderten Checkouts. Dort führte `--ignored` die damals ausdrücklich als rot markierten Tests aus.

| Befund | Alter Stand | Nachweis auf `3f3d0c8` |
| --- | --- | --- |
| 1·A01 | [`3c4cf4d`](https://github.com/Funcry241/DepotSchlopf/commit/3c4cf4d), zweimal rot. Die alte Geldschnittstelle kappt Überläufe. | `Cent::euro` und `Cent::abs` melden Überläufe. Die jeweils nächsten gültigen Werte bleiben exakt. |
| 1·F02 | [`6dc1fe9`](https://github.com/Funcry241/DepotSchlopf/commit/6dc1fe9), ein Vorschlag für den falschen Bereich erzeugt einen Auftrag. | Derselbe Vorschlag erzeugt keinen Auftrag. |
| 1·F05 | `6dc1fe9`, zum Limitpreis überschreitet der geplante Umschlag die Grenze. | `erstkauf_nutzt_den_ganzen_topf` verlangt bei vier gleichen Zielgewichten den Befund `UmschlagGekuerzt` und prüft das tatsächliche Limit. |
| 1·F06 | `6dc1fe9`, ein Teilverkauf unter der Mindestorder wird genehmigt. | Der Teilverkauf unter dem Mindestbetrag am Limit entfällt. Der getrennte Gegenfall lässt den Verkauf des gesamten Bestands unter dieser Schwelle zu. |
| 1·F08 | `6dc1fe9`, ein fehlender Vortagskurs wird akzeptiert. | Der Kursprüfer weist die Lücke zurück. `vortag_ganz_ohne_ezb` belegt zusätzlich den typisierten Fehlgrund für den betroffenen Wert und den unterbleibenden Kursbeleg. |
| 1·F09 | `6dc1fe9`, Notbremse und Umschichtung erzeugen dieselbe Kennung. | Die Kennungen bleiben eindeutig. `befund_1_f09_kennungen_ueberstehen_den_neustart` weist Wiederverwendung und Rückschritt zurück und belegt die nächste gültige Kennung. |
| 1·K04 | [`b09dab0`](https://github.com/Funcry241/DepotSchlopf/commit/b09dab0533b793ab40edaf84bbf1f510689d8e3f), Löschen, Leeren und Kürzen setzen das verfügbare Budget zurück. | Die drei Gegenproben mit gebuchtem Startstand führen beim Öffnen jeweils zu Halt. |
| 1·K05 | `b09dab0`, die alte Fassung nimmt vier fehlerhafte Historien an. | Die Gegenproben belegen die Ablehnung von rückläufigem Datum, rückläufigem Zyklus, falschem Reservierungsbetrag und zu vielen Aufrufen im Zyklus. |

**Altstand `3c4cf4d` für die Geldrechnung**

```text
cargo test --locked --offline -p depot_kern --test befunde befund_1_a01 -- --ignored
```

Die beiden Gegenproben scheitern am alten Rückgabetyp, der keinen Fehlerwert kennt. Der Quellstand belegt für beide Operationen die sättigende Rechnung.

**Altstand `6dc1fe9` für das Regelwerk**

```text
cargo test --locked --offline -p depot_regelwerk --test befunde -- --ignored
```

Die 15 markierten Gegenproben laufen rot, darunter die fünf Regelwerkbefunde in der Tabelle.

**Altstand `b09dab0` und Korrektur `1015c20` für das Kassenbuch**

```text
cargo test --locked --offline -p depot_ki --test befunde befund_1_k04 -- --ignored
cargo test --locked --offline -p depot_ki --test befunde befund_1_k05 -- --ignored
```

Am Altstand scheitern beide Befunde. Auf `1015c20` bestehen dieselben Läufe ohne `-- --ignored`.

**Geprüfter Stand `3f3d0c8`**

```text
cargo test --locked --offline -p depot_kern --test befunde
cargo test --locked --offline -p depot_regelwerk --test befunde
cargo test --locked --offline -p depot_regelwerk --test regelwerk erstkauf_nutzt_den_ganzen_topf -- --exact
cargo test --locked --offline -p depot_sammler --test tiingo vortag_ganz_ohne_ezb -- --exact
cargo test --locked --offline -p depot_journal --test befunde befund_1_f09_kennungen_ueberstehen_den_neustart -- --exact
cargo test --locked --offline -p depot_journal --test ki befund_1_k0
```

## Welche Befunde betreffen den ersten EUNL-Kauf?

Die Spalte **Echt-EUNL** zeigt, welche Nachweise aus [9bdcb30](https://github.com/Funcry241/DepotSchlopf/commit/9bdcb3093ba9da7479355d3ada1c01ce78d772ab) für den ersten automatischen EUNL-Kauf relevant sind. Dachs hat am 17.12.2026 den Sendeweg und die dafür relevanten Befunde geprüft. Die Spalte **Technisch** behält ihren bisherigen Stand für die Gesamtprüfung.

- **Belegt** verweist für den EUNL-Erstkauf auf eine vorhandene Prüfung im Sendeweg oder auf einen Test. Ein erneuter Handtest entfällt. Der Befund für die Gesamtprüfung bleibt davon unberührt.
- **Eigene Regel** verweist auf die Grenzen des Langfristprofils.
- **Entfällt** betrifft nur die separate Wiederholung einer Papier- oder Kurzfristprüfung. Der Echtbetrieb prüft weiterhin Konto, Deckung und Auftragsstatus. Auch bei einem Cash-Konto bleiben die unter 6·N01 genannten Risiken bestehen.
- **–** bedeutet, dass aus diesem Befund für den EUNL-Erstkauf keine eigene Aufgabe entsteht.
- **Teilnachweis** benennt eine Grenze der Prüfung. Die Belege für eine Wiederaufnahme nach Prozessabbruch decken keinen Stromausfall während eines Schreibvorgangs ab.

Für den tatsächlich installierten Stand gelten weiterhin die [Voraussetzungen der Erstfreigabe](ibkr-erstfreigabe.md). Diese Einordnung erteilt keine Handelsfreigabe.

### Vorhandene Nachweise

- **Kurs und Limit.** [`langfrist::entscheide`](../crates/depot_regelwerk/src/langfrist.rs) prüft positive Kurse und begrenzt den Nachkauf anhand des vorhandenen Bestands. [`kurs_passt`](../crates/depot_auftrag/src/echtversand.rs) prüft Handelstag, Alter und Limit. [`markt_passt`](../crates/depot_journal/src/ibkr_auftrag.rs) prüft auch die Spanne zwischen Geld- und Briefkurs. Die Gegenproben heißen `nur_eunl_deckung_und_schutz_vor_umschichtung` und `kursgrenzen_erkennen_abstand_unterhalb_eines_cents`.
- **Freigabe und Versand.** [`pruefe_echtlauf`](../crates/depot_journal/src/bereich.rs) prüft die Bereichssperre, den aktiven Programmstand, den Betrag und die persönliche Freigabe. Die [Generalprobe am Testbroker](../crates/depot_auftrag/tests/echt/auftragslauf/generalprobe.rs) lehnt eine Freigabe für eine alte Version ab. Nach Verbindungsabbruch und Neustart wird der Auftrag nur abgeglichen. Von zehn Stück werden vier ausgeführt und sechs storniert. Wiederholtes Einlesen bucht weder Stücke noch Gebühr doppelt.
- **Deckung und Grenzen.** Der [Echtlauf](../crates/depot_auftrag/src/echtbroker.rs) prüft die kontogebundene Reserve und das [Auftragsfenster](../crates/depot_journal/src/echtversand.rs). Im Startmonat sind höchstens zwei Versandversuche vorgesehen. Für die Orderzahl gilt der [Jahresrahmen](../crates/depot_journal/src/stand/jahresorders.rs).
- **Journal und Wiederherstellung.** Die [Journaltests](../crates/depot_journal/tests/befunde.rs) prüfen abgebrochene Anhänge, Prüfsummenfehler und gekürzte bestätigte Zeilen. Die [Persistenznachweise](befunde/journal.md) beschreiben die Grenzen dieser Tests. Bei 1·R01 fehlt die gezielte Fehlereinspeisung für die Verzeichnissynchronisation. [Unter Windows](../crates/depot_journal/src/datei.rs) synchronisiert DepotSchlopf das Verzeichnis nicht eigens.

## Prüfung 1 – Stand 383ee05 (26 Befunde)

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1·G01 | harte Lints über `cfg_attr` aussetzbar | R26, `forbid` im Crate-Kopf, Kap. 16 | `cfg_attr(…, allow(…))` in jedem Crate wird vom Compiler abgelehnt | Stufe 2, unabhängige Prüfung | berücksichtigt | offen, Test grün | – |
| 1·G02 | Reinheitsprüfung durch gruppierten Import umgehbar | R26, Crate-Grenzen, `std`-Prüfung, Kap. 16 | `use std::{fs, …}` und Umbenennung in reinem Crate rot | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·G03 | Lint-Vererbung durch TOML-Text vorgetäuscht | R26, semantische Manifestprüfung, Kap. 16 | Manifest ohne wirksame Vererbung rot, Compiler-Verstoß je Target abgelehnt | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·G04 | Abhängigkeiten nur nach Alias festgeschrieben | R26, Name, Version, Quelle, Features, Lock-Hash | umbenannte oder andere Quelle derselben Abhängigkeit rot | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·G05 | Essenz D01–D17 kann verschwinden | R26, festes Register | gelöschte oder umbenannte Regel rot | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·G06 | Unicode-Dateinamen falsch, fehlen im Export | R24, NUL-getrennte Pfadlisten | Datei mit Umlaut und Leerzeichen wird geprüft und exportiert | Stufe 2 | berücksichtigt | offen, Kodex-Test grün, Teilnachweis Export fehlt | – |
| 1·F01 | freie Laufzeitgrenzen umgehen die Festschreibung | R19, `FreigegebeneKonfiguration` | gelockerte Grenze außerhalb von Tests lässt sich nicht bauen | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·F02 | Vorschlag des falschen Beraters angenommen | R20, Vorschlag trägt Bereich und Berater | Vorschlag für fremden Bereich wird abgelehnt | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·F03 | Notaufträge mit Nullkurs möglich | R20, geprüfte Kurstypen; R36 Kursprüfung auch bei Zwang | Nullkurs erzeugt keinen Auftrag, sondern Halt | Stufe 2 | berücksichtigt | offen, Test grün, Teilnachweis fehlt | Belegt · Kurs und Limit |
| 1·F04 | Anteils- und Anzahlgrenze gilt nicht für den Bestand | R22, Ziel-, Kauf- und Bestandsgrenze | Marktbewegung über Toleranz sperrt Zukauf und erzeugt Abbaupflicht | Stufe 2 | berücksichtigt | offen, Test grün, Teilnachweis fehlt (Bereiche) | Belegt · Kurs und Limit |
| 1·F05 | Umschlaggrenze mit Schlusskurs statt Volumen | R21, Prüfbasis am Limit | Umschlag am Limit über der Grenze wird gekürzt | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·F06 | Teilverkauf unter Mindestorder am Limit | R21, R36 Matrix (Mindestorder, Gesamtbestand) | Teilverkauf unter Mindestorder am Limit abgelehnt, Gesamtverkauf erlaubt | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·F07 | „verkauft“ heißt nicht vollständig verkauft | R23, R37 Zustände | Journal meldet nur den Endzustand laut Broker | Stufe 3 | berücksichtigt | offen, Test grün am Papierkonto | Entfällt · Papier |
| 1·F08 | fehlender Vortagskurs still akzeptiert | R20, eigener Zustand „kein Vergleichskurs“ | fehlender Vortag ist kein bestandener Sprungtest | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·F09 | Auftragskennungen kollidieren | R24, zentrale Vergabe aus dem Journal | Notbremse und Umschichtung im selben Lauf vergeben verschiedene Kennungen | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·K01 | KI-Grenzen als freie Argumente | R19, gebundene Budgetkonfiguration | gelockerte KI-Grenze lässt sich nicht bauen | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·K02 | negative Preise, negative Reservierung | R20 | negativer Preis wird beim Laden abgelehnt | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·K03 | ungültige Kalenderdaten | R20 | 31.02. wird abgelehnt | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·K04 | leeres oder fehlendes Kassenbuch setzt Grenzen zurück | R25, R38 Commitprotokoll und Anker | gelöschtes, geleertes oder gekürztes Kassenbuch führt zu Halt | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·K05 | semantisch kaputte Historie akzeptiert | R20, R25, Prüfung der ganzen Historie | Zyklus- oder Summenfehler führt zu Halt | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·K06 | zwei Pfade umgehen die Sperre | R24, Sperre über Dateiidentität, Link-Verbot | zweiter Pfad auf dieselbe Datei wird gesperrt | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·E01 | Konto- und Zugangsdaten im Export | R28 Positivliste und Inhaltsprüfung | Datei mit Geheimnismuster bricht den Export ab | Stufe 2 | berücksichtigt | offen, Test grün (Gate und Export) | – |
| 1·E02 | Link exportiert fremde Inhalte | R24, R28 | Link im Projekt wird nicht gelesen | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·E03 | Festschreibungslauf meldet nie ausgeführte Prüfung | R27 | schreibender Befehl meldet nie „Gate offen“ | Stufe 2 | berücksichtigt | offen | – |
| 1·A01 | Geldoperationen sättigen still | R13, geprüfte Rechnung, Überlauf führt zu Halt | Überlauf ergibt Fehler, keinen gekappten Wert | Stufe 2 | berücksichtigt | geschlossen | – |
| 1·T01 | Zufallstest beweist die Grenzen nicht | R17, R27 Testnamen versprechen nur, was sie prüfen | gezielte Grenzfälle je harter Grenze | Stufe 2 | berücksichtigt | offen, Test grün | – |

**Gesonderte Risiken aus Prüfung 1:**

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1·R01 | Verzeichniseintrag nicht synchronisiert | R29, Kap. 9 | Neuanlage synchronisiert Datei und Verzeichnis | Stufe 2 | berücksichtigt | offen, umgesetzt, Teilnachweis fehlt | Teilnachweis · Journal |
| 1·R02 | Weiterschreiben nach Schreibfehler | R29 Fehler sperren | eingespeister Schreib- und Sync-Fehler sperrt das Objekt | Stufe 2 | berücksichtigt | offen, Test grün | Belegt · Journal |
| 1·R03 | Lesefehler beim Scan übersprungen | R29 | unlesbares Verzeichnis macht den Kodex rot | Stufe 2 | berücksichtigt | offen, Kodex-Test grün, Teilnachweis Export fehlt | – |
| 1·R04 | Export kein konsistenter Snapshot | R28, byte-gleich mit geprüftem Stand | Änderung zwischen Prüfung und Export wird erkannt | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 1·R05 | offenes Gate trotz Laufzeitsperre | R27, Build-Freigabe und Betriebsbereitschaft getrennt | Sperre erscheint als nicht betriebsbereit | Stufe 2 | berücksichtigt | offen | Belegt · Freigabe und Versand |
| 1·R06 | Kurse ohne Datum, rohe Zustände | R20 | Kurs ohne Handelstag, Währung oder Alter wird abgelehnt | Stufe 2 | berücksichtigt | offen, Test grün | Belegt · Kurs und Limit |
| 1·R07 | Genehmigung ist keine Ausführungssicherheit | R33, R34, R35, R37 | Teilausführung, Kurslücke und unbekannter Sendestatus am Papierkonto | Stufe 6 | berücksichtigt | offen | Belegt · Generalprobe |
| 1·R08 | Eigentümerfreigabe nur prozedural | R30, Freigabetypen | Freigabe ohne passenden Hash wird abgelehnt | Stufe 2 | berücksichtigt | offen, Test grün | Belegt · Freigabe und Versand |
| 1·R09 | Preis- und Tokenannahmen keine Anbieterrechnung | R8, Kap. 12, Zählung der ganzen Anfrage | Abgleich mit der Anbieterrechnung im Papierbetrieb | Stufe 5 und 7 | berücksichtigt | offen | – |

## Prüfung 2 – Stand 811aeac (12 Architekturbefunde)

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 2·A01 | Verlustgrenzen als Garantie formuliert; Stopptyp und Limitpflicht im Widerspruch | R33, R34; Kap. 5, 8, 10, 14; Schutzstopp als bewusste Ausnahme, offene Wahl in Kap. 21 | Kurslücke durch den Stopp: Bericht nennt Auslöser und tatsächlichen Verlust; zwingender Ausstieg mit Rest nach der Schrittgrenze | Stufe 6 | berücksichtigt | offen | Entfällt · Kurzfrist |
| 2·A02 | Schutz ab der ersten Sekunde bei Teilausführung unbelegt | R35; Kap. 10 Schutzfrist | 10 Stück beauftragt, 3 gefüllt, Verbindung weg: Zustand „Schutz ungewiss“, Halt und Nachricht; nach Wiederverbindung Abgleich, dann bestätigter Stopp über 3 Stück oder Zwangsverkauf (siehe 3·P2) | Stufe 6 am Papierkonto | berücksichtigt | offen, [Testbroker und Wiederanlauf](befunde/konto.md#kurzfristschutz-am-testbroker) geprüft, Praxisbeleg ausstehend | Entfällt · Kurzfrist |
| 2·A03 | Stopps blockieren reguläre Ausstiege | Kap. 9 Gruppe aus Stopp und Verkauf | Stopp löst während des Verkaufs aus: höchstens der Bestand wird verkauft | Stufe 6 | berücksichtigt | offen | Entfällt · Kurzfrist |
| 2·A04 | zwingende Ausstiege durch freiwillige Regeln blockierbar | R36; Kap. 8 Matrix | Restbestand unter Mindestorder und über Gebührenquote wird zwingend verkauft; Halt sperrt ihn nicht | Stufe 2 | berücksichtigt | offen, Test grün, Teilnachweis fehlt (Kostenbuch) | Entfällt · Kurzfrist |
| 2·A05 | Kostendeckel gegen Zwangsaufträge und tatsächliche Kosten | Kap. 5 Budget, Reservierung, Ausstiegsreserve, Laufzeit-Kostenbuch | ausgeschöpftes Budget blockiert keinen zwingenden Ausstieg; Überschreitung stoppt freiwillige Aufträge | Stufe 3 | berücksichtigt | [geschlossen](#nachweis-2a05) | – |
| 2·A06 | zwölf Papiertrades passen nicht zum Kostenrahmen | Kap. 18: Beobachtung, Evidenz, Ergebnis getrennt; höchstens 18 Monate, sonst „nicht nachgewiesen“ | Auswertung mit 11 Trades nach 18 Monaten ergibt „nicht nachgewiesen“ | Stufe 7 | berücksichtigt | offen | – |
| 2·A07 | „Sicher ohne Risiko“ und 1-%-Grenze keine Garantie | Kap. 1, 5, 18: Ziel statt Garantie, Melde- und Zukaufsregel | Unterschreiten der Schwelle sperrt nur Zukäufe und meldet | Stufe 2 | berücksichtigt | offen | – |
| 2·A08 | gegenseitige Anker ohne atomares Protokoll | R38; Kap. 9 Commitprotokoll, Wiederherstellung, Anker außerhalb | Absturz an jedem Schritt: wiederherstellbar; Kürzung: Halt | Stufe 2 | berücksichtigt | offen, Test grün | Belegt · Journal |
| 2·A09 | Journal, Konto und Broker ohne Zustandsmaschine | R37; Kap. 4, 9, 10 | unbekannter Sendestatus erzeugt keine zweite Order; derselbe Wert in zwei Bereichen; Teilfüllung mit Neustart | Stufe 3 und 6 | berücksichtigt | offen, Test grün am Papierkonto | Entfällt · Papier |
| 2·A10 | Stufe 2 hängt von Stufe 3 ab | Kap. 19: Persistenzbasis in Stufe 2 | entfällt (Reihenfolge) | Stufe 2 Abschluss | berücksichtigt | offen, Persistenzbasis gelegt | – |
| 2·A11 | `cargo metadata` liefert keine wirksamen Lints | R26; Kap. 16 | Verstoß je Target vom Compiler abgelehnt; `std::fs` in reinem Crate rot | Stufe 2 | berücksichtigt | offen, Test grün | – |
| 2·A12 | Dachs-Höchstpreis abgerundet; Freigabebindung unvollständig | R21 Rundung, R30 Freigabetypen; Kap. 7, 10, 18 | 0,144 € wird als 15 Cent reserviert; Echtgeld-Freigabe mit anderem Commit ungültig; Zustimmung nach Ablauf wirkungslos | Stufe 2 und 5 | berücksichtigt | offen, Rundungstest grün | – |

**Weitere Grenzen aus Prüfung 2:**

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 2·W1 | Steuer-, Preis- und Brokerangaben nicht freigegeben | Kap. 13, 15: vor dem Start mit Primärquellen und tatsächlichem Konto prüfen | entfällt (Prüfung vor Stufe 8) | vor Stufe 8 | berücksichtigt | offen | – |
| 2·W2 | Papierbefund ist kein Renditebeweis | R16, Kap. 19 Stufe 8 | entfällt | laufend | berücksichtigt | offen | – |
| 2·W3 | Geheimnisse in erlaubten Dateien | R28 Inhaltsprüfung | Geheimnismuster in verfolgter Datei bricht den Export ab | Stufe 2 | berücksichtigt | offen, Test grün (Gate und Export) | – |
| 2·W4 | Kursalter je Schutzfunktion | Kap. 18 Höchstalter | Nach Fristablauf frischen Kurs belegen und das Verkaufslimit neu berechnen. Ohne Beleg Bereichshalt, Warnung und kein Versand. Gegenproben `befund_2_w4_*` in Papierlauf und Echtversand mit Testbroker. | Stufe 4 | berücksichtigt | [geschlossen](#nachweis-2w4) | – |

## Prüfung 3 – Stand 254e484 (4 Restpunkte)

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 3·P1 | Kauf plus Ausstiegsreserve übersteigt das Monatsbudget | Kap. 5 Formel: Budget umfasst nur Gebühren, Höchstgebühr je Order festgeschrieben, Spread gemessen; begrenzt seit Fassung 4.2 durch die Spreadgrenze (4·B01) | Einstieg mit 250 € bei 6 € Budget und 2 € Höchstgebühr wird genehmigt (4 €); ein zweiter im selben Monat wird abgelehnt | Stufe 3 | berücksichtigt | offen | Eigene Regel · Deckung und Grenzen |
| 3·P2 | Schutzfrist ohne Brokerverbindung nicht erfüllbar | R35, Kap. 10 Zustand „Schutz ungewiss“ mit Halt, Nachricht, Neuversuch und Auflösung nach Wiederverbindung | Verbindung während Teilfüllung weg: Halt und Nachricht sofort; nach Wiederverbindung Stopp bestätigt oder Zwangsverkauf; Halt bleibt bis zur Aufhebung | Stufe 6 am Papierkonto | berücksichtigt | offen, [Testbroker und Wiederanlauf](befunde/konto.md#kurzfristschutz-am-testbroker) geprüft, Praxisbeleg ausstehend | Entfällt · Kurzfrist |
| 3·P3 | Order- und Ausstiegsreserve vermischt | Kap. 10 Tabelle der drei Reservierungen mit Anfang, Änderung und Ende | gefüllter Kauf: Orderreservierung endet, Ausstiegsreserve bleibt; Kauf ohne Füllung: beide enden | Stufe 3 | berücksichtigt | offen | Eigene Regel · Deckung und Grenzen |
| 3·P4 | Absturzprotokoll ohne Teilschreibvorgänge und Absturz in der Wiederherstellung | R38, Kap. 9 Datensatzformat, Quarantäne, wiederholbare Wiederherstellung | unvollständige letzte Zeile wird erkannt und abgeschnitten; fehlerhafte Zeile davor führt zu Halt (präzisiert in 4·B02); Absturz an jedem Schritt der Wiederherstellung ergibt beim nächsten Start dasselbe Ergebnis | Stufe 2 | berücksichtigt | offen, Test grün | Belegt · Journal |

## Prüfung 4 – Stand 0af6db1 (3 Befunde, 2 Testergänzungen)

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 4·B01 | Der Limit-Abstand begrenzt den Spread nicht | Kap. 5 und 18: eigene Spreadgrenze (Vorschlag 0,5 % der Mitte zwischen Bid und Ask), Bid und Ask nicht älter als das Kurshöchstalter, ohne Bid oder Ask kein freiwilliger Auftrag; Kap. 8: zwingende Ausstiege prüfen sie nicht; Spread zählt in Kostenregel und Bewertung | Kauf bei Spread 0,6 % wird abgelehnt; Kauf ohne Ask oder mit veraltetem Bid wird abgelehnt; zwingender Ausstieg bei Spread 2 % läuft | Stufe 3 | berücksichtigt | offen | Belegt · Kurs und Limit |
| 4·B02 | Falsche Prüfsumme in der letzten Zeile beweist keinen Schreibabbruch | Kap. 9: unvollständig und beschädigt getrennt, Bestätigungsgrenze je Datei, automatisch nur nachweislich Unbestätigtes, sonst Halt und geprüftes Reparaturverfahren mit Wolfgangs Freigabe; Quarantäne synchronisiert und byte-gleich geprüft | (1) beschädigte letzte Zeile nach bestätigtem Vorgang führt zu Halt, nichts wird zurückgerollt; (2) Absturz beim unbestätigten Anhängen behandelt nur diesen Eintrag, ein wiederholter Absturz ändert nichts Bestätigtes; (3) vorhandene, aber abweichende Quarantänedatei verhindert das Abschneiden | Stufe 2 | berücksichtigt | offen, Test grün | Belegt · Journal |
| 4·E01 | „Gesamtdeckel“ umfasst nur KI und Gebühren | Kap. 5, 13, 18: umbenannt in „Jahresbudget für KI und Gebühren“; Spread und Fondskosten werden gemessen und berichtet, aber nicht vorab gedeckelt; Kap. 21 Punkt 5 als bewusste Kostenentscheidung für Wolfgang | Bericht weist KI, Gebühren und Spread getrennt aus; Spread wird nie gegen das Jahresbudget gebucht | Stufe 3 | berücksichtigt; Entscheidung bei Wolfgang | offen | – |
| 4·T1 | Meldeweg zum Handy kann ausfallen | Kap. 11: zugestellt erst nach Annahmebestätigung, sonst Protokoll, Wiederholung, Nennung im nächsten Bericht; Halt hängt nie an der Nachricht | Nachrichtendienst nicht erreichbar: Zustellung wird nicht als erfolgt gemeldet, Halt greift trotzdem | Stufe 6 | berücksichtigt | offen | Entfällt · Kurzfrist |
| 4·T2 | Storno nach Teilfüllung | Kap. 10 Reservierungen: frei wird nur der nicht gefüllte Rest | Kauf über 10 Stück, 4 gefüllt, Rest storniert: frei werden nur die Mittel für 6 Stück, die Ausstiegsreserve bleibt | Stufe 3 | berücksichtigt | offen | Belegt · Generalprobe |

## Prüfung 5 – Stand b5f50ce (1 Restpunkt)

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 5·B02 | „Unvollständig“ heißt nicht „unbestätigt“; ein abgebrochenes Schreiben und eine später gekürzte, bestätigte Zeile hinterlassen dieselben Bytes | Kap. 9: Anhangsvermerk mit bestätigtem Stand und geplantem Anhang; gekürzt wird nur, was der Vermerk als unbestätigten Anhang ausweist; sonst Halt und Reparaturverfahren, nichts wird still zurückgesetzt; mehrdeutige Fälle bleiben gesperrt | Pflicht vor Schließen von 4·B02: (1) nach bestätigtem Vorgang Abschlusszeichen der letzten Zeile entfernen: Halt, Budget und Vorgänge unverändert; (2) letzte bestätigte Zeile teilweise kürzen: ebenso; (3) echter Schreibabbruch mit passendem Vermerk wird gekürzt; (4) erneuter Absturz in der Wiederherstellung ändert nichts Bestätigtes | Stufe 2 | berücksichtigt | offen, Test grün | Belegt · Journal |

## Klarstellung Wolfgang – Stand fb66237

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 6·W1 | Ziel ist ein Plus nach allen Kosten; der Betrag ist offen; keine feste Aufteilung; Dachs und Maus arbeiten die Einzelwerte aus | Kap. 1 Ziel und Budget, R15 Paketfreigabe, Kap. 13 und 18 Beträge als Beispiele, Kap. 19 Stufe 2, Kap. 21 und 22 | Festschreibung mit anderem Betrag (z. B. 2.000 €) lädt ohne Codeänderung; eine Festschreibung ohne Wolfgangs Paketfreigabe wird abgelehnt; Bewertung enthält KI, Gebühren, Spread und Fondskosten | Stufe 2 | berücksichtigt | offen | – |

## Prüfung 6 – Stand 665ed4b (Architektur-Befund aus der Prüfung von PR #4)

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 6·N01 | Die Zusage „Cash-Konto, nie Verlust über den Einsatz“ ist vertraglich nicht belegt; die Kundenvereinbarung regelt Fehlbeträge und kostenpflichtige Währungsumrechnung | R33 und Kap. 14 ohne Garantie, mit konkreten Schutzmaßnahmen; Kap. 9 Restrisiko Forderungen (Abgleich je Währung, Halt bei Saldo unter null, Fremdwährung oder unzugeordneter Belastung, kein automatischer Ausgleich); Kap. 13 Kostenarten Umrechnung und Fehlbetrag | Abgleich mit Saldo −0,01 €, mit Saldo in US-Dollar und mit einer unbekannten Belastung führt jeweils zu Halt und Nachricht, ohne Verkauf | Stufe 3, am Papierkonto in Stufe 6 | berücksichtigt | offen, Test grün am Papierkonto | Entfällt · Papier |

## Wunsch Wolfgang – Stand 4b009a0

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 6·W2 | Angekündigte künftige Ereignisse (Sitzungen, Treffen, Zahlen) müssen vorab in die Entscheidung | R39, Kap. 6 Ereigniskalender mit Verlässlichkeit, Bündelung im Terminhorizont, Lagebild; Kap. 7 Feld „termine“ und Pflichtabwägung, Höchstanteil vor Terminen; Kap. 13, 14, 18, 19 | Beleg auf eine Terminkennung, die nicht im Kalender steht, wird verworfen; Kauf im Horizont ohne Abwägung wird verworfen; Kauf über dem Höchstanteil vor Terminen wird gekürzt; verschobener Termin ersetzt den alten Eintrag, das Journal behält beide; zwingender Ausstieg im Horizont läuft | Stufe 4 und 5 | berücksichtigt | offen | – |

## Stand bf852b7 – Wolfgang und Abnahme des Testschritts

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 7·W3 | Nicht voraus sein, sondern beobachten: nach dem Ereignis die tatsächliche Reaktion messen und auf erkennbare Zusammenhänge reagieren | R40, Kap. 6 Beobachtungsjournal (Erwartung, Ergebnis, Reaktion), bestätigte Beobachtung, Zusammenhänge erst ab Mindestfallzahl; Kap. 7 Käufe mit Ereignisbezug nur mit bestätigter Beobachtung als Beleg | Kauf mit Ereignisbezug vor Ablauf des Beobachtungsfensters wird verworfen; Kauf nur mit Vorhersage als Beleg wird verworfen; Zusammenhang mit 9 Fällen erscheint nicht im Lagebild; Erwartung nach dem Termin nachgetragen wird abgelehnt | Stufe 4 und 5 | berücksichtigt | offen | – |
| 7·K01 | Eine Kaufgrenze vor Terminen verkleinert keinen vorhandenen Bestand | Kap. 7: Höchstanteil vor Terminen als Kauf- und Bestandsgrenze (R22), Abbau des Überhangs vor Beginn des Termins als zwingender Ausstieg; misslingt er, Nachricht und keine Zusage einer kleineren Position | gehaltener Wert über der Grenze plus Toleranz beim Eintritt in den Horizont: Zukauf gesperrt, Abbau vor dem Termin; ohne Handelsmöglichkeit bleibt der Rest, Nachricht, Bericht meldet „nicht erreicht“ | Stufe 3 und 4 | berücksichtigt | offen | – |
| 7·W4 | Wert entsteht aus Wirkungsketten: ein Ereignis (etwa ein Angriff) bewegt eine Größe (etwa den Ölpreis) und darüber handelbare Werte | R41, Kap. 6 Wirkungskarte, erste und zweite Ordnung, Reaktionszeit als Grenze, unangekündigte Ereignisse im Beobachtungsjournal; Kap. 7 Feld „kette“ | Kette mit Glied ohne Kartenverweis oder Beobachtung wird verworfen; Kette, deren Größe sich nicht bewegt hat, trägt keinen Kauf; Kauf auf erste Ordnung ohne Beobachtung „noch nicht gefolgt“ wird verworfen; unangekündigte Schlagzeile mit Stichwort legt einen Beobachtungseintrag an | Stufe 4 und 5 | berücksichtigt | offen | – |

## Prüfung 7 – Stand ed5f6aa (PR #5) und f4de9d1 (PR #6) sowie Wolfgang

Maus hat beide Teiländerungen inhaltlich abgenommen. Die Kriterien 8·K01 und 8·K02 gelten als Abnahmekriterien für Stufe 4 und 5; sie behaupten keinen vorhandenen Laufzeitfehler.

| Befund | Kern | Regel / Änderung | Negativtest | Abnahme | Architektur | Technisch | Echt-EUNL |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 8·K01 | Die Beobachtung muss zum konkreten Ereignis und zu den betroffenen Werten passen; ein beliebiger älterer bestätigter Eintrag ist kein Ersatzbeleg | Kap. 6 bestätigte Beobachtung nur für genau dieses Ereignis; Kap. 7 Käufe mit Ereignisbezug | Kauf mit Beleg auf die bestätigte Beobachtung eines anderen Ereignisses wird verworfen; Beleg auf das richtige Ereignis, aber einen nicht betroffenen Wert wird verworfen | Stufe 4 und 5 | berücksichtigt | offen | – |
| 8·K02 | Das Beobachtungsfenster muss auf tatsächlich vorliegenden Marktzeitpunkten beruhen; 30 Minuten an der Rechneruhr belegen keine gemessene Reaktion | Kap. 6: Fenster mit Zeitstempeln der Kurse belegt, fehlende Kurse heißen „nicht bestätigt“ | verzögerte Kurse: nach 30 Minuten Rechnerzeit, aber nur 20 Minuten Kursdaten, ist die Beobachtung nicht bestätigt; Handelspause im Fenster verlängert es; Kursausfall im Fenster lässt sie unbestätigt | Stufe 4 und 5 | berücksichtigt | offen | – |
| 8·I01 | PR #5 und PR #6 ersetzen beide `kodex/aenderung.txt` | Reihenfolge: zuerst PR #5, dann PR #6 auf das aktualisierte Main bringen, Deklaration passend zum verbleibenden Diff (`RefactorOnly`), Gate erneut gegen Main | Gate von PR #6 nach dem Merge von PR #5 läuft gegen das neue Main grün | Integration | berücksichtigt | offen | – |
| 8·W5 | Alle Ereignisse wirken, auch Wetter, Stürme und Klima; jede Quelle gleich behandelt | R39, Kap. 6 Ereignisregister mit fünf Arten (Termine, Vorhersagen, Unternehmensentscheidungen, spontane Ereignisse, langsame Entwicklungen), gemeinsames Format mit Zeitbezug, Verlässlichkeit und Kosten der Quelle; Vorhersagen als Termine; Auswahl nach Relevanz für das Universum | Ereignis ohne Weg in das Universum eines Bereichs bekommt keine Punkte und erscheint nicht im Lagebild; 25 relevante Ereignisse: 20 im Lagebild, 5 nur gezählt; Vorhersage mit Zeitfenster im Horizont löst den Höchstanteil vor Terminen aus; Kauf mit Wahrscheinlichkeit einer Vorhersage als einzigem Beleg wird verworfen; abgeschaltete Quellenart liefert nichts | Stufe 4 und 5 | berücksichtigt | offen | – |
| 8·W6 | Was Firmen tun und wie sie entscheiden, beeinflusst die Kurse | Kap. 6 Unternehmensentscheidungen als gleichrangige Quellenart (Investitionen, Übernahmen, Personalwechsel, Ad-hoc-Mitteilungen, Insidergeschäfte); Pflichtveröffentlichung des Unternehmens gilt als „bestätigt“; Wirkungskette erste Ordnung Unternehmen, zweite Ordnung Zulieferer und Branche | Insiderkauf ohne bestätigte Beobachtung trägt keinen Kauf; Meldung nur aus einer Nachrichtenquelle steht als „angekündigt“ | Stufe 4 und 5 | berücksichtigt | offen | – |
| 8·W7 | Das Gesamtverständnis entscheidet, was gut oder schlecht zu investieren ist, kurz- wie langfristig | R42, Kap. 6 ein gemeinsames Weltbild aus Register, Journal, Wirkungskarte und Zusammenhängen; Lageeinschätzung der Monatsprüfung nur mit Kennungen und nur als Hinweis | Lageeinschätzung mit einer Aussage ohne Kennung wird verworfen; beide Bereiche erhalten dieselbe Lageeinschätzung; ein Kauf, der nur die Lageeinschätzung als Beleg nennt, wird verworfen | Stufe 4 und 5 | berücksichtigt | offen | – |

## Nachweis 2·W4

Die Gegenproben in [#599](https://github.com/Funcry241/DepotSchlopf/pull/599) prüfen das Kursalter vor und nach der Reservierung sowie den Wiederanlauf ohne Doppelversand. Dachs hat den Stand `354d645` [unabhängig geprüft](https://github.com/Funcry241/DepotSchlopf/pull/599#pullrequestreview-6378595517). Linux und Windows waren grün. Die Vereinheitlichung des Limitabstands für Stopp und Frist folgt getrennt.

## Nachweis 2·A05

Die Gegenprobe mit ausreichendem Bargeld und erschöpftem Handelsbudget nimmt die freiwillige Kaufreservierung auf `7ee0ac0` an. Auf `e5b25d8` lehnt das Journal sie wegen des Handelsbudgets ab. Die Prüfung lief mit Rust 1.98.0 in zwei getrennten Checkouts. [Gegenprobe im Forum](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/858#beitrag-858)

Die bestehenden Gegenproben auf `e5b25d8` sind mit `cargo test --locked -p depot_journal --test konto befund_2_a05` grün:

- `befund_2_a05_zwingender_ausstieg_bleibt_bei_budget_null_buchbar`
- `befund_2_a05_geteilter_ausstieg_bucht_nur_mehrkosten_im_verkaufsjahr`
- `befund_2_a05_undatierte_altauftraege_belasten_das_aktuelle_budget`
- `befund_2_a05_budget_rundet_startgeld_je_topf_centgenau_ab`

[Dachs hat 2·A05 unabhängig bestätigt.](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/870#beitrag-870) Der Kostenbuch-Teilnachweis für 2·A04 und die Abgrenzung des Erstkaufs im Echtbetrieb stehen separat aus.
