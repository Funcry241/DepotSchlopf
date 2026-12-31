use super::*;

#[test]
fn formular_entschluesselt_streng() {
    assert_eq!(
        http::formular(b"a=1+2&b=%C3%A4"),
        Some(vec![("a".into(), "1 2".into()), ("b".into(), "ä".into())])
    );
    assert_eq!(http::formular(b"a=%G1"), None);
    assert_eq!(http::formular(b"a=%FF"), None);
    assert!(http::gleich("abc", "abc"));
    assert!(!http::gleich("abc", "abd"));
    assert!(!http::gleich("abc", "abcd"));
}

#[test]
fn estr_import_prueft_csv_und_bewahrt_gespeicherten_index() -> Result<(), String> {
    let wurzel = ordner()?;
    let datei = wurzel.join("daten/estr-index.csv");
    let d = dienst(wurzel, true);
    let t = donnerstag(12, 0)?;
    let csv = "KEY,FREQ,ISIN,TIME_PERIOD,OBS_VALUE\r\nEST.B.EU000A2QQF08.CI,B,EU000A2QQF08,2026-11-16,110.00000000\r\nEST.B.EU000A2QQF08.CI,B,EU000A2QQF08,2026-11-20,110.01100000\r\n";
    let download = format!("{csv}{}", "\r\n".repeat(http::RUMPF_MAX / 2));
    let http_anfrage = |ziel| {
        format!(
            "POST {ziel} HTTP/1.1\r\nHost: {HOST}\r\nOrigin: {HERKUNFT}\r\nContent-Type: text/csv\r\nX-DepotSchlopf-Token: {TOKEN}\r\nContent-Length: {}\r\n\r\n{download}",
            download.len()
        )
    };
    assert_eq!(
        http::lies(&mut http_anfrage("/schluessel").as_bytes()),
        Err(http::LeseFehler::ZuGross)
    );
    let import = |csv: &str, token, origin| {
        let a = anfrage(
            "POST",
            "/estr-import",
            &[
                ("Host", HOST),
                ("Origin", origin),
                ("Content-Type", "text/csv"),
                ("X-DepotSchlopf-Token", token),
            ],
            csv,
        );
        text(&behandle(&d, &Attrappe::default(), &a, t))
    };
    assert!(get(&d, "/einrichtung", t).contains("EZB-Indexreihe als CSV herunterladen"));
    assert!(import(csv, "", HERKUNFT).starts_with("HTTP/1.1 403 "));
    assert!(import(csv, TOKEN, "https://fremd.invalid").starts_with("HTTP/1.1 403 "));
    assert!(!datei.exists());
    let a = http::lies(&mut http_anfrage("/estr-import").as_bytes())
        .map_err(|e| format!("CSV-Importanfrage: {e:?}"))?;
    let antwort = text(&behandle(&d, &Attrappe::default(), &a, t));
    assert!(antwort.starts_with("HTTP/1.1 200 "));
    let zeitraum = "2 Indexstände vom 2026-11-16 bis 2026-11-20 gespeichert.";
    assert!(antwort.contains(zeitraum));
    assert!(get(&d, "/einrichtung", t).contains(zeitraum));
    let fehler = import("KEY,TIME_PERIOD,OBS_VALUE\n", TOKEN, HERKUNFT);
    assert!(fehler.starts_with("HTTP/1.1 400 "));
    assert!(fehler.contains("keine Indexstände"));
    assert_eq!(
        fs::read_to_string(datei).map_err(|e| e.to_string())?,
        download
    );
    Ok(())
}

#[test]
fn schluessel_wird_geprueft_abgelegt_und_nie_gezeigt() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let umw = Attrappe::default();
    let t = donnerstag(12, 0)?;
    let ungueltig = formular_post(
        "/schluessel",
        &format!("t={TOKEN}&wer=alphavantage&wert=kurz"),
    );
    let r = text(&behandle(&d, &umw, &ungueltig, t));
    assert!(r.contains("m=schluessel_ungueltig"));
    let geheim = "Attrappe_Dachs-0123456789_ABCDEFGHIJ";
    let gut = formular_post(
        "/schluessel",
        &format!("t={TOKEN}&wer=anthropic&wert=%20{geheim}%20"),
    );
    let r = text(&behandle(&d, &umw, &gut, t));
    assert!(r.contains("Location: /einrichtung?m=schluessel#schluessel"));
    assert!(!r.contains(geheim));
    assert_eq!(
        *umw.abgelegt.lock().unwrap_or_else(PoisonError::into_inner),
        vec![(Wer::Berater(BeraterId::Dachs), geheim.to_string())]
    );
    let seite = anfrage("GET", "/einrichtung", &[("Host", HOST)], "");
    let s = text(&behandle(&d, &umw, &seite, t));
    assert!(!s.contains(geheim), "die Seite zeigt keinen Schluessel");
    assert!(s.contains("hinterlegt"));
    assert!(s.contains("DepotSchlopf/anthropic"));
    assert!(s.contains("type=\"password\""));
    Ok(())
}

#[test]
fn schluesselregeln() {
    assert!(Wer::Kursquelle.pruefe("ABCD1234").is_ok());
    assert!(Wer::Kursquelle.pruefe("abcd1234").is_err());
    assert!(Wer::Kursquelle.pruefe("ABC123").is_err());
    let dachs = Wer::Berater(BeraterId::Dachs);
    assert!(dachs.pruefe("Attrappe_Maus-abcdefghij").is_ok());
    assert!(dachs.pruefe("Attrappe Maus-abcdefghij").is_err());
    assert!(dachs.pruefe("kurz").is_err());
    assert!(
        dachs
            .pruefe(concat!("AQ.", "Erfundener_Gemini_Testwert"))
            .is_err()
    );
    assert!(
        Wer::Gemini
            .pruefe(concat!("AQ.", "Erfundener_Gemini_Testwert"))
            .is_ok()
    );
    assert!(Wer::Gemini.pruefe("AQ.Erfundener.Gemini_Testwert").is_err());
    assert!(Wer::Gemini.pruefe("AQ.Erfundener\r\nX-Header").is_err());
    assert!(dachs.pruefe(&"a".repeat(257)).is_err());
    // Tiingo wie im Sammler: 20 bis 64 Kleinbuchstaben und Ziffern.
    let tiingo = Wer::KursquelleUs;
    assert_eq!(tiingo.adresse(), "DepotSchlopf/tiingo");
    assert!(tiingo.pruefe(&"a1".repeat(20)).is_ok());
    assert!(tiingo.pruefe(&"A1".repeat(20)).is_err());
    assert!(tiingo.pruefe(&"a1".repeat(9)).is_err());
    assert!(tiingo.pruefe(&"a".repeat(65)).is_err());
    assert_eq!(Wer::aus_kurz("tiingo"), Some(tiingo));
    assert_eq!(Wer::aus_kurz("openai"), Some(Wer::Berater(BeraterId::Maus)));
    assert_eq!(Wer::aus_kurz("fremd"), None);
}

#[test]
fn sec_kontakt_lokal_eintragen_und_ausschalten() -> Result<(), String> {
    let wurzel = ordner()?;
    let pfad = wurzel.join("daten/sec_kontakt.txt");
    let d = dienst(wurzel, true);
    let t = donnerstag(12, 0)?;
    let umw = Attrappe::default();
    let poste = |rumpf: &str| {
        let anfrage = formular_post("/sec-kontakt", rumpf);
        text(&behandle(&d, &umw, &anfrage, t))
    };
    let kontakt = "Probe Vorname probe-sec@example.invalid";
    let eingabe = "Probe+Vorname&sec_mail=probe-sec%40example.invalid";
    let seite = get(&d, "/einrichtung", t);
    let (_, details) = some(
        seite.split_once("<details id=\"sec-kontakt\">"),
        "SEC-Details",
    )?;
    let (details, _) = some(details.split_once("</details>"), "Ende der SEC-Details")?;
    assert!(details.contains("<summary>SEC: Kontakt eintragen</summary>"));
    assert!(details.contains("type=\"text\" name=\"sec_name\""));
    assert!(details.contains("type=\"email\" name=\"sec_mail\""));
    assert!(!details.contains("type=\"password\""));
    assert!(!details.contains("class=\"halt\""));

    let falsch = poste(&format!("t=veraltet&sec_name={eingabe}"));
    assert!(falsch.starts_with("HTTP/1.1 403 "));
    assert!(!pfad.exists());
    let gespeichert = poste(&format!("t={TOKEN}&sec_name={eingabe}"));
    assert!(gespeichert.contains("Location: /einrichtung?m=sec_kontakt#sec-kontakt"));
    assert!(!gespeichert.contains(kontakt));
    assert_eq!(
        fs::read_to_string(&pfad).map_err(|e| e.to_string())?,
        kontakt
    );

    let seite = get(&d, "/einrichtung?m=sec_kontakt", t);
    assert!(
        seite.contains(
            "<details id=\"sec-kontakt\" open><summary>SEC: Kontakt hinterlegt</summary>"
        )
    );
    assert!(!seite.contains(kontakt));
    assert!(!seite.contains("probe-sec@example.invalid"));
    for ungueltig in [
        format!("{eingabe}%0D%0A"),
        format!("{eingabe}%09"),
        format!("{eingabe}+zusatz"),
        "Name&sec_mail=ungültig".into(),
        "x%40y.de&sec_mail=a%40b.de".into(),
        "Nur+Name".into(),
        "probe-sec%40example.invalid".into(),
        "a".repeat(201),
        String::new(),
    ] {
        let antwort = poste(&format!("t={TOKEN}&sec_name={ungueltig}"));
        assert!(antwort.starts_with("HTTP/1.1 400 "));
        assert_eq!(
            fs::read_to_string(&pfad).map_err(|e| e.to_string())?,
            kontakt
        );
    }

    let ausgeschaltet = poste(&format!("t={TOKEN}&aktion=aus"));
    assert!(ausgeschaltet.contains("Location: /einrichtung?m=sec_kontakt#sec-kontakt"));
    assert_eq!(fs::read_to_string(&pfad).map_err(|e| e.to_string())?, "");
    let seite = get(&d, "/einrichtung", t);
    assert!(seite.contains("<summary>SEC: Kontakt eintragen</summary>"));
    assert!(!seite.contains("probe-sec@example.invalid"));
    Ok(())
}

#[test]
fn zeitplan_text_streng() -> Result<(), String> {
    let p = Zeitplan::default();
    assert_eq!(Zeitplan::lies(&p.als_text()), Ok(p));
    for kaputt in [
        "zeitplan-v1\nan=ja\ntermine=17:40\nkurse=17:45\n",
        "zeitplan-v1\nan=ja\ntermine=7:40\nkurse=17:45\npapier_danach=ja\n",
        "zeitplan-v1\nan=ja\ntermine=24:00\nkurse=17:45\npapier_danach=ja\n",
        "zeitplan-v1\nan=JA\ntermine=17:40\nkurse=17:45\npapier_danach=ja\n",
        "zeitplan-v1\nan=ja\ntermine=17:40\nkurse=17:45\npapier_danach=ja",
        "zeitplan-v1\r\nan=ja\r\ntermine=17:40\r\nkurse=17:45\r\npapier_danach=ja\r\n",
        "zeitplan-v1\nan=ja\ntermine=17:40\nkurse=17:45\npapier_danach=ja\nmehr\n",
    ] {
        assert!(Zeitplan::lies(kaputt).is_err(), "{kaputt:?}");
    }
    let tag = some(Datum::neu(2026, 11, 5), "Datum")?;
    let e = Erledigt {
        termine: Some(tag),
        kurse: None,
        kurse_nyse: None,
        ..Erledigt::default()
    };
    assert_eq!(Erledigt::lies(&e.als_text()), Ok(e));
    assert!(Erledigt::lies("erledigt-v1\ntermine=2026-13-01\nkurse=\n").is_err());
    Ok(())
}

#[test]
fn zeitplan_faellig_einmal_je_handelstag() -> Result<(), String> {
    let p = Zeitplan {
        an: true,
        ..morgenplan_test()
    };
    let do_ = some(Datum::neu(2026, 11, 5), "Donnerstag")?;
    let sa = some(Datum::neu(2026, 11, 7), "Samstag")?;
    let mo = some(Datum::neu(2026, 11, 9), "Montag")?;
    let leer = Erledigt::default();
    assert_eq!(faellig_x(p, &leer, do_, (7, 19)), None);
    assert_eq!(faellig_x(p, &leer, do_, (7, 20)), Some(Art::Termine));
    assert_eq!(faellig_x(p, &leer, do_, (23, 0)), Some(Art::Termine));
    let termine = Erledigt {
        termine: Some(do_),
        kurse: None,
        kurse_nyse: None,
        ..Erledigt::default()
    };
    assert_eq!(faellig_x(p, &termine, do_, (7, 29)), None);
    assert_eq!(
        faellig_x(p, &termine, do_, (7, 30)),
        Some(Art::KurseVon(Boerse::Xetra))
    );
    let beide = Erledigt {
        termine: Some(do_),
        kurse: Some(do_),
        kurse_nyse: None,
        ..Erledigt::default()
    };
    assert_eq!(faellig_x(p, &beide, do_, (23, 59)), None);
    assert_eq!(faellig_x(p, &leer, sa, (18, 0)), None);
    let aus = Zeitplan { an: false, ..p };
    assert_eq!(faellig_x(aus, &leer, do_, (18, 0)), None);
    assert_eq!(naechster_x(aus, &leer, do_), None);
    assert_eq!(
        naechster_x(p, &beide, do_),
        Some((
            Art::Termine,
            some(Datum::neu(2026, 11, 6), "Freitag")?,
            (7, 20)
        ))
    );
    let freitag_fertig = Erledigt {
        termine: some(Datum::neu(2026, 11, 6), "Freitag")?.into(),
        kurse: some(Datum::neu(2026, 11, 6), "Freitag")?.into(),
        kurse_nyse: None,
        ..Erledigt::default()
    };
    assert_eq!(
        naechster_x(
            p,
            &freitag_fertig,
            some(Datum::neu(2026, 11, 6), "Freitag")?
        ),
        Some((Art::Termine, mo, (7, 20)))
    );
    Ok(())
}

/// Die festgelegte Liste hat Werte von Xetra und NYSE: Der Zeitplan ruft beide ab, die NYSE
/// nach ihrem Schluss, und kennt keinen weiteren Lauf, wenn beide erledigt sind.
#[test]
fn zeitplan_der_liste_ruft_xetra_und_nyse_ab() -> Result<(), String> {
    assert_eq!(
        depot_kern::liste::boersen(),
        vec![Boerse::Xetra, Boerse::Nyse]
    );
    let p = Zeitplan {
        an: true,
        ..morgenplan_test()
    };
    let do_ = some(Datum::neu(2026, 11, 5), "Donnerstag")?;
    let xetra = Erledigt {
        termine: Some(do_),
        kurse: Some(do_),
        ..Erledigt::default()
    };
    assert_eq!(faellig(&p, &xetra, do_, (7, 29)), None);
    assert_eq!(
        faellig(&p, &xetra, do_, (7, 30)),
        Some(Art::KurseVon(Boerse::Nyse))
    );
    assert_eq!(
        naechster(&p, &xetra, do_),
        Some((Art::KurseVon(Boerse::Nyse), do_, (7, 30)))
    );
    let alle = Erledigt {
        kurse_nyse: Some(do_),
        ..xetra
    };
    assert_eq!(faellig(&p, &alle, do_, (23, 59)), None);
    Ok(())
}

/// An Feiertagen aller Boersen (hier nur Xetra) laeuft nichts; der naechste Lauf ist der naechste Tag,
/// an dem gehandelt wird.
#[test]
fn zeitplan_ruht_an_boersenfeiertagen() -> Result<(), String> {
    let p = Zeitplan {
        an: true,
        ..morgenplan_test()
    };
    let leer = Erledigt::default();
    let heiligabend = some(Datum::neu(2026, 12, 24), "Heiligabend")?;
    assert_eq!(faellig_x(p, &leer, heiligabend, (18, 0)), None);
    let karfreitag = some(Datum::neu(2026, 4, 3), "Karfreitag")?;
    assert_eq!(faellig_x(p, &leer, karfreitag, (18, 0)), None);
    let d23 = some(Datum::neu(2026, 12, 23), "23.12.")?;
    let fertig = Erledigt {
        termine: Some(d23),
        kurse: Some(d23),
        kurse_nyse: None,
        ..Erledigt::default()
    };
    assert_eq!(
        naechster_x(p, &fertig, d23),
        Some((
            Art::Termine,
            some(Datum::neu(2026, 12, 28), "28.12.")?,
            (7, 20)
        ))
    );
    Ok(())
}

#[test]
fn zeitplan_startet_termine_kurse_und_danach_papier() -> Result<(), String> {
    let wurzel = eingeschaltet(ordner()?)?;
    let d = dienst(wurzel.clone(), true);
    d.sperre().boersen = vec![Boerse::Xetra];
    // 07:31: beide faellig, Termine zuerst.
    let t = donnerstag(7, 31)?;
    let (nr, kind) = some(d.schritt(t), "Termine")?;
    assert_eq!(
        d.sperre().laufend.as_ref().map(|a| (a.art, a.anlass)),
        Some((Art::Termine, Anlass::Zeitplan))
    );
    d.verfolge(nr, kind, || donnerstag(7, 31).ok());
    let (nr, kind) = some(d.schritt(t), "Kurse")?;
    d.verfolge(nr, kind, || donnerstag(7, 32).ok());
    assert_eq!(wartend(&d), vec![(Art::Papier, Anlass::Zeitplan)]);
    let (nr, kind) = some(d.schritt(t), "Papier")?;
    d.verfolge(nr, kind, || donnerstag(7, 33).ok());
    assert!(d.schritt(t).is_none(), "heute nichts mehr");
    // Ein Neustart startet heute nichts noch einmal.
    let erledigt = fs::read_to_string(wurzel.join("daten").join("dienst_erledigt.txt"))
        .map_err(|e| format!("Erledigt fehlt: {e}"))?;
    let gelesen = Erledigt::lies(&erledigt)?;
    assert_eq!(gelesen.papier, t.frankfurt_tag());
    assert!(gelesen.erfolgreich(Boerse::Xetra, some(t.frankfurt_tag(), "Tag")?));
    let neu = dienst(wurzel, true);
    assert!(neu.schritt(donnerstag(20, 0)?).is_none());
    assert!(wartend(&neu).is_empty());
    Ok(())
}

#[test]
fn unlesbarer_zeitplan_schaltet_ihn_aus() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::write(wurzel.join("daten").join("zeitplan.txt"), "an=ja\n")
        .map_err(|e| format!("Vorbedingung: {e}"))?;
    let d = dienst(wurzel.clone(), true);
    assert!(!d.sperre().zeitplan.an);
    assert!(d.sperre().zeitplan_fehler.is_some());
    assert!(d.schritt(donnerstag(18, 0)?).is_none());
    assert!(wartend(&d).is_empty());
    // Dasselbe bei unlesbarem Erledigt: Es koennte sonst zweimal am Tag starten.
    let w2 = ordner()?;
    fs::write(
        w2.join("daten").join("dienst_erledigt.txt"),
        "erledigt-v1\n",
    )
    .map_err(|e| format!("Vorbedingung: {e}"))?;
    let d2 = dienst(w2, true);
    assert!(!d2.sperre().zeitplan.an);
    assert!(d2.schritt(donnerstag(18, 0)?).is_none());
    Ok(())
}

/// Maus K29-01: Ein Lesefehler ist kein Erststart. Nur eine fehlende Datei nimmt die
/// Voreinstellung; jeder andere Fehler haelt den Zeitplan sichtbar an.
#[test]
fn k29_01_lesefehler_halten_den_zeitplan_an() -> Result<(), String> {
    let umw = Attrappe::default();
    // Zeitplan nicht lesbar (hier ein Ordner an seiner Stelle): nichts startet, Grund sichtbar.
    let w1 = ordner()?;
    fs::create_dir_all(w1.join("daten").join("zeitplan.txt"))
        .map_err(|e| format!("Vorbedingung: {e}"))?;
    let d1 = dienst(w1, true);
    assert!(!d1.sperre().zeitplan.an);
    assert!(d1.sperre().zeitplan_fehler.is_some());
    assert!(d1.schritt(donnerstag(18, 0)?).is_none());
    assert!(wartend(&d1).is_empty());
    let seite = text(&behandle(
        &d1,
        &umw,
        &anfrage("GET", "/papier/einrichtung", &[("Host", HOST)], ""),
        donnerstag(18, 0)?,
    ));
    assert!(seite.contains("nicht lesbar"), "Grund sichtbar");
    // Erledigt nicht lesbar (kein UTF-8): nichts startet, auch nicht nach neuem Speichern.
    let w2 = ordner()?;
    fs::write(
        w2.join("daten").join("dienst_erledigt.txt"),
        [0xff_u8, 0xfe, 0x00],
    )
    .map_err(|e| format!("Vorbedingung: {e}"))?;
    // Mit fertiger Einrichtung, damit das Einschalten selbst erlaubt ist.
    let d2 = Arc::new(Dienst::neu(
        w2,
        TOKEN.into(),
        echo_starter(true),
        lagebild_mit_schluesseln(true),
    ));
    assert!(!d2.sperre().zeitplan.an);
    assert!(d2.sperre().erledigt_fehler.is_some());
    assert!(d2.schritt(donnerstag(17, 59)?).is_none());
    let an = formular_post("/zeitplan", &format!("t={TOKEN}&aktion=an"));
    assert!(
        text(&behandle(&d2, &umw, &an, donnerstag(18, 0)?)).contains("m=zeitplan_einrichtung#")
    );
    let seite = get(&d2, "/papier/einrichtung", donnerstag(18, 0)?);
    assert!(seite.contains("<b>angehalten</b>"));
    assert!(seite.contains("disabled>Speichern und Zeitplan einschalten"));
    assert!(!d2.sperre().zeitplan.an);
    assert!(d2.schritt(donnerstag(18, 0)?).is_none());
    assert!(
        wartend(&d2).is_empty(),
        "ohne gesichertes Erledigt startet nichts"
    );
    // Fehlen beide Dateien, gilt die Voreinstellung (Erststart): Zeitplan aus, ohne Fehler.
    // Ein erster neugieriger Start loest nichts aus, auch keinen KI-Aufruf.
    let d3 = dienst(ordner()?, true);
    assert!(!d3.sperre().zeitplan.an);
    assert!(d3.sperre().zeitplan_fehler.is_none());
    assert!(d3.schritt(donnerstag(18, 0)?).is_none());
    assert!(wartend(&d3).is_empty());
    assert!(d3.sperre().verlauf.is_empty());
    Ok(())
}

#[test]
fn zeitplan_klappt_nur_erklaerungen_ein() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::write(wurzel.join("daten/zeitplan.txt"), "an=ja\n").map_err(|e| e.to_string())?;
    let d = dienst(wurzel, false);
    let zeit = donnerstag(12, 0)?;
    assert!(d.schritt(zeit).is_none());
    let seite = get(&d, "/papier/einrichtung", zeit);
    let anfang = "<section id=\"zeitplan\">";
    let (_, plan) = some(seite.split_once(anfang), "Zeitplan")?;
    let (plan, _) = some(plan.split_once("</section>"), "Abschnittsende")?;
    let klappe = "<details id=\"zeitplan-erklaerung\"><summary>";
    let (sichtbar, rest) = some(plan.split_once(klappe), "eingeklappte Hilfe")?;
    let (hilfe, speichern) = some(rest.split_once("</details>"), "Hilfeende")?;
    assert!(sichtbar.contains("<p class=\"halt\">"));
    assert!(sichtbar.contains("Frankfurter Zeit") && sichtbar.contains("90 Minuten"));
    assert!(sichtbar.contains("bestätigtem Update und erfolgreichem Schlagzeilenabruf"));
    assert!(sichtbar.contains("Diese Vorbereitung nutzt KI-Budget."));
    for name in [
        "termine",
        "kurse",
        "papier_danach",
        "nachrichten_an",
        "vorbereitung_an",
        "hinweis_an",
    ] {
        assert!(sichtbar.contains(&format!("name=\"{name}\"")), "{name}");
    }
    assert!(hilfe.contains(depot_lage::html::VORBEREITUNG_HAEUFIGKEIT));
    assert!(hilfe.contains("Rücklage für Erstmeinungen") && hilfe.contains("Sprechblase"));
    assert!(!hilfe.contains("<input") && !hilfe.contains("<button"));
    assert!(speichern.contains("value=\"speichern\""));
    assert!(speichern.contains("value=\"speichern_an\""));
    Ok(())
}

#[test]
fn zeitplan_ordnet_abrufe_papierlauf_und_hinweise_den_bereichen_zu() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let zeit = donnerstag(6, 0)?;
    let seite = get(&d, "/papier/einrichtung", zeit);
    let (_, plan) = some(seite.split_once("<section id=\"zeitplan\">"), "Zeitplan")?;
    let (plan, _) = some(plan.split_once("<details"), "sichtbarer Zeitplan")?;
    let (kopf, felder) = some(plan.split_once("<fieldset>"), "Datenabrufe")?;
    assert!(kopf.contains("Hauptschalter für Papiergeld und Echtgeld"));
    assert!(kopf.contains("IBKR-Abgleich") && kopf.contains("Handelsfreigabe"));
    let (daten, felder) = some(felder.split_once("</fieldset>"), "Datenende")?;
    let (papier, dienst) = some(felder.split_once("</fieldset>"), "Papierende")?;
    assert!(daten.contains("<legend>Daten für Übersicht und Papiergeld</legend>"));
    assert!(papier.contains("<legend>Nur Papiergeld</legend>"));
    for (gruppe, name, hilfe) in [
        (daten, "termine", "zeitplan-uhrzeit"),
        (daten, "kurse", "zeitplan-uhrzeit zeitplan-kurse"),
        (daten, "nachrichten_an", "zeitplan-schlagzeilen"),
        (papier, "papier_danach", "zeitplan-papiertag"),
        (papier, "vorbereitung_an", "zeitplan-vorbereitung"),
        (dienst, "hinweis_an", "zeitplan-windows"),
    ] {
        let feld = format!("name=\"{name}\"");
        assert_eq!(plan.matches(&feld).count(), 1);
        let (_, nach_name) = some(gruppe.split_once(&feld), name)?;
        let (eingabe, _) = some(nach_name.split_once('>'), name)?;
        assert!(eingabe.contains(&format!("aria-describedby=\"{hilfe}\"")));
        for id in hilfe.split_whitespace() {
            assert!(gruppe.contains(&format!("id=\"{id}\"")));
        }
    }
    assert!(daten.contains("90 Minuten") && papier.contains("KI-Budget"));
    assert!(dienst.contains("Auch bei ausgeschaltetem Zeitplan"));
    Ok(())
}

#[test]
fn zeitplan_ueber_die_seite_speichern_und_aktivieren() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let umw = Attrappe::default();
    let t = donnerstag(12, 0)?;
    let ungueltig = formular_post(
        "/zeitplan",
        &format!("t={TOKEN}&aktion=speichern&termine=8:00&kurse=18:00"),
    );
    assert!(text(&behandle(&d, &umw, &ungueltig, t)).contains("m=zeitplan_ungueltig"));
    assert_eq!(d.sperre().zeitplan, Zeitplan::default());
    let a = formular_post(
        "/zeitplan",
        &format!("t={TOKEN}&aktion=speichern&termine=08%3A00&kurse=08%3A05"),
    );
    assert!(text(&behandle(&d, &umw, &a, t)).contains("m=zeitplan#zeitplan"));
    let erwartet = Zeitplan {
        an: false,
        termine: (8, 0),
        kurse: (8, 5),
        papier_danach: false,
        nachrichten_an: false,
        vorbereitung: depot_dienst::zeitplan::VorbereitungsPlan::Aus,
        hinweis: depot_dienst::zeitplan::HinweisPlan::Aus,
    };
    assert_eq!(d.sperre().zeitplan, erwartet);
    let datei = fs::read_to_string(wurzel.join("daten").join("zeitplan.txt"))
        .map_err(|e| format!("Datei fehlt: {e}"))?;
    assert_eq!(Zeitplan::lies(&datei), Ok(erwartet));
    let seite = text(&behandle(
        &d,
        &umw,
        &anfrage("GET", "/papier/einrichtung", &[("Host", HOST)], ""),
        t,
    ));
    assert!(seite.contains("Einstellungen gespeichert."));
    Ok(())
}

#[test]
fn neuer_schluessel_ist_wieder_nur_hinterlegt() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let umw = Attrappe::default();
    let t = donnerstag(12, 0)?;
    // Der Anbieter hat Maus' alten Schluessel abgelehnt.
    let alt = depot_lage::anbieter::Eintrag::neu(
        donnerstag(11, 0)?,
        depot_lage::anbieter::Wer::Maus,
        depot_lage::anbieter::Ergebnis::Abgelehnt,
        Some(401),
    );
    let datei = wurzel.join("daten").join(depot_lage::anbieter::DATEI);
    depot_lage::anbieter::anhaengen(&datei, &alt)?;
    let seite = anfrage("GET", "/einrichtung", &[("Host", HOST)], "");
    let s = text(&behandle(&d, &umw, &seite, t));
    assert!(s.contains("abgelehnt (05.11.2026 11:00"), "{s}");
    let neu = formular_post(
        "/schluessel",
        &format!("t={TOKEN}&wer=openai&wert=Attrappe_Maus-0123456789_ABCDEFGHIJ"),
    );
    let r = text(&behandle(&d, &umw, &neu, t));
    assert!(
        r.contains("Location: /einrichtung?m=schluessel#schluessel"),
        "{r}"
    );
    let zeilen = protokoll_text(&wurzel);
    assert_eq!(zeilen.lines().count(), 2, "{zeilen}");
    assert!(
        zeilen
            .lines()
            .last()
            .is_some_and(|z| z.contains(";maus;neu;")),
        "{zeilen}"
    );
    assert!(!zeilen.contains("Attrappe"), "kein Schluessel im Protokoll");
    let s = text(&behandle(&d, &umw, &seite, t));
    assert!(!s.contains("abgelehnt (05.11.2026 11:00"), "{s}");
    assert!(s.contains("hinterlegt, noch nicht benutzt"), "{s}");
    Ok(())
}

#[test]
fn papierbudget_fuehrt_zum_journal_und_zur_einzigen_grenztabelle() -> Result<(), String> {
    let wurzel = ordner()?;
    let journal = wurzel.join("daten/journal.txt");
    let d = Dienst::neu(
        wurzel,
        TOKEN.into(),
        echo_starter(false),
        depot_dienst::lagerechner(Arc::new(Attrappe::default())),
    );
    let zeit = donnerstag(7, 10)?;
    assert!(d.schritt(zeit).is_none());
    let leer = get(&d, "/papier/", zeit);
    let (_, budget) = some(leer.split_once("id=\"papier-ki-budget\""), "Budget")?;
    let (budget, _) = some(budget.split_once("</section>"), "Budgetende")?;
    assert!(budget.contains("<h3>Gemini</h3>"));
    assert!(budget.contains("id=\"papier-ki-budget-journal\" href=\"/aufgaben#journal\""));
    assert!(!budget.contains("<form") && !budget.contains("Verfügbar im Monat"));
    assert!(get(&d, "/aufgaben", zeit).contains("id=\"journal\""));
    assert!(!journal.exists());
    depot_journal::Journal::einrichten(&journal).map_err(|e| format!("{e:?}"))?;
    let zeit = donnerstag(7, 11)?;
    assert!(d.schritt(zeit).is_none());
    for pfad in ["/papier/", "/teil/live"] {
        let seite = get(&d, pfad, zeit);
        assert_eq!(seite.matches("id=\"papier-ki-budget\"").count(), 1);
        assert_eq!(seite.matches("class=\"budget-karte\"").count(), 3);
        assert!(seite.contains("id=\"papier-ki-budget-hilfe\""));
        assert!(seite.contains("<summary id=\"papier-ki-budget-erklaerung\">"));
        assert!(
            seite.contains("id=\"papier-ki-budget-grenzen\" href=\"/papier/einrichtung#grenzen\"")
        );
        assert!(
            seite.contains("id=\"papier-depot-details\" href=\"/papier/depot\">Mehr zum Depot</a>")
        );
        assert!(!seite.contains("<h2>Grenzen und Budgets</h2>"));
        assert!(!seite.contains("href=\"/aufgaben#journal\""));
    }
    let einrichtung = get(&d, "/papier/einrichtung", zeit);
    assert_eq!(einrichtung.matches("id=\"grenzen\"").count(), 1);
    assert!(einrichtung.contains("<h2>Grenzen und Budgets</h2><table>"));
    assert!(einrichtung.contains("href=\"/papier/#papier-ki-budget\""));
    assert!(get(&d, "/papier/depot", zeit).contains("<h2>Internes Papierdepot</h2>"));
    assert!(!get(&d, "/echt/", zeit).contains("id=\"papier-ki-budget\""));
    Ok(())
}

#[test]
fn seitenwechsel_uebernimmt_neue_quellen_aber_keine_gesperrten_oder_defekten_belege()
-> Result<(), String> {
    use depot_journal::{Journal, NachrichtBeleg};
    let d = depot_mit_positionen()?;
    let t = donnerstag(17, 50)?;
    let pfad = d.wurzel.join("daten/journal.txt");
    let kurs = "Kurs · alphavantage";
    let meldung = "Meldung · tagesschau";
    let nicht_lesbar = "Das Journal ist gerade nicht lesbar.";
    let vorher = get(&d, "/einrichtung", t);
    assert!(vorher.contains(kurs) && !vorher.contains(meldung));
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let gesperrt = get(&d, "/einrichtung", t);
    assert!(gesperrt.contains(nicht_lesbar) && !gesperrt.contains(kurs));
    let beleg = NachrichtBeleg::neu("tagesschau", t, b"Test", t, "Schlagzeile")?;
    journal
        .belege_nachricht(&beleg)
        .map_err(|e| format!("{e:?}"))?;
    drop(journal);
    let neu = get(&d, "/einrichtung", t);
    assert!(neu.contains(kurs) && neu.contains(meldung));
    let vermerk = pfad.with_extension("vermerk");
    let gut = fs::read(&vermerk).map_err(|e| e.to_string())?;
    fs::write(&vermerk, "defekt").map_err(|e| e.to_string())?;
    let defekt = get(&d, "/einrichtung", t);
    assert!(defekt.contains(nicht_lesbar) && !defekt.contains(meldung));
    fs::write(vermerk, gut).map_err(|e| e.to_string())?;
    assert!(get(&d, "/einrichtung", t).contains(meldung));
    Ok(())
}

#[test]
fn einrichtung_zeigt_journalbelege_eingeklappt_und_einen_defekt_offen() -> Result<(), String> {
    let wurzel = ordner()?;
    let journal = wurzel.join("daten/journal.txt");
    let t = donnerstag(7, 10)?;
    let d = Dienst::neu(
        wurzel,
        TOKEN.into(),
        echo_starter(true),
        depot_dienst::lagerechner(Arc::new(Attrappe::default())),
    );
    depot_journal::Journal::einrichten(&journal).map_err(|e| format!("{e:?}"))?;
    assert!(d.schritt(t).is_none());
    let anker = "<div id=\"journal\" data-teil=\"/teil/journal\">";
    let belegzahlen = "Eingerichtet und geprüft, 0 Kursbelege, 0 Termine.";
    let sicherung_ansehen = "<a href=\"/einrichtung#sicherung\">Sicherungsziel ansehen</a>";
    for an in [false, true] {
        d.sperre().zeitplan.an = an;
        let seite = get(&d, "/papier/einrichtung", t);
        assert_eq!(seite.matches("id=\"journal\"").count(), 1);
        let (vorher, bereich) = some(seite.split_once(anker), "Direktziel für das Journal")?;
        assert!(!vorher.contains("id=\"selten\""));
        let (_, details) = some(
            bereich.split_once("<details id=\"journal-status\">"),
            "Eingeklappter Journalstatus",
        )?;
        let (inhalt, _) = some(details.split_once("</details>"), "Journaldetails")?;
        assert!(inhalt.contains("<summary>Journal eingerichtet</summary>"));
        assert!(inhalt.contains(belegzahlen));
        assert_eq!(seite.matches(belegzahlen).count(), 1);
    }

    let bestaetigter_inhalt = fs::read(&journal).map_err(|e| e.to_string())?;
    let belegtes_journal =
        depot_journal::Journal::oeffnen(&journal).map_err(|e| format!("{e:?}"))?;
    assert!(d.schritt(donnerstag(7, 11)?).is_none());
    let belegt = get(&d, "/teil/journal", t);
    assert!(belegt.contains("Ein Lauf hat das Journal gerade offen"));
    assert!(!belegt.contains(sicherung_ansehen));
    assert!(!belegt.contains("journal-status") && !belegt.contains("value=\"einrichten\""));
    drop(belegtes_journal);

    fs::write(&journal, "beschädigt\n").map_err(|e| e.to_string())?;
    assert!(d.schritt(donnerstag(7, 12)?).is_none());
    let teil = get(&d, "/teil/journal", t);
    assert!(teil.contains("data-start=") && teil.contains("Nicht lesbar"));
    assert!(teil.contains(sicherung_ansehen));
    assert!(!teil.contains("journal-status"));
    assert!(!teil.contains("value=\"einrichten\""));
    let seite = get(&d, "/papier/einrichtung", t);
    let (_, bereich) = some(seite.split_once(anker), "Direktziel auch beim Lesefehler")?;
    let oben = some(bereich.split_once("id=\"zeitplan\""), "Zeitplan")?.0;
    assert!(oben.contains("Nicht lesbar"));
    assert!(oben.contains(sicherung_ansehen));
    assert!(get(&d, "/einrichtung", t).contains("id=\"sicherung\""));

    fs::write(&journal, bestaetigter_inhalt).map_err(|e| e.to_string())?;
    assert!(d.schritt(donnerstag(7, 13)?).is_none());
    let wieder = get(&d, "/teil/journal", t);
    assert!(wieder.contains("<details id=\"journal-status\">"));
    assert!(wieder.contains(belegzahlen) && !wieder.contains("Nicht lesbar"));
    assert!(!wieder.contains(sicherung_ansehen));
    Ok(())
}

#[test]
fn einrichtungsstand_verweist_bei_offenen_punkten_auf_aufgaben() -> Result<(), String> {
    let wurzel = ordner()?;
    let umw = Arc::new(Attrappe::default());
    let d = Arc::new(Dienst::neu(
        wurzel.clone(),
        TOKEN.into(),
        echo_starter(true),
        depot_dienst::lagerechner(umw.clone()),
    ));
    let t = donnerstag(12, 0)?;
    let daten = wurzel.join("daten");
    let protokoll = daten.join(depot_lage::anbieter::DATEI);
    let wer = depot_lage::anbieter::Wer::Maus;
    let abgelehnt = depot_lage::anbieter::Eintrag::neu(
        t,
        wer,
        depot_lage::anbieter::Ergebnis::Abgelehnt,
        Some(401),
    );
    depot_lage::anbieter::anhaengen(&protokoll, &abgelehnt)?;
    assert!(d.schritt(t).is_none());
    let schritte = get(&d, "/teil/status", t);
    assert!(schritte.contains("Deine Aufgaben"));
    assert!(!schritte.contains("Schlüssel erneuern"));
    assert!(!schritte.contains("Schlusskurse abrufen"));
    depot_journal::Journal::einrichten(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    let akzeptiert =
        depot_lage::anbieter::Eintrag::neu(t, wer, depot_lage::anbieter::Ergebnis::Ok, Some(200));
    depot_lage::anbieter::anhaengen(&protokoll, &akzeptiert)?;
    assert!(d.schritt(donnerstag(12, 1)?).is_none());
    d.sperre().zeitplan.an = true;
    assert!(!get(&d, "/teil/erste-schritte", t).contains("<section"));
    let seite = text(&behandle(
        &d,
        &*umw,
        &anfrage("GET", "/einrichtung", &[("Host", HOST)], ""),
        t,
    ));
    assert!(!seite.contains("id=\"erste-schritte\""));
    assert!(seite.contains("geprüft (angenommen"));
    assert!(seite.contains("id=\"journal\""));
    assert!(seite.contains("id=\"quellen\""));

    let mut journal = depot_journal::Journal::oeffnen(&daten.join("journal.txt"))
        .map_err(|e| format!("{e:?}"))?;
    let nachricht = depot_journal::NachrichtBeleg::neu("tagesschau", t, b"Test", t, "Schlagzeile")?;
    journal
        .belege_nachricht(&nachricht)
        .map_err(|e| format!("{e:?}"))?;
    drop(journal);
    d.sperre().verlauf.clear();
    d.sperre().zeitplan.an = false;
    assert!(d.schritt(donnerstag(12, 2)?).is_none());
    assert!(!schritte.contains("Schlagzeilen abrufen"));
    Ok(())
}

#[test]
fn papier_einrichtung_zeigt_letzten_ki_ausfall() -> Result<(), String> {
    let d = Dienst::neu(
        ordner()?,
        TOKEN.into(),
        echo_starter(true),
        lagebild_mit_schluesseln(true),
    );
    let t = donnerstag(12, 0)?;
    assert!(d.schritt(t).is_none());
    let fehler = "Maus (GPT): nicht erreichbar (12:00).".to_owned();
    {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        let bild = &mut some(z.lage.as_mut(), "Lage")?.bild;
        bild.ki_kontakte = vec![
            fehler.clone(),
            "Dachs (Claude): Antwort erhalten (11:59).".into(),
        ];
        bild.betrieb = depot_lage::Betrieb::Eingeschraenkt(vec![fehler.clone()]);
    }
    let html = get(&d, "/papier/einrichtung", t);
    assert!(html.contains(">Eingeschränkt<") && !html.contains("Papierbetrieb bereit"));
    assert!(html.contains(&format!("<b>Heute</b> · {fehler}")));
    let abschnitt = some(html.split_once("<section id=\"betrieb\">"), "Betrieb")?.1;
    let abschnitt = some(abschnitt.split_once("</section>"), "Ende")?.0;
    assert_eq!(abschnitt.matches(&fehler).count(), 1);
    assert!(abschnitt.contains("Antwort erhalten (11:59)"));
    Ok(())
}

#[test]
fn ki_ausfall_bleibt_bei_pause_und_aktivem_zeitplan_sichtbar() -> Result<(), String> {
    let d = Dienst::neu(
        ordner()?,
        TOKEN.into(),
        echo_starter(true),
        lagebild_mit_schluesseln(true),
    );
    let t = donnerstag(12, 0)?;
    assert!(d.schritt(t).is_none());
    let fehler = "Maus (GPT): nicht erreichbar (12:00).".to_owned();
    if let Some(lage) = d.sperre().lage.as_mut() {
        lage.bild.ki_kontakte = vec![fehler.clone()];
        lage.bild.betrieb = depot_lage::Betrieb::Eingeschraenkt(vec![fehler.clone()]);
    }
    // H1: Zeitplan aus bleibt „Pausiert“ (kein stilles „Eingeschränkt“), Fehler bleibt sichtbar.
    assert!(!d.sperre().zeitplan.an);
    let aus = d.sperre().gesamtstatus();
    assert!(
        matches!(&aus, Some(depot_lage::Betrieb::Pausiert(g))
            if matches!(g.as_slice(), [z, f] if z.starts_with("Zeitplan aus") && *f == fehler)),
        "{aus:?}"
    );
    // Zeitplan an: „Eingeschränkt“ ist kein Eingriff und keine Pause, kein Auftrag wird gesperrt.
    d.sperre().zeitplan.an = true;
    let an = d.sperre().gesamtstatus();
    assert_eq!(
        an,
        Some(depot_lage::Betrieb::Eingeschraenkt(vec![fehler.clone()]))
    );
    // H2: auch die Startseite zeigt den Ausfall, nicht „Vollständig bereit“.
    let live = seiten::live(TOKEN, "s", &d.sperre(), t);
    assert!(
        live.contains(">Eingeschränkt<") && live.contains(&fehler),
        "{live}"
    );
    assert!(!live.contains("Vollständig bereit"), "{live}");
    Ok(())
}

#[test]
fn ki_ausfall_aendert_den_papierstart_am_montag_nicht() -> Result<(), String> {
    fn morgen() -> Option<Zeitpunkt> {
        Zeitpunkt::frankfurt(Datum::neu(2027, 1, 4)?, 7, 31, 0)
    }
    let t = some(morgen(), "Morgen")?;
    for status in [
        depot_lage::Betrieb::Bereit,
        depot_lage::Betrieb::Eingeschraenkt(vec!["Maus: nicht erreichbar".into()]),
    ] {
        let rechner = lagebild_mit_schluesseln(true);
        let d = Arc::new(Dienst::neu(
            eingeschaltet(ordner()?)?,
            TOKEN.into(),
            echo_starter(true),
            Box::new(move |pfad, jetzt| {
                let mut bild = rechner(pfad, jetzt);
                bild.betrieb = status.clone();
                bild
            }),
        ));
        d.sperre().boersen = vec![Boerse::Xetra, Boerse::Nyse];
        for art in [
            Art::Termine,
            Art::KurseVon(Boerse::Xetra),
            Art::KurseVon(Boerse::Nyse),
        ] {
            let (nr, kind) = some(d.schritt(t), "Zeitplan")?;
            assert_eq!(d.sperre().laufend.as_ref().map(|a| a.art), Some(art));
            d.verfolge(nr, kind, morgen);
        }
        assert_eq!(wartend(&d), vec![(Art::Papier, Anlass::Zeitplan)]);
        let (nr, kind) = some(d.schritt(t), "Papiertag")?;
        assert_eq!(
            d.sperre().laufend.as_ref().map(|a| a.art),
            Some(Art::Papier)
        );
        d.verfolge(nr, kind, morgen);
        assert!(d.schritt(t).is_none());
    }
    Ok(())
}

#[test]
fn gesamtstatus_ergaenzt_den_zeitplan() -> Result<(), String> {
    let mit = |als_bereit| {
        Ok::<_, String>(Arc::new(Dienst::neu(
            ordner()?,
            TOKEN.into(),
            echo_starter(true),
            lagebild_mit_schluesseln(als_bereit),
        )))
    };
    let t = donnerstag(12, 0)?;
    let heute = t.datum();
    let live = |d: &Dienst| seiten::live(TOKEN, "s", &d.sperre(), t);
    // Maus zu #31: Alle Schluessel da, aber kein Journal: nie „vollständig bereit“, auch mit
    // eingeschaltetem Zeitplan.
    let d = mit(false)?;
    assert!(d.schritt(t).is_none());
    d.sperre().zeitplan.an = true;
    let s = live(&d);
    assert!(
        s.contains("Eingriff nötig") && s.contains("Journal: Noch nicht eingerichtet"),
        "{s}"
    );
    assert!(!s.contains("Vollständig bereit"), "{s}");
    let d = mit(true)?;
    assert!(d.schritt(t).is_none());
    if let Some(lage) = d.sperre().lage.as_mut() {
        lage.bild.betrieb = depot_lage::Betrieb::OhneKi(vec!["Maus: kein Schlüssel.".into()]);
    }
    let s = live(&d);
    assert!(
        s.contains(">Läuft ohne KI<") && s.contains("Automatik: Zeitplan aus"),
        "{s}"
    );
    assert!(s.contains("Maus: kein Schlüssel."), "{s}");
    let d = mit(true)?;
    assert!(d.schritt(t).is_none());
    // Ab Werk ist der Zeitplan aus: Nichts laeuft von selbst.
    assert!(!d.sperre().zeitplan.an);
    assert!(live(&d).contains(">Pausiert<"), "{}", live(&d));
    d.sperre().zeitplan.an = true;
    let zeile = live(&d);
    assert!(!zeile.contains("Vollständig bereit"), "{zeile}");
    assert!(zeile.contains("Automatik: Zeitplan an") && zeile.contains("Stand "));
    let papier = get(&d, "/papier/einrichtung", t);
    assert!(papier.contains("<h2>Papiergeld-Einstellungen</h2>"));
    assert!(papier.contains("Papierbetrieb bereit"));
    assert!(!papier.contains("Erste Schritte"));
    assert!(!papier.contains("Autostart prüfen"));
    assert!(!papier.contains("id=\"erste-schritte\""));
    d.sperre().zeitplan.an = false;
    let s = live(&d);
    assert!(
        s.contains(">Pausiert<") && s.contains("Zeitplan aus"),
        "{s}"
    );
    d.sperre().zeitplan_fehler = Some("Zeitplan: Kopfzeile fehlt".into());
    let s = seiten::status(TOKEN, "s", &d.sperre(), heute);
    assert!(
        s.contains("Eingriff nötig") && s.contains("Kopfzeile fehlt"),
        "{s}"
    );
    // Ohne Schluessel: Die Kursquelle braucht einen Eingriff, die KIs stehen dahinter.
    let d = dienst(ordner()?, true);
    assert!(d.schritt(t).is_none());
    let s = live(&d);
    assert!(
        s.contains("Eingriff nötig") && s.contains("kein Schlüssel, wird nicht gefragt"),
        "{s}"
    );
    Ok(())
}

#[test]
fn papierfreigabe_ueber_einrichtung_schreibt_bestaetigten_stand() -> Result<(), String> {
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    // Kanonisches Journal mit zwei Papier-Toepfen, Gesamtverlustsperre und Tagesabschluss.
    for (name, inhalt) in [
        (
            "journal.txt",
            concat!(
                "10;277cd26269b17f0a01f2d37944a7b625b839c8e433f0a1c7b8de229fc619ca67;journal-v2\n",
                "14;7b07d15e2cdbee2e29d32e6c3aaf5b49ff371bee867e3cf54d435e3ded8b6b03;topf;A;500000;\n",
                "14;fe147cc4e9a53116352cd71f6356db399e4320dd5ed3e60f74189c928f5b6871;topf;B;500000;\n",
                "25;284202d38e87a7d710bea9c848eeb6f46ddd11bccfa81fa08cafc800d72726b2;abrechnungstag;2026-11-04\n",
                "36;ecfa1ce0c24ac8bed0ccce2b440f8bf8c4c3454d579131113d54498cf7bc55fc;papier-halt;2026-11-04;gesamtverlust\n",
                "93;5e56b0f77370678f32322b1fe88395cad52a46b2a9bc91369339af7092cd38e4;abschluss;2026-11-04;1500000;aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            ),
        ),
        (
            "journal.vermerk",
            "vermerk-v1;606;5e56b0f77370678f32322b1fe88395cad52a46b2a9bc91369339af7092cd38e4;0\n",
        ),
        (
            "papierkonto.txt",
            concat!("papierkonto-v1\n", "bargeld;1000000\n", "sendungen;0\n",),
        ),
    ] {
        fs::write(daten.join(name), inhalt).map_err(|e| e.to_string())?;
    }
    let d = Arc::new(Dienst::neu(
        wurzel.clone(),
        TOKEN.into(),
        echo_starter(true),
        depot_dienst::lagerechner(Arc::new(Attrappe::default())),
    ));
    let t = donnerstag(12, 0)?;
    assert!(d.schritt(t).is_none());
    let formulartext = get(&d, "/aufgaben", t);
    assert!(formulartext.contains("33,33 %"));
    assert!(formulartext.contains("Bei Nein bleibt die Verlustsperre bestehen."));
    assert!(get(&d, "/teil/kopf", t).contains("Papierfreigabe wartet auf deine Entscheidung."));
    let angebot = some(
        depot_lage::papier_freigabe_angebot(&wurzel),
        "Freigabeangebot",
    )?;
    let umw = Attrappe {
        papierfreigabe: true,
        ..Attrappe::default()
    };
    let formular = |abdruck: &str| {
        formular_post(
            "/papierfreigabe",
            &format!("t={TOKEN}&geprueft=ja&abdruck={abdruck}"),
        )
    };
    let r = |a: &Anfrage, umwelt: &Attrappe| text(&behandle(&d, umwelt, a, t));
    assert!(r(&formular(&"a".repeat(64)), &umw).contains("papierfreigabe_geaendert"));
    let anfrage = formular(&angebot.abdruck);
    assert!(r(&anfrage, &Attrappe::default()).contains("papierfreigabe_unbestaetigt"));
    let antwort = r(&anfrage, &umw);
    assert!(antwort.contains("papierfreigabe_ok"), "{antwort}");
    assert!(depot_lage::papier_freigabe_angebot(&wurzel).is_none());
    assert!(get(&d, "/teil/kopf", t).contains("Keine Entscheidung offen."));
    let journal = fs::read_to_string(daten.join("journal.txt")).map_err(|e| e.to_string())?;
    assert!(journal.contains(concat!(
        "papier-freigabe;2026-11-04;1000000;einrichtung;dialog;",
        "2026-11-05T11:01:23Z"
    )));
    assert!(depot_lage::mit_journal(&daten, |zugang| {
        let Zugang::Offen(stand) = zugang else {
            return false;
        };
        stand.begruendungen().iter().any(|(_, wer, text)| {
            wer == "Einrichtung, Dialog" && text.contains("2026-11-05T11:01:23Z")
        })
    }));
    Ok(())
}

#[test]
fn zeitplan_einschalten_erst_nach_vollstaendiger_einrichtung() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let umw = Attrappe::default();
    let t = donnerstag(12, 0)?;
    let an = formular_post("/zeitplan", &format!("t={TOKEN}&aktion=an"));
    // Noch kein Lagebild: nicht eingeschaltet.
    let r = text(&behandle(&d, &umw, &an, t));
    assert!(r.contains("m=zeitplan_lage"), "{r}");
    assert!(!d.sperre().zeitplan.an);
    // Lagebild da, aber Eingriff noetig (kein Journal, keine Schluessel).
    assert!(d.schritt(t).is_none());
    let r = text(&behandle(&d, &umw, &an, t));
    assert!(r.contains("m=zeitplan_einrichtung"), "{r}");
    assert!(!d.sperre().zeitplan.an);
    assert!(
        !wurzel.join("daten").join("zeitplan.txt").exists(),
        "nichts gespeichert"
    );
    // Die Seite erklärt, warum der Einschaltknopf gesperrt ist.
    let seite = get(&d, &ort(&r), t);
    assert!(seite.contains("Zeitplan nicht eingeschaltet"), "{seite}");
    assert!(
        seite.contains("disabled>Speichern und Zeitplan einschalten"),
        "{seite}"
    );
    assert!(seite.contains("Einschalten geht erst"), "{seite}");
    // Ohne Entwurf zeigt die Seite den aktiven Plan.
    let seite = get(&d, "/papier/einrichtung", t);
    assert!(seite.contains("value=\"07:20\""), "{seite}");
    // Uhrzeiten aendern ohne Einschalten geht immer.
    let aus = formular_post(
        "/zeitplan",
        &format!("t={TOKEN}&aktion=speichern&termine=08%3A15&kurse=08%3A05"),
    );
    assert!(text(&behandle(&d, &umw, &aus, t)).contains("m=zeitplan#"));
    // Mit fertiger Einrichtung geht das Einschalten.
    let fertig = Arc::new(Dienst::neu(
        ordner()?,
        TOKEN.into(),
        echo_starter(true),
        lagebild_mit_schluesseln(true),
    ));
    assert!(fertig.schritt(t).is_none());
    assert!(!get(&fertig, "/aufgaben", t).contains("id=\"zeitplan\" open"));
    assert!(text(&behandle(&fertig, &umw, &an, t)).contains("m=zeitplan_an#"));
    assert!(fertig.sperre().zeitplan.an);
    let papier = get(&fertig, "/papier/einrichtung", t);
    assert!(!papier.contains("id=\"schluessel\""));
    assert!(get(&fertig, "/einrichtung", t).contains("id=\"schluessel\""));
    assert!(text(&behandle(&fertig, &umw, &aus, t)).contains("m=zeitplan#"));
    assert!(fertig.sperre().zeitplan.an, "Speichern schaltet nicht aus");
    let altes_formular = formular_post("/zeitplan", &format!("t={TOKEN}&an=ja"));
    assert!(text(&behandle(&fertig, &umw, &altes_formular, t)).contains("m=zeitplan_neu_laden"));
    let ausschalten = formular_post("/zeitplan", &format!("t={TOKEN}&aktion=aus"));
    assert!(text(&behandle(&fertig, &umw, &ausschalten, t)).contains("m=zeitplan_aus#"));
    let plan = fertig.sperre().zeitplan;
    assert!(!plan.an);
    assert_eq!(plan.termine, (8, 15));
    assert_eq!(plan.kurse, (8, 5));
    Ok(())
}

#[test]
fn zeitplanformular_bewahrt_entwurf_bei_aenderung_im_anderen_tab() -> Result<(), String> {
    let d = Dienst::neu(
        ordner()?,
        TOKEN.into(),
        echo_starter(true),
        lagebild_mit_schluesseln(true),
    );
    let t = donnerstag(12, 0)?;
    assert!(d.schritt(t).is_none());
    let formularstand = |html: &str| {
        html.split_once("name=\"planstand\" value=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(stand, _)| stand.to_owned())
            .ok_or("Zeitplanstand fehlt")
    };
    let seite = get(&d, "/papier/einrichtung", t);
    let alter_stand = formularstand(&seite)?;
    let nur_speichern = some(seite.find("value=\"speichern\""), "Nur speichern")?;
    let einschalten = some(seite.find("value=\"speichern_an\""), "Einschalten")?;
    assert!(
        nur_speichern < einschalten,
        "Enter darf den Zeitplan nicht einschalten"
    );
    let umw = Attrappe::default();
    let an = formular_post("/zeitplan", &format!("t={TOKEN}&aktion=an"));
    assert!(text(&behandle(&d, &umw, &an, t)).contains("m=zeitplan_an"));
    let vorher = d.sperre().zeitplan;
    let speichern = |stand: &str| {
        let post = formular_post(
            "/zeitplan",
            &format!("t={TOKEN}&aktion=speichern&planstand={stand}&termine=08%3A15&kurse=08%3A05"),
        );
        text(&behandle(&d, &umw, &post, t))
    };
    let antwort = speichern(&alter_stand);
    assert!(antwort.contains("m=zeitplan_stand_geaendert"));
    assert_eq!(d.sperre().zeitplan, vorher);
    let seite = get(&d, &ort(&antwort), t);
    let stand_nach_schalterwechsel = formularstand(&seite)?;
    assert_ne!(stand_nach_schalterwechsel, alter_stand);
    assert!(seite.contains("Der Zeitplan bleibt eingeschaltet."));
    assert!(!seite.contains("Nur speichern"));
    assert!(seite.contains("value=\"08:05\""));
    assert!(seite.contains("Deine Eingaben stehen als Entwurf"));
    assert!(seite.contains("href=\"#zeitplan\">Zeitplan und Eingaben ansehen"));
    assert!(speichern(&stand_nach_schalterwechsel).contains("m=zeitplan#"));
    let nachher = d.sperre().zeitplan;
    assert!(nachher.an);
    assert_eq!(nachher.kurse, (8, 5));
    // Auch neue Uhrzeiten bei unverändertem Schalterstand bleiben erhalten.
    let antwort = speichern(&stand_nach_schalterwechsel);
    assert!(antwort.contains("m=zeitplan_stand_geaendert"));
    assert_eq!(d.sperre().zeitplan, nachher);
    assert!(
        get(&d, &ort(&antwort), t).contains("Gespeicherte Uhrzeiten: Termine 08:15, Kurse 08:05.")
    );
    Ok(())
}

#[test]
fn kombiniertes_einschalten_bleibt_bei_fehlender_einrichtung_ohne_wirkung() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let jetzt = donnerstag(12, 0)?;
    assert!(d.schritt(jetzt).is_none());
    let formular = formular_post(
        "/zeitplan",
        &format!("t={TOKEN}&aktion=speichern_an&termine=08%3A15&kurse=08%3A05"),
    );
    let antwort = text(&behandle(&d, &Attrappe::default(), &formular, jetzt));
    assert!(antwort.contains("m=zeitplan_einrichtung"));
    assert!(!d.sperre().zeitplan.an);
    assert!(!wurzel.join("daten/zeitplan.txt").exists());
    let html = get(&d, &ort(&antwort), jetzt);
    assert!(html.contains("value=\"08:05\""));
    assert!(html.contains("disabled>Speichern und Zeitplan einschalten"));
    assert!(html.contains("Du kannst die Einstellungen schon speichern."));
    assert!(!html.contains("wähle unten <b>Speichern und Zeitplan einschalten</b>"));
    Ok(())
}

/// Maus zu #32: „Läuft ohne KI“ reicht zum Einschalten nicht; jeder Schluessel wird
/// ausdruecklich geprueft, und die Seite nennt, was fehlt.
#[test]
fn einschalten_verlangt_jeden_schluessel() -> Result<(), String> {
    let ohne_maus: Lagerechner = Box::new(|_wurzel: &Path, jetzt: Zeitpunkt| {
        let mut l = lagebild(&Umgebung {
            jetzt,
            journal: Zugang::NichtEingerichtet,
            kursquelle: Hinterlegt::Ja,
            kursquelle_us: Hinterlegt::Ja,
            berater: [
                (BeraterId::Dachs, Hinterlegt::Ja),
                (BeraterId::Maus, Hinterlegt::Nein),
            ],
            sperren: Vec::new(),
            anbieter: Vec::new(),
            anbieter_unlesbar: 0,
            ki_halt: None,
        });
        // Wie mit eingerichtetem Journal: nur Maus fehlt.
        l.betrieb = depot_lage::Betrieb::OhneKi(vec!["Maus (GPT): kein Schlüssel".into()]);
        l
    });
    let d = Arc::new(Dienst::neu(
        ordner()?,
        TOKEN.into(),
        echo_starter(true),
        ohne_maus,
    ));
    let t = donnerstag(12, 0)?;
    assert!(d.schritt(t).is_none());
    let an = formular_post("/zeitplan", &format!("t={TOKEN}&aktion=an"));
    let r = text(&behandle(&d, &Attrappe::default(), &an, t));
    assert!(r.contains("m=zeitplan_einrichtung"), "{r}");
    assert!(!d.sperre().zeitplan.an);
    let seite = get(&d, "/papier/einrichtung", t);
    assert!(
        seite.contains("<li>Maus (GPT): Schlüssel fehlt</li>"),
        "{seite}"
    );
    assert!(!seite.contains("<li>Dachs (Claude)"), "{seite}");
    Ok(())
}

#[test]
fn papierdiagnose_zeigt_ergebnis_in_der_einrichtung() -> Result<(), String> {
    let jetzt = donnerstag(12, 0)?;
    for (erfolg, ergebnis) in [(true, "erfolgreich"), (false, "fehlgeschlagen")] {
        let wurzel = ordner()?;
        fs::remove_dir(wurzel.join("daten")).map_err(|e| e.to_string())?;
        let d = dienst(wurzel.clone(), erfolg);
        let seite = get(&d, "/papier/einrichtung", jetzt);
        assert!(seite.contains("id=\"papierdiagnose\""));
        assert!(seite.contains("Simulation testen"));
        assert!(seite.contains("Kein KI-Budget nötig"));

        let anfrage = formular_post("/ausfuehren", &format!("t={TOKEN}&art=papierdiagnose"));
        let antwort = text(&behandle(&d, &Attrappe::default(), &anfrage, jetzt));
        assert!(antwort.contains("Location: /papier/einrichtung#papierdiagnose"));
        assert_eq!(wartend(&d), [(Art::Papierdiagnose, Anlass::Hand)]);
        assert!(get(&d, "/teil/papierdiagnose", jetzt).contains("wartet"));

        let (nr, kind) = some(d.schritt(jetzt), "Papierdiagnose startet")?;
        d.verfolge(nr, kind, || donnerstag(12, 1).ok());
        let ausgabe = get(&d, "/teil/papierdiagnose", jetzt);
        assert!(ausgabe.contains(ergebnis), "{ausgabe}");
        assert!(ausgabe.contains("lauf papierdiagnose"), "{ausgabe}");
        assert!(!wurzel.join("daten/journal.txt").exists());
        assert!(!wurzel.join("daten/papierkonto.txt").exists());
    }
    Ok(())
}

#[test]
fn fehlender_abschlussvermerk_zeigt_hinweis_und_haelt_zeitplan_nicht_an() -> Result<(), String> {
    let wurzel = ordner()?;
    let datei = depot_dienst::verlauf::pfad(&wurzel);
    let sicherung = datei.with_extension("test-sicherung");
    let d = dienst(wurzel, true);
    d.sperre().zeitplan.an = true;
    let t = donnerstag(12, 0)?;
    d.einreihen(Art::Termine, Anlass::Hand)?;
    let (nr, kind) = some(d.schritt(t), "Terminabruf startet")?;
    fs::rename(&datei, &sicherung).map_err(|e| e.to_string())?;
    fs::create_dir(&datei).map_err(|e| e.to_string())?;
    d.verfolge(nr, kind, || donnerstag(12, 1).ok());

    let seite = get(&d, "/teil/live", t);
    assert!(seite.contains("nicht im Verlauf vermerkt"));
    assert!(seite.contains("<section id=\"zeitstrahl\"><h2>Zeitstrahl</h2>"));
    assert!(!seite.contains("<h3>Als Nächstes</h3>"));
    assert!(!seite.contains("Zeitplan angehalten"));
    assert!(get(&d, "/papier/einrichtung", t).contains("<b>an</b>"));

    fs::remove_dir(&datei).map_err(|e| e.to_string())?;
    fs::rename(&sicherung, &datei).map_err(|e| e.to_string())?;
    d.einreihen(Art::Kurse, Anlass::Hand)?;
    let (nr, kind) = some(d.schritt(t), "weiterer Abruf startet")?;
    assert!(d.sperre().verlauf_vermerkfehler.is_none());
    d.verfolge(nr, kind, || donnerstag(12, 2).ok());
    Ok(())
}

/// Maus zu KI-Aufrufen: Die Einrichtung erklaert in Alltagssprache den Unterschied zwischen
/// einer Anfrage, die nie hinausging (wird wiederholt, kostet nichts), und einer, die nach dem
/// Absenden abbrach (Kostensperre, nie wiederholt). Mit und ohne Sperre.
#[test]
fn einrichtung_erklaert_abgebrochene_ki_anfragen() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let t = donnerstag(18, 0)?;
    let ohne = get(&d, "/einrichtung", t);
    assert!(ohne.contains("gar nicht erst hinausgegangen"), "{ohne}");
    assert!(
        ohne.contains("Ein zweiter Versuch könnte doppelt kosten"),
        "{ohne}"
    );
    fs::write(
        kostenschutz::pfad(&wurzel),
        "Dachs am Kostenschutz gesperrt: Verbindung nach dem Absenden abgebrochen\n",
    )
    .map_err(|e| format!("Vorbedingung Sperre: {e}"))?;
    let mit = get(&d, "/einrichtung", t);
    assert!(
        mit.contains("Verbindung nach dem Absenden abgebrochen"),
        "{mit}"
    );
    assert!(mit.contains("Bei Nein bleibt die Kostensperre bestehen."));
    assert!(mit.contains("id=\"ki-verbindung\""), "{mit}");
    Ok(())
}

/// Maus, Befund 3 zu #38: Ob es nach einem Ausfall von selbst weitergeht, sagt der Dienst aus
/// seinem tatsaechlichen Zeitplan, nicht der Sammler. Ohne Zeitplan: nichts von selbst; mit
/// Zeitplan: der naechste geplante Lauf. Bei unlesbarem Erledigt-Stand bleibt der Zeitplan
/// auch nach dem Einschalten angehalten.
#[test]
fn nach_einem_ausfall_sagt_der_zeitplan_wie_es_weitergeht() -> Result<(), String> {
    let zeilen: &'static [&'static str] =
        &["[Hinweis] Papiertag heute ausgefallen. Die Verbindung kam bis 17:54 Uhr nicht wieder."];
    let t = donnerstag(17, 45)?;
    for (an, angehalten) in [(false, false), (true, false), (true, true)] {
        let wurzel = if an {
            eingeschaltet(ordner()?)?
        } else {
            ordner()?
        };
        if angehalten {
            fs::write(
                wurzel.join("daten").join("dienst_erledigt.txt"),
                b"unlesbar",
            )
            .map_err(|e| format!("Vorbedingung Erledigt-Stand: {e}"))?;
        }
        let d = Arc::new(Dienst::neu(
            wurzel,
            TOKEN.into(),
            zeilen_starter(zeilen),
            lagebild_mit_schluesseln(true),
        ));
        if angehalten {
            assert!(d.schritt(t).is_none());
            // Simuliert einen bereits aktiven Zeitplan mit beschädigtem Laufstand.
            d.sperre().zeitplan.an = true;
        }
        d.einreihen(Art::Kurse, Anlass::Hand)
            .map_err(|e| format!("Vorbedingung einreihen: {e}"))?;
        let (nr, kind) = some(d.schritt(t), "Start")?;
        d.verfolge(nr, kind, || donnerstag(17, 55).ok());
        let seite = seiten::live(TOKEN, "s", &d.sperre(), t);
        let (_, rest) = some(seite.split_once("id=\"hinweis\">"), "Hinweis")?;
        let (hinweis, _) = some(rest.split_once("</p>"), "Ende")?;
        if angehalten {
            assert!(hinweis.contains("Zeitplan angehalten"), "{hinweis}");
            assert!(hinweis.contains("Dienst neu starten"), "{hinweis}");
            assert!(!hinweis.contains("geht es von selbst"), "{hinweis}");
        } else if an {
            assert!(
                hinweis.contains("Nach Zeitplan geht es von selbst weiter"),
                "{hinweis}"
            );
        } else {
            assert!(
                hinweis.contains("DepotSchlopf startet nichts von selbst"),
                "{hinweis}"
            );
            assert!(!hinweis.contains("geht es von selbst"), "{hinweis}");
        }
    }
    Ok(())
}

#[test]
fn wartender_papiertag_startet_bei_ausgeschaltetem_zeitplan_nicht() -> Result<(), String> {
    let d = nur_xetra(eingeschaltet(ordner()?)?);
    let t = donnerstag(7, 31)?;
    let (nr, kind) = some(d.schritt(t), "Termine")?;
    d.verfolge(nr, kind, || donnerstag(7, 31).ok());
    let (nr, kind) = some(d.schritt(t), "Kurse")?;
    d.verfolge(nr, kind, || donnerstag(7, 32).ok());
    assert_eq!(wartend(&d), vec![(Art::Papier, Anlass::Zeitplan)]);
    d.setze_zeitplan(Zeitplan::default())
        .map_err(|e| format!("Zeitplan ausschalten: {e:?}"))?;
    assert!(d.schritt(donnerstag(7, 33)?).is_none());
    assert!(wartend(&d).is_empty());
    assert_eq!(d.sperre().erledigt.papier, None);
    Ok(())
}

#[test]
fn zeitplan_ohne_hinweisfeld_heisst_an() -> Result<(), String> {
    let alt = "zeitplan-v1\nan=ja\ntermine=17:40\nkurse=17:45\npapier_danach=ja\n";
    assert_eq!(
        Zeitplan::lies(alt)?.hinweis,
        depot_dienst::zeitplan::HinweisPlan::An
    );
    let aus = Zeitplan {
        hinweis: depot_dienst::zeitplan::HinweisPlan::Aus,
        ..Zeitplan::default()
    };
    assert!(aus.als_text().ends_with("hinweis_aus=ja\n"));
    assert_eq!(Zeitplan::lies(&aus.als_text())?, aus);
    assert!(Zeitplan::lies(&(aus.als_text() + "hinweis_aus=ja\n")).is_err());
    Ok(())
}

#[test]
fn einrichtung_zeigt_grenzen_und_gemini_filter_vor_dem_ersten_aufruf() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let zeit = donnerstag(17, 39)?;
    let gemeinsam = get(&d, "/einrichtung", zeit);
    let papier = get(&d, "/papier/einrichtung", zeit);
    let zugaenge = some(gemeinsam.find("id=\"schluessel\""), "Zugangsdaten")?;
    let selten = some(gemeinsam.find("id=\"selten\""), "Gemeinsame Werkzeuge")?;
    let zusatz = some(gemeinsam.find("id=\"zusatz\""), "Zusatz-KIs")?;
    let dienst = some(gemeinsam.find("<h2>Dienst</h2>"), "Dienst")?;
    assert!(zugaenge < selten && selten < zusatz && zusatz < dienst);
    for text in [
        "Kursquelle Alpha Vantage (Xetra)",
        "Kursquelle Tiingo (US-Börsen)",
    ] {
        assert!(gemeinsam.contains(text), "{text}");
    }
    for text in [
        "Papier-Sperre bei Gesamtverlust</td><td class=\"z\">30 %",
        "Kurshöchstalter",
        "Maximaler Kurssprung",
        "Maximaler Limitabstand",
        "Papiergebühr je Order",
        "Gemini-Aufrufe je Tag",
    ] {
        assert!(papier.contains(text), "{text}");
    }
    assert!(!get(&d, "/papier/gespraeche", zeit).contains("<option value=\"gemini\""));
    fs::write(
        depot_lage::gespraeche::gemini_pfad(&d.wurzel.join("daten")),
        "gratisprojekt=ja\n",
    )
    .map_err(|e| e.to_string())?;
    assert!(get(&d, "/papier/gespraeche", zeit).contains("<option value=\"gemini\">Gemini"));
    Ok(())
}

#[test]
fn gemini_speichern_uebernimmt_schluessel_aus_der_einrichtung() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let t = donnerstag(17, 50)?;
    let umwelt = Attrappe {
        gemini_speicherprobe: true,
        ..Attrappe::default()
    };
    let einrichtung = |pfad: &str| {
        text(&behandle(
            &d,
            &umwelt,
            &anfrage("GET", pfad, &[("Host", HOST)], ""),
            t,
        ))
    };
    let vorher = einrichtung("/einrichtung");
    assert!(vorher.contains(">fehlt</span>"));
    assert!(vorher.contains(">Gemini-Schlüssel speichern</button>"));

    let probe = concat!("AQ.", "Nur_Ein_Erfundener_Testwert");
    let post = formular_post("/schluessel", &format!("t={TOKEN}&wer=gemini&wert={probe}"));
    let antwort = text(&behandle(&d, &umwelt, &post, t));
    assert!(antwort.contains("/einrichtung?m=schluessel&wer=gemini#zusatz"));
    let danach = einrichtung("/einrichtung?m=schluessel&wer=gemini");
    let (_, zusatz) = some(danach.split_once("id=\"zusatz\""), "Gemini-Abschnitt")?;
    assert!(zusatz.contains("hinterlegt, noch nicht benutzt"));
    assert!(zusatz.contains("Schlüssel in der Anmeldeinformationsverwaltung gespeichert."));
    assert!(!danach.contains(probe) && !antwort.contains(probe));
    Ok(())
}

#[test]
fn zeitplan_alte_datei() -> Result<(), String> {
    let wurzel = eingeschaltet(ordner()?)?;
    let datei = wurzel.join("daten/zeitplan.txt");
    let vorher = fs::read_to_string(&datei).map_err(|e| e.to_string())?;
    assert!(!vorher.contains("sicherung"));
    assert!(Zeitplan::lies(&vorher).is_ok());
    let d = dienst(wurzel, true);
    assert!(get(&d, "/teil/live", donnerstag(12, 0)?).contains("Sicherung: aus"));
    Ok(())
}

#[test]
fn ki_einstellungen_bleiben_nach_neustart_und_pruefen_modell_und_tageslimit() -> Result<(), String>
{
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone(), true);
    let t = donnerstag(17, 50)?;
    let post = |felder: &str, token: &str| {
        let a = formular_post("/ki-einstellungen", &format!("t={token}&{felder}"));
        text(&behandle(&d, &Attrappe::default(), &a, t))
    };
    let alte_werte = "dachs-modell=claude-sonnet-5-5%3Amedium&dachs-aufrufe=3&maus-modell=gpt-6.2-sol%3Amedium&maus-aufrufe=10&gemini-aufrufe=2&neuro-aufrufe=8";
    let werte = format!("{alte_werte}&neuro-empfaenger=beide");
    let vorher = get(&d, "/papier/einrichtung", t);
    let (_, neuro) = some(
        vorher.split_once(">NeuroSchlopf</th>"),
        "NeuroSchlopf-Zeile",
    )?;
    assert!(neuro.contains("value=\"aus\" selected>Ausgeschaltet"));
    assert!(neuro.contains("name=\"neuro-aufrufe\" min=\"0\" max=\"30\" step=\"1\" value=\"8\""));
    assert!(post(&werte, "").starts_with("HTTP/1.1 403 "));
    assert!(
        post(
            &werte.replace("gemini-aufrufe=2", "gemini-aufrufe=6"),
            TOKEN
        )
        .starts_with("HTTP/1.1 400 ")
    );
    assert!(
        post(
            &werte.replace("gpt-6.2-sol%3Amedium", "claude-sonnet-5-5%3Amedium"),
            TOKEN
        )
        .starts_with("HTTP/1.1 400 ")
    );
    assert!(
        post(
            &werte.replace("empfaenger=beide", "empfaenger=gemini"),
            TOKEN
        )
        .starts_with("HTTP/1.1 400 ")
    );
    let daten = wurzel.join("daten");
    assert!(!depot_journal::ki_einstellungen::pfad(&daten).exists());
    assert!(post(&werte, TOKEN).starts_with("HTTP/1.1 303 "));
    assert!(post(alte_werte, TOKEN).starts_with("HTTP/1.1 303 "));
    drop(d);
    let neu = dienst(wurzel, true);
    let seite = get(&neu, "/papier/einrichtung", t);
    assert!(seite.contains("value=\"gpt-6.2-sol:medium\" selected"));
    assert!(seite.contains("Aufrufe heute 0 von 2"));
    assert!(seite.contains("Noch keine belastbare Schätzung"));
    assert!(seite.contains("value=\"beide\" selected>Beide"));
    let e = depot_journal::ki_einstellungen::lesen(&daten)?;
    assert_eq!(
        (
            e.dachs.max_aufrufe,
            e.maus.max_aufrufe,
            e.gemini,
            e.neuroschlopf
        ),
        (3, 10, 2, 8)
    );
    assert_eq!(
        e.neuro_empfaenger,
        depot_kern::modelle::NeuroEmpfaenger::Beide
    );
    assert_eq!(e.neuro_berater(), &[BeraterId::Maus, BeraterId::Dachs]);
    Ok(())
}

#[test]
fn ki_profile_halten_echtgeld_ohne_freigabe_bei_null() -> Result<(), String> {
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let papierpfad = depot_journal::ki_einstellungen::pfad(&daten);
    let alt = "ki-einstellungen=1\ndachs=claude-opus-5-5:high;3\nmaus=gpt-6.2-sol:medium;10\ngemini=2\nneuroschlopf=6\n";
    fs::write(&papierpfad, alt).map_err(|e| e.to_string())?;
    let d = dienst(wurzel, true);
    let t = donnerstag(17, 50)?;
    let post = |pfad, f: &str| behandle(&d, &Attrappe::default(), &formular_post(pfad, f), t);

    let echt = get(&d, "/echt/einrichtung", t);
    assert!(echt.contains("KI-Profil Echtgeld"));
    assert!(!daten.join("echt").exists());
    assert_eq!(
        status(&post(
            "/echt/einrichtung",
            &format!("t={TOKEN}&konto=U12346789")
        ))?,
        303
    );
    let echt = get(&d, "/echt/einrichtung", t);
    let (_, profil) = some(echt.split_once("id=\"ki-einstellungen\""), "Echtgeldprofil")?;
    assert!(profil.contains("ohne KI-Beratung"));
    assert_eq!(profil.matches("Budget 0,00 €<br>").count(), 2);
    assert!(profil.contains("href=\"/echt/ki-budget\""));
    assert_eq!(profil.matches("<td>0</td>").count(), 2);
    assert!(profil.contains("Windows Hello"));
    assert!(!profil.contains("<form"));
    assert!(!profil.contains("Claude Opus 5.5"));
    assert_eq!(status(&post("/echt/ki-einstellungen", "t=falsch"))?, 403);
    let aenderung = "dachs-modell=claude-sonnet-5-5%3Amedium&dachs-aufrufe=2&maus-modell=gpt-6.2-sol%3Amedium&maus-aufrufe=4&gemini-aufrufe=2&neuro-aufrufe=6";
    assert_eq!(
        status(&post(
            "/echt/ki-einstellungen",
            &format!("t={TOKEN}&{aenderung}")
        ))?,
        409
    );
    assert_eq!(
        fs::read_to_string(&papierpfad).map_err(|e| e.to_string())?,
        alt
    );
    assert!(!daten.join("echt/ki-einstellungen.txt").exists());
    let papier = get(&d, "/papier/einrichtung", t);
    assert!(papier.contains("Monatsbudget je KI"));
    assert_eq!(papier.matches("Budget 20,00 €<br>").count(), 2);
    assert!(papier.contains("href=\"/echt/ki-budget\""));
    assert!(papier.contains("action=\"/papier/ki-einstellungen\""));
    assert!(papier.contains("value=\"claude-opus-5-5:high\" selected"));
    assert_eq!(
        status(&post(
            "/papier/ki-einstellungen",
            &format!("t={TOKEN}&{aenderung}")
        ))?,
        303
    );
    assert_eq!(
        depot_journal::ki_einstellungen::lesen(&daten)?
            .dachs
            .max_aufrufe,
        2
    );
    let aufgaben = get(&d, "/aufgaben", t);
    let abgleich = get(&d, "/teil/ibkr-abgleich", t);
    let (auftraege, jederzeit) = some(
        aufgaben.split_once("id=\"aufgaben-jederzeit\""),
        "Jederzeit",
    )?;
    assert!(auftraege.contains("Freigabeschlüssel einrichten</strong> · Echtgeld · Nötig"));
    assert!(auftraege.contains("id=\"echt-schluessel\" open"));
    assert!(!auftraege.contains("id=\"echtgeld-ki-budget\""));
    assert!(jederzeit.contains("id=\"echtgeld-ki-budget\""));
    assert!(jederzeit.contains("Für den EUNL-Handel ist kein KI-Budget nötig."));
    let liste = get(&d, "/teil/aufgabenliste", t);
    assert!(liste.contains("/aufgaben#echt-schluessel"));
    assert!(!liste.contains("/aufgaben#echtgeld-ki-budget"));
    assert!(abgleich.contains("href=\"/aufgaben#echtgeld-ki-budget\""));
    assert!(!abgleich.contains("0 € je Berater"));

    fs::write(daten.join("echt/ki-budget-freigabe.txt"), "unlesbar\n")
        .map_err(|e| e.to_string())?;
    let fehler = get(&d, "/teil/aufgaben", t);
    assert!(fehler.contains("Aufgaben nicht lesbar"));
    assert!(fehler.contains("KI-Budget und Freigabeschlüssel"));
    assert!(!fehler.contains("id=\"echtgeld-ki-budget\""));
    assert!(!fehler.contains("Du musst gerade nichts tun."));
    assert!(d.sperre().warteschlange.is_empty());
    Ok(())
}

#[test]
fn montagmorgen_ohne_ki_kontakt_zeigt_neutralen_hinweis() -> Result<(), String> {
    let d = Dienst::neu(
        ordner()?,
        TOKEN.into(),
        echo_starter(true),
        lagebild_mit_schluesseln(true),
    );
    let t = some(
        Datum::neu(2027, 1, 4).and_then(|tag| Zeitpunkt::frankfurt(tag, 7, 31, 0)),
        "Montagmorgen",
    )?;
    assert!(d.schritt(t).is_none());
    d.sperre().zeitplan.an = true;
    let html = get(&d, "/papier/einrichtung", t);
    let abschnitt = some(html.split_once(r#"<section id="betrieb">"#), "Betrieb")?.1;
    let abschnitt = some(abschnitt.split_once("</section>"), "Ende")?.0;
    assert!(abschnitt.contains(">Papierbetrieb bereit<"), "{abschnitt}");
    assert!(!abschnitt.contains("Eingeschränkt"));
    for name in ["Dachs (Claude)", "Maus (GPT)"] {
        let hinweis = format!(r#"<p class="ki-details">{name}: kein Aufruf protokolliert.</p>"#);
        assert!(abschnitt.contains(&hinweis), "{abschnitt}");
    }
    Ok(())
}
