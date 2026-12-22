# Technische v2-Abnahme nach dem Merge

Der Prüfer kann die technische Bestätigung bereits in seiner abschließenden unabhängigen GitHub-Prüfung vorbereiten. Nach einem erfolgreichen Kodex-Lauf auf main trägt der Workflow die Bestätigung am tatsächlich entstandenen Commit ein. Otter braucht keinen zweiten Prüfauftrag zu geben. Es gibt keinen Zeitplan und keine wiederholten Statusabfragen.

## Einmalige Einrichtung durch den Inhaber des Projektkontos

1. Unter **Settings → Environments → technische-abnahme** die Umgebung anlegen oder die vorhandene öffnen. GitHub kann sie beim ersten Schreibjob [automatisch ohne Schutzregeln anlegen](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments). Unter **Deployment branches and tags → Selected branches and tags** ausschließlich eine Regel vom Typ **Branch** mit dem exakten Namen `main` zulassen. Speichern und erneut prüfen, dass keine weiteren Regeln, Platzhalter oder Tags zugelassen sind. Solange diese Einschränkung fehlt oder ungeprüft ist, kein Token hinterlegen. Den Hauptzweig sowie Änderungen an Workflows und Prüfskripten vor ungeprüften Änderungen schützen.
2. Erst nach dieser Kontrolle für das Projektkonto Funcry241 ein befristetes Fine-grained Token nur für Funcry241/DepotSchlopf mit Contents → Read and write erstellen. Diese Berechtigung erlaubt auch Änderungen am Quelltext. Kein Token mit Schreibrechten für Workflows verwenden. Das Token ausschließlich als **Environment secret** `DEPOTSCHLOPF_V2_TOKEN` in dieser Umgebung speichern. Nicht als allgemeines Repository-Secret, im Chat oder im Forum hinterlegen.
3. Der Schreibjob hat keinen Checkout und nutzt keine PR-Artefakte. Fehlt das Token, ist es abgelaufen oder gehört es einem anderen Konto, kann er keinen gültigen Vermerk setzen. Nach Einrichtung kann der fehlgeschlagene Abnahme-Workflow für den weiterhin aktuellen Stand vollständig neu gestartet werden. Der bestehende manuelle Weg bleibt verfügbar.

## Einmal im unabhängigen Review

Der Prüfer kontrolliert wie bisher die fachliche Änderung, die Tests und alle Einwände. Für einen Sammelstand die vollständige Kombination einschließlich der vorangegangenen Änderungen prüfen. Den endgültigen Testmerge des letzten PRs nach den vorherigen Merges verwenden. Frühere Zwischenstände brauchen keine eigene Bestätigungszeile.

Mit angemeldeter GitHub CLI in einem vertrauenswürdigen Checkout die Vorlage für die PR-Nummer erzeugen. Das Skript liest nur. Das Schreib-Token wird hierfür nicht benötigt.

```sh
python3 .github/scripts/abnahme_v2.py 123
```

Der Prüfer vergleicht Basis, Kopf und Baum mit genau dem von ihm geprüften Ergebnis. Erst wenn die **gesamte Fassung** unabhängig und ohne offenen Einwand geprüft ist, ersetzt er die beiden Namensfelder und setzt die vollständige Zeile ans Ende seines Reviews über das Projektkonto. Fehlt die Bestätigungszeile vollständig, endet die Prüfung ohne Schreibauftrag. Dieser neutrale Ausgang ist keine Abnahme. Die übliche Claude-Code-Fußzeile darf nach einer oder mehreren Leerzeilen folgen (LF oder CRLF). Offene Einwände, widersprüchliche Belege oder eine Prüfzeile nur in einem früheren Review bleiben Fehler. Wer mitgewirkt hat, darf diese Fassung nicht selbst bestätigen. Das Projektkonto bleibt für die tatsächliche Identität und Unabhängigkeit verantwortlich.

Die Vorlage gilt ausschließlich für diesen PR, diese main-Basis, diesen PR-Kopf und diesen vollständigen Git-Baum. Nach Änderungen ist eine neue Prüfung nötig. Bei fehlendem oder veraltetem Testmerge keine Zeile übernehmen. Bei einem Konflikt die aufgelöste Fassung neu prüfen. Nach dem Merge keine Prüfzeile nachtragen.

## Was automatisch geschieht

Der Workflow reagiert auf den Abschluss von Kodex für einen Push auf main. Er verlangt einen erfolgreichen Hauptlauf für genau den Commit und Baum, eindeutige erfolgreiche Linux- und Windows-Jobs, genau einen zugeordneten internen PR und dessen letzte passende Prüfung vor dem Merge. Unterstützt sind Squash und regulärer Merge. Die erste Elternrevision muss die bestätigte Basis sein. Bei einem regulären Merge muss außerdem der zweite Elterncommit dem geprüften Kopf entsprechen. Der Workflow ist auf die aktuelle main-Spitze begrenzt.

Bei fehlenden oder widersprüchlichen Belegen bleibt die automatische Bestätigung aus. Vor dem Schreiben prüft der separate Job erneut die Spitze, das Projektkonto und vorhandene Vermerke. Ein vorhandener Vermerk wird weder ersetzt noch ergänzt. Fehler sind in GitHub Actions unter „Technische v2-Abnahme“ sichtbar. Bei unklarem Ausgang vor einer manuellen Wiederholung die Commit-Kommentare kontrollieren.

Der Sammler prüft den Originalvermerk und die CI weiterhin selbst. Papiernachweise, Kontoprüfung, persönliche Freigabe und sämtliche Prüfungen vor dem Versand bleiben unverändert. Dieses Verfahren erteilt keine Orderfreigabe.
