//! Klassifikation an der Prozessgrenze. Ein gemischter Fehler wird nie zum Netz-Retry.
use depot_kern::kursbefund::Befund;
use depot_sammler::{Bericht, Ergebnis, SammelFehler, netz::Ausfall};

pub(super) fn sammelfehler(fehler: &SammelFehler) -> Befund {
    match fehler {
        SammelFehler::Journal(_) => Befund::Journal,
        SammelFehler::Ablage(_) => Befund::Ablage,
        SammelFehler::Uhr => Befund::Uhr,
        SammelFehler::Kurse(_) => Befund::Antwort,
    }
}

fn http(text: &str) -> Option<u16> {
    let s = text.strip_prefix("Abruf: ").unwrap_or(text);
    s.strip_prefix("http status: ")
        .or_else(|| s.strip_prefix("HTTP status: "))
        .or_else(|| s.strip_prefix("Status "))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
        .filter(|n| (400..=599).contains(n))
}

pub(super) fn aus_bericht(b: &Bericht) -> Befund {
    if b.sicherheitsabbruch {
        return Befund::Sicherheitsabbruch;
    }
    if b.verwendbar() {
        return Befund::Verwendbar;
    }
    if b.nur_verbindungsfehler()
        && let Some(a) = &b.verbindung
    {
        if matches!(a, Ausfall::FristVorbei { .. }) {
            return Befund::Frist;
        }
        return http(a.fehler()).map_or(Befund::Netz, Befund::Http);
    }
    let fehler = b
        .werte
        .iter()
        .filter_map(|(_, e)| match e {
            Ergebnis::Fehler(t) | Ergebnis::Uebersprungen(t) => Some(t),
            _ => None,
        })
        .chain(b.abbruch.iter());
    for text in fehler {
        if let Some(code @ 400..=499) = http(text) {
            return Befund::Http(code);
        }
        let t = text.to_lowercase();
        if t.contains("kontingent") || t.contains("tageslimit") || t.contains("rate limit") {
            return Befund::Kontingent;
        }
    }
    if b.abbruch.is_some()
        || b.werte
            .iter()
            .any(|(_, e)| matches!(e, Ergebnis::Fehler(_)))
    {
        return Befund::Antwort;
    }
    if b.werte
        .iter()
        .any(|(_, e)| matches!(e, Ergebnis::Uebersprungen(_)))
    {
        return Befund::Zugang;
    }
    if b.pruefung.iter().any(|f| {
        matches!(
            f,
            depot_regelwerk::DatenFehler::KursFehlt(_)
                | depot_regelwerk::DatenFehler::KeinVergleichskurs(_)
                | depot_regelwerk::DatenFehler::KursNichtVomBezugstag { .. }
        )
    }) {
        return Befund::Pflichtkurs;
    }
    Befund::Pruefung
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teilantwort_und_harte_fehler_haben_vorrang() -> Result<(), String> {
        let mut b = Bericht {
            verbindung: Some(Ausfall::KeineVersucheMehr {
                versuche: 4,
                fehler: "http status: 503".into(),
            }),
            ..Bericht::default()
        };
        assert_eq!(aus_bericht(&b), Befund::Http(503));
        let wert = depot_sammler::beobachtungsliste()?.pop().ok_or("Wert")?;
        b.werte
            .push((wert, Ergebnis::Fehler("Abruf: http status: 429".into())));
        assert_eq!(aus_bericht(&b), Befund::Http(429));
        assert_eq!(aus_bericht(&b).exitcode(), 1);
        b.sicherheitsabbruch = true;
        assert_eq!(aus_bericht(&b), Befund::Sicherheitsabbruch);
        Ok(())
    }
}
