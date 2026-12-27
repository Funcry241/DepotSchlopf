use super::*;
use depot_journal::bereichshalt as halt;

fn stand_im_formular(html: &str) -> Option<&str> {
    let (_, form) = html.split_once("action=\"/papier/halt-aufheben\"")?;
    let (form, _) = form.split_once("</form>")?;
    let (_, wert) = form.split_once("name=\"abdruck\" value=\"")?;
    wert.split_once('"').map(|(wert, _)| wert)
}

fn statusklappe(html: &str) -> Option<(&str, &str)> {
    let (attribute, inhalt) = html
        .split("<details ")
        .skip(1)
        .filter_map(|detail| detail.split_once('>'))
        .find(|(attribute, _)| attribute.contains("class=\"statusklappe"))?;
    Some((attribute, inhalt.split_once("</details>")?.0))
}

#[test]
fn statuspanel_steht_vor_dem_menue_und_laesst_den_bereich_getrennt() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let zeit = donnerstag(18, 0)?;
    for (seite, profil) in [
        ("/", "gemeinsam"),
        ("/papier/", "papier"),
        ("/echt/", "echt"),
    ] {
        let teilpfad = format!("/teil/statuspanel?profil={profil}");
        let html = get(&d, seite, zeit);
        let (_, nach_panel) = html
            .split_once("<section id=\"statuspanel\"")
            .ok_or_else(|| format!("Statusanzeige fehlt auf {seite}"))?;
        let (panel, danach) = some(nach_panel.split_once("</section>"), "Statusbereich")?;
        assert!(panel.contains("class=\"statuspanel\""));
        assert!(panel.contains(&format!("data-teil=\"{teilpfad}\"")));
        assert!(panel.contains("aria-label=\"Statusanzeige\""));
        assert!(danach.contains("class=\"nav-seiten\""));

        let teil = get(&d, &teilpfad, zeit);
        assert!(teil.starts_with("HTTP/1.1 200"), "{teilpfad}");
        let gemeinsam = profil == "gemeinsam";
        assert_eq!(
            teil.matches(r#"class="statuspanel-gruppe""#).count(),
            if gemeinsam { 4 } else { 6 }
        );
        assert_eq!(teil.matches(r#"id="statuslampe-tentakel""#).count(), 1);
        let (_, letzte) = some(
            teil.rsplit_once(r#"<div class="statuspanel-gruppe">"#),
            "Instrument",
        )?;
        assert!(letzte.starts_with(r#"<details id="statuslampe-tentakel""#));
        assert!(letzte.contains(r#"href="/einrichtung#tentakel""#));
        assert!(!teil.contains(r#"class="tentakel""#));
        for id in [
            "statuslampe-papier",
            "statuslampe-echt",
            "statuslampe-nothalt",
        ] {
            assert_eq!(
                teil.contains(&format!("id=\"{id}\"")),
                gemeinsam,
                "{profil}"
            );
        }
        for id in [
            "statuslampe-broker",
            "statuslampe-abgleich",
            "statuslampe-halt",
            "statuslampe-kaeufe",
            "statuslampe-freigabe",
        ] {
            assert_eq!(
                teil.contains(&format!("id=\"{id}\"")),
                !gemeinsam,
                "{profil}"
            );
        }
        assert!(statusklappe(&teil).is_none());
        assert!(!teil.contains("<form"));
    }
    assert!(get(&d, "/teil/statuspanel?profil=fremd", zeit).starts_with("HTTP/1.1 404"));
    Ok(())
}

#[test]
fn sammellampen_zeigen_den_grund_der_uebersicht_zugeklappt() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let zeit = donnerstag(18, 0)?;
    let uebersicht = get(&d, "/teil/gemeinsam", zeit);
    let panel = get(&d, "/teil/statuspanel?profil=gemeinsam", zeit);
    assert!(!panel.contains("Stand offen"));
    for (profil, grund) in [
        ("papier", "IBKR-Papierkonto nicht eingerichtet"),
        ("echt", "Echtgeld nicht eingerichtet"),
    ] {
        assert!(uebersicht.contains(grund));
        let id = format!("id=\"statuslampe-{profil}\"");
        let (_, lampe) = some(panel.split_once(&id), profil)?;
        let (lampe, _) = some(lampe.split_once("</details>"), profil)?;
        let (kopf, details) = some(lampe.split_once("</summary>"), profil)?;
        assert!(kopf.contains("statuslampe--neutral"));
        let wert = format!("<span class=\"statuslampe-wert\">{grund}</span>");
        assert!(kopf.contains(&wert));
        assert!(!details.contains(grund));
        assert!(details.contains(&format!("href=\"/{profil}/\"")));
    }
    Ok(())
}

#[test]
fn statuspanel_zeigt_geschlossene_klappe_nur_fuer_das_aktuelle_papierangebot() -> Result<(), String>
{
    let d = dienst(ordner()?, false);
    let daten = d.wurzel.join("daten");
    let zeit = donnerstag(18, 0)?;
    let papierstatus = || get(&d, "/teil/statuspanel?profil=papier", zeit);
    assert!(statusklappe(&papierstatus()).is_none());

    halt::setzen(&daten)?;
    let papier = papierstatus();
    let (attribute, inhalt) = some(statusklappe(&papier), "Papier-Schutzklappe")?;
    assert!(papier.contains("<span class=\"statuslampe-wert\">Aktiv</span>"));
    assert!(
        !attribute
            .split_ascii_whitespace()
            .any(|wert| wert == "open")
    );
    assert!(inhalt.contains("href=\"/papier/#bereichshalt\""));
    assert!(!inhalt.contains("<form") && !inhalt.contains("<button"));
    let kennung = |attribute: &str| {
        attribute
            .split_once("id=\"")
            .and_then(|(_, danach)| danach.split_once('"'))
            .map(|(id, _)| id.to_owned())
    };
    let erste_kennung = some(kennung(attribute), "Klappenkennung")?;
    let gleich = papierstatus();
    assert_eq!(
        statusklappe(&gleich).and_then(|(a, _)| kennung(a)),
        Some(erste_kennung.clone())
    );

    let echt = get(&d, "/teil/statuspanel?profil=echt", zeit);
    assert!(statusklappe(&echt).is_none());
    assert!(!echt.contains("/papier/#bereichshalt"));
    assert!(echt.contains("<span class=\"statuslampe-wert\">Inaktiv</span>"));
    assert!(echt.contains("<span class=\"statuslampe-wert\">Gesperrt</span>"));
    assert!(echt.contains("<span class=\"statuslampe-wert\">Fehlt</span>"));
    let gemeinsam = get(&d, "/teil/statuspanel?profil=gemeinsam", zeit);
    assert!(statusklappe(&gemeinsam).is_none());
    assert!(gemeinsam.contains("statuslampe--halt"));
    assert!(gemeinsam.contains("<span class=\"statuslampe-wert\">Prüfung nötig</span>"));
    assert!(gemeinsam.contains("<p>Papier-Halt prüfen"));
    // „Gemeinsam“ steht schon im Kopf der gemeinsamen Seite, die Kachel wiederholt es nicht.
    assert!(!gemeinsam.contains("statuslampe-marke"));

    halt::setzen(&daten)?;
    let neuer_halt = papierstatus();
    let (attribute, _) = some(statusklappe(&neuer_halt), "Neue Papier-Schutzklappe")?;
    assert_ne!(
        some(kennung(attribute), "Neue Klappenkennung")?,
        erste_kennung
    );
    assert!(
        !attribute
            .split_ascii_whitespace()
            .any(|wert| wert == "open")
    );
    assert!(halt::pruefe(&daten, &daten).is_err());
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn kopf_fuehrt_nach_dem_letzten_halt_bis_zum_neuen_papierabgleich() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_journal::bereich::{Bereich, Papier};
    use depot_journal::papierabgleich::{Papierabgleich, dienststart};

    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let d = dienst(wurzel, false);
    let zeit = donnerstag(18, 0)?;
    let tag = zeit.frankfurt_tag().ok_or("Tag")?;
    dienststart(&daten, &"1".repeat(64))?;
    let kopf = || get(&d, "/papier/teil/kopf", zeit);
    let hinweis = "Papierabgleich nötig.";
    assert!(!kopf().contains(hinweis));
    halt::setzen(&daten)?;
    halt::nothalt(&daten)?;
    let aufheben = || -> Result<(), String> {
        let seite = get(&d, "/papier/", zeit);
        let abdruck = stand_im_formular(&seite).ok_or("Haltangebot")?;
        let post = formular_post(
            "/papier/halt-aufheben",
            &format!("t={TOKEN}&abdruck={abdruck}"),
        );
        let ja = Attrappe {
            sperrfreigabe: true,
            ..Attrappe::default()
        };
        assert_eq!(status(&behandle(&d, &ja, &post, zeit))?, 303);
        Ok(())
    };
    aufheben()?;
    let weiterer_halt = kopf();
    assert!(weiterer_halt.contains("href=\"/papier/#bereichshalt\""));
    assert!(!weiterer_halt.contains(hinweis));
    aufheben()?;
    let ohne_konto = kopf();
    assert!(ohne_konto.contains(hinweis));
    assert!(ohne_konto.contains("href=\"/papier/einrichtung#ibkr-papier\""));
    assert!(get(&d, "/papier/einrichtung", zeit).contains("id=\"ibkr-papier\""));
    assert!(!get(&d, "/echt/", zeit).contains(hinweis));

    let konto = "DU12345";
    Bereich::<Papier>::einrichten(&daten, konto).map_err(|e| e.to_string())?;
    let papier = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
    let ordner = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    Journal::oeffnen(&pfad)
        .and_then(|mut j| j.eroeffne_ibkr_papier(konto, depot_kern::Cent(100_000)))
        .map_err(|e| format!("{e:?}"))?;
    let ziel = get(&d, "/papier/einrichtung", zeit);
    assert!(ziel.contains(hinweis));
    assert!(ziel.contains("id=\"ibkr-abgleich\"") && ziel.contains("Jetzt abgleichen"));
    assert!(kopf().contains("href=\"/papier/einrichtung#ibkr-abgleich\""));
    {
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut lauf = Papierabgleich::beginne(&papier, &mut j, tag)?;
        lauf.journal()
            .beobachte(tag, depot_kern::ibkr_papier::ABGLEICH_OK)
            .map_err(|e| format!("{e:?}"))?;
        lauf.abschliessen()?;
    }
    assert!(!kopf().contains(hinweis));
    Ok(())
}

#[test]
fn papierabgleich_zeigt_neustart_fehlversuch_und_kontowechsel_auf_allen_seiten()
-> Result<(), String> {
    use depot_journal::Journal;
    use depot_journal::bereich::{Bereich, Papier};
    use depot_journal::papierabgleich::{Papierabgleich, dienststart};
    use depot_kern::ibkr_papier::{ABGLEICH_HALT, ABGLEICH_OK};

    let d = dienst(ordner()?, false);
    let daten = d.wurzel.join("daten");
    let zeit = donnerstag(18, 0)?;
    let tag = zeit.frankfurt_tag().ok_or("Tag")?;
    let einrichten = |konto| -> Result<_, String> {
        Bereich::<Papier>::einrichten(&daten, konto).map_err(|e| e.to_string())?;
        let ordner = daten.join("ibkr-papier").join(konto);
        fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
        let pfad = ordner.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        Journal::oeffnen(&pfad)
            .and_then(|mut j| j.eroeffne_ibkr_papier(konto, depot_kern::Cent(100_000)))
            .map_err(|e| format!("{e:?}"))?;
        Ok(pfad)
    };
    let pfad = einrichten("DU12345")?;
    let papier = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
    let abgleich = |text, abschliessen| -> Result<(), String> {
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut lauf = Papierabgleich::beginne(&papier, &mut j, tag)?;
        if let Some(text) = text {
            lauf.journal()
                .beobachte(tag, text)
                .map_err(|e| format!("{e:?}"))?;
        }
        if abschliessen {
            lauf.abschliessen()?;
        }
        Ok(())
    };
    let zeige =
        || ["/", "/papier/teil/kopf", "/teil/ibkr-abgleich"].map(|pfad| get(&d, pfad, zeit));
    let pruefe = |erwartet: &str, erfolg: bool| {
        for (i, seite) in zeige().into_iter().enumerate() {
            if i == 1 && erfolg {
                assert!(!seite.contains("Abgleich erfolgreich"));
                continue;
            }
            assert!(seite.contains(erwartet), "{erwartet}");
            assert_eq!(seite.contains("Abgleich erfolgreich"), erfolg);
        }
    };

    dienststart(&daten, &"1".repeat(64))?;
    abgleich(Some(ABGLEICH_OK), true)?;
    pruefe("Abgleich erfolgreich", true);

    // Der Journalbeleg bleibt maßgeblich, auch wenn der Dienstverlauf rotiert.
    fuelle_kurzverlauf(&d, zeit);
    let html = get(&d, "/", zeit);
    assert!(html.contains("Abgleich erfolgreich · 05.11.2026"));
    assert!(!html.contains("Kein erfolgreicher Abgleich im Verlauf"));
    let bericht = html
        .split_once("data-besuch=")
        .and_then(|(_, s)| s.split_once("</details>"))
        .ok_or("Rückblick fehlt")?
        .0;
    assert_eq!(bericht.matches("<li ").count(), 1);
    assert!(bericht.contains("Nach Update suchen · fehlgeschlagen"));
    d.sperre().verlauf.clear();
    dienststart(&daten, &"2".repeat(64))?;
    pruefe("Papierabgleich nötig.", false);
    assert!(get(&d, "/teil/ibkr-abgleich", zeit).contains("Letzter erfolgreicher Journalabgleich"));

    abgleich(Some(ABGLEICH_OK), true)?;
    pruefe("Abgleich erfolgreich", true);
    abgleich(None, false)?;
    pruefe("Papierabgleich nötig.", false);
    abgleich(Some(ABGLEICH_HALT), false)?;
    let [gemeinsam, heute, details] = zeige();
    assert!(gemeinsam.contains("Papier-Abgleich: Halt"));
    assert!(heute.contains("Papier-Abgleich: Halt"));
    assert!(details.contains("Halt beheben"));
    assert!(!details.contains("Abgleich erfolgreich"));
    let panel = get(&d, "/teil/statuspanel?profil=papier", zeit);
    assert!(panel.contains("<span class=\"statuslampe-wert\">Aktiv</span>"));
    assert!(panel.contains("<span class=\"statuslampe-wert\">Gesperrt</span>"));
    assert!(statusklappe(&panel).is_none());

    abgleich(Some(ABGLEICH_OK), true)?;
    pruefe("Abgleich erfolgreich", true);
    einrichten("DU54321")?;
    pruefe("Papierabgleich nötig.", false);
    assert!(
        !get(&d, "/teil/ibkr-abgleich", zeit).contains("Letzter erfolgreicher Journalabgleich")
    );
    Ok(())
}

#[test]
fn gefuehrter_papierhalt_prueft_herkunft_bereich_bestaetigung_und_wiederholung()
-> Result<(), String> {
    let ort = ordner()?;
    let daten = ort.join("daten");
    let d = dienst(ort, false);
    let zeit = donnerstag(18, 0)?;
    let nein = Attrappe::default();
    let ja = Attrappe {
        sperrfreigabe: true,
        ..Attrappe::default()
    };
    let rohe_seite = get(&d, "/papier/", zeit);
    assert!(stand_im_formular(&rohe_seite).is_none());
    let lokal = rohe_seite
        .split_once("id=\"bereichshalt\"")
        .and_then(|(_, s)| s.split_once("</section>"))
        .map(|(s, _)| s)
        .ok_or("Haltabschnitt")?;
    assert!(lokal.contains("action=\"/papier/halt\""));
    assert!(!lokal.contains("/not-halt"));
    assert!(rohe_seite.contains("<section class=\"not-halt\" id=\"not-halt\">"));
    halt::setzen(&daten)?;
    let seite = get(&d, "/papier/", zeit);
    let stand = stand_im_formular(&seite).ok_or("Kein Angebot")?;
    let felder = format!("t={TOKEN}&abdruck={stand}");
    let ziel = "/papier/halt-aufheben";
    let senden = |pfad, f: &str, u: &Attrappe| behandle(&d, u, &formular_post(pfad, f), zeit);
    assert!(seite.contains("<button>Hebe den Halt auf</button>"));
    assert!(seite.contains("Bestätige am Windows-Rechner."));
    assert!(get(&d, "/teil/kopf", zeit).contains("href=\"/papier/#bereichshalt\""));
    assert!(get(&d, ziel, zeit).starts_with("HTTP/1.1 404"));
    assert_eq!(status(&senden("/halt-aufheben", &felder, &ja))?, 404);
    assert_eq!(status(&senden("/echt/halt-aufheben", &felder, &ja))?, 409);
    assert_eq!(
        status(&senden(ziel, &format!("t=falsch&abdruck={stand}"), &ja))?,
        403
    );
    assert_eq!(
        status(&senden(ziel, &format!("{felder}&bereich=echt"), &ja))?,
        400
    );
    let fremd = anfrage(
        "POST",
        ziel,
        &[
            ("Host", HOST),
            ("Origin", "http://fremd.invalid"),
            ("Content-Type", "application/x-www-form-urlencoded"),
        ],
        &felder,
    );
    assert_eq!(status(&behandle(&d, &ja, &fremd, zeit))?, 403);
    assert!(text(&senden(ziel, &felder, &nein)).contains("bereichshalt_nicht_bestaetigt"));
    assert!(halt::pruefe(&daten, &daten).is_err());
    assert!(text(&senden(ziel, &felder, &ja)).contains("bereichshalt_aufgehoben"));
    halt::pruefe(&daten, &daten)?;
    halt::setzen(&daten)?;
    assert_eq!(status(&senden(ziel, &felder, &ja))?, 409);
    assert!(halt::pruefe(&daten, &daten).is_err());
    Ok(())
}

#[test]
fn vorfall_mit_zwei_gatewaykonten_wird_nur_fuer_papier_aufgehoben() -> Result<(), String> {
    let ort = ordner()?;
    let daten = ort.join("daten");
    let d = dienst(ort, false);
    let zeit = donnerstag(18, 0)?;
    let papier = "DU12345678";
    let echt = "U12345678";
    fs::write(daten.join("ibkr-papierkonto.txt"), papier).map_err(|e| e.to_string())?;
    depot_journal::bereich::Bereich::<depot_journal::bereich::Echt>::einrichten(&daten, echt)
        .map_err(|e| e.to_string())?;
    assert!(halt::pruefe_gatewaykonten(&daten, 4002, &[echt.into()]).is_err());
    let pruefen = |port, konto: &str| {
        let vorfall = halt::probe_beginnen(&daten, port)?;
        halt::probe_bestaetigen(&daten, vorfall.as_ref(), port, &[konto.into()], zeit)
    };
    let start = get(&d, "/papier/", zeit);
    assert!(start.contains("run.cmd ibkr papier prüfen"));
    assert!(start.contains("href=\"/echt/einrichtung#echt-gateway\""));
    assert!(!start.contains("run.cmd ibkr echt prüfen"));
    assert!(stand_im_formular(&start).is_none());
    assert_eq!(start.matches("Not-Halt: Kontoverwechslung").count(), 1);
    let statuspanel = || get(&d, "/teil/statuspanel?profil=papier", zeit);
    assert!(statusklappe(&statuspanel()).is_none());
    pruefen(4002, papier)?;
    assert!(stand_im_formular(&get(&d, "/papier/", zeit)).is_none());
    assert!(statusklappe(&statuspanel()).is_none());
    pruefen(4001, echt)?;
    assert!(statusklappe(&statuspanel()).is_some());
    let html = get(&d, "/papier/", zeit);
    let abdruck = stand_im_formular(&html).ok_or("Freigabeangebot")?;
    let ja = Attrappe {
        sperrfreigabe: true,
        ..Attrappe::default()
    };
    let aufheben = formular_post(
        "/papier/halt-aufheben",
        &format!("t={TOKEN}&abdruck={abdruck}"),
    );
    assert_eq!(status(&behandle(&d, &ja, &aufheben, zeit))?, 303);
    halt::pruefe(&daten, &daten)?;
    assert!(statusklappe(&statuspanel()).is_none());
    assert!(halt::pruefe(&daten, &daten.join("echt")).is_err());
    let echt_seite = get(&d, "/echt/", zeit);
    assert!(
        echt_seite.contains(
            "Aufhebung des Echtgeldhalts braucht einen eigenen persönlichen Freigabebeleg"
        )
    );
    assert!(!echt_seite.contains("action=\"/echt/halt-aufheben\""));
    assert!(!html.contains(papier) && !html.contains(echt));
    Ok(())
}

#[test]
fn ohne_echtkonto_reicht_die_frische_papierprobe() -> Result<(), String> {
    let ort = ordner()?;
    let daten = ort.join("daten");
    let d = dienst(ort, false);
    let zeit = donnerstag(18, 0)?;
    let papier = "DU12345678";
    fs::write(daten.join("ibkr-papierkonto.txt"), papier).map_err(|e| e.to_string())?;
    assert!(halt::pruefe_gatewaykonten(&daten, 4002, &["U12345678".into()]).is_err());
    let html = get(&d, "/papier/", zeit);
    assert!(html.contains("Prüfe das Papierkonto"));
    assert!(html.contains("run.cmd ibkr papier prüfen"));
    assert!(!html.contains("/echt/einrichtung#echt-gateway") && !html.contains("beiden Gateways"));
    assert!(stand_im_formular(&html).is_none());
    let vorfall = halt::probe_beginnen(&daten, 4002)?;
    halt::probe_bestaetigen(&daten, vorfall.as_ref(), 4002, &[papier.into()], zeit)?;
    let html = get(&d, "/papier/", zeit);
    let abdruck = stand_im_formular(&html).ok_or("Papierangebot")?;
    let ja = Attrappe {
        sperrfreigabe: true,
        ..Attrappe::default()
    };
    let post = formular_post(
        "/papier/halt-aufheben",
        &format!("t={TOKEN}&abdruck={abdruck}"),
    );
    assert_eq!(status(&behandle(&d, &ja, &post, zeit))?, 303);
    halt::pruefe(&daten, &daten)?;
    assert!(!daten.join("echt").exists());
    Ok(())
}

#[test]
fn neuer_halt_waehrend_des_desktopdialogs_bleibt_gesetzt() -> Result<(), String> {
    let ort = ordner()?;
    let daten = ort.join("daten");
    let d = dienst(ort, false);
    let zeit = donnerstag(18, 0)?;
    halt::setzen(&daten)?;
    let html = get(&d, "/papier/", zeit);
    let abdruck = stand_im_formular(&html).ok_or("Angebot")?;
    let formular = formular_post(
        "/papier/halt-aufheben",
        &format!("t={TOKEN}&abdruck={abdruck}"),
    );
    let (meldet, offen) = std::sync::mpsc::channel();
    let (weiter, wartet) = std::sync::mpsc::channel();
    let u: Arc<dyn Umwelt> = Arc::new(Attrappe {
        sperrfreigabe: true,
        dialogpause: Some(Dialogpause {
            offen: meldet,
            weiter: Mutex::new(wartet),
        }),
        ..Attrappe::default()
    });
    let stand = super::ort(&text(&depot_dienst::behandle_am_desktop(
        &d, &u, &formular, zeit,
    )));
    assert!(stand.starts_with("/desktop-dialog?id="));
    let limit = std::time::Duration::from_secs(5);
    offen.recv_timeout(limit).map_err(|e| e.to_string())?;
    let anderer_dialog = formular_post("/papierdialog-test", &format!("t={TOKEN}"));
    assert_eq!(
        status(&depot_dienst::behandle_am_desktop(
            &d,
            &u,
            &anderer_dialog,
            zeit
        ))?,
        409
    );
    halt::nothalt(&daten)?;
    weiter.send(()).map_err(|e| e.to_string())?;
    let bis = std::time::Instant::now() + limit;
    loop {
        let antwort = get(&d, &format!("/teil{stand}"), zeit);
        if !antwort.contains("Bestätige am Windows-Rechner.") {
            assert!(antwort.contains("href=\"/papier/#bereichshalt\""));
            assert!(!antwort.contains("Der bestätigte Halt im Papierbereich ist aufgehoben."));
            break;
        }
        if std::time::Instant::now() >= bis {
            return Err("Keine Dialogantwort".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(halt::pruefe(&daten, &daten).is_err());
    Ok(())
}

#[test]
fn anzeige_zaehlt_haltwechsel_auch_im_selben_augenblick() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let zeit = donnerstag(18, 0)?;
    let takt = || get(&d, "/teil/takt", zeit);
    let alt = takt();
    assert!(alt.contains("data-version="));
    assert_eq!(alt, takt());
    let panel = || get(&d, "/teil/statuspanel?profil=papier", zeit);
    let vorher = panel();
    halt::nothalt(&d.wurzel.join("daten"))?;
    assert_ne!(alt, takt());
    assert_ne!(vorher, panel());
    assert_eq!(panel(), panel());
    Ok(())
}

fn fuelle_kurzverlauf(d: &Dienst, zeit: Zeitpunkt) {
    use std::fmt::Write as _;
    let mut zeilen = String::new();
    for nr in 1..=22 {
        let sek = zeit.sekunden().saturating_sub(23).saturating_add(nr);
        let art = if nr == 1 {
            "ibkr_abgleich"
        } else {
            "update_pruefen"
        };
        let ergebnis = if nr == 22 { "fehler" } else { "ok" };
        let _ = writeln!(
            zeilen,
            "verlauf-v1;ende;{sek}-{nr};{art};zeitplan;{sek};{sek};{ergebnis}"
        );
    }
    let geladen = depot_dienst::verlauf::lies(&zeilen);
    assert_eq!(geladen.unlesbar, 0);
    assert_eq!(geladen.auftraege.len(), 20);
    assert!(
        geladen
            .auftraege
            .iter()
            .all(|a| a.art == Art::UpdatePruefen)
    );
    d.sperre().verlauf = geladen.auftraege.into();
}
