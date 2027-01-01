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
    for id in ["papierkonto", "echtkonto", "journal"] {
        let suche = format!("class=\"aufgabe\" id=\"{id}\"");
        assert_eq!(hier.matches(&suche).count(), 1, "{id}");
        assert!(!live.contains(&suche), "{id}");
        assert!(!einrichtung.contains(&suche), "{id}");
    }
    for ziel in ["/echt/einrichtung", "/ibkr-papier", "/ausfuehren"] {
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
    assert_eq!(zahl.split("\r\n\r\n").last(), Some(" · 2"));
    assert_eq!(gemeinsam.matches(r#"id="ntfy-app""#).count(), 1);
    assert!(gemeinsam.contains("ntfy-App · optional"));
    assert_eq!(
        gemeinsam.matches(r#"action="/aufgaben/ntfy-app""#).count(),
        1
    );
    for ziel in [
        "/aufgaben",
        "/teil/aufgaben",
        "/teil/aufgabenliste",
        "/teil/front",
        "/teil/gemeinsam",
        "/papier/einrichtung",
        "/echt/einrichtung",
    ] {
        assert!(!get(&dienst, ziel, jetzt).contains("ntfy-app"), "{ziel}");
    }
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
    let antwort = bestaetigen(TOKEN);
    assert_eq!(status(&antwort)?, 303);
    assert!(text(&antwort).contains("Location: /einrichtung#ntfy-app\r\n"));
    let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
    assert_eq!(status(&bestaetigen(TOKEN))?, 303);
    assert_eq!(fs::read(&pfad).map_err(|e| e.to_string())?, vorher);
    let neu = super::dienst(ort.clone(), false);
    let seite = get(&neu, "/einrichtung", jetzt);
    assert!(seite.contains("Installation bestätigt."));
    assert!(!seite.contains("App ist installiert</button>"));
    assert!(!get(&neu, "/aufgaben", jetzt).contains("ntfy-app"));
    assert_eq!(get(&neu, "/teil/aufgabenzahl", jetzt), zahl);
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
    pruefe(&["journal", "papier-merkmale"]);
    assert!(get(&d, "/aufgaben", t).contains("/papier/einrichtung#ibkr-kontobestaetigung"));
    let papier = depot_journal::bereich::Bereich::<depot_journal::bereich::Papier>::laden(&daten)
        .map_err(|_| "Papierkonto")?;
    // In der doppelten Frankfurter Stunde liefert die Anzeige kein Tagesdatum.
    let unklar = Datum::neu(2026, 10, 25)
        .and_then(|tag| Zeitpunkt::neu(tag, 1, 30, 0))
        .ok_or("Zeit")?;
    depot_journal::ibkr_kontobestaetigung::speichern(
        &papier,
        unklar.frankfurt_tag().ok_or("Datum")?,
        depot_journal::ibkr_kontobestaetigung::Kontomerkmale {
            eur: true,
            tiered: true,
            aktien_etf_rechte: true,
        },
    )?;
    pruefe(&["journal"]);
    depot_journal::Journal::einrichten(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    pruefe(&[]);
    let post = formular_post("/aufgaben/ntfy-app", &format!("t={TOKEN}"));
    assert_eq!(status(&behandle(&d, &Attrappe::default(), &post, t))?, 303);
    pruefe(&[]);
    fs::write(daten.join("aufgaben-journal.txt"), "unlesbar").map_err(|e| e.to_string())?;
    pruefe(&[]);
    let seite = get(&d, "/einrichtung", t);
    assert!(seite.contains("Die Bestätigung der Installation ist nicht lesbar."));
    assert!(!seite.contains("App ist installiert</button>"));
    pruefe_freie_tafel_und_export(&d, unklar)?;
    // Ein echter Lesefehler in einer Aufgabenquelle bleibt dagegen sichtbar.
    fs::write(daten.join("anbieter.txt"), [0xff]).map_err(|e| e.to_string())?;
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
    assert!(rest.contains("Anbieterprotokoll"));
    assert!(get(&d, "/aufgaben", t).contains("Anbieterprotokoll"));
    assert!(
        rest.contains("Aufgaben nicht lesbar") && rest.contains("href=\"/aufgaben#papierkonto\"")
    );
    Ok(())
}

fn pruefe_freie_tafel_und_export(d: &Dienst, unklar: Zeitpunkt) -> Result<(), String> {
    {
        let mut z = d.sperre();
        z.zeitplan = Zeitplan {
            an: true,
            ..morgenplan_test()
        };
        z.boersen = vec![Boerse::Xetra];
    }
    let front = get(d, "/teil/front", donnerstag(6, 0)?);
    assert!(!front.contains("Keine fällige Aufgabe"));
    assert!(
        front.contains("Börsenplan · Termine abrufen · 05.11.2026 um 07:20 Uhr"),
        "{front}"
    );
    let seite = get(d, "/aufgaben", unklar);
    let (_, export) = seite.split_once("id=\"exporte\"").ok_or("Exporte fehlen")?;
    assert!(export.contains("/aufgaben/betriebsstand.txt"));
    assert!(export.contains("Für die ZIP-Analyse fehlt das Tagesdatum."));
    assert!(!export.contains("Beide Dateien") && !export.contains("data-download"));
    assert!(get(d, "/teil/front", unklar).contains("Nächster Termin offen"));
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
    let start = stil(&d, &start, zeit)?;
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
    assert!(fehlt.contains("value=\"ibkr_echt_abgleich\""));
    b.belege_gatewaykontoart(donnerstag(10, 59)?, Some("STKMRGN"))
        .map_err(|e| e.to_string())?;
    let unklar = aufgaben(jetzt);
    assert!(unklar.contains("Im Client Portal prüfen"));
    assert!(unklar.contains("href=\"#echt-kontoart\""));
    assert!(!unklar.contains("STKMRGN") && !unklar.contains("U61723"));
    b.belege_gatewaykontoart(jetzt, Some("CASH"))
        .map_err(|e| e.to_string())?;
    let frisch = aufgaben(donnerstag(11, 15)?);
    assert!(frisch.contains("Kontakt bestätigt ·"));
    assert!(frisch.contains("Zeitplan ist ausgeschaltet"));
    assert!(!frisch.contains("Mit YubiKey bestätigen"));
    let alt = Zeitpunkt::lies("2026-11-05T10:15:01Z").ok_or("Zeit")?;
    let spaeter = aufgaben(alt);
    assert!(spaeter.contains("Letzter Kontakt ·"));
    assert!(!spaeter.contains("id=\"echt-gateway\""));
    b.setze_leseautomatik(true).map_err(|e| e.to_string())?;
    assert!(aufgaben(alt).contains("Zeitplan ist ausgeschaltet"));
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

#[test]
fn startkarte_schaltet_nur_den_leseplan_ein_und_bleibt_bei_den_aufgaben() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = eingeschaltet(ordner()?)?;
    let b = Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let d = dienst(ort, false);
    let t = donnerstag(6, 0)?;
    let karte = get(&d, "/aufgaben", t);
    assert!(karte.contains("Echtkonto prüfen und automatisch abgleichen"));
    assert!(karte.contains("action=\"/echt/leseabgleich\""));
    assert!(karte.contains("Keine Handelsfreigabe"));
    assert!(!karte.contains("value=\"ibkr_echt_kontoart\""));
    assert_eq!(b.leseautomatik(), Ok(false));
    assert!(wartend(&d).is_empty());
    let post = |s: &str| {
        behandle(
            &d,
            &Attrappe::default(),
            &formular_post("/echt/leseabgleich", s),
            t,
        )
    };
    let start = format!("t={TOKEN}&modus=an&ziel=aufgaben");
    assert_eq!(status(&post("t=falsch&modus=an&ziel=aufgaben"))?, 403);
    for eingabe in [
        format!("{start}&port=4002"),
        format!("{start}&ziel=aufgaben"),
        format!("t={TOKEN}&modus=an&ziel=fremd"),
        format!("t={TOKEN}&modus=aus&ziel=aufgaben"),
    ] {
        assert_eq!(status(&post(&eingabe))?, 400);
    }
    assert_eq!(b.leseautomatik(), Ok(false));
    let antwort = post(&start);
    assert_eq!(status(&antwort)?, 303);
    assert!(text(&antwort).contains("Location: /aufgaben#echtweg\r\n"));
    assert_eq!(b.leseautomatik(), Ok(true));
    assert_eq!(status(&post(&start))?, 409);
    let wartet = get(&d, "/aufgaben", t);
    assert!(wartet.contains("Prüfung vorgemerkt"));
    assert!(!wartet.contains("id=\"tafel-echt-gateway\""));
    assert!(!wartet.contains("Mit YubiKey bestätigen"));
    let (nr, prozess) = some(d.schritt(t), "Leseauftrag")?;
    let lauf = get(&d, "/aufgaben", t);
    assert!(lauf.contains("Prüfung läuft"));
    assert!(!lauf.contains("id=\"tafel-echt-gateway\""));
    d.verfolge(nr, prozess, || donnerstag(6, 1).ok());
    assert_eq!(
        d.sperre().verlauf.front().map(|a| a.art),
        Some(Art::IbkrEchtAbgleich)
    );
    assert!(d.schritt(donnerstag(6, 2)?).is_none());
    let fehler = get(&d, "/aufgaben", donnerstag(6, 2)?);
    assert!(fehler.contains("id=\"tafel-echt-gateway\""));
    assert!(fehler.contains("value=\"ibkr_echt_abgleich\""));
    assert!(!b.daten().join("journal.txt").exists());
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn einzelabgleich_laesst_beide_zeitplaene_aus() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let b = Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let d = dienst(ort, true);
    let t = donnerstag(10, 0)?;
    let seite = get(&d, "/aufgaben", t);
    assert!(seite.contains("Echtkonto einmal abgleichen"));
    assert!(!seite.contains("Echtkonto prüfen und automatisch abgleichen"));
    let feld = format!("t={TOKEN}&art=ibkr_echt_abgleich&ziel=aufgaben");
    let post = |s: &str| {
        behandle(
            &d,
            &Attrappe::default(),
            &formular_post("/ausfuehren", s),
            t,
        )
    };
    assert_eq!(status(&post(&format!("{feld}&konto=U61723")))?, 400);
    assert_eq!(status(&post(&format!("{feld}&port=4002")))?, 400);
    assert_eq!(
        status(&post(&format!(
            "t={TOKEN}&art=ibkr_echt_abgleich&ziel=fremd"
        )))?,
        400
    );
    let antwort = post(&feld);
    assert_eq!(status(&antwort)?, 303);
    assert!(text(&antwort).contains("Location: /aufgaben#echtweg\r\n"));
    assert_eq!(status(&post(&feld))?, 409);
    assert_eq!(wartend(&d), vec![(Art::IbkrEchtAbgleich, Anlass::Hand)]);
    assert!(!d.sperre().zeitplan.an);
    assert_eq!(b.leseautomatik(), Ok(false));
    Ok(())
}

#[test]
fn fehlende_antwort_ist_kein_kontakt_und_unbekannte_kennung_keine_wiederholung()
-> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = eingeschaltet(ordner()?)?;
    let b = Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let d = dienst(ort, true);
    let jetzt = donnerstag(11, 0)?;
    b.belege_gatewaykontoart(donnerstag(10, 59)?, None)
        .map_err(|e| e.to_string())?;
    let seite = get(&d, "/aufgaben", jetzt);
    assert!(seite.contains("Kein bestätigter Kontakt"));
    assert!(!seite.contains("Kontakt bestätigt ·"));
    for (m, roh) in [(0, "STKMRGN"), (1, "STKNOPT"), (2, "MARGIN"), (3, "FREMD")] {
        let t = donnerstag(11, m)?;
        b.belege_gatewaykontoart(t, Some(roh))
            .map_err(|e| e.to_string())?;
        let seite = get(&d, "/aufgaben", t);
        assert!(seite.contains("IBKR Client Portal"));
        assert!(seite.contains("Kontokonfiguration"));
        assert!(seite.contains("IBKR-Support"));
        let details = get(&d, "/echt/einrichtung", t);
        assert!(details.contains("id=\"echt-kontoart-befund\""));
        assert!(details.contains(roh));
        assert!(!details.contains("U61723"));
        assert!(!seite.contains(roh) && !seite.contains("U61723"));
        assert!(!seite.contains("Kontoart erneut prüfen"));
        assert!(!seite.contains("Echtkonto prüfen und automatisch abgleichen"));
        assert!(!seite.contains("Mit YubiKey bestätigen"));
        assert!(seite.contains("href=\"#echt-kontoart\""));
        assert!(
            get(&d, "/teil/statuspanel?profil=echt", t)
                .contains("href=\"/aufgaben#echt-kontoart\"")
        );
    }
    let post = formular_post(
        "/echt/leseabgleich",
        &format!("t={TOKEN}&modus=an&ziel=aufgaben"),
    );
    assert_eq!(
        status(&behandle(
            &d,
            &Attrappe::default(),
            &post,
            donnerstag(11, 4)?
        ))?,
        409
    );
    assert_eq!(b.leseautomatik(), Ok(false));
    b.belege_gatewaykontoart(donnerstag(11, 5)?, Some("STKCASH"))
        .map_err(|e| e.to_string())?;
    let details = get(&d, "/echt/einrichtung", donnerstag(11, 5)?);
    assert!(details.contains("Wertpapierbereich als Cash eingestuft"));
    assert!(!details.contains("U61723"));
    let ok = get(&d, "/aufgaben", donnerstag(11, 5)?);
    assert!(ok.contains("Wertpapierbereich"));
    assert!(!ok.contains("id=\"echt-kontoart\""));
    assert!(ok.contains("Echtkonto prüfen und automatisch abgleichen"));
    assert!(wartend(&d).is_empty());
    Ok(())
}

#[test]
fn startkarte_respektiert_stopp_halt_und_unlesbare_nachweise() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    for sperre in ["stopp", "halt", "not-halt", "defekt", "zeit", "journal"] {
        let ort = eingeschaltet(ordner()?)?;
        let daten = ort.join("daten");
        let b = Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
        let d = dienst(ort, true);
        let t = donnerstag(6, 0)?;
        let post = |s: &str| {
            behandle(
                &d,
                &Attrappe::default(),
                &formular_post("/echt/leseabgleich", s),
                t,
            )
        };
        let start = format!("t={TOKEN}&modus=an&ziel=aufgaben");
        assert!(get(&d, "/aufgaben", t).contains("Echtkonto prüfen und automatisch abgleichen"));
        match sperre {
            "stopp" => {
                assert_eq!(status(&post(&start))?, 303);
                assert_eq!(status(&post(&format!("t={TOKEN}&modus=aus")))?, 303);
            }
            "halt" => depot_journal::bereichshalt::setzen(b.daten())?,
            "not-halt" => depot_journal::bereichshalt::nothalt(&daten)?,
            "defekt" => fs::write(b.daten().join("leseabgleich.txt"), "defekt")
                .map_err(|e| e.to_string())?,
            "zeit" => {
                b.belege_gatewaykontoart(donnerstag(6, 1)?, Some("CASH"))
                    .map_err(|e| e.to_string())?;
            }
            _ => fs::write(b.daten().join("journal.txt"), "defekt").map_err(|e| e.to_string())?,
        }
        let vorher = fs::read(b.daten().join("leseabgleich.txt")).ok();
        assert_eq!(status(&post(&start))?, 409, "{sperre}");
        assert_eq!(fs::read(b.daten().join("leseabgleich.txt")).ok(), vorher);
        assert!(
            !get(&d, "/aufgaben", t).contains("Echtkonto prüfen und automatisch abgleichen"),
            "{sperre}"
        );
        assert_ne!(b.leseautomatik(), Ok(true));
        assert!(wartend(&d).is_empty());
    }
    Ok(())
}

#[test]
fn zwei_startkarten_eroeffnen_nur_ein_lesefenster() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = eingeschaltet(ordner()?)?;
    let b = Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let d = dienst(ort, true);
    let t = donnerstag(6, 0)?;
    let klick = || {
        let p = formular_post(
            "/echt/leseabgleich",
            &format!("t={TOKEN}&modus=an&ziel=aufgaben"),
        );
        status(&behandle(&d, &Attrappe::default(), &p, t))
    };
    let mut codes = std::thread::scope(|s| -> Result<_, String> {
        let erster = s.spawn(klick);
        let zweiter = klick()?;
        Ok([erster.join().map_err(|_| "Klick")??, zweiter])
    })?;
    codes.sort_unstable();
    assert_eq!(codes, [303, 409]);
    assert_eq!(b.leseautomatik(), Ok(true));
    let (nr, p) = some(d.schritt(t), "Leseauftrag")?;
    d.verfolge(nr, p, || donnerstag(6, 1).ok());
    assert_eq!(
        d.sperre().verlauf.front().map(|a| a.art),
        Some(Art::IbkrEchtAbgleich)
    );
    assert!(d.schritt(donnerstag(6, 2)?).is_none());
    Ok(())
}

#[test]
fn betriebsstand_zeigt_keine_kontodaten_und_startet_keine_auftraege() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let d = dienst(ort.clone(), false);
    let t = donnerstag(11, 0)?;
    let abruf = || get(&d, "/aufgaben/betriebsstand.txt", t);
    let html = get(&d, "/aufgaben", t);
    assert_eq!(
        html.matches("download=\"DepotSchlopf-Betriebsstand.txt\"")
            .count(),
        1
    );
    let leer = abruf();
    assert!(leer.contains("Kein Echtkonto zugeordnet"));
    assert!(leer.contains("Kein Echtabgleich im verfügbaren Verlauf"));
    assert!(leer.contains("Produktiver Lauf nicht belegt"));
    assert!(leer.contains("Keine Papierprobe im verfügbaren Verlauf"));
    let daten = ort.join("daten");
    let b = Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
    b.belege_gatewaykontoart(t, Some("CASH"))
        .map_err(|e| e.to_string())?;
    let lokal = daten.join("lokale-ki");
    fs::create_dir_all(&lokal).map_err(|e| e.to_string())?;
    fs::write(
        lokal.join("durchsatz.txt"),
        format!("{} 7 9 501\n", t.sekunden()),
    )
    .map_err(|e| e.to_string())?;
    fs::write(lokal.join("letzter-ausgang.txt"), "U61723 interneNachricht")
        .map_err(|e| e.to_string())?;
    let text = abruf();
    for wort in [
        "text/plain",
        "no-store",
        "Cash bestätigt",
        "Technische Abnahme dieser Version · offen",
        "Persönliche Freigabe",
        "Ollama",
        "7 Belege ausgewertet",
        "Neuro2026",
    ] {
        assert!(text.contains(wort), "{wort}");
    }
    for wort in ["U61723", "interneNachricht", TOKEN, "<form"] {
        assert!(!text.contains(wort));
    }
    assert!(d.sperre().laufend.is_none());
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!b.daten().join("journal.txt").exists());
    Ok(())
}

#[test]
fn betriebsstand_ordner_und_lauf_muessen_zusammenpassen() -> Result<(), String> {
    let ort = ordner()?;
    let d = dienst(ort.clone(), false);
    let t = donnerstag(11, 0)?;
    let ordner = ort.join("daten/protokolle");
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let id = format!("{}-7", t.sekunden());
    let pfad = ordner.join(format!("{id}.log"));
    let log = format!(
        "[{t}] Lauf {id} · Echtgeld abgleichen · Version {}\n[{t}] [IBKR-Echt] EUNL-Kontrakt · bestätigt · IE00B4L5Y983 · EUR · IBIS · conId 456 · Keine Handelsfreigabe.\n[{t}] [IBKR-Echt] Fehler · {TOKEN}",
        "b".repeat(40)
    );
    fs::write(&pfad, log).map_err(|e| e.to_string())?;
    d.sperre().verlauf.push_front(Auftrag {
        nr: 7,
        kennung: id,
        art: Art::IbkrEchtAbgleich,
        anlass: Anlass::Hand,
        start: t,
        ende: Some(t),
        erfolg: Some(false),
        protokoll: Vec::new(),
        hinweis: None,
        frueher: Frueher::Nein,
        update_pause: None,
        kursbeleg: None,
    });
    let abruf = || get(&d, "/aufgaben/betriebsstand.txt", t);
    let text = abruf();
    assert!(text.contains("IBIS bestätigt"));
    assert!(text.contains("Laufergebnis · fehlgeschlagen"));
    assert!(text.contains("Kein Laufnachweis für die aktuelle Dienstversion"));
    assert!(!text.contains(TOKEN));
    fs::remove_file(pfad).map_err(|e| e.to_string())?;
    assert!(abruf().contains("Laufprotokoll fehlt"));
    Ok(())
}

#[test]
fn betriebsstand_trennt_papierplan_und_kontobestaetigung() -> Result<(), String> {
    let ort = ordner()?;
    let d = dienst(ort.clone(), false);
    let t = donnerstag(11, 0)?;
    let abruf = || get(&d, "/aufgaben/betriebsstand.txt", t);
    let daten = ort.join("daten");
    let pfad = daten.join("ibkr-papier/DU12345");
    fs::create_dir_all(&pfad).map_err(|e| e.to_string())?;
    fs::write(daten.join("ibkr-papierkonto.txt"), "DU12345").map_err(|e| e.to_string())?;
    assert!(abruf().contains("Papierabgleichsplan aus"));
    fs::write(pfad.join("abgleich-zeitplan.txt"), "an;18:00\n").map_err(|e| e.to_string())?;
    let text = abruf();
    assert!(text.contains("Papierkontobestätigung fehlt"));
    assert!(!text.contains("DU12345"));
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!pfad.join("journal.txt").exists());
    Ok(())
}

#[test]
fn generalprobe_bei_einrichtung_ist_lokal_und_ohne_auftrag() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let d = dienst(ort.clone(), false);
    let t = donnerstag(11, 0)?;
    let abruf = || get(&d, "/echt/einrichtung", t);
    assert!(abruf().contains("Kein Echtkonto zugeordnet"));
    let b = Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    b.belege_gatewaykontoart(t, Some("CASH"))
        .map_err(|e| e.to_string())?;
    for _ in 0..2 {
        let html = abruf();
        let probe = html
            .split_once("id=\"generalprobe\"")
            .and_then(|(_, h)| h.split_once("</details>"))
            .ok_or("Keine Generalprobe")?
            .0;
        for text in [
            "Cash bestätigt",
            "Offen · Echtjournal abgeschlossen",
            "Kein Echtabgleich im verfügbaren Verlauf",
            "Papierkonto",
            "Persönliche Freigabe",
            "Technische v2-Abnahme",
        ] {
            assert!(probe.contains(text), "{text}");
        }
        for text in ["U61723", TOKEN, "<form", "<button", "/ausfuehren"] {
            assert!(!probe.contains(text));
        }
    }
    assert!(d.sperre().laufend.is_none());
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!b.daten().join("journal.txt").exists());
    Ok(())
}

#[test]
fn handelsgruende_ueberstehen_dienstneustart() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let t = donnerstag(11, 0)?;
    let sek = t.sekunden();
    let id = format!("{sek}-7");
    for (ausgang, grund, erwartet) in [
        (
            "ok",
            "EUNL halten. Kein Auftrag erforderlich. Auftragsfenster ausgeschöpft.",
            "Halten · Auftragsfenster ausgeschöpft.",
        ),
        (
            "fehler",
            "Verlustgrenze erreicht. Echtgeld angehalten.",
            "Halt · Verlustgrenze erreicht",
        ),
    ] {
        let ort = ordner()?;
        let daten = ort.join("daten");
        Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
        let protokolle = daten.join("protokolle");
        fs::create_dir_all(&protokolle).map_err(|e| e.to_string())?;
        let lauf = format!("{id};ibkr_echthandel;zeitplan;{sek}");
        fs::write(
            daten.join("dienst_verlauf.txt"),
            format!("verlauf-v1;start;{lauf}\nverlauf-v1;ende;{lauf};{sek};{ausgang}\n"),
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            protokolle.join(format!("{id}.log")),
            format!("[{t}] [IBKR-Echt] {grund}\n"),
        )
        .map_err(|e| e.to_string())?;
        let d = dienst(ort, false);
        let html = get(&d, "/echt/depot", t);
        assert!(html.contains(erwartet), "{erwartet}");
        assert!(html.contains("id=\"echt-handelspruefungen\""));
        if ausgang == "ok" {
            assert!(html.contains("EUNL halten · kein Auftrag erforderlich"));
        }
        assert!(d.sperre().warteschlange.is_empty());
    }
    Ok(())
}

#[derive(Default)]
struct Schluesselprobe {
    lesungen: AtomicU32,
    unbekannt: bool,
    tiingo_fehlt: bool,
}

impl Umwelt for Schluesselprobe {
    fn schluessel(&self, wer: Wer) -> Hinterlegt {
        if wer == Wer::Kursquelle {
            self.lesungen.fetch_add(1, Ordering::SeqCst);
            if self.unbekannt {
                return Hinterlegt::Unbekannt;
            }
        }
        if wer == Wer::KursquelleUs && self.tiingo_fehlt {
            return Hinterlegt::Nein;
        }
        Hinterlegt::Ja
    }

    fn schluessel_ablegen(&self, _: Wer, _: &str) -> Result<(), String> {
        Err("Nur Anzeige".into())
    }

    fn autostart(&self, _: &Path) -> autostart::Stand {
        autostart::Stand::Aus
    }

    fn autostart_setzen(&self, _: &Path, _: bool) -> Result<(), String> {
        Err("Nur Anzeige".into())
    }
}

fn anzeigefeld(d: &Dienst, u: &dyn Umwelt, ziel: &str, sekunde: i64) -> Result<String, String> {
    let zeit = donnerstag(11, 0)?
        .sekunden()
        .checked_add(sekunde)
        .ok_or("Zeit")?;
    let t = Zeitpunkt::aus_sekunden(zeit).ok_or("Sekunde")?;
    let antwort = behandle(d, u, &anfrage("GET", ziel, &[("Host", HOST)], ""), t);
    assert_eq!(status(&antwort)?, 200);
    Ok(text(&antwort))
}

fn version(d: &Dienst, u: &dyn Umwelt, sekunde: i64) -> Result<String, String> {
    let takt = anzeigefeld(d, u, "/teil/takt", sekunde)?;
    let (_, rest) = takt.split_once("data-version=\"").ok_or("Version fehlt")?;
    Ok(rest.split_once('"').ok_or("Versionsende")?.0.to_owned())
}

#[test]
fn offener_hinweis_bleibt_eine_minute_ruhig_und_wird_weiter_geprueft() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let mut u = Schluesselprobe {
        unbekannt: true,
        ..Schluesselprobe::default()
    };
    let hinweis = "Alpha Vantage · Prüfe den Schlüsselstatus";
    assert!(anzeigefeld(&d, &u, "/teil/gemeinsam", 0)?.contains(hinweis));
    let mut vorher = version(&d, &u, 0)?;
    let mut wechsel = 0_u32;
    let start = u.lesungen.load(Ordering::SeqCst);
    for sekunde in 1..=60 {
        let jetzt = version(&d, &u, sekunde)?;
        assert_eq!(version(&d, &u, sekunde)?, jetzt);
        if jetzt != vorher {
            wechsel = wechsel.saturating_add(1);
            assert!(anzeigefeld(&d, &u, "/teil/gemeinsam", sekunde)?.contains(hinweis));
            vorher = jetzt;
        }
    }
    let proben = u.lesungen.load(Ordering::SeqCst).saturating_sub(start);
    println!("Offener Hinweis · 60 s · {wechsel} Versionswechsel · {proben} Schlüsselprüfungen");
    assert_eq!(wechsel, 1, "nur die Minutengrenze darf die Version ändern");
    assert_eq!(
        proben, 12,
        "auch bei zwei Lesern nur eine Probe je fünf Sekunden"
    );

    // Die Umwelt kann sich ohne geänderten Datei- oder Journalstand erholen.
    u.unbekannt = false;
    assert_eq!(version(&d, &u, 64)?, vorher);
    let neu = version(&d, &u, 65)?;
    assert_ne!(neu, vorher);
    assert_eq!(
        neu.rsplit_once('-').map(|v| v.0),
        vorher.rsplit_once('-').map(|v| v.0)
    );
    for ziel in [
        "/teil/gemeinsam",
        "/teil/front",
        "/teil/aufgabenliste",
        "/teil/aufgaben",
    ] {
        let bild = anzeigefeld(&d, &u, ziel, 65)?;
        assert!(
            !bild.contains(hinweis) && !bild.contains("Einzelne Aufgaben nicht lesbar"),
            "{ziel}"
        );
        assert!(bild.contains("papierkonto"), "{ziel}");
    }
    let fertig = u.lesungen.load(Ordering::SeqCst);
    assert_eq!(version(&d, &u, 70)?, neu);
    assert_eq!(u.lesungen.load(Ordering::SeqCst), fertig);
    Ok(())
}

#[test]
fn anderer_schluessel_wechselt_bei_gleichem_hinweis() -> Result<(), String> {
    let d = dienst(ordner()?, false);
    let mut u = Schluesselprobe {
        unbekannt: true,
        ..Schluesselprobe::default()
    };
    let liste = |u: &Schluesselprobe, t| anzeigefeld(&d, u, "/teil/aufgabenliste", t);
    let ziel = "href=\"/aufgaben#tiingo\"";
    assert!(!liste(&u, 0)?.contains(ziel));
    let alt = version(&d, &u, 0)?;
    u.tiingo_fehlt = true;
    assert_ne!(version(&d, &u, 5)?, alt);
    let neu = liste(&u, 5)?;
    assert!(neu.contains(ziel) && neu.contains("Alpha Vantage · Prüfe den Schlüsselstatus"));
    u.tiingo_fehlt = false;
    assert!(!liste(&u, 10)?.contains(ziel));
    Ok(())
}

#[test]
fn echtfehler_trotz_gleicher_schluessel_erneut_pruefen() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let daten = ort.join("daten");
    let konto = Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
    // Derselbe Gatewaybeleg liegt zuerst in der Zukunft. Seine Datei bleibt unverändert.
    let zeit = donnerstag(11, 0)?.sekunden().checked_add(8).ok_or("Zeit")?;
    konto
        .belege_gatewayidentitaet(
            4001,
            &["U61723".into()],
            Zeitpunkt::aus_sekunden(zeit).ok_or("Zeit")?,
        )
        .map_err(|e| e.to_string())?;
    let d = dienst(ort, false);
    let u = Schluesselprobe {
        unbekannt: true,
        ..Schluesselprobe::default()
    };
    let hinweis = "Echtgeld · Prüfe Kontostand, Uhrzeit und Nachweise";
    let liste = |t| anzeigefeld(&d, &u, "/teil/aufgabenliste", t);
    assert!(liste(0)?.contains(hinweis));
    let alt = version(&d, &u, 0)?;
    assert_eq!(version(&d, &u, 5)?, alt);
    assert!(liste(5)?.contains(hinweis));
    // Auch ein einzelner Teilabruf ohne vorherigen Takt muss den neuen Stand liefern.
    assert!(!anzeigefeld(&d, &u, "/teil/echtstand", 10)?.contains("Nachweise nicht sicher lesbar"));
    assert_ne!(version(&d, &u, 10)?, alt);
    let neu = liste(10)?;
    assert!(!neu.contains(hinweis) && neu.contains("Alpha Vantage · Prüfe den Schlüsselstatus"));
    Ok(())
}

#[test]
fn direkte_uebersicht_prueft_faelligen_hinweis_ohne_takt() -> Result<(), String> {
    let hinweis = "Alpha Vantage · Prüfe den Schlüsselstatus";
    for ziel in ["/teil/gemeinsam", "/?startseite=klassisch"] {
        let d = dienst(ordner()?, false);
        let mut u = Schluesselprobe {
            unbekannt: true,
            ..Schluesselprobe::default()
        };
        assert!(anzeigefeld(&d, &u, ziel, 0)?.contains(hinweis), "{ziel}");
        let vorher = u.lesungen.load(Ordering::SeqCst);
        u.unbekannt = false;
        assert!(anzeigefeld(&d, &u, ziel, 4)?.contains(hinweis), "{ziel}");
        assert_eq!(u.lesungen.load(Ordering::SeqCst), vorher, "{ziel}");
        let neu = anzeigefeld(&d, &u, ziel, 5)?;
        assert!(
            !neu.contains(hinweis) && neu.contains("papierkonto"),
            "{ziel}"
        );
        assert_eq!(u.lesungen.load(Ordering::SeqCst), vorher + 1, "{ziel}");
        assert!(!anzeigefeld(&d, &u, ziel, 5)?.contains(hinweis), "{ziel}");
        assert_eq!(u.lesungen.load(Ordering::SeqCst), vorher + 1, "{ziel}");
    }
    Ok(())
}

#[test]
fn direkter_echtabruf_prueft_fehler_auch_ohne_aufgabenbild() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let konto =
        Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    // Nur die Uhr ändert sich. Weder ein Takt noch die Aufgabenliste gehen voraus.
    let zeit = donnerstag(11, 0)?.sekunden().checked_add(3).ok_or("Zeit")?;
    konto
        .belege_gatewayidentitaet(
            4001,
            &["U61723".into()],
            Zeitpunkt::aus_sekunden(zeit).ok_or("Zeit")?,
        )
        .map_err(|e| e.to_string())?;
    let d = dienst(ort, false);
    let u = Schluesselprobe::default();
    let echt = |t| anzeigefeld(&d, &u, "/teil/echtstand", t);
    let fehler = "Nachweise nicht sicher lesbar";
    assert!(echt(0)?.contains(fehler));
    assert!(echt(4)?.contains(fehler));
    let vorher = u.lesungen.load(Ordering::SeqCst);
    assert!(!echt(5)?.contains(fehler));
    assert!(!echt(5)?.contains(fehler));
    assert_eq!(u.lesungen.load(Ordering::SeqCst), vorher + 1);
    assert!(
        !anzeigefeld(&d, &u, "/teil/aufgabenliste", 5)?
            .contains("Echtgeld · Prüfe Kontostand, Uhrzeit und Nachweise")
    );
    Ok(())
}

#[test]
fn anhaltender_echtfehler_zaehlt_den_ersten_aufgabenaufbau_nicht_als_wechsel() -> Result<(), String>
{
    use depot_journal::bereich::{Bereich, Echt};
    let ort = ordner()?;
    let konto =
        Bereich::<Echt>::einrichten(&ort.join("daten"), "U61723").map_err(|e| e.to_string())?;
    let zeit = donnerstag(11, 0)?
        .sekunden()
        .checked_add(68)
        .ok_or("Zeit")?;
    konto
        .belege_gatewayidentitaet(
            4001,
            &["U61723".into()],
            Zeitpunkt::aus_sekunden(zeit).ok_or("Zeit")?,
        )
        .map_err(|e| e.to_string())?;
    let d = dienst(ort, false);
    let u = Schluesselprobe::default();
    let echt = |t| anzeigefeld(&d, &u, "/teil/echtstand", t);
    let fehler = "Nachweise nicht sicher lesbar";
    assert!(echt(0)?.contains(fehler));
    let alt = version(&d, &u, 0)?;
    assert_eq!(version(&d, &u, 5)?, alt);
    let minute = version(&d, &u, 60)?;
    assert_ne!(minute, alt);
    assert!(echt(60)?.contains(fehler));
    assert_eq!(version(&d, &u, 65)?, minute);
    assert!(echt(65)?.contains(fehler));
    assert_ne!(version(&d, &u, 70)?, minute);
    assert!(!echt(70)?.contains(fehler));
    Ok(())
}

#[test]
fn uebersicht_liefert_lage_nach_freigabe_ohne_journalaenderung() -> Result<(), String> {
    use depot_journal::Journal;
    use depot_kern::{Cent, Topf, TopfId};
    let ort = ordner()?;
    let pfad = ort.join("daten/journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    journal.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    drop(journal);
    let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
    let sperre = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let d = dienst(ort, false);
    let u = Schluesselprobe::default();
    let uebersicht = |t| anzeigefeld(&d, &u, "/teil/gemeinsam", t);
    assert!(!uebersicht(0)?.contains("papier-bargeld"));
    drop(sperre);
    assert!(uebersicht(5)?.contains("papier-bargeld"));
    assert_eq!(vorher, fs::read(&pfad).map_err(|e| e.to_string())?);
    Ok(())
}
