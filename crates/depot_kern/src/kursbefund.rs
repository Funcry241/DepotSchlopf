//! Festes Vokabular zwischen Sammler und Dienst. Keine Adressen, Schlüssel oder Antworttexte.

pub const KENNUNG: &str = "[Kursbefund v1] ";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Befund {
    Verwendbar,
    Sperre,
    Liste,
    Journal,
    Ablage,
    Uhr,
    Sicherheitsabbruch,
    Kontingent,
    Http(u16),
    Netz,
    Frist,
    Antwort,
    Pflichtkurs,
    Pruefung,
    Zugang,
    Start,
    Abbruch,
    OhneBeleg,
    Widerspruch,
}

impl Befund {
    pub fn text(self) -> String {
        match self {
            Self::Verwendbar => "Auswertung · verwendbar",
            Self::Sperre => "Vor Abruf · Kurssperre",
            Self::Liste => "Vor Abruf · Werteliste ungültig",
            Self::Journal => "Journal · Öffnen oder Schreiben fehlgeschlagen",
            Self::Ablage => "Auswertung · Ablage fehlgeschlagen",
            Self::Uhr => "Abruf · Uhrzeit fehlt",
            Self::Sicherheitsabbruch => "Abruf · Sicherheitsabbruch",
            Self::Kontingent => "Anbieter · Kontingent gesperrt oder erschöpft",
            Self::Http(code) => return format!("Anbieter · HTTP {code}"),
            Self::Netz => "Anbieter · Verbindungsfehler",
            Self::Frist => "Anbieter · Abruffrist abgelaufen",
            Self::Antwort => "Auswertung · Antwort nicht verwertbar",
            Self::Pflichtkurs => "Auswertung · Pflicht- oder Vergleichskurs fehlt",
            Self::Pruefung => "Auswertung · Kursprüfung fehlgeschlagen",
            Self::Zugang => "Vor Abruf · Zugang oder Referenzkurse fehlen",
            Self::Start => "Vor Abruf · Prozess nicht gestartet",
            Self::Abbruch => "Prozess · Abbruch ohne Rückgabecode",
            Self::OhneBeleg => "Prozess · kein Ergebnisbeleg",
            Self::Widerspruch => "Prozess · widersprüchliche Ergebnisbelege",
        }
        .into()
    }
    pub fn lies(text: &str) -> Option<Self> {
        if let Some(code) = text.strip_prefix("Anbieter · HTTP ") {
            let status = code.parse::<u16>().ok()?;
            return ((100..=599).contains(&status) && code.len() == 3)
                .then_some(Self::Http(status));
        }
        [
            Self::Verwendbar,
            Self::Sperre,
            Self::Liste,
            Self::Journal,
            Self::Ablage,
            Self::Uhr,
            Self::Sicherheitsabbruch,
            Self::Kontingent,
            Self::Netz,
            Self::Frist,
            Self::Antwort,
            Self::Pflichtkurs,
            Self::Pruefung,
            Self::Zugang,
            Self::Start,
            Self::Abbruch,
            Self::OhneBeleg,
            Self::Widerspruch,
        ]
        .into_iter()
        .find(|x| x.text() == text)
    }

    pub const fn exitcode(self) -> u8 {
        match self {
            Self::Verwendbar => 0,
            Self::Netz | Self::Http(500..=599) => 3,
            _ => 1,
        }
    }
}
