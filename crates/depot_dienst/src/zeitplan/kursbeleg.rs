//! Ein typisierter Kursbefund und die damalige Entscheidung des Zeitplans.
use super::{Abruf, AbrufAusgang};
use depot_kern::{
    Zeitpunkt,
    kursbefund::{Befund, KENNUNG},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kursbeleg {
    pub befund: Befund,
    versuch: u8,
    folge: Folge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Folge {
    Fertig,
    Endgueltig,
    Versuche,
    Frist,
    Manuell,
    Zeitplan,
    Termin(Zeitpunkt),
}

impl Folge {
    fn text(self) -> String {
        match self {
            Self::Fertig => "erledigt",
            Self::Endgueltig => "kein Folgeabruf · endgültiger Fehler",
            Self::Versuche => "kein Folgeabruf · Versuchsgrenze",
            Self::Frist => "kein Folgeabruf · Frist",
            Self::Manuell => "manueller Abruf",
            Self::Zeitplan => "Zeitplan angehalten",
            Self::Termin(t) => {
                return format!(
                    "Folgeabruf frühestens {t} UTC nach erneuter Sperr- und Kontingentprüfung"
                );
            }
        }
        .into()
    }
    fn lies(s: &str) -> Option<Self> {
        if let Some(t) = s.strip_prefix('@') {
            return Zeitpunkt::aus_sekunden(t.parse().ok()?).map(Self::Termin);
        }
        [
            Self::Fertig,
            Self::Endgueltig,
            Self::Versuche,
            Self::Frist,
            Self::Manuell,
            Self::Zeitplan,
        ]
        .into_iter()
        .find(|f| f.text() == s)
    }
}

impl Kursbeleg {
    pub(crate) fn neu(
        befund: Befund,
        abruf: Option<Abruf>,
        schluss: Option<Zeitpunkt>,
        ende: Option<Zeitpunkt>,
        gestoppt: bool,
    ) -> Self {
        let folge = match abruf {
            _ if gestoppt => Folge::Zeitplan,
            None => Folge::Manuell,
            Some(a) if a.ausgang == AbrufAusgang::Ok => Folge::Fertig,
            Some(a) if a.ausgang == AbrufAusgang::Fehler => Folge::Endgueltig,
            Some(a)
                if a.versuche >= 3
                    || a.ausgang == AbrufAusgang::Abgebrochen && a.abbruch_wiederholt =>
            {
                Folge::Versuche
            }
            Some(a) => schluss
                .and_then(|s| {
                    let frist = s.sekunden().checked_sub(1800)?;
                    if ende?.sekunden() >= frist {
                        return None;
                    }
                    a.wiederholung(s)
                })
                .map_or(Folge::Frist, Folge::Termin),
        };
        Self {
            befund,
            versuch: abruf.map_or(1, |a| a.versuche),
            folge,
        }
    }

    pub(crate) fn text(self) -> String {
        format!(
            "Versuch {} · {} · {}",
            self.versuch,
            self.befund.text(),
            self.folge.text()
        )
    }
    pub(crate) fn feld(self) -> String {
        let f = match self.folge {
            Folge::Termin(t) => format!("@{}", t.sekunden()),
            f => f.text(),
        };
        format!("{}|{}|{f}", self.versuch, self.befund.text())
    }
    pub(crate) fn lies(s: &str) -> Option<Self> {
        let (nr, rest) = s.split_once('|')?;
        let (b, f) = rest.split_once('|')?;
        let k = Self {
            versuch: nr.parse().ok()?,
            befund: Befund::lies(b)?,
            folge: Folge::lies(f)?,
        };
        ((1..=3).contains(&k.versuch) && k.feld() == s).then_some(k)
    }
}

pub(crate) fn ausgang(protokoll: &[String], code: Option<i32>) -> (Befund, AbrufAusgang) {
    let mut felder = protokoll.iter().filter_map(|s| s.strip_prefix(KENNUNG));
    let erster = felder.next();
    let meldung = erster.and_then(Befund::lies);
    if felder.next().is_some() || erster.is_some() && meldung.is_none() {
        return (Befund::Widerspruch, AbrufAusgang::Fehler);
    }
    match (meldung, code) {
        (None, None) => (Befund::Abbruch, AbrufAusgang::Abgebrochen),
        // Altversionen belegen den Erfolg weiterhin durch Exit 0.
        (None, Some(0)) => (Befund::OhneBeleg, AbrufAusgang::Ok),
        (None, Some(_)) => (Befund::OhneBeleg, AbrufAusgang::Fehler),
        (Some(b), Some(c)) if i32::from(b.exitcode()) == c => (b, AbrufAusgang::aus_exitcode(code)),
        _ => (Befund::Widerspruch, AbrufAusgang::Fehler),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keine_wiederholung_bei_hartem_oder_widerspruechlichem_fehler() {
        let feld = |b: Befund| format!("{KENNUNG}{}", b.text());
        let netz = feld(Befund::Http(503));
        assert_eq!(ausgang(&[], Some(1)).1, AbrufAusgang::Fehler);
        assert_eq!(ausgang(&[], None).1, AbrufAusgang::Abgebrochen);
        assert_eq!(
            ausgang(&[feld(Befund::Http(429))], Some(1)).1,
            AbrufAusgang::Fehler
        );
        assert_eq!(
            ausgang(std::slice::from_ref(&netz), Some(3)).1,
            AbrufAusgang::Voruebergehend
        );
        assert_eq!(
            ausgang(std::slice::from_ref(&netz), Some(1)).1,
            AbrufAusgang::Fehler
        );
        assert_eq!(
            ausgang(&[netz.clone(), netz], Some(3)).1,
            AbrufAusgang::Fehler
        );
    }

    #[test]
    fn dienstverlauf_behaelt_versuch_grund_und_frist() -> Result<(), String> {
        let d = depot_kern::Datum::neu(2026, 11, 10).ok_or("Tag")?;
        let zeit = |h, m| Zeitpunkt::frankfurt(d, h, m, 0).ok_or("Uhr");
        let abruf = Abruf {
            anker: zeit(7, 30)?,
            versuche: 1,
            abbruch_wiederholt: false,
            ausgang: AbrufAusgang::Voruebergehend,
        };
        let k = |ende| {
            Kursbeleg::neu(
                Befund::Http(503),
                Some(abruf),
                zeit(17, 30).ok(),
                Some(ende),
                false,
            )
        };
        let beleg = k(zeit(7, 35)?);
        assert_eq!(beleg.folge, Folge::Termin(zeit(8, 0)?));
        assert_eq!(k(zeit(17, 0)?).folge, Folge::Frist);
        let zeile = format!(
            "verlauf-v1;ende;123-4;kurse_nyse;zeitplan;{};{};fehler;{}\n",
            abruf.anker.sekunden(),
            zeit(7, 35)?.sekunden(),
            beleg.feld()
        );
        let geladen = crate::verlauf::lies(&zeile);
        let a = geladen.auftraege.first().ok_or("Verlauf fehlt")?;
        assert_eq!(a.kursbeleg, Some(beleg));
        assert_eq!(crate::verlauf::ende_zeile(a), zeile.trim_end());
        assert_eq!(
            crate::verlauf::lies(&zeile.replace("HTTP 503", "private Nutzdaten")).unlesbar,
            1
        );
        Ok(())
    }
}
