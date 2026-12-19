# Hybrider Schlüsselaustausch für HTTPS

Sammler und Berater setzen im jeweiligen HTTPS-Agenten den AWS-LC-Anbieter
von Rustls explizit. Für TLS 1.3 steht X25519MLKEM768 an erster Stelle.
Die Gegenstelle entscheidet mit. Klassische Gruppen wie X25519 und TLS 1.2
bleiben verfügbar. Der Client startet bei Fehlern keinen zweiten Versuch
mit gelockerter Zertifikatsprüfung. Vertrauensanker, Zeitgrenzen und das
Weiterleitungsverbot bleiben erhalten.

Die Einstellung gilt nur für diese beiden HTTPS-Agenten. Sie sagt nichts
über die von einzelnen Diensten tatsächlich ausgewählte Gruppe aus. Der
lokale Modellzugriff, die IBKR-Schnittstelle, Hello, YubiKey, Journal,
Updates und Sicherungen erhalten dadurch keinen zusätzlichen Schutz.
Es gibt keinen prozessweiten Anbieterwechsel.

## Prüfung und Betrieb

Mit `cargo test --locked -p depot_sammler -p depot_berater https_bevorzugt_hybrid`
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
