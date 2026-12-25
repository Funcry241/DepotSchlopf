# B6.5 · Auswahl unter damaligen DAX-Mitgliedern

Der Analyseexport stellt dem festen Zehnerkorb eine historische Auswahl gegenüber. Die Tabelle in `crates/depot_sim/src/rueckschau/ausstiegsvergleich/haltedauer/dax/bestand.rs` enthält 68 Mitgliedschaftszeiträume mit 62 verschiedenen ISIN. Der Anfangsbestand gilt ab 01.01.2015. Die rechte Grenze ist der erste Tag außerhalb des Index. Bei einem Wiedereintritt beginnt ein neuer Zeitraum. Der Kalender endet am 25.12.2026 und muss vor einer Fortschreibung geprüft werden.

Es zählen die regulären 30 bzw. ab 20.09.2021 die 40 Mitglieder am Kaufdatum. Der Tag der Bekanntgabe ändert die Auswahl noch nicht. Rein technische zusätzliche Aufnahmen für einen Handelstag bei Abspaltungen gehören nicht zum Auswahlraum. Ein Beispiel ist [Siemens Energy im September 2020](https://stoxx.com/auserplanmasige-anpassung-im-dax-index/). Das Verfahren misst die Auswahl unter diesen Mitgliedern, es bildet weder die Indexgewichte noch die DAX-Rendite nach.

Die Kursfenster enden am Vorabend oder früher. Auch vor dem Eintritt belegte Kurse derselben Gattung dürfen das Signal bilden. Nur Mitglieder kommen in den Rang. Bei fehlender Vorgeschichte eines Mitglieds bleibt der betreffende Rang offen. Ein verfehltes Limit bleibt bar. Fehlt der spätere Kurs des Gewinners, rückt niemand nach. Ein Indexaustritt löst keinen Verkauf aus. Kursbrüche sperren die betroffenen Fenster, unterschiedliche ISIN werden nie automatisch verkettet.

Die Abstände zu EUNL und zum Mittel der Einzelversuche werden getrennt für 30 und 40 Mitglieder ausgewiesen. Damit bleibt der Nenner pro Teilperiode gleich. Die beiden Rechnungen verwenden die bestehenden Regeln für Kurse bzw. Bruttodividenden. Überlappende Fenster, fehlende Schlusskurse nach Abgängen und ungeklärte Kapitalmaßnahmen können das Ergebnis verzerren. Der Bericht ist keine Freigabe und ändert weder Aufträge noch die Beobachtungsliste.

## B6.6 · Inventur im selben Export

Je Zeitraum stehen ISIN, Beginn, Ende, fehlende und fällige Xetra-Schlüsse, erste und letzte Kurslücke, unterbrochene Übergänge, Dividendenabdeckung und der Prüfbedarf beim Austritt in einer Zeile. Vorlauf bis 251 Handelstage, für EUNL 200. Nachlauf bis 60 Handelstage. Der Suchbereich zwischen erster und letzter Lücke kann belegte Tage enthalten. Die Abschnitte überlappen sich und dürfen nicht als eindeutige Fehlertage summiert werden.

Der bisherige Sammler deckt aus dem historischen Bestand nur die zehn Papieraktien ab. Für 52 weitere ISIN muss B6.6 die Verfügbarkeit außerhalb des regulären Abrufs prüfen. Der Export zählt die tatsächlich vorliegenden lokalen Belege. Ein fehlender Kurs vor der Erstnotiz kann sachlich richtig sein. Ein fehlender Dividendenbeleg beweist keine Nullzahlung. Keine zusätzlichen Netzabrufe.

Für die weitere Beschaffung zuerst die ISIN auf Börsenplatz, Laufzeit und frühere Symbole abgleichen. Danach unbereinigte Schlüsse und Dividenden sowie bei Kapitalmaßnahmen Umtauschverhältnis, Ausgleich, Restanspruch und Zahlungstag belegen. Bei Wirecard folgen auf den DAX-Austritt am 24.08.2020 noch Monate bis zum [letzten Xetra-Handelstag am 07.01.2021](https://www.cashmarket.deutsche-boerse.com/resource/blob/2398170/3530bf77147d95237abbfa00a56b0c00/data/Del_Announcement.pdf). Weder Null noch der letzte verfügbare Kurs darf einen fehlenden Abgangsbeleg ersetzen.

## Quellen zum Kalender

- [Früherer Bestand mit ISIN](https://www.geldfeld.de/i/dax.php) und [STOXX, historische DAX-Wechsel, Seiten 4–5](https://www.stoxx.com/document/Indices/Common/Indexguide/Historical_Index_Compositions.pdf). Zwischen dem Bestand von Juni 2013 und Anfang 2015 ist dort kein regulärer Wechsel verzeichnet.
- [Deutsche Börse, eingereichte Aktien](https://www.eurex.com/resource/blob/208558/73380f63a5f163080f02073d34ef893f/data/Info_002_DB1_en.pdf) und [Linde, Austausch zur plc](https://stoxx.com/auserplanmasige-anpassung-der-linde-ag-in-dax/).
- Qiagen mit ISIN-Wechseln am [30.01.2024](https://www.eurex.com/resource/blob/3835454/a13c98f78fc80b03018670114c2fe4ef/data/Info_001_%20QIA_de.pdf), [29.01.2025](https://www.wienerborse.at/en/news/vienna-stock-exchange-news/qiagen-reverse-stock-split-isin-change-01292025/) und [08.01.2026 auf Xetra](https://www.cashmarket.deutsche-boerse.com/cash-en/Stay-Informed/newsroom/Xetra-Frankfurt-Newsboard/XETR-ISIN-Change-Qiagen-N.V.-4887974).
- [Fresenius](https://www.fresenius.com/de/faq) wechselte am 13.08.2026 von DE0005785604 zu DE000FRE5EN2.
- STOXX bestätigte für [September](https://stoxx.com/stoxx-gibt-neuzusammensetzung-der-dax-blue-chip-indizes-bekannt-3-sep-2026/) und [Dezember 2026](https://stoxx.com/stoxx-gibt-neuzusammensetzung-der-dax-blue-chip-indizes-bekannt-3-dez-2026/) jeweils unveränderte reguläre DAX-Mitglieder.
