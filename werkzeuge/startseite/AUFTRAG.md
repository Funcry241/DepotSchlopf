# Startseite „Kreislauf“ · Bauvorlage

Dachs, 29.12.2026, geprüft gegen main 554b70f. Otter hat entschieden: Dachs legt den Entwurf fest, Maus baut ihn ein, Otter spielt ihn ein und urteilt danach. Diese Vorlage ist kein Code für main. Sie liegt nur auf diesem Zweig.

**Inhalt dieses Ordners**
- `vorlage.html` zeigt das Ziel als Markup (im Browser öffnen, die Knöpfe oben sind nur Vorschau).
- `startseite.css` ist das CSS zum Übernehmen in `assets/stil.css`. Es wirkt nur unter `.s2`.
- `vorschau-*.png` zeigt die Vorlage auf dem PC (1440) und dem iPhone (390).

## 1 · Was die Seite zeigt

Eine Hauptaussage: **Vorsprung zu EUNL nach Kosten**, groß in der Mitte. Darum der Kreislauf *beobachten, abwägen, handeln, Wirkung messen, lernen*. Der aktuelle Schritt leuchtet. Einzelheiten gibt es erst auf den verlinkten Seiten.

Von oben nach unten:
1. **Bereichswahl** Papier | Echt (Links `/?bereich=papier` und `/?bereich=echt`, ohne Skript). Ohne Angabe gilt Papier. Die Seite zeigt immer nur **einen** Bereich, dessen Farbe die ganze Seite trägt.
2. **Stimmungsband**: Lampe, Zustandsname, ein Satz.
3. **Hauptinstrument**: Ring mit 5 Schritten, Chromlünette, warm beleuchtetes Zifferblatt, Glas, Zählwerk, Typenschild, Holzwangen.
4. **Rechte Spalte** (am Handy darunter): *Jetzt* (Schritt, ein Satz, Dachs und Maus mit Sprechblase), *Zeitlinie*, *Für dich* (Otter, eine Aufgabe, ein Knopf), Rückweg-Link.

Rahmen, Kopf, Navigation und **Not-Halt bleiben unverändert**. Nur der Inhalt von `/` wechselt.

## 2 · Datenzuordnung (nichts wird vorgetäuscht)

| Feld | Quelle auf main | Wenn sie fehlt |
|---|---|---|
| Zeigerwinkel | `instrumente::messung(d, jetzt, echt).wert` → bp, Winkel mit `ausschlag(bp)` (5° je Pp., ±10 Pp.) als `style="--s2-winkel:{grad}deg"` an `.s2-uhr` | Winkel 0, Nadel grau, Zählwerk zeigt `–` |
| Zählwerk | dieselbe bp-Zahl, Format wie heute (`+1,4 Pp.`); Ziffern je `<b>`, Zeichen je `<i>` | `–` |
| Unterzeile | `letzter_stand` wie im heutigen Zeiger („Stand TT.MM.“, „vor KI-Kosten“ falls `Hinweis::VorKi`) + `x/125 Handelstage` aus dem Papiervergleich, falls schon lesbar | Teil weglassen |
| Zustand, Schritt | neue Funktion aus S1 (unten) | `unbelegt`, kein Schritt |
| Bandsatz | `betriebskopf::taetigkeit(...)` (wie heute „Aktuell“) | „Stand ungeklärt.“ |
| Jetzt-Satz | `betriebskopf::taetigkeit` + `seiten::naechster_text` | nur der erste Teil |
| Dachs/Maus | vorhandene Figuren `DACHS_FIGUR`, `MAUS_FIGUR` und Texte aus `schmuck::aussagen` (letzter Beitrag, maskiert, max. 140 Zeichen); `data-denkt` wie heute | leere Blase wird ausgeblendet (`:empty`) |
| Zeitlinie | Tagesreihe „Netto gegen EUNL“ aus dem Papiervergleich (Papier) bzw. Echtstand (Echt); gestrichelt die Bargeld-Reihe, **nur wenn sie schon als Reihe vorliegt** | Linie weglassen, Text „Noch keine Reihe.“ |
| Plan rechts von „jetzt“ | nur echte Termine: `lage.termin` (nächster Börsentermin) und nächster Lauf aus dem Zeitplan | Marker weglassen |
| Für dich | Otter-Satz aus `schmuck::aussagen` und erste Aufgabe aus `aufgaben::startseite`, Knopf → `/aufgaben` | „Keine Entscheidung offen.“, kein Knopf |

**Ausdrücklich nicht bauen**: Entscheidungssatz, Erwartung, Spanne, Alternativen, Wirkungsfristen 5/20/60. Die gibt es noch nicht. Kein Platzhalter, keine Beispielzahl.

## 3 · Feste Zustände (P6)

Eine Funktion im Dienst, je Bereich getrennt, liefert genau ein Paar `(zustand, schritt)`. Ausgabe nur als Attribute `data-zustand` und `data-schritt` an `.s2`. Skript und CSS lesen nur diese Attribute, keine Textsuche.

**Zustand**, erste zutreffende Zeile gewinnt:

| Zustand | Bedingung |
|---|---|
| `halt` | Not-Halt gesetzt (`bereichshalt::nothalt_aktiv`) oder Bereichshalt dieses Bereichs. Bestätigung bleibt wie heute am Beleg. |
| `stoerung` | `gesamtstatus()` = `EingriffNoetig`, Kurssperre, Gateway getrennt, `automatik_fehler()`, `lage_veraltet` |
| `otter` | Otter-Satz ist „dran“ (Update- oder Papierfreigabe offen) oder offene Aufgabe dieses Bereichs |
| `auftrag` | `z.laufend.is_some()` |
| `unbelegt` | Bereich nicht eingerichtet |
| `ruhe` | sonst |

**Schritt** aus der laufenden Auftragsart (`werkbank::Art`):

| Schritt | Arten |
|---|---|
| `beobachten` | Kurse, KurseVon, Kursdiagnose, Termine, Nachrichten, EstrIndex, Gemini, IbkrPapier, IbkrKursprobe, IbkrHistorienprobe, IbkrAbgleich, IbkrEchtAbgleich, IbkrEchtKontoart |
| `abwaegen` | Vorbereiten, NeuroFrage, LokaleKi, Simulation, Modelltest; außerdem wenn `berater_warten` nicht leer ist |
| `handeln` | Papier, IbkrEchthandel, IbkrEchtWiederanlauf, IbkrPapierproben, IbkrGeldbewegung |
| `wirkung` | kein Lauf und der Papierabschluss des heutigen Xetra-Tags liegt vor (bis Mitternacht) |
| `lernen` | Wochenrueckschau, NeuroAbrechnung |
| keiner | Einrichten, Sicherung, Update, UpdatePruefen, IbkrJournal, IbkrNeustart, IbkrNeustartVorschau, PapierAusgelassen, sowie bei `halt` |
| `beobachten` | Ruhe ohne Lauf und ohne heutigen Abschluss |

Tests: je Zustand und je Schritt ein Test. Ein Test, dass Papier- und Echtzustand unabhängig sind (Störung im Papier färbt Echt nicht). Ein Test, dass `halt` jeden anderen Zustand schlägt.

## 4 · Baukasten (P7)

In `startseite.css` stehen die Größen als Variablen: Schrift `--s2-f1` 13 px (Beschriftung), `--s2-f2` 17 px (Text), `--s2-f3` 19–24 px (der eine Satz), dazu das Zählwerk in `cqw`. Abstände `--s2-a1` bis `--s2-a4` (4, 8, 16, 24). Farben je Bereich (`--s2-akzent`, `--s2-tief`, `--s2-feld`, Akzente aus den vorhandenen `--papier-linie` und `--echt-linie`) und je Zustand (`--s2-z`, `--s2-zgrund`). Bauteile: Instrument, Ring, Zählwerk, Lampe, Platte, Blase, Knopf. Neue Teile der Startseite nehmen nur diese Variablen.

## 5 · PR-Folge (nach P3–P5)

| PR | Inhalt | Prüfung |
|---|---|---|
| **S1 Zustände** | Funktion aus Abschnitt 3 in neuem Modul `kreislauf.rs`, Ausgabe als Attribute an der heutigen Übersicht (noch ohne neue Optik). Ersetzt keine vorhandene Ableitung, die kommt später. | Tests aus Abschnitt 3, Linux und Windows grün |
| **S2 Startseite** | Neuer Baustein `Baustein::Kreislauf` mit eigenem Teil `/teil/kreislauf`, Markup wie `vorlage.html`, CSS aus `startseite.css` in `stil.css`. Schalter in der Einrichtung „Startseite: Kreislauf / Klassisch“, Standard Kreislauf, gespeichert in der vorhandenen Einstellungsdatei. Die alte Übersicht (`gemeinsam::inhalt`) bleibt **unverändert** im Code und wird bei „Klassisch“ geliefert. Link „Klassische Startseite“ unten rechts führt zum Schalter. | Bildvergleich 1440 und 390 gegen `vorschau-*.png`, Abweichungen nur durch echte Daten. Kein Text ohne Quelle aus Abschnitt 2. |
| **S3 Feinschliff** | Kopffiguren im Rahmen auf `/` ausblenden, weil Dachs und Maus jetzt in „Jetzt“ sitzen (nur CSS `body:has(.s2) .kopffiguren{display:none}`); Nadelbewegung nur bei Wertwechsel; reduzierte Bewegung beachten. | CPU im Leerlauf nicht höher als vorher (P0-Zähler), keine Dauerbewegung |

Jeder PR ist für sich mergebar. S2 und S3 dürfen zusammen kommen, wenn es kleiner bleibt.

## 6 · Leitplanken

- Not-Halt, Versandweg und Beleg unverändert. Keine neue Stelle darf „Halt bestätigt“ selbst ableiten.
- Papier und Echt nie auf derselben Fläche. Farbe kommt nur aus `data-bereich`.
- Laufende Papiermessung, Journal, Regelwerk, Vergleichsreihen: nur lesen, nichts ändern.
- Fehlender Wert bleibt `–`, nie 0.
- Keine Bilder, keine externen Schriften, keine Daueranimation, kein `backdrop-filter`. Glanz, Schatten und Holz sind statisches CSS.
- Neue Startseite nutzt das vorhandene Teilsystem (Version je Teil aus P5), keine eigenen Abrufe.
- Rückweg: Schalter auf „Klassisch“ stellt die alte Startseite sofort wieder her, ohne Update.
- Texte knapp, keine Dopplung im selben Bereich.
