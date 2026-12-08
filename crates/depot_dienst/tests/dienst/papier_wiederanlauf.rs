use super::*;
use depot_journal::Journal;
use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_abruf::{EXIT_WIEDERANLAUF_GATEWAY, vermerken};
use depot_journal::papierabgleich::{Papierabgleich, dienststart, wiederanlauf_abdruck};
use depot_kern::{Cent, ibkr_papier::ABGLEICH_OK};

const KONTO: &str = "DU123456";

fn vorbereiten(gateway_fehlt: bool) -> Result<(Arc<Dienst>, Bereich<Papier>, PathBuf), String> {
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    Bereich::<Papier>::einrichten(&daten, KONTO).map_err(|e| e.to_string())?;
    let papier = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
    dienststart(&daten, &"1".repeat(64))?;
    let ordner = daten.join("ibkr-papier").join(KONTO);
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    Journal::oeffnen(&pfad)
        .and_then(|mut j| j.eroeffne_ibkr_papier(KONTO, Cent(100_000)))
        .map_err(|e| format!("{e:?}"))?;
    fs::write(ordner.join("abgleich-zeitplan.txt"), "an;18:00\n").map_err(|e| e.to_string())?;
    let starter: Starter = Box::new(move |_, _| {
        let code = if gateway_fehlt {
            EXIT_WIEDERANLAUF_GATEWAY
        } else {
            0
        };
        #[cfg(windows)]
        {
            let mut c = Command::new("cmd");
            c.args(["/C", &format!("exit /b {code} & rem")]);
            c
        }
        #[cfg(not(windows))]
        {
            let mut c = Command::new("sh");
            c.args(["-c", &format!("exit {code}")]);
            c
        }
    });
    let d = Arc::new(Dienst::neu(
        wurzel,
        TOKEN.into(),
        starter,
        leeres_lagebild(),
    ));
    {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        z.zeitplan.termine = (23, 0);
        z.zeitplan.kurse = (23, 1);
        z.zeitplan.papier_danach = false;
    }
    Ok((d, papier, pfad))
}

fn fuehre_aus(
    d: &Arc<Dienst>,
    start: Zeitpunkt,
    ende: fn() -> Option<Zeitpunkt>,
    anlass: Anlass,
) -> Result<(), String> {
    let (nr, prozess) = some(d.schritt(start), "Abgleichauftrag")?;
    assert!(
        d.sperre()
            .laufend
            .as_ref()
            .is_some_and(|a| { a.nr == nr && a.art == Art::IbkrAbgleich && a.anlass == anlass })
    );
    assert!(d.schritt(start).is_none());
    d.verfolge(nr, prozess, ende);
    Ok(())
}

fn belege_erfolg(papier: &Bereich<Papier>, pfad: &Path, tag: Datum) -> Result<(), String> {
    let mut journal = Journal::oeffnen(pfad).map_err(|e| format!("{e:?}"))?;
    let abdruck = wiederanlauf_abdruck(papier)?;
    let mut abgleich = Papierabgleich::beginne_wiederanlauf(papier, &mut journal, tag, &abdruck)?;
    abgleich
        .journal()
        .beobachte(tag, ABGLEICH_OK)
        .map_err(|e| format!("{e:?}"))?;
    abgleich.abschliessen()
}

#[test]
fn dienststart_abgleich_wartet_nach_gateway_fehler_bis_zum_neuen_papierabruf() -> Result<(), String>
{
    let (d, _, pfad) = vorbereiten(true)?;
    let abruf = |m| {
        vermerken(&d.wurzel, KONTO, Some((donnerstag(8, m)?, Cent(100_000))))
            .map_err(|e| e.to_string())
    };
    abruf(58)?;
    let alt = fs::read(&pfad).map_err(|e| e.to_string())?;
    fuehre_aus(
        &d,
        donnerstag(9, 0)?,
        || donnerstag(9, 0).ok(),
        Anlass::Dienststart,
    )?;
    assert_eq!(fs::read(&pfad).map_err(|e| e.to_string())?, alt);
    assert!(get(&d, "/papier/teil/kopf", donnerstag(9, 1)?).contains("Gateway-Anmeldung nötig"));
    assert!(d.schritt(donnerstag(9, 1)?).is_none());
    vermerken(&d.wurzel, KONTO, Some((donnerstag(9, 2)?, Cent(100_000))))
        .map_err(|e| e.to_string())?;
    fuehre_aus(
        &d,
        donnerstag(9, 2)?,
        || donnerstag(9, 2).ok(),
        Anlass::Dienststart,
    )?;
    assert!(d.schritt(donnerstag(9, 3)?).is_none());
    fuehre_aus(
        &d,
        donnerstag(18, 0)?,
        || donnerstag(18, 0).ok(),
        Anlass::Dienststart,
    )?;
    assert!(d.schritt(donnerstag(18, 1)?).is_none());
    Ok(())
}

#[test]
fn dienststart_abgleich_ist_einmalig_und_laesst_abendtermin_faellig() -> Result<(), String> {
    let (d, papier, pfad) = vorbereiten(false)?;
    let t = donnerstag(9, 0)?;
    fuehre_aus(&d, t, || donnerstag(9, 0).ok(), Anlass::Dienststart)?;
    belege_erfolg(&papier, &pfad, some(t.frankfurt_tag(), "Papiertag")?)?;
    assert!(d.schritt(donnerstag(9, 1)?).is_none());
    assert!(!get(&d, "/papier/teil/kopf", donnerstag(9, 1)?).contains("Papierabgleich nötig"));
    fuehre_aus(
        &d,
        donnerstag(18, 0)?,
        || donnerstag(18, 0).ok(),
        Anlass::Zeitplan,
    )?;
    assert!(d.schritt(donnerstag(18, 1)?).is_none());
    dienststart(papier.daten(), &"2".repeat(64))?;
    fuehre_aus(
        &d,
        donnerstag(18, 2)?,
        || donnerstag(18, 2).ok(),
        Anlass::Dienststart,
    )?;
    assert!(d.schritt(donnerstag(18, 3)?).is_none());
    Ok(())
}

#[test]
fn dienststart_abgleich_respektiert_handbetrieb_und_halt() -> Result<(), String> {
    let (d, papier, _) = vorbereiten(false)?;
    d.sperre().zeitplan.an = false;
    assert!(d.schritt(donnerstag(9, 0)?).is_none());
    depot_journal::bereichshalt::setzen(papier.daten())?;
    d.sperre().zeitplan.an = true;
    assert!(d.schritt(donnerstag(9, 1)?).is_none());
    Ok(())
}
