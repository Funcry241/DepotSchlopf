use super::*;

const ABGLEICH_DETAILS: &str = "<details id=\"ibkr-abgleich-details\"><summary id=\"ibkr-abgleich-details-knopf\">Details zum Papierabgleich</summary>";

#[test]
fn papierabgleich_zeigt_bereichshalt_vor_unverfuegbarem_journal() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Papier};
    use depot_journal::{Journal, bereichshalt};

    let d = dienst(ordner()?, false);
    let zeit = donnerstag(18, 0)?;
    let daten = d.wurzel.join("daten");
    let konto = "DU12345";
    Bereich::<Papier>::einrichten(&daten, konto).map_err(|e| e.to_string())?;
    let ordner = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let pruefungen = || get(&d, "/teil/papierpruefungen", zeit);
    assert!(pruefungen().contains("Papierjournal ist in Arbeit."));

    bereichshalt::setzen(&daten)?;
    let halt = "Der Handel in diesem Bereich ist angehalten.";
    for ziel in ["/", "/papier/teil/kopf"] {
        assert!(get(&d, ziel, zeit).contains(halt), "{ziel}");
    }
    let panel = get(&d, "/teil/statuspanel?profil=papier", zeit);
    assert!(panel.contains(halt));
    assert!(panel.contains("<span class=\"statuslampe-wert\">Pausiert</span>"));
    assert!(!panel.contains("Journal in Arbeit"));
    let pruefe = |journalhinweis: &str| -> Result<(), String> {
        let html = pruefungen();
        let (tabelle, details) = some(html.split_once("</table>"), "Prüftabelle")?;
        assert!(tabelle.contains(halt));
        assert!(tabelle.contains("href=\"/papier/#bereichshalt\">Prüfe den Halt</a>"));
        assert!(!tabelle.contains(journalhinweis));
        assert!(!tabelle.contains("Jetzt abgleichen"));
        assert!(details.contains(journalhinweis));
        Ok(())
    };
    pruefe("Papierjournal ist in Arbeit.")?;

    drop(journal);
    fs::remove_file(pfad.with_extension("vermerk")).map_err(|e| e.to_string())?;
    pruefe("Papierjournal nicht lesbar.")?;
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn papierfreigabe_zeigt_lesestand_in_kachel_und_nachweisen() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_journal::bereich::{Bereich, Papier};
    use depot_kern::ibkr_papier::KONTO_DATEI;

    let d = dienst(ordner()?, false);
    let zeit = donnerstag(18, 0)?;
    let konto = "DU12345";
    let daten = d.wurzel.join("daten");
    let ordner = daten.join("ibkr-papier").join(konto);
    let pfad = ordner.join("journal.txt");
    let vermerk = pfad.with_extension("vermerk");
    let bestand =
        || [daten.join(KONTO_DATEI), pfad.clone(), vermerk.clone()].map(|p| fs::read(p).ok());

    let pruefe = |wert: &str, grund: &str, einzelwert: &str| -> Result<(), String> {
        let vorher = bestand();
        let panel = get(&d, "/teil/statuspanel?profil=papier", zeit);
        let lampe = panel
            .split_once("id=\"statuslampe-freigabe\"")
            .and_then(|(_, rest)| rest.split_once("</details>"))
            .map(|(lampe, _)| lampe)
            .ok_or("Freigabe-Kachel fehlt")?;
        let klasse = match grund {
            "Papierjournal ist in Arbeit." => "blau",
            "Papierjournal nicht lesbar." => "fehler",
            "Papierkonto fehlt." | "Papierjournal fehlt." => "neutral",
            _ => "wartet",
        };
        assert!(lampe.contains(&format!("statuslampe--{klasse}")), "{grund}");
        assert!(
            lampe.contains(&format!("class=\"statuslampe-wert\">{wert}</span>")),
            "{grund}"
        );
        assert!(lampe.contains(grund), "{grund}");
        assert!(lampe.contains("href=\"/papier/einrichtung#echtgeld-nachweise\""));
        let seite = get(&d, "/papier/einrichtung", zeit);
        let ziel = seite
            .split_once("<section id=\"echtgeld-nachweise\">")
            .and_then(|(_, rest)| rest.split_once("</section>"))
            .map(|(ziel, _)| ziel)
            .ok_or("Ziel der Kachel fehlt")?;
        let (sichtbar, details) = ziel.split_once("<details ").ok_or("Probendetails fehlen")?;
        assert!(sichtbar.contains(&format!("{wert} · {grund}")), "{grund}");
        for probe in ["Stornoprobe", "Füllprobe"] {
            assert!(
                details.contains(&format!("<dt>{probe}</dt><dd>{einzelwert}</dd>")),
                "{grund}"
            );
        }
        assert_eq!(bestand(), vorher);
        assert!(wartend(&d).is_empty());
        Ok(())
    };
    let nicht_pruefbar = |grund| pruefe("Nicht prüfbar", grund, "Aktuell nicht prüfbar");
    let ausstehend = || {
        pruefe(
            "Ausstehend",
            "Storno- und Füllprobe stehen aus.",
            "Ausstehend",
        )
    };

    nicht_pruefbar("Papierkonto fehlt.")?;
    Bereich::<Papier>::einrichten(&daten, konto).map_err(|e| e.to_string())?;
    nicht_pruefbar("Papierjournal fehlt.")?;
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    ausstehend()?;

    let schreiber = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    nicht_pruefbar("Papierjournal ist in Arbeit.")?;
    drop(schreiber);
    ausstehend()?;

    fs::remove_file(&vermerk).map_err(|e| e.to_string())?;
    nicht_pruefbar("Papierjournal nicht lesbar.")
}

#[test]
fn papierprofil_bindet_manuelles_eur_und_rechte_an_das_angezeigte_konto() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let zeit = donnerstag(12, 0)?;
    let tag = some(zeit.frankfurt_tag(), "Bestätigungsdatum")?;
    let ziel = "/ibkr-papier/kontobestaetigung";
    let post = |ziel: &str, daten: &str| {
        let anfrage = formular_post(ziel, daten);
        behandle(&d, &Attrappe::default(), &anfrage, zeit)
    };
    assert!(!get(&d, "/papier/einrichtung", zeit).contains("Kontoangaben bestätigen"));
    let konto = "DUR1234567";
    let kontoformular = |konto| format!("t={TOKEN}&konto={konto}");
    assert!(text(&post("/ibkr-papier", &kontoformular(konto))).contains("ibkr=gespeichert"));
    let seite = get(&d, "/papier/einrichtung", zeit);
    assert!(!seite.contains(konto));
    assert!(!seite.contains("Cash-Konto"));
    assert!(seite.contains("Bestätigung für Papierkonto ••••4567 ausstehend."));
    for beschriftung in ["Basiswährung EUR", "Tiered", "Aktien und ETFs erlaubt"] {
        assert!(seite.contains(beschriftung));
    }
    let abdruck = some(
        seite
            .split_once("name=\"kontoabdruck\" value=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(wert, _)| wert),
        "Kontobindung",
    )?;
    let teil = format!("t={TOKEN}&kontoabdruck={abdruck}&eur=ja");
    let alle = format!("{teil}&aktien_etf_rechte=ja");
    assert_eq!(status(&post(ziel, &teil))?, 400);
    assert_eq!(status(&post(ziel, &alle.replace(TOKEN, "falsch")))?, 403);
    assert_eq!(status(&post(&format!("/echt{ziel}"), &alle))?, 404);
    assert!(
        get(&d, "/papier/einrichtung", zeit)
            .contains("Bestätigung für Papierkonto ••••4567 ausstehend.")
    );
    assert!(
        text(&post(ziel, &alle)).contains("Location: /papier/einrichtung#ibkr-kontobestaetigung")
    );
    let datum = depot_lage::datum_text(tag);
    assert!(get(&d, "/papier/einrichtung", zeit).contains(&format!(
        "Kontoangaben für Papierkonto ••••4567 am {datum} bestätigt."
    )));
    assert!(wartend(&d).is_empty());

    assert!(text(&post("/ibkr-papier", &kontoformular("DU7654321"))).contains("ibkr=gespeichert"));
    assert_eq!(status(&post(ziel, &alle))?, 409);
    assert!(
        get(&d, "/papier/einrichtung", zeit)
            .contains("Bestätigung für Papierkonto ••••4321 ausstehend.")
    );
    Ok(())
}

#[test]
fn neustart_formular_bindet_den_geprueften_papierbestand() -> Result<(), String> {
    use depot_journal::{
        Journal,
        bereich::{Bereich, Papier},
        ibkr_neustart,
    };
    use depot_kern::ibkr_papier::{
        ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_HALTGRUND, KONTO_DATEI,
    };
    use depot_kern::{Cent, Topf, TopfId};

    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(12, 0)?;
    let daten = wurzel.join("daten");
    let konto = "DUR123456";
    fs::write(daten.join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    let ordner = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
    journal.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    let tag = some(zeit.frankfurt_tag(), "Handelstag")?;
    journal
        .beobachte(
            tag,
            &format!("{ABGLEICH_HALT}{ABGLEICH_FELDTRENNER}{ABGLEICH_HALTGRUND}abgleich"),
        )
        .map_err(|e| format!("{e:?}"))?;
    drop(journal);

    let pruefungen = || get(&d, "/teil/papierpruefungen", zeit);
    let post = |ziel: &str, felder: &str| {
        let a = formular_post(ziel, &format!("t={TOKEN}&{felder}"));
        text(&behandle(&d, &Attrappe::default(), &a, zeit))
    };
    assert!(pruefungen().contains("Bestand prüfen"));
    assert!(!pruefungen().contains("Papierjournal neu einrichten"));
    assert!(pruefungen().contains("Stattdessen Geldbewegung eintragen"));
    let ziel = "/ibkr-papierjournal-neustart";
    assert!(post(ziel, "abdruck=falsch").starts_with("HTTP/1.1 409"));
    assert!(post("/ausfuehren", "art=ibkr_neustart").starts_with("HTTP/1.1 400"));
    assert!(wartend(&d).is_empty());

    let papier = Bereich::<Papier>::laden(&daten).map_err(|e| format!("{e:?}"))?;
    ibkr_neustart::vorschau(&papier, Cent(198_759))?;
    let a = some(ibkr_neustart::angebot(&daten, konto), "Angebot")?;
    let seite = pruefungen();
    assert!(seite.contains("Papierjournal neu einrichten"));
    assert!(seite.contains(&a.abdruck));
    assert!(!seite.contains(konto));
    let felder = format!("abdruck={}", a.abdruck);
    assert!(post("/echt/ibkr-papierjournal-neustart", &felder).starts_with("HTTP/1.1 404"));
    assert!(post(ziel, &felder).contains("Location: /papier/einrichtung#papierabgleich-hilfe"));
    assert_eq!(wartend(&d), [(Art::IbkrNeustart, Anlass::Hand)]);
    assert!(post(ziel, &felder).contains("ibkrabgleich=belegt"));
    assert_eq!(wartend(&d).len(), 1);
    Ok(())
}

#[test]
fn geldbewegung_ist_an_papierkonto_und_formular_gebunden() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_kern::ibkr_papier::{ABGLEICH_HALT, KONTO_DATEI};
    use depot_kern::{Cent, Topf, TopfId, abdruck::sha256_hex};

    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(12, 0)?;
    let konto = "DUR123456";
    let daten = wurzel.join("daten");
    fs::write(daten.join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    let ordner = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, Cent(80_000)).map_err(|e| format!("{e:?}"))?;
    journal.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    let tag = some(zeit.frankfurt_tag(), "Handelstag")?;
    journal
        .beobachte(tag, &format!("{ABGLEICH_HALT} | IBKR-Papier-Halt: bargeld"))
        .map_err(|e| format!("{e:?}"))?;
    drop(journal);
    let pruefungen = get(&d, "/teil/papierpruefungen", zeit);
    assert!(pruefungen.contains("Prüfen und übernehmen"));
    assert!(!pruefungen.contains("Stattdessen Geldbewegung eintragen"));
    assert!(!pruefungen.contains(konto));

    let ziel = "/ibkr-papier-geldbewegung";
    let abdruck = sha256_hex(format!("{TOKEN};{konto}").as_bytes());
    let bewegung = format!("datum={tag}&richtung=aus&betrag=12%2C50&referenz=beleg%201");
    let post = |ziel: &str, rumpf: &str| {
        let a = formular_post(ziel, rumpf);
        behandle(&d, &Attrappe::default(), &a, zeit)
    };
    let felder = format!("t={TOKEN}&kontoabdruck={abdruck}&{bewegung}");
    assert_eq!(status(&post(ziel, &bewegung))?, 403);
    assert_eq!(
        status(&post("/echt/ibkr-papier-geldbewegung", &felder))?,
        404
    );
    assert_eq!(
        status(&post(
            "/ausfuehren",
            &format!("t={TOKEN}&art=ibkr_geldbewegung")
        ))?,
        400
    );
    assert_eq!(
        status(&post(
            ziel,
            &format!("t={TOKEN}&kontoabdruck=falsch&{bewegung}")
        ))?,
        409
    );
    assert_eq!(
        status(&post(
            ziel,
            &felder.replace("betrag=12%2C50", "betrag=-12%2C50")
        ))?,
        400
    );
    assert!(wartend(&d).is_empty());

    let antwort = text(&post(ziel, &felder));
    assert!(antwort.contains("Location: /papier/einrichtung#papierabgleich-hilfe"));
    assert!(!antwort.contains("beleg"));
    assert_eq!(wartend(&d), [(Art::IbkrGeldbewegung, Anlass::Hand)]);
    assert_eq!(status(&post(ziel, &felder))?, 409);
    assert!(
        text(&post("/ibkr-papier", &format!("t={TOKEN}&konto=DUR345678"))).contains("ibkr=belegt")
    );
    assert_eq!(
        fs::read_to_string(daten.join(KONTO_DATEI)).map_err(|e| e.to_string())?,
        konto
    );
    Ok(())
}

#[test]
fn papierpruefungen_buendeln_aktionen_und_zeigen_hilfe_bei_journalhalt() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_journal::bereich::{Bereich, Papier};
    use depot_journal::papierabgleich::{Papierabgleich, dienststart};
    use depot_kern::ibkr_papier::{ABGLEICH_HALT, ABGLEICH_OK, KONTO_DATEI};
    use depot_kern::{Cent, Topf, TopfId};

    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(12, 0)?;
    let konto = "DUR123456";
    let daten = wurzel.join("daten");
    fs::write(daten.join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    let ordner = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
    journal.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    drop(journal);

    let seite = get(&d, "/papier/einrichtung", zeit);
    let (tabelle, _) = some(
        seite
            .split("aria-label=\"Papierprüfungen\"")
            .nth(1)
            .and_then(|teil| teil.split_once("</table>")),
        "Tabelle",
    )?;
    for knopf in [
        "Simulation testen",
        "Papierabruf testen",
        ">Kursprobe</button>",
        "Jetzt abgleichen",
    ] {
        assert_eq!(tabelle.matches(knopf).count(), 1);
    }
    assert!(!seite.contains("So behebst du den Halt"));
    let tag = some(zeit.frankfurt_tag(), "Handelstag")?;
    let beobachte = |titel: &str| {
        Journal::oeffnen(&pfad)
            .and_then(|mut j| j.beobachte(tag, titel))
            .map_err(|e| format!("{e:?}"))
    };
    beobachte(&format!("{ABGLEICH_HALT} | IBKR-Papier-Halt: abgleich"))?;
    let pruefungen = || get(&d, "/teil/papierpruefungen", zeit);
    let halt = pruefungen();
    let (tabelle, darunter) = some(halt.split_once("</table>"), "Tabelle")?;
    let (_, abgleich) = some(tabelle.split_once("id=\"ibkr-abgleich\""), "Abgleichzeile")?;
    assert!(abgleich.contains("Halt · Abweichung vom Papierjournal"));
    assert!(abgleich.contains("href=\"#papierabgleich-hilfe-inhalt\""));
    assert_eq!(abgleich.matches("Halt beheben").count(), 1);
    assert_eq!(abgleich.matches("href=").count(), 1);
    assert!(!abgleich.contains("Jetzt abgleichen"));
    assert!(darunter.contains("id=\"papierabgleich-hilfe-inhalt\""));
    assert!(darunter.contains("Jetzt abgleichen"));
    assert!(!halt.contains(konto));

    dienststart(&daten, &"1".repeat(64))?;
    let papier = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
    {
        let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut abgleich = Papierabgleich::beginne(&papier, &mut journal, tag)?;
        abgleich
            .journal()
            .beobachte(tag, ABGLEICH_OK)
            .map_err(|e| format!("{e:?}"))?;
        abgleich.abschliessen()?;
    }
    let erfolgreich = pruefungen();
    let (kurz, details) = some(erfolgreich.split_once(ABGLEICH_DETAILS), "Details")?;
    assert!(kurz.contains("Abgleich erfolgreich"));
    assert!(!kurz.contains("Praxistage"));
    assert!(!kurz.contains("Abweichung vom Papierjournal"));
    assert!(!kurz.contains("Halt beheben"));
    assert!(!kurz.contains("id=\"papierabgleich-hilfe-inhalt\""));
    assert!(details.contains("Abweichung vom Papierjournal"));
    Ok(())
}

#[test]
fn erste_praxisstufe_zeigt_den_kontohinweis_bis_zum_speichern() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(12, 0)?;
    let link = "href=\"/papier/einrichtung#ibkr-papierkonto\">Erst Papierkonto speichern</a>";
    for pfad in ["/papier/einrichtung", "/teil/ibkr-abgleich"] {
        let html = get(&d, pfad, zeit);
        assert_eq!(html.matches(link).count(), 1);
    }

    let post = formular_post("/ibkr-papier", &format!("t={TOKEN}&konto=DU1234567"));
    assert!(text(&behandle(&d, &Attrappe::default(), &post, zeit)).contains("ibkr=gespeichert"));
    for pfad in ["/papier/einrichtung", "/teil/ibkr-abgleich"] {
        let html = get(&d, pfad, zeit);
        assert!(!html.contains(link), "{pfad}");
        assert!(!html.contains("Praxistage"));
    }

    let ordner = wurzel.join("daten/ibkr-papier/DU1234567");
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    fs::write(ordner.join("journal.txt"), "ungültiges Journal\n").map_err(|e| e.to_string())?;
    let html = get(&d, "/teil/ibkr-abgleich", zeit);
    assert!(html.contains("Papierjournal nicht lesbar."));
    assert!(!html.contains("Praxistage"));
    assert!(html.contains("<dt>Füllprobe</dt><dd>Aktuell nicht prüfbar</dd>"));
    assert!(!html.contains(link));
    Ok(())
}

#[test]
fn ibkr_papierkonto_in_der_oberflaeche_speichern_und_lesen() -> Result<(), String> {
    let wurzel = ordner()?;
    let jetzt = donnerstag(12, 0)?;
    let d = Arc::new(Dienst::neu(
        wurzel.clone(),
        TOKEN.into(),
        Box::new(|_, _| {
            #[cfg(windows)]
            let (programm, option, skript) = (
                "cmd",
                "/C",
                "echo [IBKR-Diagnose] Zeilen fuer SettledCash: 0& echo [Hinweis] Gateway neu starten.& exit /b 1",
            );
            #[cfg(not(windows))]
            let (programm, option, skript) = (
                "sh",
                "-c",
                "echo '[IBKR-Diagnose] Zeilen fuer SettledCash: 0'; echo '[Hinweis] Gateway neu starten.'; exit 1",
            );
            let mut c = Command::new(programm);
            c.args([option, skript]);
            c
        }),
        leeres_lagebild(),
    ));
    let post = |ziel: &str, felder: &str| {
        text(&behandle(
            &d,
            &Attrappe::default(),
            &formular_post(ziel, &format!("t={TOKEN}&{felder}")),
            jetzt,
        ))
    };
    let seite = get(&d, "/papier/einrichtung", jetzt);
    assert!(seite.contains("href=\"#ibkr-papier\">IBKR-Papierkonto einrichten</a>"));
    assert!(!seite.contains("href=\"#ibkr-papier\">IBKR-Papierabruf testen</a>"));
    assert!(seite.contains("Schreibgeschützte API") && seite.contains("4002"));
    assert!(!seite.contains("<summary>Papierkontonummer ändern</summary>"));
    assert!(post("/ausfuehren", "art=ibkr_papier").contains("ibkr=format"));
    assert!(post("/ibkr-papier", "konto=U1234").contains("ibkr=format"));
    assert!(post("/ibkr-papier", "konto=DUR1234567").contains("ibkr=gespeichert"));
    let datei = wurzel.join("daten/ibkr-papierkonto.txt");
    assert_eq!(
        fs::read_to_string(&datei).map_err(|e| e.to_string())?,
        "DUR1234567\n"
    );
    let seite = get(&d, "/papier/einrichtung", jetzt);
    assert!(seite.contains("href=\"#ibkr-papier\">IBKR-Papierabruf testen</a>"));
    assert!(!seite.contains("href=\"#ibkr-papier\">IBKR-Papierkonto einrichten"));
    let (_, ibkr) = some(seite.split_once("id=\"ibkr-papier\""), "IBKR-Abschnitt")?;
    let (status, details) = some(ibkr.split_once("<details>"), "eingeklappte Bearbeitung")?;
    assert!(status.contains("class=\"gut\">✓ Papierkontonummer lokal gespeichert"));
    assert!(status.contains("Papierabruf testen"));
    assert!(seite.contains("03:00 Uhr Ortszeit"));
    assert!(seite.contains("Nach dem IBKR-Wochenreset"));
    assert!(!status.contains("name=\"konto\""));
    assert!(details.starts_with("<summary>Papierkontonummer ändern</summary>"));
    assert!(details.contains("<details><summary>Hilfe zur Einrichtung</summary>"));
    assert!(details.contains(
        "Konfigurieren → Einstellungen → Sperren und schließen → Automatischer Neustart"
    ));
    assert!(details.contains("03:00 AM"));
    assert!(!seite.contains("DUR1234567"));
    let formatfehler = get(&d, "/papier/einrichtung?ibkr=format", jetzt);
    assert!(formatfehler.contains("<details open><summary>Papierkontonummer ändern</summary>"));
    assert_eq!(Art::IbkrPapier.argumente(), ["ibkr", "papier", "pruefen"]);
    assert!(post("/ausfuehren", "art=ibkr_papier").contains("/papier/einrichtung#ibkr-papier"));
    assert_eq!(wartend(&d), vec![(Art::IbkrPapier, Anlass::Hand)]);
    assert!(post("/ibkr-papier", "konto=DU7654321").contains("ibkr=belegt"));
    let (nr, kind) = some(d.schritt(jetzt), "Papierabruf gestartet")?;
    d.verfolge(nr, kind, || donnerstag(12, 0).ok());
    let status = get(&d, "/teil/ibkr-papier", jetzt);
    assert!(status.contains("Gateway neu starten."));
    assert!(status.contains("Gateway-Diagnose"));
    assert!(status.contains("Zeilen fuer SettledCash: 0"));
    assert!(status.contains("Papierabruf testen"));
    assert!(!status.contains("DUR1234567"));
    assert!(post("/ibkr-papier", "konto=DU7654321").contains("ibkr=gespeichert"));
    let status = get(&d, "/teil/ibkr-papier", jetzt);
    assert!(!status.contains("Gateway neu starten."));
    assert!(!status.contains("DU7654321"));
    Ok(())
}

fn kursprobe_starter() -> Starter {
    let versuche = AtomicU32::new(0);
    Box::new(move |art, _| {
        assert_eq!(art, Art::IbkrKursprobe);
        let (ausgabe, mehrzeilig, code) = match versuche.fetch_add(1, Ordering::SeqCst) {
            0 => ("[IBKR-Kursprobe] handelszeit", false, "1"),
            1 => ("[IBKR-Kursprobe] preis", true, "1"),
            2 => ("[IBKR-Kursprobe] DUR1234567", false, "1"),
            3 => ("[IBKR-Kursprobe] ok", true, "0"),
            4 => ("[IBKR-Kursprobe] kontraktdatei-fehlt", false, "1"),
            5 => ("[IBKR-Kursprobe] gateway-konto", false, "1"),
            _ => ("[IBKR-Kursprobe] ok", false, "0"),
        };
        #[cfg(windows)]
        let (programm, option, skript) = {
            let zusatz = if mehrzeilig { "echo DUR1234567&" } else { "" };
            (
                "cmd",
                "/C",
                format!("echo {ausgabe}&{zusatz}exit /b {code}"),
            )
        };
        #[cfg(not(windows))]
        let (programm, option, skript) = {
            let zusatz = if mehrzeilig { "echo DUR1234567; " } else { "" };
            ("sh", "-c", format!("echo '{ausgabe}'; {zusatz}exit {code}"))
        };
        let mut c = Command::new(programm);
        c.args([option, &skript]);
        c
    })
}

#[test]
fn kursprobe_ist_in_papierpruefungen_geschuetzt_und_zeigt_diagnosen() -> Result<(), String> {
    let d = Arc::new(Dienst::neu(
        ordner()?,
        TOKEN.into(),
        kursprobe_starter(),
        leeres_lagebild(),
    ));
    let jetzt = donnerstag(12, 0)?;
    let post = |ziel, felder: &str| {
        behandle(
            &d,
            &Attrappe::default(),
            &formular_post(ziel, felder),
            jetzt,
        )
    };
    let probe = format!("t={TOKEN}&art=ibkr_kursprobe");
    let pruefungen = || get(&d, "/teil/papierpruefungen", jetzt);
    let knopf = "id=\"ibkr-kursprobe-starten\"";
    let ohne_konto = pruefungen();
    assert!(ohne_konto.contains("<button type=\"button\" disabled>Kursprobe</button>"));
    assert!(!ohne_konto.contains(knopf));
    assert!(text(&post("/ausfuehren", &probe)).contains("ibkr=format"));
    assert!(wartend(&d).is_empty());

    let speichern = format!("t={TOKEN}&konto=DUR1234567");
    assert!(text(&post("/ibkr-papier", &speichern)).contains("ibkr=gespeichert"));
    let seite = get(&d, "/papier/einrichtung", jetzt);
    let (_, ab_zeile) = some(
        seite.split_once("<tr id=\"ibkr-kursprobe\""),
        "Kursprobe-Zeile",
    )?;
    let (zeile, _) = some(ab_zeile.split_once("</tr>"), "Kursprobe-Zeilenende")?;
    assert!(zeile.contains(knopf));
    assert!(zeile.contains("einen eingerichteten Xetra-Wert"));
    assert!(zeile.contains("Bei diesem Dienststart noch nicht geprüft."));
    assert_eq!(seite.matches(knopf).count(), 1);
    assert!(!seite.contains("DUR1234567"));
    assert_eq!(
        status(&post("/ausfuehren", "t=falsch&art=ibkr_kursprobe"))?,
        403
    );
    assert_eq!(status(&post("/echt/ausfuehren", &probe))?, 404);
    assert_eq!(
        status(&post("/ausfuehren", &format!("{probe}&isin=FREMD")))?,
        400
    );
    assert!(wartend(&d).is_empty());

    d.sperre().neustart = true;
    assert!(text(&post("/ausfuehren", &probe)).contains("ibkr=kursprobe_belegt"));
    assert!(
        get(&d, "/papier/einrichtung?ibkr=kursprobe_belegt", jetzt)
            .contains("Die Kursprobe konnte gerade nicht gestartet werden.")
    );
    assert!(wartend(&d).is_empty());
    d.sperre().neustart = false;
    for meldung in [
        "Die Handelszeit fehlt oder ist ungültig.",
        "Kein verwendbarer Kursbeleg.",
        "Kein verwendbarer Kursbeleg.",
        "Kein verwendbarer Kursbeleg.",
        "daten/ibkr-papier/&lt;Papierkonto&gt;/kontrakte.txt fehlt",
        "Das Gateway meldet eine unpassende Kontoliste.",
        "Kursbeleg erstellt.",
    ] {
        assert!(text(&post("/ausfuehren", &probe)).contains("ibkr=kursprobe#ibkr-kursprobe"));
        assert!(text(&post("/ausfuehren", &probe)).contains("ibkr=kursprobe_belegt"));
        assert_eq!(wartend(&d), [(Art::IbkrKursprobe, Anlass::Hand)]);
        assert!(text(&post("/ibkr-papier", &speichern)).contains("ibkr=belegt"));
        assert!(pruefungen().contains("Kursprobe · wartet"));
        let (nr, kind) = some(d.schritt(jetzt), "Kursprobe gestartet")?;
        assert!(pruefungen().contains("Kursprobe · läuft"));
        d.verfolge(nr, kind, || donnerstag(12, 0).ok());
        let ansicht = pruefungen();
        assert!(ansicht.contains(meldung));
        assert!(!ansicht.contains("DUR1234567"));
    }
    assert!(
        d.sperre()
            .verlauf
            .iter()
            .filter(|a| a.art == Art::IbkrKursprobe)
            .all(|a| {
                a.protokoll
                    .iter()
                    .all(|zeile| !zeile.contains("DUR1234567"))
            })
    );
    Ok(())
}

#[test]
fn depot_zeigt_letzten_ibkr_abruf_getrennt_von_der_simulation() -> Result<(), String> {
    use depot_journal::{Journal, ibkr_abruf::vermerken};
    use depot_kern::{Cent, Topf, TopfId};

    let wurzel = ordner()?;
    let journal = wurzel.join("daten/journal.txt");
    Journal::einrichten(&journal).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&journal).map_err(|e| format!("{e:?}"))?;
    for id in [TopfId::A, TopfId::B] {
        let topf = Topf::neu(id, Cent(500_000)).map_err(|e| format!("{e:?}"))?;
        journal.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    }
    drop(journal);
    let t = donnerstag(12, 0)?;
    let d = dienst(wurzel.clone(), true);
    let datei = wurzel.join("daten/ibkr-papierkonto.txt");
    let abschnitt = |d| get(d, "/teil/ibkr-depot", t);
    assert!(abschnitt(&d).contains("Noch kein Papierabruf"));
    assert!(abschnitt(&d).contains("/papier/einrichtung#ibkr-papier"));

    let konto = "DUR1234567";
    fs::write(&datei, konto).map_err(|e| e.to_string())?;
    let vermerke = |abruf| vermerken(&wurzel, konto, abruf).map_err(|e| e.to_string());
    let testlink = "href=\"#ibkr-papier\">IBKR-Papierabruf testen</a>";
    let einstieg = |d| get(d, "/teil/ibkr-einstiegslink", t);
    assert!(einstieg(&d).contains(testlink));
    vermerke(None)?;
    assert!(abschnitt(&d).contains("Der jüngste Papierabruf ist fehlgeschlagen."));
    let pruefungen = |d| get(d, "/teil/papierpruefungen", t);
    assert!(pruefungen(&d).contains("Der jüngste Papierabruf ist fehlgeschlagen."));
    assert!(!abschnitt(&d).contains("<strong"));

    vermerke(Some((t, Cent(100_000))))?;
    assert!(!abschnitt(&d).contains("ibkr-papier-jahresbudget"));
    assert!(!einstieg(&d).contains(testlink));
    let einrichtung = get(&d, "/papier/einrichtung", t);
    assert!(!einrichtung.contains(testlink));
    assert!(einrichtung.contains(">Papierabruf testen</button>"));
    let letzter_erfolg = format!(
        "Letzter erfolgreicher Papierabruf {}",
        depot_lage::zeit_text(t)
    );
    assert!(einrichtung.contains(&letzter_erfolg));
    let seite = get(&d, "/papier/depot", t);
    let (ibkr, intern) = some(
        seite.split_once("<h2>Internes Papierdepot</h2>"),
        "interne Simulation",
    )?;
    assert!(ibkr.contains("data-teil=\"/teil/ibkr-depot\""));
    assert!(ibkr.contains("<h2>IBKR-Papierkonto</h2>"));
    assert!(ibkr.contains(&format!(
        "<strong class=\"gross\">{}</strong>",
        Cent(100_000)
    )));
    assert!(ibkr.contains(&depot_lage::zeit_text(t)));
    assert!(intern.contains("10.000,00"));
    assert!(!intern.contains(&Cent(100_000).to_string()));
    assert!(!seite.contains(konto));

    vermerke(None)?;
    let neu = dienst(wurzel.clone(), true);
    assert!(einstieg(&neu).contains(testlink));
    let html = abschnitt(&neu);
    assert!(html.contains("Der jüngste Papierabruf ist fehlgeschlagen."));
    assert!(html.contains(&Cent(100_000).to_string()));
    assert!(pruefungen(&neu).contains("Der jüngste Papierabruf ist fehlgeschlagen."));

    vermerke(Some((t, Cent(105_000))))?;
    assert!(abschnitt(&neu).contains(&Cent(105_000).to_string()));
    assert!(!abschnitt(&neu).contains("fehlgeschlagen"));
    assert!(pruefungen(&neu).contains(&letzter_erfolg));
    assert!(!pruefungen(&neu).contains("Der jüngste Papierabruf ist fehlgeschlagen."));
    fs::write(&datei, "DU7654321").map_err(|e| e.to_string())?;
    assert!(einstieg(&neu).contains(testlink));
    assert!(abschnitt(&neu).contains("Noch kein Papierabruf"));
    assert!(!abschnitt(&neu).contains(&Cent(105_000).to_string()));
    assert!(!pruefungen(&neu).contains(&letzter_erfolg));
    Ok(())
}

#[test]
fn papierdepot_zeigt_das_handelsbudget_und_der_abgleich_den_ueberschuss() -> Result<(), String> {
    use depot_journal::{Journal, ibkr_abruf::vermerken};
    use depot_kern::{Cent, messlatte::ibkr::LANGFRIST};

    let wurzel = ordner()?;
    let konto = "DU1234567";
    let papierpfad = wurzel.join("daten/ibkr-papier").join(konto);
    fs::create_dir_all(&papierpfad).map_err(|e| e.to_string())?;
    fs::write(wurzel.join("daten/ibkr-papierkonto.txt"), konto).map_err(|e| e.to_string())?;
    let pfad = papierpfad.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    journal
        .eroeffne_ibkr_papier(konto, Cent(350_000))
        .map_err(|e| format!("{e:?}"))?;
    drop(journal);

    let zeit = donnerstag(18, 0)?;
    vermerken(&wurzel, konto, Some((zeit, Cent(350_000)))).map_err(|e| e.to_string())?;
    let d = dienst(wurzel, true);
    let depot = get(&d, "/teil/ibkr-depot", zeit);
    assert!(depot.contains(&format!(
        "Bargeld im Handelsbudget <strong class=\"gross\">{}</strong>",
        Cent(100_000)
    )));
    assert!(!depot.contains(&Cent(350_000).to_string()));
    let jahresrest = format!(
        "Rest {} · {} Orders bis 31.12.",
        LANGFRIST.handelsbudget_jahr_ohne_erstkauf, LANGFRIST.orders_je_jahr_max_ohne_erstkauf,
    );
    assert!(depot.contains(&jahresrest));
    assert!(get(&d, "/papier/depot", zeit).contains(&jahresrest));
    let panel = get(&d, "/teil/statuspanel?profil=papier", zeit);
    assert!(panel.contains(&jahresrest));
    assert!(panel.contains("Budget verfügbar"));
    let abgleich = get(&d, "/teil/ibkr-abgleich", zeit);
    let (kurz, details) = some(abgleich.split_once(ABGLEICH_DETAILS), "Details")?;
    assert!(!kurz.contains("Papierüberschuss außerhalb des Handelsbudgets"));
    assert!(details.contains(&format!(
        "Papierüberschuss außerhalb des Handelsbudgets · {}",
        Cent(250_000)
    )));
    assert!(!kurz.contains("Praxistage"));
    assert!(!abgleich.contains(konto));
    Ok(())
}

#[test]
fn papierkaufstatus_zeigt_den_selben_ersten_sperrgrund_in_lampe_und_depot() -> Result<(), String> {
    use depot_journal::{bereichshalt, kurssperre::KURSSPERRE};

    let d = dienst(ordner()?, true);
    let daten = d.wurzel.join("daten");
    let zeit = donnerstag(18, 0)?;
    let pruefe = |grund: &str, ziel: &str| -> Result<(), String> {
        let panel = get(&d, "/teil/statuspanel?profil=papier", zeit);
        let (_, lampe) = some(panel.split_once("id=\"statuslampe-kaeufe\""), "Käufe-Lampe")?;
        let (lampe, _) = some(lampe.split_once("</details>"), "Ende der Käufe-Lampe")?;
        let depot = get(&d, "/teil/ibkr-depot", zeit);
        assert!(lampe.contains("statuslampe--halt"));
        assert!(lampe.contains(grund));
        assert!(depot.contains(grund));
        assert!(lampe.contains(ziel));
        assert!(depot.contains(ziel));
        Ok(())
    };

    fs::write(daten.join("ki.halt"), "Kostenprüfung offen").map_err(|e| e.to_string())?;
    fs::write(daten.join(KURSSPERRE), "Kursbeleg fehlt").map_err(|e| e.to_string())?;
    bereichshalt::setzen(&daten)?;
    pruefe(
        "Der Handel in diesem Bereich ist angehalten.",
        "/papier/#bereichshalt",
    )?;
    fs::remove_file(daten.join("bereich.halt")).map_err(|e| e.to_string())?;
    pruefe(
        "Kurssperre aktiv. Kursbeleg fehlt",
        "/einrichtung#kurssperre",
    )?;
    fs::remove_file(daten.join(KURSSPERRE)).map_err(|e| e.to_string())?;
    pruefe(
        "Der Kostenschutz hat die KI angehalten.",
        "/einrichtung#kostenschutz",
    )?;
    Ok(())
}

#[test]
fn ibkr_journalabgleich_laesst_sich_einrichten_und_je_handelstag_planen() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_kern::ibkr_papier::{
        ABGLEICH_AUSFUEHRUNGEN, ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_OK, KONTO_DATEI,
    };
    use depot_kern::{Cent, Topf, TopfId};

    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let t = donnerstag(9, 0)?;
    let tag = |tag| some(Datum::neu(2026, 11, tag), "Journaltag");
    let zeitpunkt = |tt, h, m| some(Zeitpunkt::frankfurt(tag(tt)?, h, m, 0), "Zeitpunkt");
    let post = |ziel: &str, felder: &str| {
        let a = formular_post(ziel, &format!("t={TOKEN}&{felder}"));
        text(&behandle(&d, &Attrappe::default(), &a, t))
    };
    let konto = "DUR123456";
    fs::write(wurzel.join("daten").join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    let schalter = "aktiv=ja&uhrzeit=09%3A00";
    assert!(post("/ibkr-abgleich", schalter).contains("ibkrabgleich=journal"));
    let teil = || get(&d, "/teil/ibkr-abgleich", t);
    assert!(teil().contains("IBKR-Papierjournal einrichten"));
    assert!(post("/ausfuehren", "art=ibkr_journal").contains("ibkrabgleich=eingereiht"));
    let (nr, kind) = some(d.schritt(t), "Manuelle Journaleinrichtung")?;
    d.verfolge(nr, kind, || donnerstag(9, 0).ok());

    let daten = wurzel.join("daten/ibkr-papier").join(konto);
    fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
    let pfad = daten.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    assert!(post("/ausfuehren", "art=ibkr_abgleich").contains("ibkrabgleich=journal"));
    let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
    j.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    drop(j);
    let beobachte = |tt, text: &str| {
        Journal::oeffnen(&pfad)
            .and_then(|mut j| j.beobachte(tt, text))
            .map_err(|e| format!("{e:?}"))
    };
    beobachte(tag(4)?, ABGLEICH_OK)?;
    beobachte(tag(4)?, ABGLEICH_OK)?;
    assert!(teil().contains("Letzter erfolgreicher Journalabgleich am 04.11.2026."));
    assert!(teil().contains("Jetzt abgleichen"));
    assert!(!teil().contains(konto));
    let vorher = get(&d, "/papier/einrichtung", t);
    assert!(!vorher.contains("name=\"aktiv\" value=\"ja\" checked"));

    assert!(post("/ibkr-abgleich", "aktiv=ja&uhrzeit=25%3A00").contains("ibkrabgleich=uhrzeit"));
    assert!(post("/ibkr-abgleich", schalter).contains("ibkrabgleich=gespeichert"));
    assert!(d.schritt(t).is_none()); // Hauptzeitplan aus.
    let vorbereiten = |d: &Dienst| {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        z.zeitplan.termine = (23, 0);
        z.zeitplan.kurse = (23, 1);
        z.zeitplan.papier_danach = false;
    };
    vorbereiten(&d);
    assert!(d.schritt(donnerstag(8, 59)?).is_none());
    let (nr, kind) = some(d.schritt(t), "Geplanter IBKR-Abgleich")?;
    assert!(
        d.sperre()
            .laufend
            .as_ref()
            .is_some_and(|a| a.art == Art::IbkrAbgleich && a.anlass == Anlass::Zeitplan)
    );
    d.verfolge(nr, kind, || donnerstag(9, 0).ok());
    assert!(d.schritt(donnerstag(9, 1)?).is_none());

    let neu = dienst(wurzel, true);
    vorbereiten(&neu);
    assert!(neu.schritt(donnerstag(9, 2)?).is_none());
    beobachte(tag(6)?, ABGLEICH_OK)?;
    assert!(neu.schritt(zeitpunkt(6, 9, 0)?).is_none());
    let freitag = get(&neu, "/teil/ibkr-abgleich", zeitpunkt(6, 9, 0)?);
    assert!(freitag.contains("Letzter erfolgreicher Journalabgleich am 06.11.2026."));
    assert!(neu.schritt(zeitpunkt(7, 9, 0)?).is_none());
    assert!(post("/ibkr-abgleich", "uhrzeit=09%3A00").contains("ibkrabgleich=gespeichert"));
    assert!(neu.schritt(zeitpunkt(9, 9, 0)?).is_none());
    assert!(
        post("/ibkr-abgleich", "aktiv=ja&uhrzeit=18%3A00").contains("ibkrabgleich=gespeichert")
    );
    beobachte(tag(9)?, ABGLEICH_OK)?;
    assert!(neu.schritt(zeitpunkt(9, 17, 59)?).is_none());
    let (nr, kind) = some(
        neu.schritt(zeitpunkt(9, 18, 0)?),
        "Abendabruf trotz Vormittagsabgleich",
    )?;
    neu.verfolge(nr, kind, || {
        Zeitpunkt::frankfurt(Datum::neu(2026, 11, 9)?, 18, 0, 0)
    });
    let text = format!(
        "{ABGLEICH_HALT}{ABGLEICH_FELDTRENNER}{ABGLEICH_AUSFUEHRUNGEN}2026-11-10T16:45:00Z 1 id1"
    );
    beobachte(tag(10)?, &text)?;
    assert!(neu.schritt(zeitpunkt(10, 18, 0)?).is_some());
    Ok(())
}

#[test]
fn abgleichszeitplan_schnellaktion_bindet_stand_und_konto() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_kern::{Cent, ibkr_papier::KONTO_DATEI};

    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let zeit = donnerstag(9, 0)?;
    let d = dienst(wurzel, true);
    let vorbereiten = |konto| -> Result<PathBuf, String> {
        let ordner = daten.join("ibkr-papier").join(konto);
        fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
        let pfad = ordner.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        Journal::oeffnen(&pfad)
            .and_then(|mut j| j.eroeffne_ibkr_papier(konto, Cent(100_000)))
            .map_err(|e| format!("{e:?}"))?;
        Ok(ordner.join("abgleich-zeitplan.txt"))
    };
    let altes_konto = "DUR123456";
    let plan = vorbereiten(altes_konto)?;
    let lesen = |pfad: &Path| fs::read_to_string(pfad).map_err(|e| e.to_string());
    let einstellen = |pfad: &Path, plan| fs::write(pfad, plan).map_err(|e| e.to_string());
    fs::write(daten.join(KONTO_DATEI), altes_konto).map_err(|e| e.to_string())?;
    einstellen(&plan, "an;09:00\n")?;

    let seite = || get(&d, "/papier/einrichtung", zeit);
    let knopf = "Abgleich auf 18:00 Uhr stellen";
    let aus = seite();
    let (_, zeitplan) = some(aus.split_once("IBKR-Abgleichszeitplan"), "IBKR-Zeitplan")?;
    assert!(zeitplan.contains("Zeitplan einschalten"));
    assert!(!aus.contains(knopf));
    assert!(!aus.contains("Der geplante Abgleich liegt vor oder bei Xetra-Schluss."));
    d.sperre().zeitplan.an = true;
    let an = seite();
    assert_eq!(an.matches(knopf).count(), 1);
    assert!(!get(&d, "/teil/ibkr-abgleich", zeit).contains(knopf));
    let (davor, _) = some(an.split_once(knopf), "Schnellaktion")?;
    let (_, formular) = some(davor.rsplit_once("<form"), "Formular der Schnellaktion")?;
    assert!(formular.contains("action=\"/ibkr-abgleich\""));
    assert!(formular.contains("name=\"vorher\" value=\"09:00\""));
    let abdruck = some(
        formular
            .split_once("name=\"kontoabdruck\" value=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(wert, _)| wert),
        "Stand des Papierkontos",
    )?;
    let felder = format!("vorher=09%3A00&kontoabdruck={abdruck}");
    let post = |ziel, token| {
        let anfrage = formular_post(ziel, &format!("t={token}&{felder}"));
        behandle(&d, &Attrappe::default(), &anfrage, zeit)
    };
    let ziel = "/ibkr-abgleich";
    assert_eq!(status(&post(ziel, "falsch"))?, 403);
    assert_eq!(lesen(&plan)?, "an;09:00\n");
    assert_eq!(status(&post(ziel, TOKEN))?, 303);
    assert_eq!(lesen(&plan)?, "an;18:00\n");
    assert!(!seite().contains(knopf));

    einstellen(&plan, "an;10:00\n")?;
    let _ = post(ziel, TOKEN);
    assert_eq!(lesen(&plan)?, "an;10:00\n");
    einstellen(&plan, "aus;09:00\n")?;
    let _ = post(ziel, TOKEN);
    assert_eq!(lesen(&plan)?, "aus;09:00\n");
    einstellen(&plan, "an;09:00\n")?;
    d.sperre().zeitplan.an = false;
    let _ = post(ziel, TOKEN);
    assert_eq!(lesen(&plan)?, "an;09:00\n");
    d.sperre().zeitplan.an = true;

    let anderes_konto = "DU7654321";
    let anderer_plan = vorbereiten(anderes_konto)?;
    einstellen(&anderer_plan, "an;09:00\n")?;
    let wechsel = formular_post("/ibkr-papier", &format!("t={TOKEN}&konto={anderes_konto}"));
    assert!(text(&behandle(&d, &Attrappe::default(), &wechsel, zeit)).contains("ibkr=gespeichert"));
    let _ = post(ziel, TOKEN);
    assert_eq!(lesen(&anderer_plan)?, "an;09:00\n");
    assert_eq!(lesen(&plan)?, "an;09:00\n");
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn ibkr_nachweise_zeigen_halt_und_ausfuehrungsluecken_auch_nach_erfolg() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_kern::ibkr_papier::{
        ABGLEICH_AUSFUEHRUNGEN, ABGLEICH_HALT, ABGLEICH_HALTGRUND, ABGLEICH_KONTOSTRUKTUR,
        ABGLEICH_OK, KONTO_DATEI,
    };
    use depot_kern::{Cent, Topf, TopfId};

    let wurzel = ordner()?;
    let konto = "DUR123456";
    let daten = wurzel.join("daten/ibkr-papier").join(konto);
    fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
    fs::write(wurzel.join("daten").join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    let pfad = daten.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
    j.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    let tag = |tag| some(Datum::neu(2026, 11, tag), "Journaltag");
    j.beobachte(tag(4)?, ABGLEICH_OK)
        .map_err(|e| format!("{e:?}"))?;
    j.beobachte(
        tag(5)?,
        &format!(
            "{ABGLEICH_HALT}. Interne Meldung {konto} | {ABGLEICH_HALTGRUND}gateway | {ABGLEICH_AUSFUEHRUNGEN}fehlt daten"
        ),
    )
    .map_err(|e| format!("{e:?}"))?;
    j.beobachte(
        tag(6)?,
        &format!(
            "{ABGLEICH_OK} | {ABGLEICH_KONTOSTRUKTUR}Einzelkonto | {ABGLEICH_AUSFUEHRUNGEN}2026-11-06T17:00:00Z 0"
        ),
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(j);

    let d = dienst(wurzel, true);
    let montag = |h| some(Zeitpunkt::frankfurt(tag(9)?, h, 0, 0), "Montag");
    let vorher = get(&d, "/teil/ibkr-abgleich", montag(10)?);
    let (kurz, details) = some(vorher.split_once(ABGLEICH_DETAILS), "Details")?;
    assert!(!kurz.contains("Praxistage"));
    assert!(kurz.contains("Papierabgleich nötig."));
    assert!(!kurz.contains("Abgleich erfolgreich"));
    assert!(!kurz.contains("Letzter Halt"));
    assert!(!kurz.contains("Fehlender Ausführungsabruf"));
    assert!(!kurz.contains("Kontostruktur laut IBKR"));
    assert!(!details.contains("class=\"offen\""));
    assert!(!details.contains("class=\"halt\""));
    assert!(!details.contains("Papierüberschuss außerhalb des Handelsbudgets"));
    assert!(details.contains("Letzter erfolgreicher Journalabgleich am 06.11.2026."));
    assert!(details.contains("Letzter Halt am 05.11.2026 · Gateway-Abruf fehlgeschlagen."));
    assert!(
        details.contains("Letzter belegter Ausführungsabruf für diesen API-Client am 06.11.2026")
    );
    assert!(
        details
            .contains("Stand 18:00:00 Uhr (Frankfurter Zeit) · 0 sichtbare Ausführungsmeldungen.")
    );
    assert!(details.contains("Abdeckung des gesamten IBKR-Kontos · nicht belegt."));
    assert!(details.contains("2 Xetra-Handelstage (04.11.2026, 05.11.2026)"));
    assert!(details.contains(
        "Letzter offener Ausführungsnachweis am 05.11.2026 · Broker-Daten fehlen oder sind ungültig."
    ));
    assert!(details.contains("Kontostruktur laut IBKR · Einzelkonto"));
    assert!(!vorher.contains("Cash- oder Margin-Konto · nicht belegt."));
    assert!(!vorher.contains("Drei Monate tatsächlicher IBKR-Papierhandel"));
    assert!(!vorher.contains("Interne Meldung"));
    assert!(!vorher.contains(konto));

    let nachher = get(&d, "/teil/ibkr-abgleich", montag(18)?);
    assert!(nachher.contains("3 Xetra-Handelstage (04.11.2026, 05.11.2026, 09.11.2026)"));
    Ok(())
}

#[test]
fn ibkr_verlauf_behaelt_halt_und_luecke_ohne_tageszaehler_auch_nach_neustart() -> Result<(), String>
{
    use depot_journal::Journal;
    use depot_kern::ibkr_papier::{ABGLEICH_HALT, ABGLEICH_OK, KONTO_DATEI};
    use depot_kern::{Cent, Topf, TopfId};

    let wurzel = ordner()?;
    let konto = "DUR123456";
    let daten = wurzel.join("daten/ibkr-papier").join(konto);
    fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
    fs::write(wurzel.join("daten").join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    let pfad = daten.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
    journal.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    drop(journal);

    let datum = |tag| some(Datum::lies(tag), "Journaltag");
    let beobachte = |tag, beleg| {
        let tag = datum(tag)?;
        Journal::oeffnen(&pfad)
            .and_then(|mut j| j.beobachte(tag, beleg))
            .map_err(|e| format!("{e:?}"))
    };
    let pruefe = |d: &Dienst, tag| -> Result<String, String> {
        let jetzt = some(Zeitpunkt::frankfurt(datum(tag)?, 18, 30, 0), "Prüfzeit")?;
        let html = get(d, "/teil/ibkr-abgleich", jetzt);
        for alt in [
            "Praxistage",
            "von 5",
            "Reihe seit",
            "Abbruch der Reihe",
            "Zähler zurück",
        ] {
            assert!(!html.contains(alt), "{tag}: {alt}");
        }
        assert!(html.contains("<dt>Stornoprobe</dt>"));
        assert!(html.contains("<dt>Füllprobe</dt>"));
        assert!(html.contains("<dt>Technische Abnahme</dt><dd>Ausstehend</dd>"));
        Ok(html)
    };

    let d = dienst(wurzel.clone(), true);
    for tag in [
        "2026-12-23",
        "2026-12-28",
        "2026-12-29",
        "2026-12-30",
        "2027-01-04",
    ] {
        beobachte(tag, ABGLEICH_OK)?;
        assert!(!pruefe(&d, tag)?.contains("Fehlender Journalabgleich"));
    }
    let dienstag = "2027-01-05";
    beobachte(dienstag, ABGLEICH_HALT)?;
    assert!(pruefe(&d, dienstag)?.contains("Letzter Halt am 05.01.2027"));
    beobachte(dienstag, ABGLEICH_OK)?;
    drop(d);
    let d = dienst(wurzel, true);
    let html = pruefe(&d, dienstag)?;
    assert!(html.contains("Letzter Halt am 05.01.2027"));
    assert!(html.contains("Letzter erfolgreicher Journalabgleich am 05.01.2027."));
    beobachte("2027-01-06", ABGLEICH_OK)?;
    assert!(!pruefe(&d, "2027-01-07")?.contains("Fehlender Journalabgleich"));
    assert!(pruefe(&d, "2027-01-08")?.contains("Fehlender Journalabgleich am 07.01.2027."));
    Ok(())
}

#[test]
fn gateway_start_nur_vom_desktop_mit_token_und_frischem_anmeldebedarf() -> Result<(), String> {
    use depot_journal::{gatewayprogramm, ibkr_abruf};
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let d = dienst(wurzel.clone(), true);
    let zeit = donnerstag(12, 0)?;
    #[cfg(windows)]
    let exe = {
        let pfad = wurzel.join("ibgateway.exe");
        fs::write(&pfad, []).map_err(|e| e.to_string())?;
        pfad.to_str().ok_or("Testordner")?.to_owned()
    };
    #[cfg(not(windows))]
    let exe = r"C:\Programme\IB Gateway\ibgateway.exe".to_owned();
    let u = Attrappe {
        gatewaydatei: Some(exe.clone()),
        ..Default::default()
    };
    let sende =
        |pfad, rumpf: &str, zeit| text(&behandle(&d, &u, &formular_post(pfad, rumpf), zeit));
    let token = format!("t={TOKEN}");
    assert!(get(&d, "/papier/einrichtung", zeit).contains("Gateway-Programm wählen"));
    assert!(get(&d, "/ib-gateway/waehlen", zeit).contains("404"));
    assert!(sende("/ib-gateway/waehlen", "t=fremd", zeit).contains("403"));
    assert!(
        sende(
            "/ib-gateway/waehlen",
            &format!("{token}&pfad=anderes.exe"),
            zeit
        )
        .contains("400")
    );
    assert!(
        gatewayprogramm::lesen(&daten)
            .map_err(|e| e.to_string())?
            .is_none()
    );
    assert!(sende("/ibkr-papier", &format!("{token}&konto=DUR123"), zeit).contains("gespeichert"));
    ibkr_abruf::port_verweigert(&wurzel, "DUR123", zeit).map_err(|e| e.to_string())?;
    ibkr_abruf::gateway_geschlossen(&wurzel, "DUR123", zeit).map_err(|e| e.to_string())?;
    assert!(sende("/ib-gateway/starten", &token, zeit).contains("/papier/einrichtung#ibkr-papier"));
    assert!(sende("/ib-gateway/waehlen", &token, zeit).contains("gatewayprogramm_gesetzt"));
    assert_eq!(
        gatewayprogramm::lesen(&daten)
            .map_err(|e| e.to_string())?
            .as_deref(),
        Some(exe.as_str())
    );
    assert!(get(&d, "/ib-gateway/starten", zeit).contains("404"));
    assert!(
        sende("/ib-gateway/starten", &token, donnerstag(12, 16)?).contains("/aufgaben#gateway")
    );
    assert!(sende("/ib-gateway/starten", "t=falsch", zeit).contains("403"));
    assert!(
        sende(
            "/ib-gateway/starten",
            &format!("{token}&argument=login"),
            zeit
        )
        .contains("400")
    );
    assert!(sende("/ib-gateway/starten", &token, zeit).contains("gateway_gestartet"));
    ibkr_abruf::vermerken(&wurzel, "DUR123", Some((zeit, depot_kern::Cent(17))))
        .map_err(|e| e.to_string())?;
    assert!(sende("/ib-gateway/starten", &token, zeit).contains("/aufgaben#gateway"));
    ibkr_abruf::vermerken(&wurzel, "DUR123", None).map_err(|e| e.to_string())?;
    assert!(sende("/ib-gateway/starten", &token, zeit).contains("/aufgaben#gateway"));
    assert_eq!(
        u.gatewaystarts.lock().map_err(|_| "Testsperre")?.as_slice(),
        [exe]
    );
    Ok(())
}

#[test]
fn mehr_unterscheidet_papierabruf_pruefung_und_anmeldung() -> Result<(), String> {
    use depot_journal::ibkr_abruf;
    use depot_kern::{Cent, ibkr_papier::KONTO_DATEI};

    let d = dienst(ordner()?, false);
    let konto = "DU12345";
    let zeit = donnerstag(11, 0)?;
    let papier = |jetzt| -> Result<String, String> {
        let html = get(&d, "/teil/klappe", jetzt);
        let (_, beide) = some(html.split_once("Papiergeld · IB Gateway"), "Papiergeld")?;
        let (feld, echt) = some(beide.split_once("Echtgeld · IB Gateway"), "Echtgeld")?;
        assert!(echt.contains("Nicht eingerichtet"));
        assert!(!echt.contains("API-Client getrennt"));
        assert!(!echt.contains("Abruf erfolgreich"));
        Ok(feld.to_owned())
    };
    assert!(papier(zeit)?.contains("Nicht eingerichtet"));
    fs::write(d.wurzel.join("daten").join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
    assert!(papier(zeit)?.contains("Noch kein bestätigter Kontakt"));
    ibkr_abruf::vermerken(&d.wurzel, konto, Some((zeit, Cent::NULL))).map_err(|e| e.to_string())?;
    let zukunft = papier(donnerstag(10, 59)?)?;
    assert!(
        zukunft.contains("Kontaktzeit prüfen")
            && zukunft.contains("glas rot")
            && !zukunft.contains("Abruf erfolgreich")
    );
    let frisch = papier(donnerstag(11, 15)?)?;
    assert!(frisch.contains("Abruf erfolgreich") && frisch.contains("glas gut"));
    assert!(frisch.contains("11:00"));
    assert!(frisch.contains(&format!(
        r#"data-zeit="{}" data-zeitart="alter">–</span>"#,
        zeit.sekunden()
    )));
    assert_eq!(papier(zeit)?, frisch);
    assert!(frisch.contains("API-Client getrennt"));
    let spaeter = some(
        zeit.sekunden()
            .checked_add(901)
            .and_then(Zeitpunkt::aus_sekunden),
        "901 s",
    )?;
    let alt = papier(spaeter)?;
    assert!(alt.contains("Aktuell nicht geprüft") && alt.contains("Letzter erfolgreicher Abruf"));
    assert!(alt.contains("glas blau") && !alt.contains("anmelden"));
    assert!(!alt.contains("Verbindung ungeklärt") && !alt.contains("/aufgaben#gateway"));

    ibkr_abruf::port_verweigert(&d.wurzel, konto, spaeter).map_err(|e| e.to_string())?;
    let fehler = papier(spaeter)?;
    assert!(fehler.contains("Letzter Abruf fehlgeschlagen") && fehler.contains("11:00"));
    assert!(!fehler.contains("anmelden") && !fehler.contains("glas gut"));
    ibkr_abruf::gateway_geschlossen(&d.wurzel, konto, spaeter).map_err(|e| e.to_string())?;
    let anmelden = papier(spaeter)?;
    assert!(anmelden.contains("Papier-Gateway anmelden"));
    assert!(anmelden.contains("href=\"/aufgaben#gateway\">Zur Aufgabe"));
    let pruefen = papier(donnerstag(11, 31)?)?;
    assert!(!pruefen.contains("anmelden"));
    assert!(pruefen.contains("href=\"/aufgaben#gateway\">Papierverbindung prüfen"));
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn papierprofil_braucht_aktuellen_eurobeleg_und_rechte_ohne_tarifhaken() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_journal::bereich::{Bereich, Papier};
    use depot_journal::ibkr_kontobestaetigung::{BASIS_EUR, automatische_basis, lesen};
    use depot_journal::papierabgleich::{Papierabgleich, dienststart};
    use depot_kern::ibkr_papier::ABGLEICH_OK;

    let d = dienst(ordner()?, true);
    let zeit = donnerstag(12, 0)?;
    let tag = some(zeit.frankfurt_tag(), "Tag")?;
    let daten = d.wurzel.join("daten");
    let konto = "DU12345";
    Bereich::<Papier>::einrichten(&daten, konto).map_err(|e| e.to_string())?;
    let papier = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
    let ordner = daten.join("ibkr-papier").join(konto);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    dienststart(&daten, &"1".repeat(64))?;
    let abgleich = |am, zusatz: &str| -> Result<(), String> {
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut a = Papierabgleich::beginne(&papier, &mut j, am)?;
        a.journal()
            .beobachte(am, &format!("{ABGLEICH_OK}. Salden.{zusatz}"))
            .map_err(|e| format!("{e:?}"))?;
        a.abschliessen()
    };
    let seite = || get(&d, "/papier/einrichtung", zeit);
    let html = seite();
    let abdruck = some(
        html.split_once("name=\"kontoabdruck\" value=\"")
            .and_then(|(_, s)| s.split_once('"'))
            .map(|(wert, _)| wert),
        "Kontobindung",
    )?;
    let post = |felder: &str| {
        let anfrage = formular_post(
            "/ibkr-papier/kontobestaetigung",
            &format!("t={TOKEN}&kontoabdruck={abdruck}&basis=abruf&{felder}"),
        );
        behandle(&d, &Attrappe::default(), &anfrage, zeit)
    };
    let rechte = "aktien_etf_rechte=ja";
    assert_eq!(status(&post(rechte))?, 409);
    abgleich(some(tag.plus_tage(-1), "Vortag")?, BASIS_EUR)?;
    assert_eq!(status(&post(rechte))?, 409);
    abgleich(tag, BASIS_EUR)?;
    assert!(seite().contains("heute im Papierabgleich belegt"));
    assert!(seite().contains("Tiered · Standardannahme für Papierproben · Gebührengrenze 2,18 €"));
    assert!(!seite().contains(r#"name="tiered""#));
    assert_eq!(
        depot_kern::messlatte::ibkr::LANGFRIST.ordergebuehr_max.0,
        218
    );
    assert!(!seite().contains("name=\"eur\""));
    for teil in [
        "",
        "tarif=Fixed&aktien_etf_rechte=ja",
        "tiered=nein&aktien_etf_rechte=ja",
        "eur=ja&aktien_etf_rechte=ja",
    ] {
        assert_eq!(status(&post(teil))?, 400);
    }
    abgleich(tag, "")?;
    assert_eq!(status(&post(rechte))?, 409);
    abgleich(tag, BASIS_EUR)?;
    dienststart(&daten, &"2".repeat(64))?;
    assert_eq!(status(&post(rechte))?, 409);
    assert_eq!(lesen(&papier)?, None);
    abgleich(tag, BASIS_EUR)?;
    assert!(text(&post(rechte)).contains("Location: /papier/einrichtung#ibkr-kontobestaetigung"));
    assert_eq!(lesen(&papier)?, Some(tag));
    assert!(automatische_basis(&papier)?);
    let beleg = std::fs::read_to_string(daten.join("ibkr-papier-kontobestaetigung.txt"))
        .map_err(|e| e.to_string())?;
    assert!(beleg.contains(";tiered-annahme;"));
    Ok(())
}

#[test]
fn historienprobe_nur_manuell_in_der_ruhezeit() -> Result<(), String> {
    let starter: Starter = Box::new(|art, _| {
        assert_eq!(art, Art::IbkrHistorienprobe);
        #[cfg(windows)]
        let mut c = Command::new("cmd");
        #[cfg(windows)]
        c.args(["/C", "echo [Historie] EUNL 2014 5&echo DUR1234567&echo [Historie] Adidas 2014 ibkr-162&exit /b 1"]);
        #[cfg(not(windows))]
        let mut c = Command::new("sh");
        #[cfg(not(windows))]
        c.args(["-c", "echo '[Historie] EUNL 2014 5'; echo DUR1234567; echo '[Historie] Adidas 2014 ibkr-162'; exit 1"]);
        c
    });
    let d = Arc::new(Dienst::neu(
        ordner()?,
        TOKEN.into(),
        starter,
        leeres_lagebild(),
    ));
    let tags = donnerstag(12, 0)?;
    let nachts = donnerstag(22, 30)?;
    let post =
        |ziel, felder: &str, t| behandle(&d, &Attrappe::default(), &formular_post(ziel, felder), t);
    let probe = format!("t={TOKEN}&art=ibkr_historienprobe");
    assert!(text(&post("/ausfuehren", &probe, nachts)).contains("ibkr=format"));
    let konto = format!("t={TOKEN}&konto=DUR1234567");
    assert!(text(&post("/ibkr-papier", &konto, tags)).contains("ibkr=gespeichert"));
    assert_eq!(status(&post("/ausfuehren", &probe, tags))?, 409);
    assert_eq!(status(&post("/echt/ausfuehren", &probe, nachts))?, 404);
    assert_eq!(
        status(&post("/ausfuehren", &format!("{probe}&isin=FREMD"), nachts))?,
        400
    );
    assert!(wartend(&d).is_empty());
    assert!(get(&d, "/papier/einrichtung", nachts).contains("ibkr_historienprobe"));
    assert!(text(&post("/ausfuehren", &probe, nachts)).contains("#ibkr-historienprobe"));
    assert_eq!(wartend(&d), [(Art::IbkrHistorienprobe, Anlass::Hand)]);
    let (nr, kind) = some(d.schritt(nachts), "Historienprobe")?;
    d.verfolge(nr, kind, || donnerstag(22, 31).ok());
    let sicht = get(&d, "/teil/papierpruefungen", nachts);
    assert!(sicht.contains("Januar 2014 · 5 Tageskurse"));
    assert!(sicht.contains("nicht verfügbar (IBKR 162)"));
    assert!(!sicht.contains("DUR1234567"));
    Ok(())
}
