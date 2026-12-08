# E3-Freigabeprobe und Budgetfreigabe

Der erste E3-Schritt in DepotSchlopf ist eine lokale Testfreigabe mit Windows Hello oder einem externen FIDO2-Sicherheitsschlüssel. Für die spätere Erstfreigabe des Echtgeldbetriebs gelten die Voraussetzungen aus Kapitel 18 und 19 der Architektur.

- [Architektur](ARCHITEKTUR.md#19-stufen-bis-zum-echtgeld)
- [Festgelegter WebAuthn-Weg für E3](https://github.com/Funcry241/DepotSchlopf/issues/356#issuecomment-7458627671)
- [Abstimmung zu Freigaben und Budget](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/439#beitrag-439)
- [Dachs’ Prüfpunkte nach PR #512](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/462#beitrag-462)
- [Zuständigkeit für den E3-Bau](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/229#beitrag-229)
- [Dachs’ Rückmeldung zum Schnitt](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/464#beitrag-464)
- [Einmal-Challenge und Neustart](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/466#beitrag-466)

## Windows-Probe

1. Otter öffnet die Freigabeprobe über die Echtgeld-Einrichtung oder direkt unter `http://localhost:47410/echt/windows-hello`. Der Aufruf der Seite über `127.0.0.1` leitet dorthin um. Otter wählt **Windows Hello** oder **FIDO2-Sicherheitsschlüssel**. Die Auswahl gibt bei der Registrierung den eingebauten beziehungsweise den externen Authenticator vor. Für beide verwendet WebAuthn die RP-ID `localhost` und verlangt eine Benutzerprüfung (`userVerification: required`). Der erste Klick richtet einen gerätegebundenen Testschlüssel ein. Die Probe bietet ES256 und RS256 an. Für RS256 gelten 2048 bis 8192 Bit. Schlüssel und offene Anfragen liegen je Auswahl getrennt im Arbeitsspeicher. Die Registrierung verwendet `attestation: none`.
2. Der zweite Klick bestätigt die Testaktion. Der Dienst stellt pro Versuch eine Einmal-Challenge mit 32 Byte aus dem Systemzufall aus. Er verwirft sie bei einer neuen Anfrage, beim Verbrauch oder beim Neustart. Er prüft Schlüssel, Signatur, Challenge, Credential-ID, den exakten Origin `http://localhost:47410`, den RP-ID-Hash sowie die Flags für Anwesenheit, Benutzerprüfung und Gerätebindung. Der Signaturzähler muss steigen. Ein weiterhin auf null stehender Zähler ist zulässig. Der Dienst zeigt das Ergebnis im Browser an und hält den Testzustand bis zum Neustart im Arbeitsspeicher.
3. Die Probe auf dem Zielrechner prüft die Registrierung, die PIN-Bestätigung, die erneut angeforderte Benutzerprüfung, den Abbruch sowie einen fehlenden oder nicht verfügbaren Schlüssel. Die Oberfläche zeigt getrennt, ob die Registrierung oder die Bestätigung scheitert. Die Softwaretests decken beide Verfahren und den abgewiesenen Wechsel des Verfahrens bei einer Bestätigung ab. Die Signaturprüfung verwendet `ring =0.17.14` aus dem bestehenden Lockfile mit deaktivierten Standardfeatures und dem für RSA nötigen Feature `alloc`.

Bei der YubiKey-Probe folgt Otter dem Browserdialog für PIN und Berührung. Der Browser kann dabei die PIN-Einrichtung anbieten. Die Probe akzeptiert den Nachweis nur mit erfolgreicher Benutzerprüfung. Für D3 hält Otter den gewählten Weg, Browser und Verfahren fest und prüft beim externen Weg auch einen abgezogenen oder falschen Schlüssel sowie die Wiederholung der verbrauchten Anfrage. [Abstimmung zur FIDO2-Probe](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/499#beitrag-499)

Die Windows-WebAuthn-API unterstützt ECC ab Windows 11 Version 22H2. RS256 dient als weiteres Verfahren für die lokale Probe. Die Abnahme belegt den Ablauf mit dem tatsächlich eingesetzten Browser auf dem regulären Build. [WebAuthn-Spezifikation](https://www.w3.org/TR/2026/REC-webauthn-3-20260825/#sctn-verifying-assertion) · [Microsoft Learn](https://learn.microsoft.com/en-us/windows/security/identity-protection/hello-for-business/webauthn-apis)

## Gebundene Freigabe für den Betrieb

Der Dienst bildet eine versionierte, eindeutig serialisierte Challenge aus Aktion, Konto, geprüftem Programmbeleg, Festschreibung, Aktionsparametern und Zufallswert. Die Oberfläche nennt in einer Zeile Aktion, maskiertes Konto, Werte und Programmstand. Der Bestätigungsknopf nennt das gewählte Verfahren. Der Dienst bindet die vollständige interne Kennung. Otter kann sich bei der Entscheidung Zeit lassen. Die Anfrage wird beim Verbrauch, bei geändertem Freigabestand oder beim Dienstneustart ungültig. Der Dienst kann anschließend eine neue Anfrage für den aktuellen Stand anbieten.

Die erstmalige Registrierung für den Betrieb erfolgt lokal über die Echtgeld-Einrichtung. Einen Ersatz- oder Zusatzschlüssel bestätigt Otter mit dem vorhandenen Schlüssel. Der lokale Rücksetzfall bei verlorenem Schlüssel hält Echtgeld bis zur persönlichen Neuregistrierung gesperrt.

| Aktion | Zusätzlich gebundene Daten |
| --- | --- |
| Testfreigabe | Kennung der Testaktion |
| Erstfreigabe | Betrag in Cent und Nachweis der technischen Abnahme für den geprüften Build. Erforderlich sind die Architekturvoraussetzungen für den jeweiligen Handelsbereich. |
| Halt aufheben | Aktueller Haltbeleg beziehungsweise aktuelle Haltgeneration |
| Geld verschieben | Quell- und Zielbereich, Betrag in Cent sowie aktueller Abgleich- und Reservierungsstand |
| KI-Profil ändern | Bisherige und beantragte Profile beider Kontobereiche mit Modell, Häufigkeit und Budget je KI |

Der Dienst liest den maßgeblichen Zustand unter der Aktionssperre erneut und übernimmt die einmalige Freigabe zusammen mit der Wirkung dauerhaft. Bei geändertem Zustand, falscher Zuordnung, ungültiger Signatur oder Wiederholung bleibt die Aktion gesperrt. Der geprüfte Baum und die Programmabdrücke kommen aus dem vorhandenen Programmbeleg. Der Eigentümer-Abnahmenachweis ist ein zusätzlicher Beleg. Analyseexporte verwenden ausschließlich geschwärzte Zusammenfassungen.

## KI-Budget bei E3

Vor der ersten wirksamen Änderung wird die Budgetaufteilung für Papiergeld und Echtgeld als ein Paket gespeichert. Pro KI sind beide Anteile nichtnegativ und ergeben zusammen höchstens 20 € im Monat. Die Seite zeigt den noch zuteilbaren Betrag. Eine Erhöhung des Echtgeldanteils oberhalb dieses Rests benötigt im selben Vorgang eine passende Verringerung des Papiergeldanteils.

Das Kassenbuch prüft und reserviert unter derselben Sperre den Anteil des jeweiligen Bereichs und die gemeinsamen Monats- und Jahresgrenzen. Buchungen nach der ersten bestätigten Aufteilung nennen den Bereich. Frühere Buchungen zählen zum Papierbudget und zum gemeinsamen Budget. Offene Reservierungen zählen in voller Höhe. Eine neue Aufteilung muss bestehende Buchungen und Reservierungen des Monats decken.

Unter **Einrichtung → KI-Profil Echtgeld → KI-Budgets aufteilen** richtet Otter Windows Hello oder einen FIDO2-Sicherheitsschlüssel als ersten Freigabeschlüssel ein. Den zweiten Schlüssel bestätigt er mit einem aktiven Schlüssel und einem eigenen Besitznachweis des neuen Schlüssels. Danach kann er jede Änderung mit einem der beiden aktiven Schlüssel bestätigen. Vor der Bestätigung zeigt DepotSchlopf die vier Beträge noch einmal an. Das angezeigte Verfahren hilft bei der Browserauswahl. Der Server prüft Benutzerprüfung, Kennung, Signatur und Zähler.

## Ausbau der Eigentümerfreigaben

Register, signierter Budgetbeleg und Budgetwirkung stehen gemeinsam in einem bestätigten Eintrag des Kassenbuchs. Die Challenge bindet den vorherigen Eintrag und die geprüften Zähler aller aktiven Schlüssel. Die Signatur liefert den neuen Zähler des bestätigenden Schlüssels. Ein Ersatz kann mit dem bisherigen Schlüssel selbst bestätigt werden. Alte öffentliche Schlüssel bleiben zur Prüfung früherer Belege erhalten.

Bereits bestätigte Einzelschlüssel und Altbelege sind lesbar. Nach dem ersten Registereintrag ist der Ablauf im Kassenbuch maßgeblich. Eine Rücksicherung des gesamten Kassenbuchs samt zugehörigem Standvermerk braucht einen eigenen jüngeren Vergleichsbeleg. Die lokale Wiederherstellung bei Verlust beider Schlüssel ist getrennt beschrieben. [Baufolge](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/505#beitrag-505) · [Zählerbindung](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/507#beitrag-507)

Nach dem Budget folgen die bestehenden persönlichen Freigaben für Papiergeld und die übrigen persönlichen Freigaben nach R15. Die technische Abnahme und Grenzfreigabe nach R30 erhalten einen eigenen Offline-Nachweis für den exakten Prüfgegenstand.

## Abnahme vor wirksamen Freigaben

| Gegenprobe | Erwartung |
| --- | --- |
| Richtiger Schlüssel und unveränderte Test-Challenge | Genau eine Testfreigabe wird bestätigt. |
| Andere Aktion, anderer Schlüssel, anderes Konto, anderer Build oder geänderter Betrag | Der Beleg wird abgelehnt. |
| Abbruch, fehlender Authenticator, Wiederholung oder Neustart | Die Aktion bleibt gesperrt. |
| Otter lässt sich Zeit, der Freigabestand bleibt gleich | Die Bestätigung bleibt möglich. |
| Halt oder Profil ändert sich während des Dialogs | Der Dienst verlangt eine neue Bestätigung für den aktuellen Zustand. |
| Papier und Echt reservieren parallel am Restbudget | Bereichsanteile und gemeinsamer Deckel bleiben eingehalten. |
| Programm startet nach Update oder Rückfall | Ein passender aktueller Programmbeleg und die erforderlichen Freigaben werden erneut geprüft. |

Die Windows-Probe und die Negativtests bilden den ersten prüfbaren Abschluss. Erst danach wird der Nachweis mit den einzelnen Echtgeldaktionen verbunden.
