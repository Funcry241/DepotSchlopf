# Update und beschädigte Bauordner

Unter Windows liegt der Bauordner je Projekt unter
`%LOCALAPPDATA%\DepotSchlopf\depotschlopf-<Kennung>\bau-update`.
Die Prüfkopie bleibt in TEMP. Der Updater prüft Abbruchvermerke an beiden
Orten. Alte Bauordner in TEMP werden weder kopiert noch gelöscht.
Der erste Windows-Bau am neuen Ort ist ein vollständiger Neubau.
Plane dafür Zeit und Platz ein. Die Frist vor dem ersten Auftrag gilt weiter.
Auf anderen Systemen bleibt die temporäre Ablage erhalten. Vor dem
vollständigen Gate prüft er `bau-update` sowie die Unterziele
`kodex-sonde` und `auftragsprobe`. Zwei Befunde lösen einen Wechsel aus.

- Unter `debug/build/serde_core-<16 Hexziffern>` liegen die Cargo-Belege
  `output` und `root-output`, aber `out/private.rs` fehlt.
- Eine Cargo-Sperrdatei im Debug-Profil belegt das Bauziel und die
  vorhandene `CACHEDIR.TAG` hat eine ungültige Signatur.

Fehlt die Kennung bei sonst intakten Cargo-Spuren, bleibt es bei einem
Hinweis. Der Ersatz selbst braucht eine gültige Kennung.

Eine teilweise Bereinigung des temporären Verzeichnisses oder ein
unterbrochener Bau kommt als Ursache infrage. Im Linux-Nachbau mit Cargo
1.98 und serde_core 1.0.229 führte das Entfernen der erzeugten Datei nach
`cargo check` bei Clippy zum Fehler. In einem schon angelegten Ziel fehlte
auch nach erfolgreichem Bau die Kennung. Die Ursache des Windows-Vorfalls
vom 31.12.2026 bleibt offen.

## Einmaliger Neubau

Bei eindeutigem Schaden bleibt der alte Ordner unverändert stehen.
`bau-update-neu.status` reserviert exklusiv den einzigen Ersatz.
Cargo selbst erzeugt das zuvor nicht vorhandene Ziel `bau-update-neu`.
Beide Ziele teilen sich einen Elternordner, sodass der bestehende
Abbruchvermerk auch beim Ersatz greift. Der Updater prüft vorher, ob
mindestens die logische Größe des Altbaums plus 2 GiB frei ist, mindestens
aber 8 GiB. Das ist eine Schätzung. Der Platz wird nicht reserviert.

Bei einem vorhandenen Primärziel baut Cargo zuerst nur depot_kodex.
Scheitert dieser Bau mit Cargo-Code 101 bei unveränderter Kopie, startet
cargo run einmal mit einem leeren Ersatz. Auch ein Quellfehler kann
diesen Versuch auslösen. Abbruch, Signal und Fristablauf erlauben ihn nicht.
Ein vorhandener Ersatz wird nie durch ein drittes Ziel ergänzt.
Das volle Gate läuft höchstens einmal. Bei unveränderter Kopie kann der Updater
das technisch intakte Ersatzziel auch nach einer regulären Ablehnung
(Exitcode 1) für spätere Updates bestätigen. Das gilt auch bei erneutem
Code 101 nach Vorbaufehler 101. Ein Quellfehler ist vor dem Neubau nicht
allein am Code vom Verlust einer generierten Datei zu unterscheiden. Der aktuelle Stand bleibt
abgelehnt. Die Statusdatei bestätigt ausschließlich den Bauordner.
Nur nach bestandenem Gate folgt die Datenprobe im selben Ziel.
Sicherung, Freigaben, Frist, Git-Wechsel und Rückfall bleiben unverändert.
Ein fehlgeschlagener Test oder ein erst während des Gates auftretender
Schaden führt zum Abbruch. Es gibt keine automatische Testwiederholung.

## Wenn das Update anhält

- Bei belegten Sperren warte auf das Ende der beteiligten Prozesse.
  Bei Verknüpfungen prüfe beide Ablagepfade einschließlich ihrer Vorfahren.
  Der Updater lehnt auch Windows-Reparse-Points auf diesem Pfad ab.
  Verwende für Updates ein lokales, nur dem Benutzer zugängliches
  temporäres Verzeichnis. Pfadprüfungen und kooperierende Sperren können
  einen Tausch durch einen fremden Prozess zwischen Prüfung und
  Cargo-Start nicht vollständig ausschließen.
- Bei zu wenig oder unbekanntem Platz bleibt der alte Ordner erhalten.
  Prüfe das Laufwerk der Bauablage.
- Bei unterbrochenem Neubau, fehlendem Status zum Ersatz oder erneutem
  Schaden hält das Update an. Bewahre das Protokoll auf. Prüfe zuerst
  die Ursache und kläre einen offenen Prozessabbruch gesondert.
  Schreibe weder die Cargo-Kennung noch den Status von Hand.
- Es gibt keine zeitgesteuerte Bereinigung. Nach bestätigtem Neubau kann
  der alte Ordner separat archiviert werden. Soll die gesamte Bauablage
  neu entstehen, verschiebe nach Prüfung ausschließlich die vorhandenen
  Einträge `bau-update`, `bau-update-neu` und `bau-update-neu.status`
  zusammen in einen eigenen freien Archivordner. Prüfe zuvor die exakte
  projektbezogene Bauablage, die Inhalte und mögliche Verknüpfungen.
  Dazu müssen sämtliche Updates, Prüfungen und Cargo-Prozesse beendet
  sein. Andere Einträge, insbesondere Abbruchvermerke, bleiben bestehen.

Die Änderung wirkt erst, wenn der installierte Updater sie enthält.
