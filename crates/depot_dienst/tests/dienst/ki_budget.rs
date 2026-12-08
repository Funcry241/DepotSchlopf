use super::*;

const SEITE: &str = "/echt/ki-budget";
const ANFRAGE: &str = "/echt/ki-budget/anfrage";
const ANTWORT: &str = "/echt/ki-budget/antwort";
const LOKALER_HOST: &str = "localhost:47410";
const LOKALE_HERKUNFT: &str = "http://localhost:47410";

#[test]
fn budgetfreigabe_ist_an_localhost_und_bestaetigung_gebunden() -> Result<(), String> {
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    depot_journal::bereich::Bereich::<depot_journal::bereich::Echt>::einrichten(
        &daten,
        "U12345678",
    )
    .map_err(|e| e.to_string())?;
    let d = dienst(wurzel, true);
    let zeit = donnerstag(12, 0)?;
    let u = Attrappe::default();
    let seite = behandle(&d, &u, &anfrage("GET", SEITE, &[("Host", HOST)], ""), zeit);
    assert_eq!(status(&seite)?, 303);
    assert!(text(&seite).contains("Location: http://localhost:47410/echt/ki-budget\r\n"));

    let post = |pfad, herkunft, rumpf| {
        behandle(
            &d,
            &u,
            &anfrage(
                "POST",
                pfad,
                &[
                    ("Host", LOKALER_HOST),
                    ("Origin", herkunft),
                    ("Content-Type", "application/x-www-form-urlencoded"),
                ],
                rumpf,
            ),
            zeit,
        )
    };
    let verteilung =
        format!("t={TOKEN}&dachs-papier=1200&dachs-echt=800&maus-papier=1500&maus-echt=500");
    assert_eq!(status(&post(ANFRAGE, HERKUNFT, &verteilung))?, 403);
    assert_eq!(status(&post(ANFRAGE, LOKALE_HERKUNFT, "t=ungueltig"))?, 403);
    assert!(status(&post(ANFRAGE, LOKALE_HERKUNFT, &verteilung))? >= 400);
    assert!(status(&post(ANTWORT, LOKALE_HERKUNFT, &verteilung))? >= 400);
    assert!(!daten.join("echt/ki-budget-freigabe.txt").exists());
    Ok(())
}
