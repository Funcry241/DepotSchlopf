use super::*;
use depot_dienst::werkbank::Auftrag;
use depot_journal::{ibkr_abruf, postausgang};

#[test]
fn aufgaben_stehen_einmal_und_nur_auf_ihrer_seite() -> Result<(), String> {
    let ort = ordner()?;
    let jetzt = donnerstag(11, 0)?;
    let dienst = dienst(ort.clone(), false);
    let hier = get(&dienst, "/aufgaben", jetzt);
    let live = get(&dienst, "/papier/", jetzt);
    let einrichtung = get(&dienst, "/papier/einrichtung", jetzt);
    for id in ["ntfy-app", "papierkonto", "echtkonto", "journal"] {
        let suche = format!("class=\"aufgabe\" id=\"{id}\"");
        assert_eq!(hier.matches(&suche).count(), 1, "{id}");
        assert!(!live.contains(&suche), "{id}");
        assert!(!einrichtung.contains(&suche), "{id}");
    }
    for ziel in [
        "/aufgaben/ntfy-app",
        "/echt/einrichtung",
        "/ibkr-papier",
        "/ausfuehren",
    ] {
        assert_eq!(hier.matches(&format!("action=\"{ziel}\"")).count(), 1);
    }
    assert!(!hier.contains("Echtkonto zuordnen</strong> · Echtgeld · Nötig"));
    assert!(hier.contains("Echtkonto zuordnen</strong> · Echtgeld</summary>"));
    assert!(!hier.contains("Persönliche Bestätigung testen"));
    assert!(!hier.contains("IB Gateway anmelden"));
    assert!(get(&dienst, "/echt/", jetzt).contains("href=\"/aufgaben#echtkonto\""));
    let gemeinsam = get(&dienst, "/einrichtung", jetzt);
    for seite in [&live, &hier, &gemeinsam, &einrichtung] {
        let nav = seite
            .split_once("class=\"nav-seiten\"")
            .and_then(|(_, rest)| rest.split_once("</nav>"))
            .ok_or("Hauptnavigation fehlt")?
            .0;
        assert!(!nav.contains("/aufgaben"));
    }
    assert!(hier.contains("href=\"/einrichtung\" aria-current=\"page\""));
    assert!(hier.contains("Zurück zur Einrichtung"));
    assert!(gemeinsam.contains("href=\"/aufgaben\">Deine Aufgaben"));
    assert_eq!(gemeinsam.matches("/teil/aufgabenliste").count(), 1);
    assert!(!gemeinsam.contains("/teil/aufgabenzahl"));
    assert!(!live.contains("/teil/aufgabenliste"));
    let zahl = get(&dienst, "/teil/aufgabenzahl", jetzt);
    assert_eq!(zahl.split("\r\n\r\n").last(), Some(" · 3"));
    let pfad = ort.join("daten/aufgaben-journal.txt");
    assert!(!pfad.exists());
    let bestaetigen = |token| {
        behandle(
            &dienst,
            &Attrappe::default(),
            &formular_post("/papier/aufgaben/ntfy-app", &format!("t={token}")),
            jetzt,
        )
    };
    assert_eq!(status(&bestaetigen("falsch"))?, 403);
    assert!(!pfad.exists());
    assert_eq!(status(&bestaetigen(TOKEN))?, 303);
    let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
    assert_eq!(status(&bestaetigen(TOKEN))?, 303);
    assert_eq!(fs::read(&pfad).map_err(|e| e.to_string())?, vorher);
    let neu = super::dienst(ort.clone(), false);
    let hier = get(&neu, "/aufgaben", jetzt);
    assert!(hier.contains(
        "id=\"ntfy-app\"><summary><strong>ntfy-App installieren</strong> · Gemeinsam · Erledigt"
    ));
    assert!(!hier.contains("App ist installiert</button>"));
    assert!(!ort.join("daten/journal.txt").exists());
    Ok(())
}

#[test]
fn einrichtung_zeigt_nur_faellige_schritte_und_keine_entwarnung_bei_lesefehlern()
-> Result<(), String> {
    let ort = ordner()?;
    let daten = ort.join("daten");
    let d = dienst(ort, false);
    let t = donnerstag(11, 0)?;
    d.sperre().zeitplan.an = true;
    fs::write(daten.join("ibkr-papierkonto.txt"), "DU12345").map_err(|e| e.to_string())?;
    let pruefe = |ziele: &[&str]| {
        let liste = get(&d, "/teil/aufgabenliste", t);
        let kopf = get(&d, "/teil/front", t);
        let karten = get(&d, "/aufgaben", t);
        let n = ziele.len();
        assert!(
            liste.contains(&format!("Deine Aufgaben</a> ({n})")),
            "{liste}"
        );
        assert_eq!(liste.matches("class=\"aufgabenschritt\"").count(), n);
        assert_eq!(liste.matches("href=\"/aufgaben#").count(), n);
        assert_eq!(liste.contains("Alles erledigt"), n == 0);
        assert!(kopf.contains(&format!("data-faellig=\"{n}\"")));
        assert!(!liste.contains("/einrichtung") && !liste.contains("<form"));
        for ziel in ziele {
            let link = format!("href=\"/aufgaben#{ziel}\"");
            assert!(liste.contains(&link) && kopf.contains(&link));
            assert!(karten.contains(&format!("class=\"aufgabe\" id=\"{ziel}\" open")));
        }
        let seite = get(&d, "/einrichtung", t);
        assert!(
            seite.contains(
                liste
                    .split_once("\r\n\r\n")
                    .map_or(liste.as_str(), |(_, inhalt)| inhalt)
            )
        );
    };
    pruefe(&["journal", "ntfy-app"]);
    depot_journal::Journal::einrichten(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    pruefe(&["ntfy-app"]);
    let post = formular_post("/aufgaben/ntfy-app", &format!("t={TOKEN}"));
    assert_eq!(status(&behandle(&d, &Attrappe::default(), &post, t))?, 303);
    pruefe(&[]);
    fs::write(daten.join("aufgaben-journal.txt"), "unlesbar").map_err(|e| e.to_string())?;
    for ziel in [
        "/teil/aufgabenliste",
        "/einrichtung",
        "/teil/front",
        "/teil/aufgaben",
    ] {
        let html = get(&d, ziel, t);
        assert!(html.contains("Aufgaben nicht lesbar"), "{ziel}");
        assert!(!html.contains("Alles erledigt") && !html.contains("Keine fällige Aufgabe"));
        assert!(!html.contains("Du musst gerade nichts tun."));
    }
    fs::remove_file(daten.join("ibkr-papierkonto.txt")).map_err(|e| e.to_string())?;
    let rest = get(&d, "/teil/aufgabenliste", t);
    assert!(
        rest.contains("Aufgaben nicht lesbar") && rest.contains("href=\"/aufgaben#papierkonto\"")
    );
    Ok(())
}

#[test]
fn verbindung_und_poststau_erzeugen_nur_die_belegten_meldungen() -> Result<(), String> {
    let ort = ordner()?;
    let konto = "DU12345";
    let jetzt = donnerstag(11, 0)?;
    let dienst = dienst(ort.clone(), false);
    let daten = ort.join("daten");
    fs::write(daten.join("ibkr-papierkonto.txt"), konto).map_err(|e| e.to_string())?;
    ibkr_abruf::port_verweigert(&ort, konto, jetzt).map_err(|e| e.to_string())?;
    ibkr_abruf::gateway_geschlossen(&ort, konto, jetzt).map_err(|e| e.to_string())?;
    let aufgaben = get(&dienst, "/aufgaben", jetzt);
    assert!(aufgaben.contains("IB Gateway anmelden</strong> · Papiergeld · Nötig"));
    assert!(aufgaben.contains("Gateway-Programm wählen"));
    let kopf = get(&dienst, "/teil/kopf", jetzt);
    let sichtbar = kopf
        .split("<details id=\"betriebsdetails\">")
        .next()
        .ok_or("Kopf fehlt")?;
    assert!(!sichtbar.contains("wartet auf die Verbindung zum IB Gateway"));
    assert_eq!(sichtbar.matches("data-heute").count(), 1);
    ibkr_abruf::vermerken(&ort, konto, Some((jetzt, depot_kern::Cent::NULL)))
        .map_err(|e| e.to_string())?;
    let aufgaben = get(&dienst, "/aufgaben", jetzt);
    assert!(aufgaben.contains(
        "id=\"gateway\"><summary><strong>IB Gateway anmelden</strong> · Papiergeld · Erledigt"
    ));
    assert!(!aufgaben.contains("Gateway-Programm wählen"));
    let spaeter = donnerstag(11, 16)?;
    assert!(!get(&dienst, "/aufgaben", spaeter).contains("IB Gateway anmelden</strong>"));
    let ausgang = daten.join("postausgang");
    fs::create_dir_all(&ausgang).map_err(|e| e.to_string())?;
    fs::write(ausgang.join("ueberlauf.json"), b"{}").map_err(|e| e.to_string())?;
    assert!(postausgang::staut_sich(&daten).map_err(|e| e.to_string())?);
    assert!(get(&dienst, "/teil/kopf", spaeter).contains("Handy-Nachrichten stauen sich."));
    assert!(
        !get(&dienst, "/aufgaben", spaeter)
            .contains("IB Gateway anmelden</strong> · Papiergeld · Nötig")
    );
    Ok(())
}

#[test]
fn kopf_zeigt_fuer_jede_laufende_art_einen_satz() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let jetzt = donnerstag(12, 0)?;
    for (art, erwartet) in [
        (Art::Einrichten, "Papierjournal ein"),
        (Art::Kurse, "jüngsten Börsenkurse"),
        (Art::Kursdiagnose, "warum der Kursabruf"),
        (Art::KurseVon(Boerse::Xetra), "von Xetra"),
        (Art::KurseVon(Boerse::Nyse), "US-Börsen"),
        (Art::Termine, "Börsentermine"),
        (Art::Nachrichten, "Schlagzeilen"),
        (Art::EstrIndex, "Vergleichszins"),
        (Art::IbkrPapier, "Verbindung zum Papierkonto"),
        (Art::IbkrJournal, "für das IBKR-Papierkonto"),
        (Art::IbkrAbgleich, "mit IBKR ab"),
        (Art::Gemini, "sortiert die eingegangenen Nachrichten"),
        (Art::NeuroFrage, "passenden Belegen"),
        (Art::NeuroAbrechnung, "Kosten der Belegsuche"),
        (Art::Vorbereiten, "nächsten Handelstag"),
        (Art::Wochenrueckschau, "die Woche zurück"),
        (Art::Simulation, "Entscheidung mit den Beratern"),
        (Art::Papier, "Handelstag im Papierdepot"),
        (Art::Papierdiagnose, "Stand des Papierhandels"),
        (Art::Sicherung, "lokalen Daten"),
        (Art::PapierAusgelassen, "Papiertag ist ausgefallen"),
        (Art::UpdatePruefen, "nach einer neuen Version"),
        (Art::Update, "spielt die neue Version"),
    ] {
        d.sperre().laufend = Some(Auftrag {
            nr: 1,
            kennung: "test".into(),
            art,
            anlass: Anlass::Hand,
            start: jetzt,
            ende: None,
            erfolg: None,
            protokoll: Vec::new(),
            hinweis: None,
            frueher: Frueher::Nein,
            update_pause: None,
            kursbeleg: None,
        });
        let html = get(&d, "/teil/kopf", jetzt);
        let satz = html
            .split_once("data-taetigkeit><strong>")
            .and_then(|(_, h)| h.split_once("</strong>"))
            .map(|(h, _)| h)
            .ok_or("Kopfsatz fehlt")?;
        assert!(satz.contains(erwartet), "{art:?}: {satz}");
        assert!(satz.ends_with('.'));
        assert!(html.contains("<details id=\"betriebsdetails\"><summary>"));
    }
    Ok(())
}

#[test]
fn kopf_nennt_den_tatsaechlich_geplanten_papierabgleich() -> Result<(), String> {
    let ort = ordner()?;
    let daten = ort.join("daten");
    let konto = "DU12345";
    let ordner = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    fs::write(daten.join("ibkr-papierkonto.txt"), konto).map_err(|e| e.to_string())?;
    let journal = ordner.join("journal.txt");
    depot_journal::Journal::einrichten(&journal).map_err(|e| format!("{e:?}"))?;
    depot_journal::Journal::oeffnen(&journal)
        .and_then(|mut j| j.eroeffne_ibkr_papier(konto, depot_kern::Cent(100_000)))
        .map_err(|e| format!("{e:?}"))?;
    fs::write(ordner.join("abgleich-zeitplan.txt"), "an;18:10\n").map_err(|e| e.to_string())?;
    let angehalten = dienst(ort.clone(), false);
    let zeit = donnerstag(12, 0)?;
    let start = ordner.join("abgleich-zeitplan-start.txt");
    let satz = "den nächsten Papierabgleich mit IBKR am 05.11.2026 um 18:10 Uhr";
    let aus = get(&angehalten, "/teil/kopf", zeit);
    assert!(aus.contains("Der Zeitplan ist aus"));
    assert!(!aus.contains(satz));
    assert!(angehalten.schritt(donnerstag(18, 10)?).is_none());
    assert!(!start.exists());

    let d = dienst(ort, false);
    {
        let mut z = d.sperre();
        let tag = zeit.frankfurt_tag().ok_or("Tag")?;
        z.zeitplan = Zeitplan {
            an: true,
            ..morgenplan_test()
        };
        z.boersen = vec![Boerse::Xetra];
        z.erledigt.setze(Art::Termine, tag);
        z.erledigt.setze(Art::KurseVon(Boerse::Xetra), tag);
    }
    assert!(get(&d, "/teil/kopf", zeit).contains(satz));
    assert!(!start.exists());
    fs::write(&start, "2026-11-05\n").map_err(|e| e.to_string())?;
    assert!(get(&d, "/teil/kopf", zeit).contains("Börsentermine am 06.11.2026 um 07:20 Uhr"));
    fs::remove_file(&start).map_err(|e| e.to_string())?;
    fs::write(ordner.join("abgleich-zeitplan.txt"), "aus;18:10\n").map_err(|e| e.to_string())?;
    assert!(!get(&d, "/teil/kopf", zeit).contains("nächsten Papierabgleich mit IBKR"));
    Ok(())
}

#[test]
fn erstfreigabe_bleibt_ohne_abnahme_rein_lesend() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let jetzt = donnerstag(11, 0)?;
    let dienst = dienst(ort.clone(), false);
    let pfad = "/aufgaben/erstfreigabe";
    assert!(!get(&dienst, "/aufgaben", jetzt).contains(pfad));
    let bereich =
        Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let danach = get(&dienst, "/aufgaben", jetzt);
    assert!(danach.contains(pfad));
    assert!(danach.contains("Echt-Gateway anmelden</strong> · Echtgeld · Nötig"));
    assert!(!danach.contains("Echtkonto zuordnen</strong>"));

    let hier = get(&dienst, pfad, jetzt);
    assert!(hier.contains("Versand gesperrt"));
    assert!(hier.contains("Der Broker wurde nicht abgefragt"));
    assert!(!hier.contains("U61723"));
    assert!(!bereich.daten().join("journal.txt").exists());
    Ok(())
}

#[test]
fn erstfreigabe_und_versand_lassen_sich_nicht_als_freies_formular_ausloesen() -> Result<(), String>
{
    let ort = ordner()?;
    let d = dienst(ort.clone(), true);
    let zeit = donnerstag(11, 0)?;
    let senden = |a: &Anfrage| status(&behandle(&d, &Attrappe::default(), a, zeit));
    for art in [
        "ibkr_echthandel",
        "ibkr_echt_wiederanlauf",
        "ibkr_papierproben",
    ] {
        assert_eq!(
            senden(&formular_post(
                "/ausfuehren",
                &format!("t={TOKEN}&art={art}")
            ))?,
            400
        );
    }
    for ziel in ["/echt/erstfreigabe/anfrage", "/echt/erstfreigabe/antwort"] {
        assert_eq!(senden(&formular_post(ziel, &format!("t={TOKEN}")))?, 403);
        let lokal = |inhalt: &str| {
            anfrage(
                "POST",
                ziel,
                &[
                    ("Host", "localhost:47410"),
                    ("Origin", "http://localhost:47410"),
                    ("Content-Type", "application/x-www-form-urlencoded"),
                ],
                inhalt,
            )
        };
        assert_eq!(senden(&lokal("t=alt"))?, 403);
        assert_eq!(
            senden(&lokal(&format!("t={TOKEN}&betrag=100000&freigabe=01")))?,
            409
        );
    }
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!ort.join("daten/echt/journal.txt").exists());
    Ok(())
}

#[test]
fn rote_lampe_und_aufgaben_zaehlen_dieselben_sperren() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let daten = d.wurzel.join("daten");
    let konto = "DU12345";
    fs::write(daten.join("ibkr-papierkonto.txt"), konto).map_err(|e| e.to_string())?;
    ibkr_abruf::port_verweigert(&d.wurzel, konto, donnerstag(10, 0)?).map_err(|e| e.to_string())?;
    ibkr_abruf::gateway_geschlossen(&d.wurzel, konto, donnerstag(10, 0)?)
        .map_err(|e| e.to_string())?;
    for zeit in [donnerstag(10, 1)?, donnerstag(10, 16)?] {
        let liste = get(&d, "/teil/aufgaben", zeit);
        let anzahl = liste.matches(" · Nötig</summary>").count();
        let anzeige = get(&d, "/teil/front", zeit);
        assert!(anzeige.contains(&format!("data-faellig=\"{anzahl}\"")));
        assert!(anzeige.contains("href=\"/aufgaben#gateway\""));
        assert!(anzeige.contains("Papiergeld · "));
        for seite in ["/echt/", "/papier/", "/", "/einrichtung", "/aufgaben"] {
            let html = get(&d, seite, zeit);
            assert_eq!(html.matches("action=\"/not-halt\"").count(), 1);
            assert!(html.contains(&format!("data-faellig=\"{anzahl}\"")));
        }
    }
    assert!(
        depot_journal::bereichshalt::pruefe_gatewaykonten(&daten, 4001, &[konto.into()]).is_err()
    );
    let spaet = get(&d, "/teil/front", donnerstag(12, 0)?);
    assert!(spaet.contains("/aufgaben#gateway-konten"));
    assert!(spaet.contains("HALT"));
    Ok(())
}

#[test]
fn dunkle_papierzeile_und_not_halt_auch_bei_fehlern() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let zeit = donnerstag(11, 0)?;
    let start = get(&d, "/", zeit);
    assert_eq!(start.matches("--papier-grund:").count(), 1);
    assert!(start.contains("--papier-grund:#251b1d;"));
    assert!(start.contains("--text:#efe6d3;"));
    let seite = get(&d, "/papier/gibt-es-nicht", zeit);
    assert!(seite.starts_with("HTTP/1.1 404"));
    assert_eq!(seite.matches("data-pilz").count(), 1);
    let fremd = text(&behandle(
        &d,
        &Attrappe::default(),
        &anfrage("GET", "/", &[("Host", "fremd.invalid")], ""),
        zeit,
    ));
    assert!(fremd.starts_with("HTTP/1.1 403"));
    assert!(!fremd.contains(TOKEN));
    Ok(())
}

#[test]
fn echtweg_zeigt_kontakt_und_abgleich_ohne_auftrag_oder_freigabe() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let d = dienst(ort.clone(), true);
    let jetzt = donnerstag(11, 0)?;
    let aufgaben = |t| get(&d, "/aufgaben", t);
    assert!(aufgaben(jetzt).contains("Noch kein Echtkonto zugeordnet"));
    let b = Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let fehlt = aufgaben(jetzt);
    assert!(fehlt.contains("Kein bestätigter Kontakt"));
    assert!(fehlt.contains("href=\"#echt-gateway\""));
    assert!(fehlt.contains("value=\"ibkr_echt_kontoart\""));
    b.belege_gatewaykontoart(donnerstag(10, 59)?, Some("STKCASH"))
        .map_err(|e| e.to_string())?;
    let unklar = aufgaben(jetzt);
    assert!(unklar.contains("Im Client Portal prüfen"));
    assert!(unklar.contains("href=\"#echt-kontoart\""));
    assert!(!unklar.contains("STKCASH") && !unklar.contains("U61723"));
    b.belege_gatewaykontoart(jetzt, Some("CASH"))
        .map_err(|e| e.to_string())?;
    let frisch = aufgaben(donnerstag(11, 15)?);
    assert!(frisch.contains("Kontakt bestätigt ·"));
    assert!(frisch.contains("Abgleich einrichten"));
    assert!(!frisch.contains("Mit YubiKey bestätigen"));
    let alt = Zeitpunkt::lies("2026-11-05T10:15:01Z").ok_or("Zeit")?;
    let spaeter = aufgaben(alt);
    assert!(spaeter.contains("Aktuell ungeklärt · letzter Kontakt"));
    assert!(!spaeter.contains("id=\"echt-gateway\""));
    b.setze_leseautomatik(true).map_err(|e| e.to_string())?;
    assert!(aufgaben(alt).contains("Echtkonto abgleichen"));
    let depot = get(&d, "/echt/depot", alt);
    assert!(depot.contains("data-teil=\"/teil/echtstand\""));
    assert!(depot.contains("Der erste erfolgreiche Echtabgleich fehlt"));
    assert!(get(&d, "/teil/echtstand", alt).contains("data-start="));
    assert!(!get(&d, "/papier/teil/echtstand", alt).contains("class=\"echtstatus\""));
    let pfad = b.daten().join("journal.txt");
    assert!(!pfad.exists());
    fs::write(&pfad, "defekt").map_err(|e| e.to_string())?;
    let unsicher = get(&d, "/teil/echtstand", alt);
    assert!(unsicher.contains("Keine Order erneut aufgeben"));
    assert!(!unsicher.contains("Automatik aktiv") && !unsicher.contains("<form"));
    assert!(!aufgaben(alt).contains("Mit YubiKey bestätigen"));
    assert_eq!(
        fs::read_to_string(&pfad).map_err(|e| e.to_string())?,
        "defekt"
    );
    assert!(wartend(&d).is_empty());
    Ok(())
}
