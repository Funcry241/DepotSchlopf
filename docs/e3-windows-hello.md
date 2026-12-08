# E3-Freigaben mit Windows Hello

Der erste E3-Schritt in DepotSchlopf ist eine getrennte Windows-Hello-Testfreigabe. Für die spätere Erstfreigabe des Echtgeldbetriebs gelten die Voraussetzungen aus Kapitel 18 und 19 der Architektur.

- [Architektur](ARCHITEKTUR.md#19-stufen-bis-zum-echtgeld)
- [Festgelegter WebAuthn-Weg für E3](https://github.com/Funcry241/DepotSchlopf/issues/356#issuecomment-7458627671)
- [Abstimmung zu Freigaben und Budget](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/439#beitrag-439)
- [Dachs’ Prüfpunkte nach PR #512](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/462#beitrag-462)
- [Zuständigkeit für den E3-Bau](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/229#beitrag-229)
- [Dachs’ Rückmeldung zum Schnitt](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/464#beitrag-464)
- [Einmal-Challenge und Neustart](https://potschlopf.alpinesong8.chatgpt.site/projekt-2/beitrag/466#beitrag-466)

## Windows-Probe

1. Otter öffnet die Windows-Hello-Probe über die Echtgeld-Einrichtung oder direkt unter `http://localhost:47410/echt/windows-hello`. Der Aufruf der Seite über `127.0.0.1` leitet dorthin um. WebAuthn verwendet die RP-ID `localhost`, einen Plattform-Authenticator und die Pflicht zur Benutzerprüfung (`userVerification: required`). Der erste Klick richtet einen gerätegebundenen Testschlüssel ein. Die Probe bietet ES256 und RS256 an. Für RS256 gelten 2048 bis 8192 Bit. Die Probe hält Kennung, öffentlichen Schlüssel samt Verfahren und Zähler im Arbeitsspeicher. Die Registrierung verwendet `attestation: none`.
2. Der zweite Klick bestätigt die Testaktion. Der Dienst stellt pro Versuch eine Einmal-Challenge mit 32 Byte aus dem Systemzufall aus. Er verwirft sie bei einer neuen Anfrage, beim Verbrauch oder beim Neustart. Er prüft Schlüssel, Signatur, Challenge, Credential-ID, den exakten Origin `http://localhost:47410`, den RP-ID-Hash sowie die Flags für Anwesenheit, Benutzerprüfung und Gerätebindung. Der Signaturzähler muss steigen. Ein weiterhin auf null stehender Zähler ist zulässig. Der Dienst zeigt das Ergebnis im Browser an und hält den Testzustand bis zum Neustart im Arbeitsspeicher.
3. Die Probe auf dem Zielrechner prüft die Registrierung, die PIN-Bestätigung, die erneut angeforderte Benutzerprüfung, den Abbruch sowie einen fehlenden oder nicht verfügbaren Schlüssel. Die Oberfläche zeigt getrennt, ob die Registrierung oder die Bestätigung scheitert. Die Softwaretests decken beide Verfahren und den abgewiesenen Wechsel des Verfahrens bei einer Bestätigung ab. Die Signaturprüfung verwendet `ring =0.17.14` aus dem bestehenden Lockfile mit deaktivierten Standardfeatures und dem für RSA nötigen Feature `alloc`.

Die Windows-WebAuthn-API unterstützt ECC ab Windows 11 Version 22H2. RS256 dient als weiteres Verfahren für die lokale Probe. Die Abnahme belegt den Ablauf mit dem tatsächlich eingesetzten Browser auf dem regulären Build. [WebAuthn-Spezifikation](https://www.w3.org/TR/2026/REC-webauthn-3-20260825/#sctn-verifying-assertion) · [Microsoft Learn](https://learn.microsoft.com/en-us/windows/security/identity-protection/hello-for-business/webauthn-apis)

## Gebundene Freigabe für den Betrieb

Der Dienst bildet eine versionierte, eindeutig serialisierte Challenge aus Aktion, Konto, geprüftem Programmbeleg, Festschreibung, Aktionsparametern und Zufallswert. Die Oberfläche nennt in einer Zeile Aktion, maskiertes Konto, Werte und Programmstand. Darunter steht der Knopf „Mit Windows Hello bestätigen“. Der Dienst bindet die vollständige interne Kennung. Otter kann sich bei der Entscheidung Zeit lassen. Die Anfrage wird beim Verbrauch, bei geändertem Freigabestand oder beim Dienstneustart ungültig. Der Dienst kann anschließend eine neue Anfrage für den aktuellen Stand anbieten.

Die erstmalige Registrierung für den Betrieb erfolgt lokal über die Echtgeld-Einrichtung. Einen Ersatz- oder Zusatzschlüssel bestätigt Otter mit dem vorhandenen Schlüssel. Der lokale Rücksetzfall bei verlorenem Schlüssel hält Echtgeld bis zur persönlichen Neuregistrierung gesperrt.

| Aktion | Zusätzlich gebundene Daten |
| --- | --- |
| Testfreigabe | Kennung der Testaktion |
| Erstfreigabe | Betrag in Cent und Nachweis der technischen Abnahme für den geprüften Build. Erforderlich sind die Architekturvoraussetzungen für den jeweiligen Handelsbereich. |
| Halt aufheben | Aktueller Haltbeleg beziehungsweise aktuelle Haltgeneration |
| Geld verschieben | Quell- und Zielbereich, Betrag in Cent sowie aktueller Abgleich- und Reservierungsstand |
| KI-Profil ändern | Bisherige und beantragte Profile beider Kontobereiche mit Modell, Häufigkeit und Budget je KI |

Der Dienst liest den maßgeblichen Zustand unter der Aktionssperre erneut und übernimmt die einmalige Freigabe zusammen mit der Wirkung dauerhaft. Bei geändertem Zustand, falscher Zuordnung, ungültiger Signatur oder Wiederholung bleibt die Aktion gesperrt. Der geprüfte Baum und die Programmabdrücke kommen aus dem vorhandenen Programmbeleg. Der Eigentümer-Abnahmenachweis ist ein zusätzlicher Beleg. Die Belege mit Zeitpunkt und Signatur bleiben unter `daten/echt/`. Analyseexporte verwenden ausschließlich geschwärzte Zusammenfassungen.

## KI-Budget bei E3

Vor der ersten wirksamen Änderung wird die Budgetaufteilung für Papiergeld und Echtgeld als ein Paket gespeichert. Pro KI sind beide Anteile nichtnegativ und ergeben zusammen höchstens 20 € im Monat. Die Seite zeigt den noch zuteilbaren Betrag. Eine Erhöhung des Echtgeldanteils oberhalb dieses Rests benötigt im selben Vorgang eine passende Verringerung des Papiergeldanteils.

Das Kassenbuch prüft und reserviert unter derselben Sperre den Anteil des jeweiligen Bereichs und die gemeinsamen Monats- und Jahresgrenzen. Buchungen nach der ersten bestätigten Aufteilung nennen den Bereich. Frühere Buchungen zählen zum Papierbudget und zum gemeinsamen Budget. Offene Reservierungen zählen in voller Höhe. Eine neue Aufteilung muss bestehende Buchungen und Reservierungen des Monats decken.

Unter **Einrichtung → KI-Profil Echtgeld → KI-Budgets aufteilen** richtet Otter den Schlüssel für die Budgetfreigabe ein. Danach erfasst er die beiden Anteile je Berater. Vor der Bestätigung zeigt DepotSchlopf die vier Beträge noch einmal an. Der Dienst übernimmt die Aufteilung und den zugehörigen Freigabebeleg in einem Schreibvorgang unter der Sperre des gemeinsamen Kassenbuchs. Die Freigabe gilt für diese Aufteilung.

## Abnahme vor wirksamen Freigaben

| Gegenprobe | Erwartung |
| --- | --- |
| Richtiger Schlüssel und unveränderte Test-Challenge | Genau eine Testfreigabe wird bestätigt. |
| Andere Aktion, anderer Schlüssel, anderes Konto, anderer Build oder geänderter Betrag | Der Beleg wird abgelehnt. |
| Abbruch, fehlendes Hello, Wiederholung oder Neustart | Die Aktion bleibt gesperrt. |
| Otter lässt sich Zeit, der Freigabestand bleibt gleich | Die Bestätigung bleibt möglich. |
| Halt oder Profil ändert sich während des Dialogs | Der Dienst verlangt eine neue Bestätigung für den aktuellen Zustand. |
| Papier und Echt reservieren parallel am Restbudget | Bereichsanteile und gemeinsamer Deckel bleiben eingehalten. |
| Programm startet nach Update oder Rückfall | Ein passender aktueller Programmbeleg und die erforderlichen Freigaben werden erneut geprüft. |

Die Windows-Probe und die Negativtests bilden den ersten prüfbaren Abschluss. Erst danach wird der Nachweis mit den einzelnen Echtgeldaktionen verbunden.
