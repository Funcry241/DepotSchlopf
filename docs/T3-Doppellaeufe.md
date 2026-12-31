# T3 · Alte PR-Läufe und doppelte Arbeit

**Empfehlung vom 31.12.2026** · Abbruchregel beibehalten. In keinem zuordenbaren Fall erreichte der Nachlauf 60 Sekunden. Ein zusätzlicher Startaufschub würde auch den letzten Stand verzögern. Kein Vorschlag zur Änderung der Pflichtprüfungen.

## Nachrechnung zu T1

Die 20 Kodex-PR-Läufe aus T1 (53012219883 bis 53026874629, Auswahl gemäß T1) hatten 20 verschiedene head_sha. Im jeweils letzten Versuch hatten die 266 Jobs mit Schritten innerhalb ihres Laufs eindeutige Namen. 53026874629 hatte einen zweiten Versuch. Über identische Testfälle in verschiedenen Jobs sagt die Namensprüfung nichts aus.

Sechs Läufe wurden abgebrochen. Für vier gab es in der Stichprobe einen späteren Stand desselben Zweigs. Zeiten in Sekunden ab created_at des nächsten Laufs bis zum letzten completed_at eines Prüfjobs ohne die beiden Sammeljobs kodex und kodex-windows bzw. bis updated_at des alten Laufs.

| Alter Lauf | Nächster Lauf | Prüfjobs | Gesamt |
|---|---|---:|---:|
| 53012219883 | 53012924680 | 16 | 53 |
| 53016906142 | 53018790375 | 11 | 23 |
| 53024239038 | 53024444413 | 5 | 15 |
| 53024444413 | 53024933563 | 0 | 13 |

In allen vier Fällen endete zuletzt ein Sammeljob. Für 53012924680 und 53018790375 fehlt der Nachfolger in der Stichprobe. Die Zuordnung über Zweig und Zeit beweist keinen Abbruchgrund. Überlappung misst keine Wartezeit des Folgelaufs. Bereits verbrauchte Rechnerzeit vor einem neuen Push lässt sich durch schnelleren Abbruch nicht zurückholen.

## Auslöser und Grenzen

- kodex.yml gruppiert PRs nach Nummer und bricht den Vorgänger ab. Push-Läufe auf main bleiben getrennt. Die 20 zeitlich passenden Basisläufe (gleicher Zweig, Startabstand unter 10 s) prüfen den Kandidaten mit dem Kodex des Basisstands. Bei allen vier Paaren war die alte Basisprüfung vor dem neuen Lauf fertig.
- Bei zwölf grünen Läufen griff der bestehende Windows-Update-Filter achtmal. Viermal lief das Update. Linux-Update lief zwölfmal als eigene Plattformprüfung. Der Windows-Pfadfilter belegt keine Entbehrlichkeit der Linux-Prüfung. Die separate v2-Gegenprobe ist bei PRs auf Änderungen ihres Workflows oder ihrer Prüfscripte begrenzt.
- Vorher und bei unveränderter Regel beträgt der Median der zwölf grünen Läufe 18:13 Minuten. Rechnerische Änderung 0 s. Kein neuer Messlauf. Auswirkungen auf die Warteschlange anderer PRs sind offen.
