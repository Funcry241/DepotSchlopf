//! Ein Messbericht enthält je Modell einen Kalt- und einen Warmlauf.
use std::fmt::Write as _;

fn messung(text: &str) -> Option<(u64, u64)> {
    let (probe, zeit) = text.split_once(" gültig, Ø ")?;
    let (gueltig, gesamt) = probe.split_once('/')?;
    let n = gesamt.parse::<u64>().ok()?;
    let ms = zeit.split_once(" ms/Beleg")?.0.parse::<u64>().ok()?;
    (n > 0 && gueltig.parse::<u64>().ok()? <= n).then_some((n, ms))
}

pub(super) fn grafik(text: &str) -> String {
    let werte = |name| {
        let abschnitt = text.split_once(name)?.1.split(" · ").next()?;
        let mut teile = abschnitt.split(", warm ");
        Some([
            teile.next().and_then(messung),
            teile.next().and_then(messung),
        ])
    };
    let [vier_kalt, vier_warm] = werte("Qwen 4 kalt ").unwrap_or_default();
    let [gross_kalt, gross_warm] = werte("Qwen 3.6 kalt ").unwrap_or_default();
    let laeufe = [vier_kalt, vier_warm, gross_kalt, gross_warm];
    let anzahl = laeufe.iter().flatten().count();
    let [
        Some((n, kalt)),
        Some((m, warm)),
        Some((o, alt)),
        Some((p, folge)),
    ] = laeufe
    else {
        return format!("<p>Zu wenig Läufe · {anzahl} von 4 Messwerten verfügbar.</p>");
    };
    if n != m || n != o || n != p {
        return "<p>Einzelmessungen · Unterschiedliche Stichprobenumfänge. Kein direkter Vergleich.</p>"
            .into();
    }
    let max = kalt.max(warm).max(alt).max(folge).max(1);
    let mut html = format!(
        r#"<figure><figcaption>Je Modell ein Kalt- und ein Warmlauf · Einzelmessung mit je {n} Belegen · Zeit pro Beleg in Millisekunden. Kürzer ist schneller.</figcaption><svg viewBox="0 0 480 148" width="100%" role="img" aria-label="Kaltstart und Folgelauf im Vergleich" fill="currentColor" font-size="14">"#
    );
    for (titel, y, ms, farbe) in [
        ("Kalt · Qwen 4", 20, kalt, "#9acdb5"),
        ("Kalt · Qwen 3.6", 51, alt, "#b2bec6"),
        ("Warm · Qwen 4", 95, warm, "#9acdb5"),
        ("Warm · Qwen 3.6", 126, folge, "#b2bec6"),
    ] {
        let breite = u128::from(ms)
            .saturating_mul(225)
            .checked_div(u128::from(max))
            .unwrap_or_default();
        let _ = write!(
            html,
            r#"<g transform="translate(0 {y})"><text>{titel}</text><rect x="134" y="-11" width="{breite}" height="12" fill="{farbe}"/><text x="475" text-anchor="end">{ms} ms</text></g>"#
        );
    }
    html.push_str("</svg></figure>");
    html
}

#[test]
fn nur_vollstaendige_vergleiche_zeichnen() {
    assert!(grafik("").contains("0 von 4"));
    let kalt = "Qwen 4 kalt 20/20 gültig, Ø 2848 ms/Beleg";
    assert!(grafik(kalt).contains("1 von 4"));
    let alle = format!(
        "{kalt}, warm 20/20 gültig, Ø 449 ms/Beleg · Qwen 3.6 kalt 20/20 gültig, Ø 1990 ms/Beleg, warm 20/20 gültig, Ø 1152 ms/Beleg"
    );
    assert!(grafik(&alle).contains("Je Modell ein Kalt- und ein Warmlauf · Einzelmessung"));
    assert_eq!(grafik(&alle).matches("<rect ").count(), 4);
    assert!(!grafik(&alle.replacen("20/20", "9/10", 1)).contains("<svg"));
}
