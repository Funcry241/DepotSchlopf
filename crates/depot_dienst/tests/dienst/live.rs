use super::*;

#[test]
fn profilkopf_zeigt_das_starteigene_papierprofil_auf_jeder_seite() -> Result<(), String> {
    let wurzel = ordner()?;
    let konto = "DU98761234";
    fs::write(wurzel.join("daten/ibkr-papierkonto.txt"), konto).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;

    for pfad in [
        "/",
        "/papier/",
        "/papier/depot?profil=echtgeld",
        "/papier/einrichtung",
    ] {
        let html = get(&d, pfad, zeit);
        assert!(html.starts_with("HTTP/1.1 200 "), "{pfad}");
        assert!(
            html.contains("<html lang=\"de\" data-betriebsprofil=\"papiergeld\">"),
            "{pfad}"
        );
        let profilkopf = some(
            html.split_once("class=\"profilkopf\"")
                .and_then(|(_, kopf)| kopf.split_once("</div>"))
                .map(|(kopf, _)| kopf),
            pfad,
        )?;
        assert!(
            profilkopf.contains("<strong aria-current=\"true\">Papiergeld</strong>"),
            "{pfad}"
        );
        assert!(
            profilkopf.contains("<a href=\"/echt/\">Echtgeld</a>"),
            "{pfad}"
        );
        assert!(profilkopf.contains("IBKR-Papierkonto · ••••1234"), "{pfad}");
        assert!(!profilkopf.contains(konto), "{pfad}");
        assert!(profilkopf.contains("/papier/#bereichshalt"), "{pfad}");
    }

    let depot = get(&d, "/papier/depot", zeit);
    assert!(depot.contains("<h2>Internes Papierdepot</h2>"));

    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn profilwechsel_aendert_nur_die_ansicht() -> Result<(), String> {
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let kontopfad = daten.join("ibkr-papierkonto.txt");
    let journalpfad = daten.join("journal.txt");
    let konto = "DU98761234\n";
    let journal = depot_journal::inhalt_fuer(&[(depot_journal::Art::Topf, "A;100000;")]);
    fs::write(&kontopfad, konto).map_err(|e| e.to_string())?;
    fs::write(&journalpfad, &journal).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;

    let papier = get(&d, "/papier/", zeit);
    assert!(papier.contains("<strong aria-current=\"true\">Papiergeld</strong>"));
    assert!(papier.contains("<a href=\"/echt/\">Echtgeld</a>"));

    let echt = get(&d, "/echt/", zeit);
    assert!(echt.starts_with("HTTP/1.1 200 "));
    assert!(echt.contains("data-betriebsprofil=\"echtgeld\""));
    assert!(echt.contains("<strong aria-current=\"true\">Echtgeld</strong>"));
    assert!(echt.contains("<a href=\"/papier/\">Papiergeld</a>"));
    assert!(echt.contains("<h1>Echtgeld nicht eingerichtet</h1>"));
    assert!(!echt.contains("••••1234"));
    assert!(!echt.contains("profilkonto\""));
    assert!(!echt.contains("<form"));
    assert!(!echt.contains("<script"));
    assert!(!echt.contains("data-teil="));
    assert!(!echt.to_ascii_lowercase().contains("set-cookie:"));

    let zurueck = get(&d, "/papier/", zeit);
    assert!(zurueck.contains("<strong aria-current=\"true\">Papiergeld</strong>"));
    assert_eq!(
        fs::read_to_string(kontopfad).map_err(|e| e.to_string())?,
        konto
    );
    assert_eq!(fs::read(journalpfad).map_err(|e| e.to_string())?, journal);
    assert!(!daten.join("echt").exists());
    {
        let zustand = d.sperre();
        assert!(zustand.laufend.is_none());
        assert!(zustand.warteschlange.is_empty());
        assert!(zustand.verlauf.is_empty());
    }

    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn nicht_eingerichteter_echtgeldpfad_greift_nicht_auf_papierkonto_zu() -> Result<(), String> {
    let wurzel = ordner()?;
    let kontopfad = wurzel.join("daten/ibkr-papierkonto.txt");
    let konto = "DU98761234\n";
    fs::write(&kontopfad, konto).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;

    let html = get(&d, "/echt/ibkr-papier", zeit);
    assert!(html.starts_with("HTTP/1.1 404 "));
    assert!(!html.contains("data-betriebsprofil=\"papiergeld\""));
    assert!(!html.contains("••••1234"));

    for pfad in ["/echt/", "/echt/ibkr-papier"] {
        let post = formular_post(pfad, &format!("t={TOKEN}&konto=DU7654321"));
        assert_eq!(
            status(&behandle(&d, &Attrappe::default(), &post, zeit))?,
            404,
            "{pfad}"
        );
    }
    assert_eq!(
        fs::read_to_string(kontopfad).map_err(|e| e.to_string())?,
        konto
    );

    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn lokale_echt_einrichtung_ist_getrennt_vom_papierkonto_und_handelt_nicht() -> Result<(), String> {
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let papierkonto = daten.join("ibkr-papierkonto.txt");
    fs::write(&papierkonto, "DU76543210").map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;
    let anlegen = |pfad, f: &str| behandle(&d, &Attrappe::default(), &formular_post(pfad, f), zeit);
    let konto = "U12346789";
    let formular = format!("t={TOKEN}&konto={konto}");

    assert!(get(&d, "/echt/einrichtung", zeit).contains("<button>Zuordnen</button>"));
    assert!(!daten.join("echt").exists());
    for pfad in [
        "/einrichtung",
        "/papier/einrichtung",
        "/papier/echt/einrichtung",
    ] {
        assert_eq!(status(&anlegen(pfad, &formular))?, 404);
    }
    let ohne_token = anlegen("/echt/einrichtung", "konto=U12346789");
    assert_eq!(status(&ohne_token)?, 403);
    assert!(text(&ohne_token).contains("data-betriebsprofil=\"echtgeld\""));
    assert_eq!(
        status(&anlegen(
            "/echt/einrichtung",
            &format!("t={TOKEN}&konto=DU76543210")
        ))?,
        409
    );
    assert!(!daten.join("echt/umgebung.txt").exists());
    let antwort = anlegen("/echt/einrichtung", &formular);
    assert_eq!(status(&antwort)?, 303);
    assert!(text(&antwort).contains("Location: /echt/\r\n"));
    let html = get(&d, "/echt/", zeit);
    assert!(html.contains("IBKR-Echtkonto · ••••6789"));
    assert_eq!(html.matches("<h1>Echtkonto zugeordnet</h1>").count(), 1);
    assert_eq!(html.matches("Handel noch nicht freigegeben.").count(), 1);
    assert!(html.contains("<details><summary>Prüfen, welches Konto angemeldet ist</summary>"));
    assert!(html.contains("action=\"/echt/export\""));
    assert_eq!(status(&anlegen("/echt/export", "t=falsch"))?, 403);
    let beleg = anlegen("/echt/export", &format!("t={TOKEN}"));
    assert_eq!(status(&beleg)?, 200);
    assert!(text(&beleg).contains("application/zip"));
    assert!(!html.contains(konto));
    assert!(!html.contains("••••3210"));
    assert!(get(&d, "/?profil=echt", zeit).contains("IBKR-Papierkonto · ••••3210"));
    for pfad in ["/echt/ibkr-papier", "/echt/ausfuehren"] {
        let antwort = anlegen(pfad, &format!("t={TOKEN}&art=papier&konto=DU99999"));
        assert_eq!(status(&antwort)?, 404);
        assert!(text(&antwort).contains("data-betriebsprofil=\"echtgeld\""));
        assert!(text(&antwort).contains("href=\"/echt/\">Zurück"));
    }
    assert_eq!(
        fs::read_to_string(papierkonto).map_err(|e| e.to_string())?,
        "DU76543210"
    );
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!daten.join("echt/journal.txt").exists());
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

#[test]
fn haltformulare_sperren_nur_ihren_bereich_und_nothalt_beide() -> Result<(), String> {
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;
    let formular =
        |ziel, inhalt: &str| behandle(&d, &Attrappe::default(), &formular_post(ziel, inhalt), zeit);
    let tokenfeld = format!("t={TOKEN}");
    assert_eq!(
        status(&formular(
            "/echt/einrichtung",
            &format!("{tokenfeld}&konto=U12346789")
        ))?,
        303
    );
    assert!(get(&d, "/echt/", zeit).contains("action=\"/echt/halt\""));
    assert!(get(&d, "/papier/", zeit).contains("action=\"/papier/halt\""));
    for pfad in ["/halt", "/echt/halt", "/not-halt", "/papier/not-halt"] {
        let _ = get(&d, pfad, zeit);
        assert_eq!(status(&formular(pfad, "t=falsch"))?, 403);
    }
    let echt = daten.join("echt");
    let pruefe = |bereich| depot_journal::bereichshalt::pruefe(&daten, bereich);
    assert!(pruefe(&daten).is_ok() && pruefe(&echt).is_ok());
    assert_eq!(status(&formular("/echt/halt", &tokenfeld))?, 303);
    assert!(pruefe(&daten).is_ok() && pruefe(&echt).is_err());
    assert!(get(&d, "/echt/", zeit).contains("<strong>Halt</strong>"));
    assert_eq!(status(&formular("/not-halt", &tokenfeld))?, 303);
    assert!(pruefe(&daten).is_err() && pruefe(&echt).is_err());
    assert!(get(&d, "/", zeit).contains("<strong>Halt</strong>"));
    let gemeldet = ["U12345".to_owned()];
    assert!(depot_journal::bereichshalt::pruefe_gatewaykonten(&daten, 4002, &gemeldet).is_err());
    for pfad in ["/papier/", "/echt/"] {
        assert!(
            get(&d, pfad, zeit).contains("Not-Halt: Kontoverwechslung"),
            "{pfad}"
        );
    }
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

#[test]
fn auftrag_laeuft_mit_protokoll_und_eindeutiger_kennung() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    d.einreihen(Art::Termine, Anlass::Hand)
        .map_err(|e| format!("Vorbedingung einreihen: {e}"))?;
    let (nr, kind) = some(d.schritt(t), "Start")?;
    assert!(d.sperre().laufend.is_some());
    assert!(
        d.einreihen(Art::Termine, Anlass::Hand).is_err(),
        "laeuft schon"
    );
    // Waehrend ein Auftrag laeuft, wird kein Lagebild gerechnet.
    assert!(d.sperre().lage.is_none());
    let detail = format!("<details id=\"protokoll-{}-{nr}\"", t.sekunden());
    assert!(get(&d, "/teil/live", t).contains(&format!("{detail} open>")));
    d.verfolge(nr, kind, || donnerstag(12, 1).ok());
    let z = d.sperre();
    assert!(z.laufend.is_none());
    let a = some(z.verlauf.front(), "Verlauf")?;
    assert_eq!(a.erfolg, Some(true));
    assert_eq!(a.protokoll, vec!["lauf termine".to_string()]);
    assert_eq!(a.kennung, format!("{}-{nr}", t.sekunden()));
    let seite = seiten::live(TOKEN, "s", &z, t);
    assert!(seite.contains(&format!("{detail}>")));
    assert!(seite.contains("data-protokoll-kopieren>Auszug kopieren"));
    assert!(seite.contains("<pre class=\"konsole\" tabindex=\"0\">lauf termine\n</pre>"));
    drop(z);
    assert!(d.schritt(t).is_none());
    assert!(d.sperre().lage.is_some(), "danach das Lagebild");
    Ok(())
}

#[test]
fn live_zeitstrahl_zeigt_boersenzeiten_und_bedingten_papiertag() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let t = donnerstag(7, 19)?;
    let tag = some(t.datum(), "Tag des Zeitplans")?;
    let html = get(&d, "/teil/live", t);
    assert!(!html.contains("<h2>Zeitstrahl</h2><p>Zeitplan aus"));
    assert_eq!(get(&d, "/", t).matches("Der Zeitplan ist aus.").count(), 1);
    {
        let mut z = d.sperre();
        z.boersen = vec![Boerse::Xetra, Boerse::Nyse];
        z.zeitplan.an = true;
        z.zeitplan.termine = (7, 20);
        z.zeitplan.kurse = (7, 30);
        z.zeitplan.papier_danach = true;
        z.zeitplan.nachrichten_an = true;
    }
    let html = get(&d, "/teil/live", t);
    let termine = some(html.find("<b>07:20 Uhr</b> · Termine"), "Terminabruf")?;
    let xetra = some(html.find("<b>07:30 Uhr</b> · Kurse Xetra"), "Xetra-Abruf")?;
    let nyse = some(html.find("<b>07:30 Uhr</b> · Kurse US-Börsen"), "US-Abruf")?;
    assert!(termine < xetra && xetra < nyse);
    assert!(html.contains("Kurse Xetra abrufen · ohne KI"));
    assert!(html.contains("Dachs (Claude Sonnet 5.5 · Denktiefe Mittel)"));
    assert!(html.contains("Maus (GPT-6.1 Terra · Denktiefe Mittel)"));
    assert!(
        html.contains("nach dem letzten Kursabruf, wenn Kurse für alle gehaltenen Werte vorliegen")
    );
    assert!(html.contains("täglich von 08:00 bis vor 23:00 Uhr"));
    assert!(!html.contains("danach optional kostenlose Gemini-Zuarbeit"));
    let schalter = depot_lage::gespraeche::gemini_pfad(&d.wurzel.join("daten"));
    fs::write(schalter, "gratisprojekt=ja\n").map_err(|e| e.to_string())?;
    assert!(get(&d, "/teil/live", t).contains("danach optional kostenlose Gemini-Zuarbeit"));

    {
        let mut z = d.sperre();
        z.erledigt.kurse = Some(tag);
        z.erledigt.kurse_nyse = Some(tag);
    }
    let html = get(&d, "/teil/live", donnerstag(8, 0)?);
    assert!(html.contains("entfällt: kein erfolgreicher Kursabruf"));
    d.sperre().erledigt.termine = Some(tag);
    let html = get(&d, "/teil/live", donnerstag(8, 0)?);
    assert!(html.contains("Nächster Börsentag · Fr 06.11.2026"));
    d.sperre().zeitplan.kurse = (7, 30);
    let einrichtung = get(&d, "/einrichtung", t);
    assert!(einrichtung.contains("Im Morgenlauf gilt der letzte abgeschlossene Handelstag"));
    assert!(!einrichtung.contains("Beim Abendplan wird jede andere Börse"));

    Ok(())
}

#[test]
fn live_ki_ausblick_zeigt_neue_einstellungen_und_bewahrt_den_alten_aufruf() -> Result<(), String> {
    use depot_lage::gespraeche::{Gespraech, anhaengen};

    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(7, 19)?;
    let tag = some(zeit.frankfurt_tag(), "Frankfurter Tag")?;
    {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        z.zeitplan.papier_danach = true;
        z.zeitplan.termine = (7, 20);
        z.zeitplan.kurse = (7, 30);
    }
    fs::write(
        depot_lage::gespraeche::gemini_pfad(&daten),
        "gratisprojekt=ja\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(daten.join("neuroschlopf.txt"), "an\n").map_err(|e| e.to_string())?;
    anhaengen(
        &daten,
        &Gespraech {
            zeit,
            lauf: "hand-1".into(),
            wer: "dachs".into(),
            rolle: "haupt".into(),
            modell: "claude-sonnet-5-5".into(),
            zweck: "erstmeinung".into(),
            ergebnis: "ok".into(),
            http: Some(200),
            token_ein: None,
            token_aus: None,
            cache: None,
            buchung: None,
            schlopfmodell: None,
            kosten_cent: None,
            system: None,
            frage: None,
            antwort: None,
            fehler: None,
        },
    )
    .map_err(|e| e.to_string())?;
    let vor = get(&d, "/teil/live", zeit);
    assert!(vor.contains("Nächster Aufruf · Claude Sonnet 5.5 · Denktiefe Mittel"));
    let post = formular_post(
        "/ki-einstellungen",
        &format!(
            "t={TOKEN}&dachs-modell=claude-opus-5-5%3Ahigh&dachs-aufrufe=2&maus-modell=gpt-6.2-sol%3Alow&maus-aufrufe=10&gemini-aufrufe=1&neuro-aufrufe=8&neuro-empfaenger=dachs"
        ),
    );
    assert!(text(&behandle(&d, &Attrappe::default(), &post, zeit)).starts_with("HTTP/1.1 303 "));
    let vorher = dateien(&wurzel)?;
    for pfad in ["/", "/teil/live"] {
        let html = get(&d, pfad, zeit);
        let abschnitt = some(
            html.split_once("<section id=\"ki-ausblick\">")
                .map(|(_, s)| s),
            "KI-Ausblick",
        )?;
        let (ausblick, danach) = some(abschnitt.split_once("</section>"), "Ende des KI-Ausblicks")?;
        assert_eq!(ausblick.matches("<th scope=\"row\">").count(), 4);
        assert!(ausblick.contains("Papiertag am 05.11.2026 · nach dem letzten Kursabruf"));
        assert!(ausblick.contains("Nächster Aufruf · Claude Opus 5.5 · Denktiefe Hoch"));
        assert!(ausblick.contains("Nächster Aufruf · GPT-6.2 Sol · Denktiefe Niedrig"));
        assert!(
            ausblick.contains("Sortiert Schlagzeilen im Vorlauf, sobald die Termine vorliegen")
        );
        assert!(ausblick.contains("Belegvergleich · Wartet auf einen bestätigten Journalstand."));
        assert!(ausblick.contains("Externe Fragen · Warten auf einen geeigneten Beleg."));
        assert!(danach.contains("Dachs (Claude Opus 5.5 · Denktiefe Hoch)"));
        assert!(danach.contains("Maus (GPT-6.2 Sol · Denktiefe Niedrig)"));
        assert!(danach.contains("Dachs (claude-sonnet-5-5)</a> · Antwort erhalten"));
        assert!(danach.contains("<details id=\"weitere-ki-auftraege\"><summary>"));
    }
    assert_eq!(dateien(&wurzel)?, vorher);
    assert!(d.sperre().warteschlange.is_empty());

    fs::write(
        depot_lage::gespraeche::gemini_kontingent(&daten, tag),
        format!("{}\n", "a".repeat(64)),
    )
    .map_err(|e| e.to_string())?;
    d.einreihen(Art::Papier, Anlass::Hand)?;
    let html = get(&d, "/teil/live", zeit);
    assert!(html.contains("<td>Papiertag · wartet auf den Start."));
    assert!(html.contains("<td>Pausiert · Kontingent für heute erreicht."));
    Ok(())
}

#[test]
fn live_ki_ausblick_behaelt_budgetpause_bis_zur_neuen_bestaetigung() -> Result<(), String> {
    use depot_lage::{BudgetStatus, SchluesselStand, ki_budget};

    let phase = Arc::new(AtomicU32::new(0));
    let zaehler = Arc::clone(&phase);
    let leer = leeres_lagebild();
    let d = Arc::new(Dienst::neu(
        ordner()?,
        TOKEN.into(),
        echo_starter(true),
        Box::new(move |wurzel, jetzt| {
            let mut bild = leer(wurzel, jetzt);
            bild.schluessel = vec![(
                Wer::Berater(BeraterId::Dachs).protokoll(),
                SchluesselStand::Hinterlegt,
            )];
            if let Some(tag) = jetzt.frankfurt_tag()
                && zaehler.load(Ordering::SeqCst) != 1
            {
                let mut budget = ki_budget(&[], BeraterId::Dachs, tag);
                budget.status = if zaehler.load(Ordering::SeqCst) == 0 {
                    BudgetStatus::PausiertBisMorgen
                } else {
                    BudgetStatus::Bereit
                };
                bild.budget.push(budget);
            }
            bild
        }),
    ));
    let jetzt = donnerstag(12, 0)?;
    let dachs = |zeit| -> Result<String, String> {
        let html = get(&d, "/teil/live", zeit);
        let (_, rest) = some(html.split_once("<th scope=\"row\">Dachs</th><td>"), "Dachs")?;
        let (zeile, _) = some(rest.split_once("</td>"), "Ende Dachs-Zeile")?;
        Ok(zeile.to_owned())
    };
    let pause = "Reguläres KI-Budget pausiert bis morgen";
    assert!(dachs(jetzt)?.contains("Reguläres KI-Budget noch nicht bestätigt."));
    assert!(d.schritt(jetzt).is_none());
    assert!(dachs(jetzt)?.contains(&format!("{pause}.")));

    d.sperre().lage_veraltet = true;
    let alte_pause = format!("{pause} (zuletzt geprüft).");
    assert!(dachs(jetzt)?.contains(&alte_pause));
    phase.store(1, Ordering::SeqCst);
    assert!(d.schritt(jetzt).is_none());
    assert!(dachs(jetzt)?.contains(&alte_pause));

    let morgen = some(
        jetzt
            .frankfurt_tag()
            .and_then(|tag| tag.plus_tage(1))
            .and_then(|tag| Zeitpunkt::frankfurt(tag, 12, 0, 0)),
        "Tageswechsel",
    )?;
    let zeile = dachs(morgen)?;
    assert!(zeile.contains("Reguläres KI-Budget noch nicht bestätigt."));
    assert!(!zeile.contains(pause));

    d.einreihen(Art::Papier, Anlass::Hand)?;
    let zeile = dachs(jetzt)?;
    assert!(zeile.contains("Papiertag · wartet auf den Start."));
    assert!(zeile.contains(&alte_pause));
    let (nr, kind) = some(d.schritt(jetzt), "Papiertag-Start")?;
    d.verfolge(nr, kind, || donnerstag(12, 0).ok());
    phase.store(2, Ordering::SeqCst);
    assert!(d.schritt(jetzt).is_none());
    let zeile = dachs(jetzt)?;
    assert!(!zeile.contains("Reguläres KI-Budget"));
    Ok(())
}

#[test]
fn live_ki_ausblick_springt_nach_erfolglosen_abrufen_zum_naechsten_papiertag() -> Result<(), String>
{
    use depot_dienst::zeitplan::{Abruf, AbrufAusgang};

    let d = dienst(ordner()?, true);
    let zeit = donnerstag(12, 0)?;
    let tag = some(zeit.frankfurt_tag(), "Frankfurter Tag")?;
    {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        z.zeitplan.papier_danach = true;
        z.zeitplan.nachrichten_an = false;
        z.erledigt.termine = Some(tag);
        z.erledigt.kurse = Some(tag);
        z.erledigt.kurse_nyse = Some(tag);
        let abruf = Abruf {
            anker: donnerstag(7, 30)?,
            versuche: 1,
            ausgang: AbrufAusgang::Fehler,
        };
        z.erledigt.xetra_abruf = Some(abruf);
        z.erledigt.nyse_abruf = Some(abruf);
        z.boersen = vec![Boerse::Xetra, Boerse::Nyse];
    }
    let html = get(&d, "/teil/live", zeit);
    assert!(html.contains("Papiertag am 06.11.2026 · nach dem letzten Kursabruf"));
    assert!(!html.contains("Papiertag am 05.11.2026"));
    assert!(html.contains("<th scope=\"row\">Gemini</th><td>Ausgeschaltet"));
    assert!(html.contains("<th scope=\"row\">NeuroSchlopf</th><td>Belegvergleich · Ausgeschaltet"));
    d.einreihen(Art::Gemini, Anlass::Hand)?;
    let (nr, kind) = some(d.schritt(zeit), "Gemini-Start")?;
    assert!(
        get(&d, "/teil/live", zeit)
            .contains("<th scope=\"row\">Gemini</th><td>Sortiert Schlagzeilen vor.")
    );
    d.verfolge(nr, kind, || donnerstag(12, 1).ok());
    Ok(())
}

#[test]
fn live_zeigt_wiederanlauf_aus_journal_und_papierkonto() -> Result<(), String> {
    use depot_journal::Art::{Abrechnungstag, Abschluss, Auftrag, Topf, Zustand};
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let t = donnerstag(18, 0)?;
    let abschluss = format!("2026-11-04;1000000;{}", "a".repeat(64));
    let journal = depot_journal::inhalt_fuer(&[
        (Topf, "A;500000;"),
        (Topf, "B;500000;"),
        (Abrechnungstag, "2026-11-04"),
        (Abschluss, &abschluss),
        (Abrechnungstag, "2026-11-05"),
        (Auftrag, "1;A;DE0007164600;Kauf;1;10000;Umschichtung"),
        (Zustand, "1;gesendet"),
        (Zustand, "1;angenommen"),
    ]);
    let vermerk = some(depot_journal::vermerk_fuer(&journal, 0), "Vermerk")?;
    fs::write(daten.join("journal.txt"), &journal).map_err(|e| e.to_string())?;
    fs::write(daten.join("journal.vermerk"), &vermerk).map_err(|e| e.to_string())?;

    let live = || {
        let d = Dienst::neu(
            wurzel.clone(),
            TOKEN.into(),
            echo_starter(true),
            depot_dienst::lagerechner(Arc::new(Attrappe::default())),
        );
        assert!(d.schritt(t).is_none());
        get(&d, "/teil/live", t)
    };
    assert!(live().contains("Papierkonto nicht prüfbar"));

    let konto = daten.join("papierkonto.txt");
    fs::write(
        &konto,
        concat!(
            "papierkonto-v1\nbargeld;1000000\nsendungen;1\n",
            "order;1;DE0007164600;kauf;1;10000;offen\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    assert!(live().contains("Journal und Papierkonto stimmen in den geprüften Daten überein."));

    let ausgefuehrt = concat!(
        "papierkonto-v1\nbargeld;989850\nsendungen;1\n",
        "bestand;DE0007164600;1\norder;1;DE0007164600;kauf;1;10000;gefuellt\n",
        "ausfuehrung;1;1;10000;150\n"
    );
    fs::write(&konto, ausgefuehrt).map_err(|e| e.to_string())?;
    let html = live();
    assert!(html.contains("Papiertag ohne Abschluss"));
    assert!(html.contains("Letzter bestätigter Abschluss: 04.11.2026"));
    assert!(html.contains("liegt beim Papiermakler · 0 Stück ausgeführt"));
    assert!(html.contains("ausgeführt · 1 Stück ausgeführt"));
    assert!(html.contains("Journal und Papierkonto müssen abgeglichen werden."));
    assert!(html.contains("Bestand DE0007164600: Journal 0 Stück, Papierkonto 1 Stück."));
    assert_eq!(
        fs::read(daten.join("journal.txt")).map_err(|e| e.to_string())?,
        journal
    );
    assert_eq!(
        fs::read_to_string(daten.join("journal.vermerk")).map_err(|e| e.to_string())?,
        vermerk
    );
    assert_eq!(
        fs::read_to_string(&konto).map_err(|e| e.to_string())?,
        ausgefuehrt
    );
    Ok(())
}

#[test]
fn angehaltene_automatik_zeigt_wartenden_handauftrag_und_rot_im_zeitstrahl() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        z.erledigt_fehler = Some("Laufstand unlesbar".into());
    }
    d.einreihen(Art::Termine, Anlass::Hand)?;
    let html = get(&d, "/teil/live", t);
    assert!(html.contains("Als Nächstes: Termine abrufen (von Hand)"));
    assert!(html.contains(r#"<h2>Zeitstrahl</h2><p class="halt">Zeitplan angehalten"#));
    Ok(())
}

#[test]
fn konsole_stil_hell_dunkel() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let html = get(&d, "/", donnerstag(12, 0)?);
    assert!(html.contains(":root{--konsole:#f0f0ec}"));
    assert!(html.contains("@media (prefers-color-scheme:dark){:root{--konsole:#10100f}}"));
    assert!(html.contains(".konsole{border:1px solid var(--linie)"));
    assert!(html.contains("max-height:24em;overflow:auto"));
    Ok(())
}

#[test]
fn app_js_liefert_die_gepruefte_fassung() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let antwort = get(&d, "/app.js", donnerstag(12, 0)?);
    let (_, js) = some(antwort.split_once("\r\n\r\n"), "HTTP-Antwort")?;
    // SHA-256 der geprüften Fassung mit Depot-Netzgrafik und Lernkurve.
    assert_eq!(
        depot_kern::abdruck::sha256_hex(js.as_bytes()),
        "67ffe3f88837ee90f8deda4458342667b55e18d84e19d690dbbbdcd80979bc71"
    );
    Ok(())
}

#[test]
fn app_js_rettet_scrollstand() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let js = get(&d, "/app.js", donnerstag(12, 0)?);
    let (vorher, nachher) = some(js.split_once("ziel.innerHTML = t"), "Auffrischung")?;
    assert!(vorher.contains("pre.konsole"));
    assert!(vorher.contains("pre.scrollHeight - pre.scrollTop - pre.clientHeight < 20"));
    assert!(nachher.contains("konsolePosition(d, vorher && vorher.position)"));
    assert!(js.contains("navigator.clipboard.writeText(log.textContent)"));
    Ok(())
}

#[test]
fn andere_pre_unveraendert() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::write(kostenschutz::pfad(&wurzel), "Kosten unbekannt").map_err(|e| e.to_string())?;
    fs::write(kostenschutz::kurse_pfad(&wurzel), "Kursabruf angehalten")
        .map_err(|e| e.to_string())?;
    let d = dienst(wurzel, true);
    let html = get(&d, "/einrichtung", donnerstag(12, 0)?);
    assert!(html.contains("<pre>Kosten unbekannt</pre>"));
    assert!(html.contains("<pre>Kursabruf angehalten</pre>"));
    assert!(html.contains("Bei Nein bleibt die Kurssperre bestehen."));
    assert!(!html.contains("<pre class=\"konsole\""));
    Ok(())
}

#[test]
fn gespeichertes_protokoll_entfernt_nur_die_trefferzeile() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::create_dir(wurzel.join("daten/protokolle")).map_err(|e| e.to_string())?;
    // Ein älteres Log, das noch nicht mit der heutigen Musterschicht geschrieben wurde.
    let text = "Anfang bleibt\r\nAuthorization: Basic beispiel\r\nEnde bleibt ohne Zeilenende";
    fs::write(wurzel.join("daten/protokolle/123-1.log"), text).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), true);
    let t = donnerstag(12, 0)?;
    for adresse in ["/protokoll?lauf=123-1", "/protokoll.txt?lauf=123-1"] {
        let antwort = get(&d, adresse, t);
        assert!(antwort.starts_with("HTTP/1.1 200"));
        assert!(antwort.contains(
            "Anfang bleibt\r\n[Ausgabe mit Zugangsdaten entfernt.]\r\nEnde bleibt ohne Zeilenende"
        ), "{adresse}: {antwort:?}");
        assert!(!antwort.contains("beispiel"));
    }
    assert_eq!(
        fs::read_to_string(wurzel.join("daten/protokolle/123-1.log")).map_err(|e| e.to_string())?,
        text
    );
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn live_zeigt_den_tatsaechlichen_stand_der_vorbereitungsautomatik() -> Result<(), String> {
    use depot_dienst::zeitplan::VorbereitungsPlan;

    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    assert!(d.schritt(t).is_none());
    for (an, vorbereitung, fehler, erwartet) in [
        (
            false,
            VorbereitungsPlan::An,
            None,
            "Automatische Vorbereitung pausiert.",
        ),
        (true, VorbereitungsPlan::Aus, None, "ist ausgeschaltet."),
        (true, VorbereitungsPlan::An, None, "ist eingeschaltet."),
        (
            true,
            VorbereitungsPlan::An,
            Some("Zeitplan nicht lesbar"),
            "Zeitplan angehalten.",
        ),
    ] {
        {
            let mut z = d.sperre();
            z.zeitplan.an = an;
            z.zeitplan.nachrichten_an = true;
            z.zeitplan.vorbereitung = vorbereitung;
            z.zeitplan_fehler = fehler.map(str::to_owned);
        }
        let live = get(&d, "/teil/live", t);
        let abschnitt = live
            .split_once("<section id=\"vorbereitung\">")
            .and_then(|(_, rest)| rest.split_once("</section>"))
            .map(|(abschnitt, _)| abschnitt)
            .ok_or("Vorbereitung fehlt")?;
        assert!(abschnitt.contains("Noch keine separate Vorbereitung belegt."));
        assert!(abschnitt.contains(erwartet), "{abschnitt}");
        assert!(abschnitt.contains("Heute ist Handelstag."));
        assert!(!abschnitt.contains("Automatik einrichten"));
    }
    Ok(())
}

#[test]
fn live_zustand_in_worten() -> Result<(), String> {
    let d = depot_mit_order()?;
    let zeit = donnerstag(18, 0)?;
    let bild = depot_lage::mit_journal(&d.wurzel.join("daten"), |journal| {
        lagebild(&Umgebung {
            jetzt: zeit,
            journal,
            kursquelle: Hinterlegt::Nein,
            kursquelle_us: Hinterlegt::Nein,
            berater: [
                (BeraterId::Dachs, Hinterlegt::Nein),
                (BeraterId::Maus, Hinterlegt::Nein),
            ],
            sperren: Vec::new(),
            anbieter: Vec::new(),
            anbieter_unlesbar: 0,
            ki_halt: None,
        })
    });
    d.sperre().lage = Some(depot_dienst::werkbank::Lage {
        stand: zeit,
        depot_version: 1,
        bild,
    });
    let html = get(&d, "/teil/live", zeit);
    assert!(
        html.contains("liegt beim Papiermakler") && html.contains("Mehr zum Depot"),
        "{html}"
    );
    assert!(!html.contains("Angenommen"));
    Ok(())
}

#[test]
fn neuro_lernlauf_zeigt_den_referenzstand_unabhaengig_vom_belegvergleich() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    let link = "href=\"/neuroschlopf/lernlauf\"";
    // Der archivierte Referenzlauf bleibt unter seinem direkten Pfad erreichbar.
    assert!(get(&d, "/teil/live", t).contains("href=\"/neuroschlopf\">Vergleich ansehen"));
    assert!(!get(&d, "/neuroschlopf", t).contains(link));
    assert!(!get(&d, "/einrichtung", t).contains(link));
    let seite = get(&d, "/neuroschlopf/lernlauf", t);
    assert!(seite.starts_with("HTTP/1.1 200 OK"));
    assert!(seite.contains("Der lokale Belegvergleich ist ausgeschaltet."));
    assert!(seite.contains("Referenzlauf Multiplikation"));
    assert!(seite.contains("data-messung=\"/neuroschlopf/lernlauf.json\""));
    let antwort = get(&d, "/neuroschlopf/lernlauf.json", t);
    assert!(antwort.contains("Content-Type: application/json"));
    let (_, messdaten) = antwort.split_once("\r\n\r\n").ok_or("HTTP-Rumpf fehlt")?;
    assert_eq!(
        depot_kern::abdruck::sha256_hex(messdaten.as_bytes()),
        "025649b4417e88eb92f6484914ff60280a510a30b797045e8bb92dbe57a2ddb4"
    );
    let post = formular_post("/neuroschlopf", &format!("t={TOKEN}&an=ja"));
    assert!(text(&behandle(&d, &Attrappe::default(), &post, t)).contains("303 See Other"));
    assert!(
        get(&d, "/neuroschlopf/lernlauf", t)
            .contains("Der lokale Belegvergleich ist eingeschaltet.")
    );
    assert_eq!(get(&d, "/neuroschlopf/lernlauf.json", t), antwort);
    Ok(())
}

fn dateien(wurzel: &std::path::Path) -> Result<Vec<(std::path::PathBuf, Vec<u8>)>, String> {
    let mut alle = Vec::new();
    let mut offen = vec![wurzel.to_path_buf()];
    while let Some(ordner) = offen.pop() {
        for e in std::fs::read_dir(&ordner).map_err(|e| e.to_string())? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                offen.push(p);
            } else {
                let inhalt = std::fs::read(&p).map_err(|e| e.to_string())?;
                alle.push((p, inhalt));
            }
        }
    }
    alle.sort();
    Ok(alle)
}

#[test]
fn neuro_topologie_uebernimmt_schichten_des_lokalen_modellberichts() -> Result<(), String> {
    let wurzel = ordner()?;
    let bericht = format!(
        r#"{{"schema":"depot-belegpaar-v1","modellversion":"0.1.16","modellabdruck":"{}",
        "lernkurve":{{"schichten":[4,8,8,1],"paare":20,"anfang":0.4,"ende":0.2,"fehler":[0.4,0.2]}},
        "stand":"Lokaler Modelllauf abgeschlossen.","paare":20,"urteile":20,
        "ki_konsens":true,"trainingstage":2,"prueftage":1,"gruppen":[]}}"#,
        "a".repeat(64)
    );
    fs::write(wurzel.join("daten/neuro2026-beobachtung.json"), bericht)
        .map_err(|e| e.to_string())?;
    let d = dienst(wurzel, true);
    let seite = get(&d, "/neuroschlopf", donnerstag(12, 0)?);
    assert!(seite.contains("Netz des trainierten Depotmodells"));
    assert!(seite.contains("data-netzschichten=\"[4,8,8,1]\""));
    assert!(seite.contains("data-depotmodell="));
    assert!(!seite.contains("Vorgesehener Aufbau des Depotmodells"));
    Ok(())
}

#[test]
fn neuroschlopf_seite_ist_ueber_menue_und_live_erreichbar_und_nur_lesend() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let t = donnerstag(12, 0)?;
    for pfad in ["/", "/teil/live"] {
        let html = get(&d, pfad, t);
        assert!(html.contains("<section id=\"schlopfmodell\">"), "{pfad}");
        assert!(
            html.contains("<a href=\"/neuroschlopf\">Vergleich ansehen</a>"),
            "{pfad}"
        );
    }
    assert!(get(&d, "/", t).contains("<a href=\"/neuroschlopf\">NeuroSchlopf</a>"));
    let vorher = dateien(&wurzel)?;
    for _ in 0..3 {
        let seite = get(&d, "/neuroschlopf", t);
        assert!(seite.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(seite.matches("NeuroSchlopf einrichten</a>").count(), 1);
        assert!(!seite.contains("Multiplikation"));
        assert!(!seite.contains("data-depotmodell="));
        assert_eq!(seite.matches("aria-current=\"page\"").count(), 1);
        assert!(seite.contains("<a href=\"/neuroschlopf\" aria-current=\"page\">NeuroSchlopf</a>"));
        for teil in [
            "Hintergrundvergleich · Ausgeschaltet",
            "data-teil=\"/teil/neuroschlopf-aktivitaet\"",
            "CPU-Auslastung nicht gemessen",
            "<h3>Offene Thesen und ihre Belege</h3>",
            "Noch kein abgeschlossener Vergleich. Es fehlt ein bestätigter Stand.",
            "Neuro2026 · Depotmodell",
            "Wartet auf die erste lokale Modellauswertung.",
            "Vorgesehener Aufbau des Depotmodells",
            "data-netzschichten=\"[4,16,16,1]\"",
            "Es liegen noch keine Trainingsmesswerte für die Lernkurve vor.",
            "href=\"/neuroschlopf/belegpruefung\">Blindbewertung</a>",
            "Übermittlung an Dachs und Maus",
        ] {
            assert!(seite.contains(teil), "{teil}");
        }
    }
    assert_eq!(
        dateien(&wurzel)?,
        vorher,
        "Öffnen der Seite ändert keine Datei"
    );
    let post = formular_post("/neuroschlopf", &format!("t={TOKEN}&an=ja"));
    assert!(
        text(&behandle(&d, &Attrappe::default(), &post, t)).contains("/einrichtung#neuroschlopf")
    );
    let vorher = dateien(&wurzel)?;
    let seite = get(&d, "/neuroschlopf", t);
    assert!(seite.contains("Wartet auf einen bestätigten Journalstand."));
    let aktivitaet = get(&d, "/teil/neuroschlopf-aktivitaet", t);
    assert!(aktivitaet.starts_with("HTTP/1.1 200 OK"));
    assert!(aktivitaet.contains("Wartet auf einen bestätigten Journalstand."));
    assert!(aktivitaet.contains("CPU-Budget des Belegvergleichs 10 %"));
    assert!(!seite.contains("NeuroSchlopf einrichten"));
    assert!(!get(&d, "/neuroschlopf/lernlauf", t).contains("NeuroSchlopf einrichten"));
    assert_eq!(dateien(&wurzel)?, vorher);
    for unterseite in ["/neuroschlopf/lernlauf", "/neuroschlopf/belegpruefung"] {
        assert!(
            get(&d, unterseite, t).contains("<a href=\"/neuroschlopf\">Zurück zu NeuroSchlopf</a>"),
            "{unterseite}"
        );
    }
    Ok(())
}

#[test]
fn heute_erklaert_den_ausgeschalteten_zeitplan_in_live_einrichtung_und_kopf() -> Result<(), String>
{
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;
    for pfad in ["/", "/einrichtung", "/teil/kopf"] {
        let html = get(&d, pfad, zeit);
        assert!(
            html.contains("data-heute><b>Heute</b> · Der Zeitplan ist aus."),
            "{pfad}"
        );
        assert!(
            html.contains("<a href=\"/einrichtung#zeitplan\">Zeitplan ansehen</a>"),
            "{pfad}"
        );
    }
    let einrichtung = get(&d, "/einrichtung", zeit);
    assert!(einrichtung.contains("0 von 5 aufeinanderfolgenden Xetra-Handelstagen belegt."));
    assert!(einrichtung.contains("<dt>Stornoprobe</dt><dd>Ausstehend</dd>"));
    assert!(einrichtung.contains("<dt>Füllprobe</dt><dd>Ausstehend</dd>"));
    assert!(einrichtung.contains("<dt>Technische Abnahme</dt><dd>Ausstehend</dd>"));
    assert!(einrichtung.contains("<dt>Deine Echtgeldfreigabe</dt><dd>Ausstehend</dd>"));
    fs::write(
        wurzel.join("daten/kurse.halt"),
        "Sicherheitsabbruch: Kursdaten unbekannt\n",
    )
    .map_err(|e| e.to_string())?;
    for pfad in ["/", "/einrichtung", "/teil/kopf"] {
        let html = get(&d, pfad, zeit);
        assert!(
            html.contains("class=\"halt\" data-heute><b>Heute</b> · Papiertag gesperrt."),
            "{pfad}"
        );
        assert!(
            html.contains("<a href=\"/einrichtung#kurssperre\">Kurssperre prüfen</a>"),
            "{pfad}"
        );
        assert!(
            !html.contains("data-heute><b>Heute</b> · Der Zeitplan ist aus."),
            "{pfad}"
        );
    }
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    Ok(())
}
