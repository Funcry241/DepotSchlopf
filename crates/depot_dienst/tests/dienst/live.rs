use super::*;

#[test]
fn profilkopf_zeigt_das_starteigene_papierprofil_auf_papierseiten() -> Result<(), String> {
    let wurzel = ordner()?;
    let konto = "DU98761234";
    fs::write(wurzel.join("daten/ibkr-papierkonto.txt"), konto).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;

    for pfad in [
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
        let wechsel = if pfad.starts_with("/papier/depot") {
            "/echt/depot"
        } else if pfad == "/papier/einrichtung" {
            "/echt/einrichtung"
        } else {
            "/echt/"
        };
        assert!(
            profilkopf.contains(&format!("<a href=\"{wechsel}\">Echtgeld</a>")),
            "{pfad}"
        );
        assert!(profilkopf.contains("IBKR-Papierkonto · ••••1234"), "{pfad}");
        assert!(!profilkopf.contains(konto), "{pfad}");
        assert!(html.contains("action=\"/not-halt\""), "{pfad}");
    }

    let depot = get(&d, "/papier/depot", zeit);
    assert!(depot.contains("<h2>Internes Papierdepot</h2>"));

    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn gemeinsame_seiten_waehlen_kein_konto_und_trennen_die_kontobereiche() -> Result<(), String> {
    use depot_kern::messlatte::ibkr::LANGFRIST;

    let wurzel = ordner()?;
    let papierkonto = "DU98761234";
    let echtkonto = "U12346789";
    fs::write(wurzel.join("daten/ibkr-papierkonto.txt"), papierkonto).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;
    let anlegen = formular_post("/echt/einrichtung", &format!("t={TOKEN}&konto={echtkonto}"));
    assert_eq!(
        status(&behandle(&d, &Attrappe::default(), &anlegen, zeit))?,
        303
    );
    let vorher = dateien(&wurzel)?;

    let live = get(&d, "/?profil=echtgeld&startseite=klassisch", zeit);
    assert!(live.starts_with("HTTP/1.1 200 "));
    assert!(live.contains("Gemeinsam"));
    assert!(!live.contains("data-betriebsprofil=\"papiergeld\""));
    assert!(!live.contains("data-betriebsprofil=\"echtgeld\""));
    for (pfad, bereich) in [
        ("/einrichtung#quellen", "Datenbasis"),
        ("/papier/", "Papiergeld"),
        ("/echt/", "Echtgeld"),
    ] {
        assert!(
            live.contains(&format!("href=\"{pfad}\">{bereich}</a>")),
            "{bereich}"
        );
    }
    assert_eq!(live.matches("action=\"/not-halt\"").count(), 1);
    assert!(live.contains("Not-Halt: Papiergeld und Echtgeld anhalten"));
    assert!(!live.contains("action=\"/papier/halt\""));
    assert!(!live.contains("data-teil=\"/teil/live\""));
    assert!(!live.contains(papierkonto) && !live.contains(echtkonto));
    let jahresrahmen = format!(
        "bis zu {} Orders nach dem Erstkauf · {} Gebührenbudget · {} Gesamtkostendeckel",
        LANGFRIST.orders_je_jahr_max_ohne_erstkauf,
        LANGFRIST.handelsbudget_jahr_ohne_erstkauf,
        LANGFRIST.ki_und_gebuehrenbudget_jahr,
    );
    let echt = get(&d, "/echt/", zeit);
    assert!(echt.contains("Handel noch nicht freigegeben."));
    assert!(echt.contains("Geplanter Jahresrahmen") && echt.contains(&jahresrahmen));
    assert!(!echt.contains("ibkr-papier-jahresbudget"));
    assert!(!get(&d, "/papier/depot", zeit).contains("Geplanter Jahresrahmen"));
    let falscher_token = formular_post("/not-halt", "t=falsch");
    assert_eq!(
        status(&behandle(&d, &Attrappe::default(), &falscher_token, zeit))?,
        403
    );

    for pfad in ["/depot", "/gespraeche"] {
        let auswahl = get(&d, pfad, zeit);
        assert!(auswahl.contains("Gemeinsam"), "{pfad}");
        assert!(!auswahl.contains("autofocus"), "{pfad}");
        let papier_link = format!("href=\"/papier{pfad}\"");
        let echt_link = format!("href=\"/echt{pfad}\"");
        assert!(
            some(auswahl.find(&papier_link), &papier_link)?
                < some(auswahl.find(&echt_link), &echt_link)?,
            "{pfad}"
        );
        let papier = get(&d, &format!("/papier{pfad}"), zeit);
        assert!(
            papier.contains("data-betriebsprofil=\"papiergeld\""),
            "{pfad}"
        );
        assert!(!papier.contains(echtkonto) && !papier.contains("U…6789"));
        let echt = get(&d, &format!("/echt{pfad}"), zeit);
        assert!(echt.starts_with("HTTP/1.1 200 "), "{pfad}");
        assert!(echt.contains("data-betriebsprofil=\"echtgeld\""), "{pfad}");
        assert!(echt.contains("U…6789"), "{pfad}");
        assert!(!echt.contains(echtkonto) && !echt.contains("••••1234"));
        assert_eq!(echt.matches("<form").count(), 1, "{pfad}");
        assert!(echt.contains("action=\"/not-halt\""));
        assert!(
            papier.contains(&format!("{echt_link}>Echtgeld</a>")),
            "{pfad}"
        );
        assert!(
            echt.contains(&format!("{papier_link}>Papiergeld</a>")),
            "{pfad}"
        );
    }
    for pfad in ["/aufgaben", "/neuroschlopf", "/einrichtung"] {
        let gemeinsam = get(&d, pfad, zeit);
        assert!(
            gemeinsam.contains("class=\"gemeinsam-kopf\">Gemeinsam</p>"),
            "{pfad}"
        );
        assert!(
            gemeinsam.contains(r#"class="profilkopf neutral""#),
            "{pfad}"
        );
        assert!(!gemeinsam.contains("data-betriebsprofil="), "{pfad}");
        assert_eq!(gemeinsam.matches(r#"id="bereichswahl""#).count(), 1);
    }
    assert!(get(&d, "/papier/", zeit).contains("data-teil=\"/teil/live\""));
    assert_eq!(vorher, dateien(&wurzel)?);
    assert!(d.sperre().warteschlange.is_empty());
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

#[test]
fn gemeinsame_live_zeilen_warnen_bei_veralteten_daten_und_echthalt() -> Result<(), String> {
    let wurzel = ordner()?;
    let papierkonto = "DU98761234";
    let echtkonto = "U12346789";
    fs::write(wurzel.join("daten/ibkr-papierkonto.txt"), papierkonto).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;
    let attrappe = Attrappe::default();
    let anlegen = formular_post("/echt/einrichtung", &format!("t={TOKEN}&konto={echtkonto}"));
    assert_eq!(status(&behandle(&d, &attrappe, &anlegen, zeit))?, 303);
    let echt_halt = formular_post("/echt/halt", &format!("t={TOKEN}"));
    assert_eq!(status(&behandle(&d, &attrappe, &echt_halt, zeit))?, 303);
    d.sperre().lage_veraltet = true;
    let live = get(&d, "/teil/gemeinsam", zeit);
    assert!(live.contains(
        "bereichswarnung\"><a href=\"/einrichtung#quellen\">Datenbasis</a> · Datenstand veraltet"
    ));
    let (echt, papier) = some(live.split_once("id=\"blick-papier\""), "Papierbereich")?;
    assert!(
        echt.contains("id=\"blick-echt\"")
            && echt.contains(
                "bereichsgrund bereichswarnung\">Der Handel in diesem Bereich ist angehalten."
            )
    );
    assert!(!papier.contains("Der Handel in diesem Bereich ist angehalten."));
    assert!(papier.contains("class=\"depotblick papier\""));
    let gemeinsame_sperre = "Not-Halt für Papier und Echtgeld ist gesetzt.";
    let einstiege = [
        ("/", "Gemeinsam", false, false),
        ("/papier/", "Papiergeld", true, false),
        ("/echt/", "Echtgeld", false, true),
    ];
    for (pfad, _, _, _) in einstiege {
        assert!(!get(&d, pfad, zeit).contains(gemeinsame_sperre), "{pfad}");
    }
    let nothalt = formular_post("/not-halt", &format!("t={TOKEN}"));
    assert_eq!(status(&behandle(&d, &attrappe, &nothalt, zeit))?, 303);
    let live = get(&d, "/teil/gemeinsam", zeit);
    assert_eq!(live.matches(gemeinsame_sperre).count(), 2);
    for (pfad, bereich, papier, echt) in einstiege {
        let html = get(&d, pfad, zeit);
        assert!(
            html.contains(bereich) && html.contains(gemeinsame_sperre),
            "{pfad}"
        );
        assert!(
            !html.contains(papierkonto) && !html.contains(echtkonto),
            "{pfad}"
        );
        assert_eq!(html.contains("••••1234"), papier, "{pfad}");
        assert_eq!(html.contains("U…6789"), echt, "{pfad}");
    }
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

#[test]
fn fehlerseiten_zeigen_denselben_bereich_wie_der_einstieg() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), false);
    let zeit = donnerstag(12, 0)?;
    let attrappe = Attrappe::default();
    for (einstieg, formular, rahmen) in [
        (
            "/aufgaben",
            "/aufgaben/ntfy-app",
            "<p class=\"gemeinsam-kopf\">Gemeinsam</p>",
        ),
        (
            "/papier/einrichtung",
            "/ibkr-papier",
            "<html lang=\"de\" data-betriebsprofil=\"papiergeld\">",
        ),
        (
            "/echt/einrichtung",
            "/echt/einrichtung",
            "<html lang=\"de\" data-betriebsprofil=\"echtgeld\">",
        ),
    ] {
        let normal = get(&d, einstieg, zeit);
        assert!(normal.starts_with("HTTP/1.1 200 ") && normal.contains(rahmen));
        let fremd = anfrage("GET", einstieg, &[("Host", "fremd.invalid")], "");
        let formular = formular_post(formular, "t=falsch");
        for anfrage in [&fremd, &formular] {
            let antwort = behandle(&d, &attrappe, anfrage, zeit);
            assert_eq!(status(&antwort)?, 403);
            let html = text(&antwort);
            assert!(html.contains(rahmen), "{}", anfrage.pfad);
            if einstieg == "/aufgaben" {
                assert!(!html.contains("data-betriebsprofil=\"papiergeld\""));
                assert!(!html.contains("data-betriebsprofil=\"echtgeld\""));
            }
        }
    }
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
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
    assert_eq!(echt.matches("<form").count(), 1);
    assert!(echt.contains("action=\"/not-halt\""));
    assert_eq!(echt.matches("<script src=\"/app-").count(), 1);
    assert!(!echt.contains("data-teil=\"/teil/kopf"));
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

    assert!(get(&d, "/aufgaben", zeit).contains("<button>Echtkonto zuordnen</button>"));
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
    assert!(text(&antwort).contains("Location: /aufgaben#echtweg\r\n"));
    let html = get(&d, "/echt/", zeit);
    assert!(html.contains("U…6789"));
    assert_eq!(html.matches("<h1>Echtkonto zugeordnet</h1>").count(), 1);
    assert_eq!(html.matches("Handel noch nicht freigegeben.").count(), 1);
    assert!(html.contains(
        "<a href=\"/papier/einrichtung#echtgeld-nachweise\">Offene Nachweise ansehen</a>"
    ));
    let nachweise = get(&d, "/papier/einrichtung", zeit);
    assert!(nachweise.contains("id=\"echtgeld-nachweise\"><h4>Weg zum Echtgeld</h4>"));
    assert!(html.contains(
        "id=\"echt-gateway\" open><summary>Prüfen, welches Konto angemeldet ist</summary>"
    ));
    let hinweis = "Kontoart noch nicht gelesen: Echt-Gateway (Port 4001) anmelden.";
    for pfad in [
        "/echt/einrichtung",
        "/teil/statuspanel?profil=echt",
        "/aufgaben",
    ] {
        assert!(get(&d, pfad, zeit).contains(hinweis), "{pfad}");
    }
    assert!(html.contains("action=\"/echt/export\""));
    assert_eq!(status(&anlegen("/echt/export", "t=falsch"))?, 403);
    let beleg = anlegen("/echt/export", &format!("t={TOKEN}"));
    assert_eq!(status(&beleg)?, 200);
    assert!(text(&beleg).contains("application/zip"));
    assert!(!html.contains(konto));
    assert!(!html.contains("••••3210"));
    assert!(get(&d, "/papier/?profil=echt", zeit).contains("IBKR-Papierkonto · ••••3210"));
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
fn echt_kontoart_startet_nur_den_lesenden_sammler() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(12, 0)?;
    let start = |felder: &str| {
        behandle(
            &d,
            &Attrappe::default(),
            &formular_post("/ausfuehren", felder),
            zeit,
        )
    };
    let formular = format!("t={TOKEN}&art=ibkr_echt_kontoart");
    assert_eq!(status(&start(&formular))?, 409);
    assert!(d.sperre().warteschlange.is_empty());

    let bereich =
        Bereich::<Echt>::einrichten(&wurzel.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let seite = get(&d, "/echt/einrichtung", zeit);
    assert!(seite.contains("name=\"art\" value=\"ibkr_echt_kontoart\""));
    assert!(!seite.contains("run.cmd ibkr echt prüfen"));
    assert!(d.sperre().warteschlange.is_empty());
    assert_eq!(status(&start("t=falsch&art=ibkr_echt_kontoart"))?, 403);
    assert_eq!(status(&start(&format!("{formular}&port=4002")))?, 400);
    let antwort = start(&formular);
    assert_eq!(status(&antwort)?, 303);
    assert!(text(&antwort).contains("Location: /echt/einrichtung#echt-gateway\r\n"));
    assert_eq!(status(&start(&formular))?, 409);
    assert!(get(&d, "/echt/einrichtung", zeit).contains("Kontoart prüfen · wartet"));
    let art = Art::IbkrEchtKontoart;
    assert_eq!(art.argumente(), &["ibkr", "echt", "pruefen"]);
    let starter = depot_dienst::werkbank::cargo_starter();
    let befehl = starter(art, &wurzel);
    assert!(befehl.get_args().eq([
        "run",
        "--quiet",
        "-p",
        "depot_sammler",
        "--",
        "ibkr",
        "echt",
        "pruefen"
    ]));
    let (nr, prozess) = some(d.schritt(zeit), "Lesender Testauftrag")?;
    d.verfolge(nr, prozess, || donnerstag(12, 1).ok());
    assert!(
        d.sperre()
            .verlauf
            .front()
            .is_some_and(|lauf| lauf.art == art && lauf.erfolg == Some(true))
    );
    assert!(!bereich.daten().join("journal.txt").exists());

    bereich
        .belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(|e| e.to_string())?;
    assert!(get(&d, "/echt/einrichtung", zeit).contains("Cash-Konto bestätigt."));
    assert!(get(&d, "/teil/statuspanel?profil=echt", zeit).contains("Cash bestätigt"));
    fs::write(bereich.daten().join("gateway-kontoart.txt"), "defekt\n")
        .map_err(|e| e.to_string())?;
    for pfad in ["/echt/einrichtung", "/teil/statuspanel?profil=echt"] {
        assert!(get(&d, pfad, zeit).contains("Kontoart-Beleg unlesbar. Echtgeld bleibt gesperrt."));
    }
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
    assert!(pruefe(&daten).is_ok());
    assert!(pruefe(&echt).is_err_and(|grund| grund == depot_journal::bereich::KONTOART_FEHLT));
    assert_eq!(status(&formular("/echt/halt", &tokenfeld))?, 303);
    let bereich = depot_journal::bereich::Bereich::<depot_journal::bereich::Echt>::laden(&daten)
        .map_err(|e| e.to_string())?
        .ok_or("Echtgeldbereich fehlt")?;
    bereich
        .belege_gatewaykontoart(zeit, Some("Cash"))
        .map_err(|e| e.to_string())?;
    assert!(!get(&d, "/aufgaben", zeit).contains("id=\"echt-gateway\""));
    assert!(pruefe(&daten).is_ok() && pruefe(&echt).is_err());
    assert!(get(&d, "/echt/", zeit).contains("<strong>Halt</strong>"));
    assert_eq!(status(&formular("/not-halt", &tokenfeld))?, 303);
    assert!(pruefe(&daten).is_err() && pruefe(&echt).is_err());
    assert!(get(&d, "/papier/", zeit).contains("<strong>Halt</strong>"));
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
fn pilz_folgt_dem_bestaetigten_not_halt_auch_bei_geschlossener_klappe() -> Result<(), String> {
    use depot_journal::bereichshalt;
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let d = dienst(wurzel.clone(), false);
    let t = donnerstag(12, 0)?;
    let pruefe = |stand: &str| {
        let kennzeichen = format!(r#"data-nothalt="{stand}""#);
        for pfad in [
            "/teil/not-halt",
            "/teil/front",
            "/",
            "/papier/",
            "/echt/",
            "/einrichtung",
        ] {
            let html = get(&d, pfad, t);
            assert_eq!(html.matches(&kennzeichen).count(), 1, "{pfad} {stand}");
            if pfad.starts_with("/teil/") {
                assert_eq!(html.matches("data-start=").count(), 1, "{pfad} {stand}");
                assert!(html.contains(&format!(r#"data-start="{}""#, d.start)));
            } else {
                assert_eq!(html.matches(r#"action="/not-halt""#).count(), 1);
                assert!(html.contains("Zum Lösen: Halt aufheben"));
            }
        }
    };
    pruefe("frei");
    bereichshalt::setzen(&daten)?;
    pruefe("frei");
    assert!(bereichshalt::pruefe_gatewaykonten(&daten, 4002, &["U12345".into()]).is_err());
    pruefe("frei");
    bereichshalt::nothalt(&daten)?;
    pruefe("gesetzt");
    let marke = daten.join("not-halt");
    fs::remove_file(&marke).map_err(|e| e.to_string())?;
    fs::create_dir(&marke).map_err(|e| e.to_string())?;
    pruefe("offen");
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
fn zeitstrahl_zeigt_leerstand_nur_ohne_eintraege() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let t = donnerstag(7, 19)?;
    for pfad in ["/?startseite=klassisch", "/teil/live"] {
        let html = get(&d, pfad, t);
        assert!(html.contains(r#"<h2>Zeitstrahl</h2><p class="leise">Keine Einträge.</p>"#));
    }
    {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        z.zeitplan.termine = (7, 20);
    }
    let html = zeitstrahl_auf_live(&d, t)?;
    assert!(!html.contains("Keine Einträge."));
    assert!(html.contains(r#"<div class="zeitfolge"><h3>Als Nächstes</h3>"#));
    assert!(
        html.contains(r#"aria-hidden="true" style="--stunde:7;--minute:20"></i><b>07:20 Uhr</b>"#)
    );
    Ok(())
}

#[test]
fn live_zeitstrahl_zeigt_boersenzeiten_und_bedingten_papiertag() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let t = donnerstag(7, 19)?;
    let tag = some(t.datum(), "Tag des Zeitplans")?;
    let html = get(&d, "/teil/live", t);
    assert!(!html.contains("<h2>Zeitstrahl</h2><p>Zeitplan aus"));
    assert_eq!(
        get(&d, "/papier/", t)
            .matches("Der Zeitplan ist aus.")
            .count(),
        1
    );
    {
        let mut z = d.sperre();
        z.boersen = vec![Boerse::Xetra, Boerse::Nyse];
        z.zeitplan.an = true;
        z.zeitplan.termine = (7, 20);
        z.zeitplan.kurse = (7, 30);
        z.zeitplan.papier_danach = true;
        z.zeitplan.nachrichten_an = true;
    }
    let html = zeitstrahl_auf_live(&d, t)?;
    let termine = some(html.find("<b>07:20 Uhr</b> Termine"), "Terminabruf")?;
    let xetra = some(html.find("<b>07:30 Uhr</b> Xetra-Kurse"), "Xetra-Abruf")?;
    let nyse = some(html.find("<b>07:30 Uhr</b> US-Kurse"), "US-Abruf")?;
    assert!(termine < xetra && xetra < nyse);
    assert!(html.contains("<h3>Als Nächstes</h3>"));
    assert!(html.contains("<summary>Planungsdetails</summary>"));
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
    let html = zeitstrahl_auf_live(&d, donnerstag(8, 0)?)?;
    assert!(html.contains("Kein Ergebnis protokolliert"));
    d.sperre().erledigt.termine = Some(tag);
    let html = zeitstrahl_auf_live(&d, donnerstag(8, 0)?)?;
    assert!(html.contains("Termine · Fr 06.11.2026"));
    assert!(html.contains(">geplant</span>"));
    d.sperre().zeitplan.kurse = (7, 30);
    let einrichtung = get(&d, "/papier/einrichtung", t);
    assert!(einrichtung.contains("Im Morgenlauf gilt der letzte abgeschlossene Handelstag"));
    assert!(!einrichtung.contains("Beim Abendplan wird jede andere Börse"));

    Ok(())
}

fn zeitstrahl_auf_live(d: &Dienst, zeit: Zeitpunkt) -> Result<String, String> {
    let antwort = get(d, "/teil/live", zeit);
    let (_, zeitstrahl) = some(
        antwort.split_once("<section id=\"zeitstrahl\">"),
        "Zeitstrahl",
    )?;
    let (inhalt, _) = some(zeitstrahl.split_once("</section>"), "Zeitstrahlinhalt")?;
    Ok(inhalt.to_owned())
}

#[test]
fn live_zeitstrahl_behaelt_vier_automatische_morgenlaeufe_nach_neustart_und_abschalten()
-> Result<(), String> {
    use depot_dienst::werkbank::VERLAUF;

    type Testuhr = fn() -> Option<Zeitpunkt>;

    let wurzel = eingeschaltet(ordner()?)?;
    let d = dienst(wurzel.clone(), true);
    d.sperre().boersen = vec![Boerse::Xetra, Boerse::Nyse];
    let laeufe: [(Art, u8, Testuhr); 4] = [
        (Art::Termine, 21, || donnerstag(7, 22).ok()),
        (Art::KurseVon(Boerse::Xetra), 32, || donnerstag(7, 34).ok()),
        (Art::KurseVon(Boerse::Nyse), 35, || donnerstag(7, 36).ok()),
        (Art::Papier, 38, || donnerstag(7, 41).ok()),
    ];
    for (art, minute, ende) in laeufe {
        let (nr, kind) = some(d.schritt(donnerstag(7, minute)?), "Automatischer Lauf")?;
        assert_eq!(
            d.sperre().laufend.as_ref().map(|a| (a.art, a.anlass)),
            Some((art, Anlass::Zeitplan))
        );
        d.verfolge(nr, kind, ende);
    }
    d.einreihen(Art::Termine, Anlass::Hand)?;
    let (nr, kind) = some(d.schritt(donnerstag(8, 0)?), "Manueller Terminabruf")?;
    d.verfolge(nr, kind, || donnerstag(8, 1).ok());

    let pruefen = |d: &Dienst, plan_an| -> Result<(), String> {
        let html = zeitstrahl_auf_live(d, donnerstag(9, 0)?)?;
        assert!(html.contains("Heute · Do 05.11.2026"));
        assert!(!html.contains("Ergebnis unbekannt"));
        assert!(!html.contains("Kein Ergebnis protokolliert"));
        let (_, nach_heute) = some(html.split_once("Heute ·"), "heutige Läufe")?;
        let (heute, _) = some(nach_heute.split_once("</ol>"), "heutige Liste")?;
        let zeilen: Vec<_> = heute.split("<li>").skip(1).collect();
        assert_eq!(zeilen.len(), 4, "{heute}");
        for (zeile, (uhrzeit, art)) in zeilen.into_iter().zip([
            ("07:22", "Termine"),
            ("07:34", "Xetra-Kurse"),
            ("07:36", "US-Kurse"),
            ("07:41", "Papiertag"),
        ]) {
            assert!(
                zeile.contains(&format!("<b>{uhrzeit} Uhr</b> {art}")),
                "{zeile}"
            );
            assert!(zeile.contains(">erfolgreich</span>"), "{zeile}");
        }
        assert_eq!(html.contains("Als Nächstes"), plan_an, "{html}");
        Ok(())
    };
    pruefen(&d, true)?;
    d.setze_zeitplan(Zeitplan::default())
        .map_err(|e| format!("Zeitplan ausschalten: {e:?}"))?;
    for _ in 0..=VERLAUF {
        d.einreihen(Art::Nachrichten, Anlass::Hintergrund)?;
        let (nr, kind) = some(d.schritt(donnerstag(8, 5)?), "Hintergrundlauf")?;
        d.verfolge(nr, kind, || donnerstag(8, 6).ok());
    }
    assert_eq!(d.sperre().verlauf.len(), VERLAUF);
    assert!(
        d.sperre()
            .verlauf
            .iter()
            .all(|a| a.anlass == Anlass::Hintergrund)
    );
    pruefen(&d, false)?;
    drop(d);
    let neu = dienst(wurzel, true);
    assert!(!neu.sperre().zeitplan.an);
    assert_eq!(neu.sperre().verlauf.len(), VERLAUF);
    assert!(
        neu.sperre()
            .verlauf
            .iter()
            .all(|a| a.anlass == Anlass::Hintergrund)
    );
    pruefen(&neu, false)
}

#[test]
fn live_zeitstrahl_unterscheidet_geplant_wartend_laufend_und_fehlenden_abschluss()
-> Result<(), String> {
    let wurzel = eingeschaltet(ordner()?)?;
    let d = dienst(wurzel.clone(), true);
    d.sperre().boersen = vec![Boerse::Xetra];
    let plan = zeitstrahl_auf_live(&d, donnerstag(7, 19)?)?;
    assert!(plan.contains("Als Nächstes"));
    assert!(plan.contains("<b>07:20 Uhr</b> Termine · <span class=\"leise\">geplant"));
    let start = donnerstag(7, 21)?;
    d.einreihen(Art::Termine, Anlass::Zeitplan)?;
    let wartet = zeitstrahl_auf_live(&d, start)?;
    assert!(wartet.contains("Termine · <span class=\"offen\">wartet"));
    let (nr, kind) = some(d.schritt(start), "Terminabruf")?;
    let laeuft = zeitstrahl_auf_live(&d, start)?;
    assert!(laeuft.contains(r#"--stunde:7;--minute:21"></i>seit <b>07:21 Uhr</b>"#));
    assert!(laeuft.contains("seit <b>07:21 Uhr</b> Termine · <span class=\"offen\">läuft"));

    // Ein Zeitplanvermerk allein belegt kein Ergebnis. Daneben bleibt der echte Start sichtbar.
    let tag = some(start.frankfurt_tag(), "Frankfurter Tag")?;
    let erledigt = Erledigt {
        termine: Some(tag),
        kurse: Some(tag),
        ..Erledigt::default()
    };
    fs::write(
        wurzel.join("daten/dienst_erledigt.txt"),
        erledigt.als_text(),
    )
    .map_err(|e| e.to_string())?;
    let wieder = dienst(wurzel, true);
    wieder.sperre().boersen = vec![Boerse::Xetra];
    let vergangen = zeitstrahl_auf_live(&wieder, donnerstag(8, 0)?)?;
    assert!(vergangen.contains("<b>07:21 Uhr</b> Termine · <span class=\"halt\">unterbrochen"));
    assert!(vergangen.contains("Xetra-Kurse · <span class=\"leise\">Kein Ergebnis protokolliert"));
    assert!(!vergangen.contains("Ergebnis unbekannt"));
    d.verfolge(nr, kind, || donnerstag(7, 22).ok());
    Ok(())
}

#[test]
fn live_zeitstrahl_zeigt_konfigurierten_papierabgleich_und_seinen_tatsaechlichen_abschluss()
-> Result<(), String> {
    use depot_journal::Journal;
    use depot_kern::{Cent, ibkr_papier::KONTO_DATEI};

    let wurzel = eingeschaltet(ordner()?)?;
    let daten = wurzel.join("daten");
    let konto = "DU1234567";
    let papierpfad = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&papierpfad).map_err(|e| e.to_string())?;
    fs::write(daten.join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    fs::write(papierpfad.join("abgleich-zeitplan.txt"), "an;18:05\n").map_err(|e| e.to_string())?;
    let journal = papierpfad.join("journal.txt");
    Journal::einrichten(&journal).map_err(|e| format!("{e:?}"))?;
    Journal::oeffnen(&journal)
        .and_then(|mut j| j.eroeffne_ibkr_papier(konto, Cent(100_000)))
        .map_err(|e| format!("{e:?}"))?;
    let d = dienst(wurzel, true);
    let vor = donnerstag(17, 55)?;
    let tag = some(vor.frankfurt_tag(), "Frankfurter Tag")?;
    {
        let mut z = d.sperre();
        z.boersen = vec![Boerse::Xetra];
        z.zeitplan.papier_danach = false;
        z.erledigt.termine = Some(tag);
        z.erledigt.kurse = Some(tag);
    }
    let plan = zeitstrahl_auf_live(&d, vor)?;
    assert!(plan.contains("<b>18:05 Uhr</b> Papierabgleich · <span class=\"leise\">geplant"));
    let kopf = get(&d, "/teil/kopf", donnerstag(18, 8)?);
    assert!(kopf.contains("den nächsten Papierabgleich mit IBKR am 05.11.2026 um 18:05 Uhr"));

    let mut bild = leeres_lagebild()(&d.wurzel, vor);
    bild.betrieb = depot_lage::Betrieb::Pausiert(vec!["Anbieterlimit.".into()]);
    {
        let mut z = d.sperre();
        z.lage = Some(depot_dienst::werkbank::Lage {
            stand: vor,
            depot_version: 1,
            bild,
        });
        z.lage_veraltet = false;
    }
    let plan = zeitstrahl_auf_live(&d, vor)?;
    let (_, naechste) = some(
        plan.split_once("<h3>Als Nächstes</h3>"),
        "Vorschau bei Pause",
    )?;
    let (liste, _) = some(naechste.split_once("</ol>"), "Geplante Läufe bei Pause")?;
    assert!(liste.contains("<b>18:05 Uhr</b> Papierabgleich · <span class=\"leise\">geplant"));
    assert!(liste.contains("Termine · Fr 06.11.2026"));
    assert!(liste.contains("Xetra-Kurse · Fr 06.11.2026"));
    let kopf = get(&d, "/teil/kopf", vor);
    assert!(kopf.contains("Papierbetrieb pausiert"));
    assert!(kopf.contains("den nächsten Papierabgleich mit IBKR am 05.11.2026 um 18:05 Uhr"));
    let live_kopf = get(&d, "/teil/kopf?ansicht=live", vor);
    assert!(live_kopf.contains("Papierbetrieb pausiert"));
    assert!(!live_kopf.contains("den nächsten Papierabgleich mit IBKR"));
    assert!(!live_kopf.contains("Nächster geplanter Lauf"));
    let live = get(&d, "/papier/", vor);
    assert!(live.contains("id=\"betriebsleiste\" data-teil=\"/teil/kopf?ansicht=live\""));
    assert!(!live.contains("den nächsten Papierabgleich mit IBKR"));
    assert!(!live.contains("Nächster geplanter Lauf"));
    assert!(live.contains("<b>18:05 Uhr</b> Papierabgleich · <span class=\"leise\">geplant"));

    let startvermerk = papierpfad.join("abgleich-zeitplan-start.txt");
    assert!(!startvermerk.try_exists().map_err(|e| e.to_string())?);
    let (nr, kind) = some(d.schritt(donnerstag(18, 9)?), "IBKR-Papierabgleich")?;
    assert!(startvermerk.try_exists().map_err(|e| e.to_string())?);
    assert_eq!(
        d.sperre().laufend.as_ref().map(|a| (a.art, a.anlass)),
        Some((Art::IbkrAbgleich, Anlass::Zeitplan))
    );
    d.verfolge(nr, kind, || donnerstag(18, 11).ok());
    d.setze_zeitplan(Zeitplan::default())
        .map_err(|e| format!("Zeitplan ausschalten: {e:?}"))?;
    let fertig = zeitstrahl_auf_live(&d, donnerstag(18, 12)?)?;
    assert!(fertig.contains("<b>18:11 Uhr</b> Papierabgleich · <span class=\"gut\">erfolgreich"));
    assert!(!fertig.contains("Als Nächstes"));
    Ok(())
}

#[test]
fn live_zeitstrahl_zeigt_erfolgreichen_kursabruf_ohne_belegte_abschlusszeit() -> Result<(), String>
{
    use depot_dienst::zeitplan::{Abruf, AbrufAusgang};

    let wurzel = eingeschaltet(ordner()?)?;
    let anker = donnerstag(7, 32)?;
    let tag = some(anker.frankfurt_tag(), "Frankfurter Tag des Kursabrufs")?;
    let erledigt = Erledigt {
        kurse: Some(tag),
        xetra_abruf: Some(Abruf {
            abbruch_wiederholt: false,
            anker,
            versuche: 2,
            ausgang: AbrufAusgang::Ok,
        }),
        ..Erledigt::default()
    };
    fs::write(
        wurzel.join("daten/dienst_erledigt.txt"),
        erledigt.als_text(),
    )
    .map_err(|e| e.to_string())?;
    let d = dienst(wurzel, true);
    d.sperre().boersen = vec![Boerse::Xetra];

    let zeitstrahl = zeitstrahl_auf_live(&d, donnerstag(9, 0)?)?;
    let (_, heute) = some(zeitstrahl.split_once("Heute ·"), "Heutige Läufe")?;
    let (liste, _) = some(heute.split_once("</ol>"), "Heutige Ergebnisliste")?;
    let zeile = some(
        liste
            .split("<li>")
            .find(|zeile| zeile.contains("Xetra-Kurse")),
        "Xetra-Kursabruf",
    )?;
    assert!(
        zeile.contains("erfolgreich · Abschlusszeit unbekannt"),
        "{zeile}"
    );
    assert!(!zeile.contains("laufuhr"), "{zeile}");
    assert!(!zeile.contains(" Uhr"), "{zeile}");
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
    for pfad in ["/papier/", "/teil/live"] {
        let html = get(&d, pfad, zeit);
        let (verlauf, abschnitt) = some(
            html.split_once("<section id=\"ki-ausblick\">"),
            "KI-Ausblick",
        )?;
        let (ausblick, _) = some(abschnitt.split_once("</section>"), "Ende des KI-Ausblicks")?;
        assert_eq!(ausblick.matches("<th scope=\"row\">").count(), 4);
        assert!(ausblick.contains("Papiertag am 05.11.2026 · nach dem letzten Kursabruf"));
        assert!(ausblick.contains("Nächster Aufruf · Claude Opus 5.5 · Denktiefe Hoch"));
        assert!(ausblick.contains("Nächster Aufruf · GPT-6.2 Sol · Denktiefe Niedrig"));
        assert!(ausblick.contains("Vorlauf nach der ersten Nachrichtenaktualisierung"));
        assert!(ausblick.contains("Belegvergleich · Wartet auf einen bestätigten Journalstand."));
        assert!(ausblick.contains("Externe Fragen · Warten auf einen geeigneten Beleg."));
        assert!(verlauf.contains("Dachs (Claude Opus 5.5 · Denktiefe Hoch)"));
        assert!(verlauf.contains("Maus (GPT-6.2 Sol · Denktiefe Niedrig)"));
        assert!(verlauf.contains("Dachs (claude-sonnet-5-5)</a> · Antwort erhalten"));
        assert!(verlauf.contains("<details id=\"weitere-ki-auftraege\"><summary>"));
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
            abbruch_wiederholt: false,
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
    let (_, taetigkeit) = some(html.split_once("id=\"taetigkeit\""), "Tätigkeit")?;
    let (taetigkeit, _) = some(taetigkeit.split_once("</section>"), "Ende der Tätigkeit")?;
    assert_eq!(
        taetigkeit
            .matches("Wartet: Termine abrufen (von Hand)")
            .count(),
        1
    );
    assert!(!taetigkeit.contains("Als Nächstes: Termine abrufen"));
    assert!(taetigkeit.contains("<p class=\"halt\">Zeitplan angehalten: Laufstand unlesbar"));
    assert!(html.contains(r#"<h2>Zeitstrahl</h2><p class="halt">Zeitplan angehalten"#));
    Ok(())
}

#[test]
fn konsole_stil_hell_dunkel() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let html = get(&d, "/papier/", donnerstag(12, 0)?);
    let html = stil(&d, &html, donnerstag(12, 0)?)?;
    assert!(html.contains(":root{--konsole:#f0f0ec}"));
    assert!(html.contains("@media (prefers-color-scheme:dark){:root{--konsole:#10100f}}"));
    assert!(html.contains(".konsole{border:1px solid var(--linie)"));
    assert!(html.contains("max-height:24em;overflow:auto"));
    Ok(())
}

#[test]
fn ruhegarten_liefert_das_gepruefte_webp_und_aendert_keine_daten() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), false);
    let vorher = dateien(&wurzel)?;
    let zeit = donnerstag(12, 0)?;
    let umwelt = Attrappe::default();
    let pfad = "/ruhegarten.webp";

    let abruf = anfrage("GET", pfad, &[("Host", HOST)], "");
    let antwort = behandle(&d, &umwelt, &abruf, zeit);
    assert_eq!(status(&antwort)?, 200);
    let trennung = some(
        antwort.windows(4).position(|w| w == b"\r\n\r\n"),
        "HTTP-Kopf des Ruhegartenbildes",
    )?;
    let (kopf, webp) = some(
        antwort.split_at_checked(trennung.saturating_add(4)),
        "HTTP-Rumpf des Ruhegartenbildes",
    )?;
    let kopf = std::str::from_utf8(kopf).map_err(|e| e.to_string())?;
    for zeile in [
        "Content-Type: image/webp",
        "Cache-Control: no-store",
        "Content-Security-Policy: default-src 'none'; script-src 'self'; \
         style-src 'self'; style-src-attr 'unsafe-inline'; connect-src 'self'; form-action 'self'; \
         frame-ancestors 'none'; base-uri 'none'",
    ] {
        assert!(
            kopf.lines().any(|tatsaechlich| tatsaechlich == zeile),
            "{zeile}"
        );
    }
    assert!(webp.starts_with(b"RIFF"));
    assert_eq!(webp.get(8..12), Some(b"WEBP".as_slice()));
    assert_eq!(webp.len(), 542_784);
    assert_eq!(
        depot_kern::abdruck::sha256_hex(webp),
        "46815b647882ebb74d6ffe2fd4de41aebbc197c74bd7013c6106a2a5b4497212"
    );

    let post = formular_post(pfad, &format!("t={TOKEN}"));
    let antwort = behandle(&d, &umwelt, &post, zeit);
    assert!(matches!(status(&antwort)?, 404 | 405));
    assert!(!text(&antwort).contains("Content-Type: image/webp"));
    assert!(wartend(&d).is_empty());
    assert_eq!(dateien(&wurzel)?, vorher);
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn app_js_liefert_die_gepruefte_fassung() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let antwort = get(&d, "/app.js", donnerstag(12, 0)?);
    let (_, js) = some(antwort.split_once("\r\n\r\n"), "HTTP-Antwort")?;
    // SHA-256 des mit den Browser-Verhaltensproben geprüften Skripts.
    assert_eq!(
        depot_kern::abdruck::sha256_hex(js.as_bytes()),
        "e8ccba5da0d6763028bb73d78d91af419dd5e866c1340050fbf6a4ed485eed48"
    );
    Ok(())
}

#[test]
fn app_js_rettet_scrollstand() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let js = get(&d, "/app.js", donnerstag(12, 0)?);
    let (vorher, nachher) = some(js.split_once("teilErneuern(ziel, t);"), "Auffrischung")?;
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
    let seite = get(&d, "/protokoll?lauf=123-1", t);
    assert!(seite.contains("id=\"betriebsleiste\" data-teil=\"/teil/kopf\""));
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
    let samstag = some(
        Datum::neu(2026, 11, 7).and_then(|d| Zeitpunkt::frankfurt(d, 12, 0, 0)),
        "Samstag",
    )?;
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
        assert!(!live.contains("<section id=\"vorbereitung\">"));
        // Auch beim noch vom Donnerstag stammenden Lagebild gilt die Anzeigezeit.
        let live = get(&d, "/teil/live", samstag);
        let abschnitt = live
            .split_once("<section id=\"vorbereitung\">")
            .and_then(|(_, rest)| rest.split_once("</section>"))
            .map(|(abschnitt, _)| abschnitt)
            .ok_or("Vorbereitung fehlt")?;
        assert!(abschnitt.contains("Noch keine separate Vorbereitung belegt."));
        assert!(abschnitt.contains(erwartet), "{abschnitt}");
        assert!(!abschnitt.contains("Heute ist Handelstag."));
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
    for pfad in ["/papier/", "/teil/live"] {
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
    for pfad in ["/papier/", "/papier/einrichtung", "/teil/kopf"] {
        let html = get(&d, pfad, zeit);
        assert!(
            html.contains("data-heute><b>Heute</b> · Der Zeitplan ist aus."),
            "{pfad}"
        );
        assert!(
            html.contains("<a href=\"/papier/einrichtung#zeitplan\">Zeitplan ansehen</a>"),
            "{pfad}"
        );
    }
    let einrichtung = get(&d, "/papier/einrichtung", zeit);
    assert!(!einrichtung.contains("Praxistage"));
    assert!(einrichtung.contains("<dt>Stornoprobe</dt><dd>Aktuell nicht prüfbar</dd>"));
    assert!(einrichtung.contains("<dt>Füllprobe</dt><dd>Aktuell nicht prüfbar</dd>"));
    assert!(einrichtung.contains("<dt>Technische Abnahme</dt><dd>Ausstehend</dd>"));
    assert!(einrichtung.contains("<dt>Deine Echtgeldfreigabe</dt><dd>Ausstehend</dd>"));
    fs::write(
        wurzel.join("daten/kurse.halt"),
        "Sicherheitsabbruch: Kursdaten unbekannt\n",
    )
    .map_err(|e| e.to_string())?;
    for pfad in ["/papier/", "/papier/einrichtung", "/teil/kopf"] {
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

#[test]
fn echtabgleich_braucht_bestaetigtes_konto_und_feste_argumente() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(12, 0)?;
    let start = |felder: &str| {
        behandle(
            &d,
            &Attrappe::default(),
            &formular_post("/ausfuehren", felder),
            zeit,
        )
    };
    let formular = format!("t={TOKEN}&art=ibkr_echt_abgleich");
    assert_eq!(status(&start(&formular))?, 409);
    Bereich::<Echt>::einrichten(&wurzel.join("daten"), "U61723").map_err(|e| e.to_string())?;
    assert!(get(&d, "/echt/einrichtung", zeit).contains("ibkr_echt_abgleich"));
    assert_eq!(status(&start(&format!("{formular}&port=4002")))?, 400);
    assert_eq!(status(&start("t=falsch&art=ibkr_echt_abgleich"))?, 403);
    assert!(d.sperre().warteschlange.is_empty());
    assert_eq!(status(&start(&formular))?, 303);
    assert_eq!(status(&start(&formular))?, 409);
    let befehl = depot_dienst::werkbank::cargo_starter()(Art::IbkrEchtAbgleich, &wurzel);
    assert!(befehl.get_args().eq([
        "run",
        "--quiet",
        "-p",
        "depot_sammler",
        "--",
        "ibkr",
        "echt",
        "abgleichen"
    ]));
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

#[test]
fn echt_leseautomatik_nur_nach_einschalten_einmal_je_fenster() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let wurzel = eingeschaltet(ordner()?)?;
    let b =
        Bereich::<Echt>::einrichten(&wurzel.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(6, 0)?;
    let post = |felder: &str| {
        behandle(
            &d,
            &Attrappe::default(),
            &formular_post("/echt/leseabgleich", felder),
            zeit,
        )
    };
    assert_eq!(b.leseautomatik(), Ok(false));
    assert_eq!(status(&post("t=falsch&modus=an"))?, 403);
    assert_eq!(
        status(&post(&format!("t={TOKEN}&modus=an&port=4002")))?,
        400
    );
    assert!(d.schritt(zeit).is_none());
    assert_eq!(status(&post(&format!("t={TOKEN}&modus=an")))?, 303);
    assert_eq!(b.leseautomatik(), Ok(true));
    let (nr, prozess) = some(d.schritt(zeit), "Erster Abgleich vor Journaleinrichtung")?;
    d.verfolge(nr, prozess, || donnerstag(6, 1).ok());
    assert_eq!(
        d.sperre().verlauf.front().map(|a| a.art),
        Some(Art::IbkrEchtAbgleich)
    );
    assert!(d.schritt(zeit).is_none());
    assert!(!b.daten().join("journal.txt").exists());
    let wieder = dienst(wurzel.clone(), true);
    let tag = zeit.frankfurt_tag().ok_or("Tag")?;
    {
        let mut z = wieder.sperre();
        z.boersen = vec![Boerse::Xetra];
        z.erledigt.termine = Some(tag);
        z.erledigt.kurse = Some(tag);
        z.zeitplan.papier_danach = false;
    }
    let fenster: [fn() -> Option<Zeitpunkt>; 3] = [
        || donnerstag(6, 0).ok(),
        || donnerstag(9, 20).ok(),
        || donnerstag(18, 0).ok(),
    ];
    for uhr in fenster {
        let t = some(uhr(), "Lesezeit")?;
        let (nr, prozess) = some(wieder.schritt(t), "Leseauftrag")?;
        wieder.verfolge(nr, prozess, uhr);
        assert_eq!(
            wieder.sperre().verlauf.front().map(|a| a.art),
            Some(Art::IbkrEchtAbgleich)
        );
        assert!(wieder.schritt(t).is_none());
    }
    assert_eq!(status(&post(&format!("t={TOKEN}&modus=aus")))?, 303);
    assert_eq!(b.leseautomatik(), Ok(false));
    assert!(dienst(wurzel.clone(), true).schritt(zeit).is_none());
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

#[test]
fn uebersicht_bleibt_auch_ohne_handel_lesbar_und_ohne_vorauswahl() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let zeit = donnerstag(12, 0)?;
    let vorher = dateien(&d.wurzel)?;
    let start = get(&d, "/?startseite=klassisch", zeit);
    let teil = get(&d, "/teil/gemeinsam", zeit);
    let (_, fragment) = some(teil.split_once("\r\n\r\n"), "Inhalt")?;
    assert!(start.contains(fragment));
    assert!(fragment.contains(&seiten::marke(&d.start)));
    assert!(start.contains(r#"href="/" aria-current="page">Übersicht</a>"#));
    assert!(start.contains(r#"data-teil="/teil/gemeinsam""#));
    for id in [
        "blick-echt",
        "blick-papier",
        "zeitstrahl",
        "offene-aufgaben",
        "aufgaben-alle",
        "ki-ausblick",
        "papier-gespraeche",
        "echt-details",
        "papier-details",
    ] {
        assert_eq!(
            fragment.matches(&format!(r#"id="{id}""#)).count(),
            1,
            "{id}"
        );
    }
    assert!(fragment.find("blick-echt") < fragment.find("blick-papier"));
    assert!(fragment.contains(r#"href="/papier/gespraeche""#));
    assert!(!fragment.contains("<form") && !fragment.contains("data-wert="));
    assert_eq!(fragment.matches("Depotwert</dt><dd>OFFEN").count(), 2);
    assert_eq!(fragment.matches("Bargeld</dt><dd>OFFEN").count(), 2);
    assert_eq!(
        fragment
            .matches("Gewinn/Verlust seit Start</dt><dd>OFFEN")
            .count(),
        2
    );
    assert!(!fragment.contains("0,00 €") && !fragment.contains("Noch kein Auftrag"));
    assert!(fragment.matches("class=\"aufgabenschritt\"").count() <= 3);
    assert_eq!(start.matches(r#"action="/not-halt""#).count(), 1);
    assert_eq!(vorher, dateien(&d.wurzel)?);
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn uebersicht_zeigt_die_betraege_des_internen_papierdepots() -> Result<(), String> {
    let d = depot_mit_positionen()?;
    let t = donnerstag(18, 0)?;
    let teil = get(&d, "/teil/gemeinsam", t);
    for pfad in [
        "/",
        "/?startseite=kreislauf",
        "/papier/",
        "/echt/",
        "/papier/depot",
        "/echt/depot",
        "/neuroschlopf",
        "/einrichtung",
        "/teil/gemeinsam",
    ] {
        let html = get(&d, pfad, t);
        let mut ids = std::collections::BTreeSet::new();
        for tag in html
            .split('<')
            .filter_map(|s| s.split_once('>').map(|(tag, _)| tag))
        {
            if !tag.contains(" data-roh=") {
                continue;
            }
            let (_, rest) = some(tag.split_once(r#" data-schluessel=""#), "Kennung fehlt")?;
            let (id, _) = some(rest.split_once('"'), "Kennung unvollständig")?;
            assert!(!id.is_empty() && ids.insert(id), "{pfad} · Kennung {id}");
            if let Some((_, rest)) = tag.split_once(r#" data-wert=""#) {
                let (betrag, _) = some(rest.split_once('"'), "Betrag fehlt")?;
                assert!(
                    betrag.parse::<i64>().is_ok()
                        && tag.contains(&format!(r#" data-roh="{betrag}""#))
                );
            }
        }
        if matches!(pfad, "/" | "/teil/gemeinsam") {
            assert!(ids.contains("papier-gesamt"), "{pfad}");
        }
        if pfad == "/papier/depot" {
            assert!(ids.contains("depot-gesamt"));
        }
    }
    let (echt, papier) = some(teil.split_once("id=\"blick-papier\""), "Papier")?;
    let details = get(&d, "/papier/depot", t);
    for feld in ["gesamt", "bargeld", "start"] {
        let (_, wert) = some(
            details.split_once(&format!(r#"data-schluessel="depot-{feld}" "#)),
            feld,
        )?;
        let (zahl, _) = some(wert.split_once("</span>"), "Betrag")?;
        assert!(
            papier.contains(&format!(r#"data-schluessel="papier-{feld}" {zahl}</span>"#)),
            "{feld}"
        );
        assert!(!echt.contains(zahl));
    }
    assert!(papier.contains("Noch kein Auftrag"));
    let order = depot_mit_order()?;
    let html = get(&order, "/?startseite=klassisch", t);
    assert!(html.contains("Kauf · 10 ×") && html.contains("liegt beim Papiermakler"));
    assert!(html.contains("Vergleich mit EUNL"));
    Ok(())
}

#[test]
fn uebersicht_zeigt_nur_das_dem_echtkonto_zugeordnete_journal() -> Result<(), String> {
    use depot_journal::{
        Journal,
        bereich::{Bereich, Echt},
    };
    use depot_kern::{Topf, TopfId, messlatte::ibkr::LANGFRIST};
    let d = depot_mit_positionen()?;
    let t = donnerstag(18, 0)?;
    let tag = some(t.frankfurt_tag(), "Tag")?;
    let b = Bereich::<Echt>::einrichten(&d.wurzel.join("daten"), "U12345")
        .map_err(|e| format!("{e:?}"))?;
    let pfad = b.daten().join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, LANGFRIST.startkapital).map_err(|e| format!("{e:?}"))?;
    {
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        j.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    }
    let echt = |html: String| {
        html.split_once("id=\"blick-papier\"")
            .map(|(teil, _)| teil.to_owned())
            .ok_or("Spalte".to_owned())
    };
    let offen = echt(get(&d, "/teil/gemeinsam", t))?;
    assert!(offen.contains("Bargeld</dt><dd>OFFEN"));
    assert!(!offen.contains("data-schluessel=\"echt-"));
    {
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let hash = depot_kern::abdruck::sha256_hex(b.konto().as_bytes());
        j.beobachte(tag, &format!("echt-start-v1;{hash};22222"))
            .map_err(|e| format!("{e:?}"))?;
    }
    let vorher = dateien(&d.wurzel)?;
    let detail = get(&d, "/echt/depot", t);
    let ansicht = echt(get(&d, "/teil/gemeinsam", t))?;
    assert!(!offen.contains("Echtjournal · kein offener Auftrag"));
    assert!(ansicht.contains("Echtjournal · kein offener Auftrag"));
    assert!(!ansicht.contains("Kein erfolgreicher Abgleich im Verlauf"));
    for text in [
        format!(
            r#"data-schluessel="echt-bargeld" data-wert="{}""#,
            LANGFRIST.startkapital.0
        ),
        "Noch kein Auftrag".into(),
        format!(
            r#"data-schluessel="echt-gesamt" data-wert="{}""#,
            LANGFRIST.startkapital.0
        ),
        r#"data-schluessel="echt-start" data-wert="0""#.into(),
        "Nur Bargeld".into(),
    ] {
        assert!(ansicht.contains(&text) && detail.contains(&text), "{text}");
    }
    assert!(ansicht.contains("Vergleich mit EUNL offen · Erster Depotabschluss fehlt."));
    assert!(ansicht.contains("Depotrendite seit Start in Prozent"));
    assert!(ansicht.contains("rotate(0.00deg)") && ansicht.contains("EUNL offen"));
    assert!(!ansicht.contains("U12345") && !ansicht.contains("22222"));
    assert_eq!(vorher, dateien(&d.wurzel)?);
    assert!(wartend(&d).is_empty());
    // Die Basis ist der Startbeleg, der Wert kommt aus dem aktuellen Topf.
    let mut aktuell =
        Topf::neu(TopfId::A, depot_kern::Cent(98_765)).map_err(|e| format!("{e:?}"))?;
    let speichern = |topf: &Topf| {
        Journal::oeffnen(&pfad)
            .and_then(|mut j| j.setze_topf(topf))
            .map_err(|e| format!("{e:?}"))
    };
    speichern(&aktuell)?;
    for html in [
        echt(get(&d, "/teil/gemeinsam", t))?,
        get(&d, "/teil/echtstand", t),
    ] {
        assert!(html.contains(r#"data-schluessel="echt-gesamt" data-wert="98765""#));
        assert!(html.contains(r#"data-schluessel="echt-start" data-wert="-1235""#));
    }
    aktuell.setze_bestand(
        depot_kern::Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?,
        1,
    );
    speichern(&aktuell)?;
    let position = echt(get(&d, "/teil/gemeinsam", t))?;
    assert!(position.contains("Depotwert</dt><dd>OFFEN"));
    assert!(position.contains("Gewinn/Verlust seit Start</dt><dd>OFFEN"));
    assert!(position.contains(r#"data-schluessel="echt-bargeld" data-wert="98765""#));
    Ok(())
}

#[test]
fn pflanzenbewuchs_gilt_sofort_und_nach_neustart() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let t = donnerstag(12, 0)?;
    let poste = |wert: &str| {
        let a = formular_post("/pflanzenbewuchs", &format!("t={TOKEN}&bewuchs={wert}"));
        text(&behandle(&d, &Attrappe::default(), &a, t))
    };
    assert!(get(&d, "/einrichtung", t).contains(r#"value="an" selected>an"#));
    assert!(get(&d, "/teil/takt", t).contains(r#"data-pflanzen="an""#));
    assert!(poste("aus").contains("Location: /einrichtung#pflanzen"));
    assert!(get(&d, "/teil/takt", t).contains(r#"data-pflanzen="aus""#));
    assert!(poste("falsch").starts_with("HTTP/1.1 400 "));
    for pfad in ["/", "/papier/", "/echt/"] {
        assert!(!get(&d, pfad, t).contains("data-ruhegarten"));
    }
    let neu = dienst(wurzel, true);
    assert!(get(&neu, "/einrichtung", t).contains(r#"value="aus" selected>aus"#));
    assert!(poste("an").contains("Location: /einrichtung#pflanzen"));
    assert!(get(&d, "/teil/takt", t).contains(r#"data-pflanzen="an""#));
    Ok(())
}

#[test]
fn erststand_und_dateien_sind_an_den_inhalt_gebunden() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    let u: Arc<dyn Umwelt> = Arc::new(Attrappe::default());
    let antwort =
        depot_dienst::behandle_am_desktop(&d, &u, &anfrage("GET", "/", &[("Host", HOST)], ""), t);
    let html = text(&antwort);
    assert!(html.contains("\r\nServer-Timing: dienst;dur="));
    for url in [
        "/",
        "/papier/",
        "/echt/",
        "/einrichtung",
        "/neuroschlopf",
        "/aufgaben",
        "/papier/depot",
    ] {
        let s = get(&d, url, t);
        assert!(s.contains("Cache-Control: no-store"));
        assert!(s.contains("name=\"erststand\""), "{url}");
        assert!(s.contains("class=\"lagezeile\"") && s.contains("Papier-Zwilling"));
        assert!(
            !s.contains("<style>")
                && !s.contains("Wird geprüft")
                && !s.contains("Messwerte werden geprüft"),
            "{url}"
        );
    }
    for (anfang, name, endung) in [
        (r#"<script src=""#, "app", "js"),
        (r#"rel="stylesheet" href=""#, "stil", "css"),
    ] {
        let pfad = html
            .split_once(anfang)
            .and_then(|(_, s)| s.split_once('"'))
            .ok_or("Dateipfad")?
            .0;
        let datei = get(&d, pfad, t);
        let (kopf, rumpf) = datei.split_once("\r\n\r\n").ok_or("Datei")?;
        assert!(kopf.contains("Cache-Control: private, max-age=31536000, immutable"));
        let hash = depot_kern::abdruck::sha256_hex(rumpf.as_bytes());
        assert_eq!(pfad, format!("/{name}-{hash}.{endung}"));
        assert!(!get(&d, &format!("/{name}-alt.{endung}"), t).contains("immutable"));
    }
    Ok(())
}

#[test]
fn anzeigetakt_erkennt_kontowechsel_bei_identischen_dateimetadaten()
-> Result<(), Box<dyn std::error::Error>> {
    let d = dienst(ordner()?, false);
    let zeit = donnerstag(11, 0)?;
    let pfad = d
        .wurzel
        .join("daten")
        .join(depot_kern::ibkr_papier::KONTO_DATEI);
    fs::write(&pfad, "DU12345")?;
    let stand = fs::metadata(&pfad)?.modified()?;
    let vorher = get(&d, "/teil/takt", zeit);
    assert_eq!(vorher, get(&d, "/teil/takt", zeit));
    fs::write(&pfad, "DU54321")?;
    fs::File::options()
        .write(true)
        .open(&pfad)?
        .set_modified(stand)?;
    assert_ne!(vorher, get(&d, "/teil/takt", zeit));
    Ok(())
}

#[test]
fn takt_folgt_dem_papierbeleg_statt_dateizeiten() -> Result<(), Box<dyn std::error::Error>> {
    use depot_journal::ibkr_abruf;
    use depot_kern::{Cent, ibkr_papier::KONTO_DATEI};

    let d = dienst(ordner()?, false);
    let zeit = donnerstag(11, 0)?;
    let konto = "DU12345";
    let datenpfad = d.wurzel.join("daten");
    let kontopfad = datenpfad.join(KONTO_DATEI);
    let ordner = datenpfad.join("ibkr-papier").join(konto);
    let abruf = ordner.join("abrufstand.txt");
    fs::write(&kontopfad, konto)?;
    ibkr_abruf::vermerken(&d.wurzel, konto, Some((zeit, Cent(123))))?;
    let vorher = get(&d, "/teil/takt", zeit);
    let datum = std::time::UNIX_EPOCH;
    for pfad in [&kontopfad, &abruf] {
        let datei = fs::File::options().write(true).open(pfad)?;
        datei.set_modified(datum)?;
        drop(datei);
        assert_eq!(vorher, get(&d, "/teil/takt", zeit));
    }

    // Gleiche Länge, gleiche Dateiänderungszeit und weiterhin frisch.
    let laenge = fs::metadata(&abruf)?.len();
    ibkr_abruf::vermerken(&d.wurzel, konto, Some((zeit, Cent(456))))?;
    let datei = fs::File::options().write(true).open(&abruf)?;
    datei.set_modified(datum)?;
    drop(datei);
    assert_eq!(fs::metadata(&abruf)?.len(), laenge);
    assert_eq!(fs::metadata(&abruf)?.modified()?, datum);
    let neu = get(&d, "/teil/takt", zeit);
    assert_ne!(vorher, neu);
    assert_eq!(neu, get(&d, "/teil/takt", zeit));
    Ok(())
}

#[test]
fn anzeigetakt_erkennt_den_ablauf_des_papierabrufs_in_derselben_minute() -> Result<(), String> {
    use depot_kern::{Cent, ibkr_papier::KONTO_DATEI};

    let d = dienst(ordner()?, false);
    let konto = "DU12345";
    fs::write(d.wurzel.join("daten").join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    depot_journal::ibkr_abruf::vermerken(&d.wurzel, konto, Some((donnerstag(11, 0)?, Cent::NULL)))
        .map_err(|e| e.to_string())?;
    let grenze = donnerstag(11, 15)?;
    let danach = some(
        Zeitpunkt::aus_sekunden(grenze.sekunden().saturating_add(1)),
        "901 s",
    )?;
    let frisch = get(&d, "/teil/takt", grenze);
    assert_eq!(frisch, get(&d, "/teil/takt", grenze));
    let alt = get(&d, "/teil/takt", danach);
    assert_ne!(frisch, alt);
    assert_eq!(alt, get(&d, "/teil/takt", danach));
    Ok(())
}

#[test]
fn teilstand_liefert_nur_geaenderte_lesefelder() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    let laden = |felder: &str| {
        text(&behandle(
            &d,
            &Attrappe::default(),
            &anfrage(
                "GET",
                "/teil/staende",
                &[("Host", HOST), ("X-Teile", felder)],
                "",
            ),
            t,
        ))
    };
    let s = get(&d, "/?startseite=klassisch", t);
    let hash = s
        .split_once(r#"id="hauptseite" data-abdruck=""#)
        .and_then(|(_, s)| s.split_once('"'))
        .ok_or("Erststand")?
        .0;
    let gleich = laden(&format!("/teil/gemeinsam:{hash}"));
    assert!(gleich.ends_with("\r\n\r\n{}"));
    let neu = laden(&format!("/teil/gemeinsam:{hash},/teil/live:"));
    assert!(neu.contains("\"/teil/live\":[") && !neu.contains("\"/teil/gemeinsam\":["));
    let feld = |url: &str| -> Result<String, String> {
        let direkt = get(&d, url, t);
        let (_, html) = direkt.split_once("\r\n\r\n").ok_or("Teilantwort")?;
        let hash = depot_kern::abdruck::sha256_hex(html.as_bytes());
        Ok(format!(
            r#""{url}":["{hash}",{}]"#,
            depot_kern::json::zitiere(html)
        ))
    };
    let beide = laden(&format!(
        "/teil/lage?seite=ki:,/teil/gemeinsam:{hash},/teil/lage?seite=echt:"
    ));
    let (_, json) = beide.split_once("\r\n\r\n").ok_or("Sammelantwort")?;
    assert_eq!(
        json,
        format!(
            "{{{},{}}}",
            feld("/teil/lage?seite=echt")?,
            feld("/teil/lage?seite=ki")?
        )
    );
    let fehler = laden("/teil/live:,/unbekannt:");
    assert!(fehler.starts_with("HTTP/1.1 409 ") && fehler.ends_with("\r\n\r\nTeilstand fehlt"));
    for seite in [
        "papier",
        "echt",
        "beide",
        "aufgaben",
        "ki",
        "neuro",
        "einrichtung",
    ] {
        let url = format!("/teil/lage?seite={seite}");
        let direkt = get(&d, &url, t);
        let (_, html) = direkt.split_once("\r\n\r\n").ok_or("Lagezeile")?;
        assert!(html.contains("lage-papier"));
        let hash = depot_kern::abdruck::sha256_hex(html.as_bytes());
        assert!(laden(&format!("{url}:{hash}")).ends_with("\r\n\r\n{}"));
        assert!(laden(&format!("{url}:")).contains(&depot_kern::json::zitiere(html)));
    }
    for feld in [
        "/teil/lage?seite=fremd:",
        "/teil/lage?seite=echt&zusatz=1:",
        "/not-halt:",
        "/teil/staende:",
        "/teil/live:,/teil/live:",
        "/teil/live:x",
    ] {
        assert!(laden(feld).starts_with("HTTP/1.1 4"));
    }
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn echtabgleich_wartet_auf_programmstand_ohne_auftrag_zu_verlieren() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    for anlass in [Anlass::Dienststart, Anlass::Hand] {
        let wurzel = eingeschaltet(ordner()?)?;
        let konto = Bereich::<Echt>::einrichten(&wurzel.join("daten"), "U61723")
            .map_err(|e| e.to_string())?;
        let d = dienst(wurzel.clone(), true);
        let zeit = donnerstag(6, 0)?;
        d.sperre().programmstand_wird_gesichert = true;
        if anlass == Anlass::Hand {
            d.einreihen(Art::IbkrEchtAbgleich, anlass)?;
        } else {
            konto.setze_leseautomatik(true).map_err(|e| e.to_string())?;
        }
        for _ in 0..2 {
            assert!(d.schritt(zeit).is_none());
            assert_eq!(wartend(&d), vec![(Art::IbkrEchtAbgleich, anlass)]);
        }
        d.sperre().programmstand_wird_gesichert = false;
        let (nr, prozess) = some(d.schritt(zeit), "Abgleich nach der Sicherung")?;
        d.verfolge(nr, prozess, || donnerstag(6, 1).ok());
        assert_eq!(
            d.sperre().verlauf.front().map(|a| a.art),
            Some(Art::IbkrEchtAbgleich)
        );
        assert!(d.schritt(zeit).is_none());
        assert!(wartend(&d).is_empty());
        fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
fn wartender_echtabgleich_beachtet_inzwischen_abgeschalteten_leseplan() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let wurzel = eingeschaltet(ordner()?)?;
    let konto =
        Bereich::<Echt>::einrichten(&wurzel.join("daten"), "U61723").map_err(|e| e.to_string())?;
    konto.setze_leseautomatik(true).map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(6, 0)?;
    d.sperre().programmstand_wird_gesichert = true;
    assert!(d.schritt(zeit).is_none());
    assert_eq!(
        wartend(&d),
        vec![(Art::IbkrEchtAbgleich, Anlass::Dienststart)]
    );
    konto
        .setze_leseautomatik(false)
        .map_err(|e| e.to_string())?;
    d.sperre().programmstand_wird_gesichert = false;
    assert!(d.schritt(zeit).is_none());
    assert!(wartend(&d).is_empty());
    assert!(d.sperre().laufend.is_none());
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

#[test]
fn erster_gescheiterter_echtabgleich_ist_auch_ohne_abschluss_rot() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let wurzel = eingeschaltet(ordner()?)?;
    Bereich::<Echt>::einrichten(&wurzel.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let d = dienst(wurzel, false);
    let zeit = donnerstag(6, 0)?;
    let panel = "/teil/statuspanel?profil=echt";
    let vorher = get(&d, panel, zeit);
    assert!(vorher.contains(r#"id="statuslampe-broker" class="statuslampe statuslampe--wartet""#));
    assert!(
        vorher.contains(r#"id="statuslampe-abgleich" class="statuslampe statuslampe--neutral""#)
    );
    d.einreihen(Art::IbkrEchtAbgleich, Anlass::Hand)?;
    let (nr, prozess) = some(d.schritt(zeit), "Abgleich")?;
    d.verfolge(nr, prozess, || donnerstag(6, 1).ok());
    let danach = get(&d, panel, donnerstag(6, 2)?);
    assert!(
        danach.contains(r#"id="statuslampe-abgleich" class="statuslampe statuslampe--fehler""#)
    );
    assert!(danach.contains("Gescheitert"));
    Ok(())
}

#[test]
fn seitenwechsel_haelt_kopf_lage_und_nothalt_auf_demselben_stand() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    let teil = |url: &str| {
        let antwort = get(&d, url, t);
        assert!(antwort.starts_with("HTTP/1.1 200"), "{url}");
        antwort
            .split_once("\r\n\r\n")
            .map(|(_, inhalt)| inhalt.to_owned())
            .ok_or("Teilantwort fehlt")
    };
    for halt in ["frei", "gesetzt"] {
        if halt == "gesetzt" {
            depot_journal::bereichshalt::nothalt(&d.wurzel.join("daten"))?;
        }
        for (ziel, ansicht) in [
            ("/depot", "beide"),
            ("/gespraeche", "ki"),
            ("/einrichtung", "einrichtung"),
            ("/", "beide"),
            ("/papier/depot", "papier"),
            ("/papier/gespraeche", "ki"),
            ("/papier/einrichtung", "einrichtung"),
            ("/echt/depot", "echt"),
            ("/echt/gespraeche", "ki"),
            ("/echt/einrichtung", "einrichtung"),
        ] {
            let seite = get(&d, ziel, t);
            let front = teil("/teil/front")?;
            let lage = teil(&format!("/teil/lage?seite={ansicht}"))?;
            assert!(front.contains(&format!(r#"data-nothalt="{halt}""#)));
            assert!(seite.contains(&front), "Kopf {ziel} bei {halt}");
            assert!(seite.contains(&lage), "Lage {ziel} bei {halt}");
            assert!(seite.contains("Cache-Control: no-store"));
        }
    }
    Ok(())
}

#[test]
fn mehr_liefert_beide_teile_mit_dem_angezeigten_profil_aus() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    let offen = "eins=1; depotschlopf_mehr=auf; zwei=2";
    let seite = |ziel, cookie, host| {
        let a = anfrage("GET", ziel, &[("Host", host), ("Cookie", cookie)], "");
        text(&behandle(&d, &Attrappe::default(), &a, t))
    };
    for (ziel, profil) in [
        ("/einrichtung", "gemeinsam"),
        ("/papier/?profil=echt", "papier"),
        ("/echt/", "echt"),
    ] {
        let html = seite(ziel, offen, HOST);
        assert!(html.starts_with("HTTP/1.1 200 "), "{ziel}");
        let (_, nach) = some(html.split_once(r#"<details id="mehr" open>"#), ziel)?;
        let (mehr, _) = some(nach.split_once("<nav "), "Hauptnavigation")?;
        assert_eq!(mehr.matches(r#"class="gatewaypaar""#).count(), 1);
        assert_eq!(mehr.matches(r#"id="statuslampe-tentakel""#).count(), 1);
        for url in [
            "/teil/klappe",
            &format!("/teil/statuspanel?profil={profil}"),
        ] {
            let teil = get(&d, url, t);
            let (_, inhalt) = some(teil.split_once("\r\n\r\n"), url)?;
            assert!(
                inhalt.contains("data-start=") && mehr.contains(inhalt),
                "{ziel} {url}"
            );
        }
        let zu = get(&d, ziel, t);
        assert!(zu.contains(r#"<details id="mehr">"#));
        assert!(!zu.contains(r#"class="gatewaypaar""#));
        assert!(!zu.contains(r#"id="statuslampe-tentakel""#));
    }
    let fremd = seite("/", offen, "fremd.invalid");
    assert!(fremd.starts_with("HTTP/1.1 403 ") && !fremd.contains(TOKEN));
    let unpassend = "xdepotschlopf_mehr=auf; depotschlopf_mehr=aufgeklappt";
    assert!(!seite("/", unpassend, HOST).contains(r#"class="gatewaypaar""#));
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn kreislauf_getrennt_mit_klassischem_rueckweg() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(12, 0)?;
    let vorher = dateien(&d.wurzel)?;
    for (weg, profil) in [
        ("/?startseite=kreislauf", "papier"),
        ("/?bereich=papier", "papier"),
        ("/?bereich=echt", "echt"),
    ] {
        let seite = get(&d, weg, t);
        assert_eq!(seite.matches(r#"action="/not-halt""#).count(), 1);
        assert!(seite.contains(&format!(r#"id="kreislauf" data-bereich="{profil}""#)));
        let teil = get(&d, &format!("/teil/kreislauf?bereich={profil}"), t);
        let (_, fragment) = some(teil.split_once("\r\n\r\n"), "Teil")?;
        assert!(seite.contains(fragment));
        assert!(!fragment.contains("23/125") && !fragment.contains("17:45."));
    }
    for weg in ["/", "/?startseite=klassisch"] {
        let klassisch = get(&d, weg, t);
        assert!(klassisch.contains("blick-papier"));
        assert!(!klassisch.contains(r#"id="kreislauf""#));
        assert_eq!(klassisch.matches(r#"action="/not-halt""#).count(), 1);
    }
    let mit_wahl = |ziel, cookie| {
        text(&behandle(
            &d,
            &Attrappe::default(),
            &anfrage("GET", ziel, &[("Host", HOST), ("Cookie", cookie)], ""),
            t,
        ))
    };
    let wahl = "sonst=1; depot_startseite_47410=kreislauf";
    let kreis = mit_wahl("/", wahl);
    assert!(kreis.contains(r#"id="kreislauf""#));
    assert!(!kreis.contains("blick-papier"));
    assert!(mit_wahl("/?startseite=klassisch", wahl).contains("blick-papier"));
    assert!(mit_wahl("/", "depot_startseite_47410=kreislaufX").contains("blick-papier"));
    assert!(!get(&d, "/app.js", t).contains(r#"location.replace("/?startseite="#));
    assert_eq!(vorher, dateien(&d.wurzel)?);
    assert!(wartend(&d).is_empty());
    Ok(())
}
