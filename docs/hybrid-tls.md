# Hybrider Schlüsselaustausch für HTTPS

Sammler und Berater setzen im jeweiligen HTTPS-Agenten den AWS-LC-Anbieter
von Rustls explizit. Für TLS 1.3 steht X25519MLKEM768 an erster Stelle.
Die Gegenstelle entscheidet mit. Klassische Gruppen wie X25519 und TLS 1.2
bleiben verfügbar. Der Client startet bei Fehlern keinen zweiten Versuch
mit gelockerter Zertifikatsprüfung. Vertrauensanker, Zeitgrenzen und das
Weiterleitungsregeln bleiben erhalten.

Auch der Windows-Download des Ollama-Archivs nutzt diese Einstellung.
Die lokalen HTTP-Aufrufe bleiben unverändert. Die Einstellung sagt nichts
über die von einzelnen Diensten tatsächlich ausgewählte Gruppe aus. Der
lokale Modellzugriff, die IBKR-Schnittstelle, Hello, YubiKey, Journal,
Updates und Sicherungen erhalten dadurch keinen zusätzlichen Schutz.
Es gibt keinen prozessweiten Anbieterwechsel.

## Prüfung und Betrieb

Mit `cargo test --locked -p depot_sammler -p depot_berater`
prüfen beide Crates die Gruppenreihenfolge am tatsächlich gebauten Agenten.
Bei Updates von ureq oder Rustls die explizite Anbieterwahl erneut prüfen,
da ureq diese Schnittstelle als unversioniert kennzeichnet.

Eine separate Linux-Probe verwendete die Anbieter beider Agenten und einen
lokalen Rustls-Server mit temporärem Zertifikat. Je Agent gelangen je 50
TLS-Handshakes mit einem Server, der nur X25519MLKEM768 bzw. nur X25519
zuließ. Die ausgewählte Gruppe wurde nach dem Handshake geprüft.
Das war eine einmalige Speicherprobe ohne externe Dienste.

AWS-LC bringt nativen Code mit. Vor Übernahme den Windows-x64-Build und
Linux mit der festgeschriebenen Lockdatei prüfen. Bei Inkompatibilität
die Änderung samt Manifesten und Festschreibung als Einheit zurücknehmen.

## Abhängigkeiten

ureq verwendet rustls-no-provider mit rustls-webpki-roots. Alle drei
Agenten setzen den Anbieter explizit. Die bestehende direkte Nutzung von
ring außerhalb von TLS bleibt erhalten.

Die MIT-Lizenz des Projekts deckt fremde Bestandteile nicht ab.
aws-lc-rs 1.20.0 und aws-lc-sys 0.48.0 enthalten eigene LICENSE-Dateien
mit den Bedingungen der übernommenen Bestandteile, darunter ISC,
Apache-2.0, MIT und BSD-3-Clause. Vor einer Binärweitergabe die
Lizenztexte und Urheberhinweise der eingebundenen Komponenten beilegen.
Dieser PR enthält Quellcode und Abhängigkeitsverweise, keine Binärdateien.
