//! Einrichtung und Zeitplan für den lesenden Abgleich mit dem IBKR-Papierjournal.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use depot_journal::ibkr_auftrag::{Haltgrund, Praxisprobe};
use depot_journal::{IbkrPapierGeldbewegung, Journal};
use depot_kern::ibkr_papier::{
    ABGLEICH_AUSFUEHRUNGEN, ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_HALTGRUND,
    ABGLEICH_KONTOSTRUKTUR, ABGLEICH_OK, MAX_AUSFUEHRUNGEN, ausfuehrungs_id_gueltig,
};
use depot_kern::{Boerse, Cent, Datum, Zeitpunkt};

use crate::http::{feld, umleitung};
use crate::seiten::{auftrag_knopf, marke};
use crate::werkbank::{Art, Dienst, lies_falls_da, schreibe_ganz};
use crate::zeitplan::{lies_uhrzeit, uhrzeit_text};

const ZEITPLAN: &str = "abgleich-zeitplan.txt";
const LETZTER_START: &str = "abgleich-zeitplan-start.txt";
const VORGABE: (u8, u8) = (18, 0);
const JOURNAL: &str = "journal.txt";
const PRAXISTAGE: usize = 5;
const LUECKENDATEN: usize = 5;
const ABWEICHUNG: &str = "Abweichung vom Papierjournal";
const ABWEICHUNG_LAUF: &str = "Abweichung vom IBKR-Papierjournal";
const BARGELD_ABWEICHUNG: &str = "Bargeld weicht vom Papierjournal ab";
const GELDBEWEGUNG_ABGLEICH: &str = "Geldbewegung konnte nicht im Journal gesichert werden";
const HALT_IM_PROTOKOLL: &str = "[IBKR-Papier] Halt: ";
const HALT_BELEGT: &str = "[IBKR-Papier] Abgleichhalt im Journal belegt.";

fn kontopfad(d: &Dienst) -> Option<(String, PathBuf)> {
    let konto = crate::ibkr_papier::konto(d)?;
    let ordner = d.wurzel.join("daten/ibkr-papier").join(&konto);
    Some((konto, ordner))
}

#[derive(Clone, Copy)]
struct Plan {
    aktiv: bool,
    uhrzeit: (u8, u8),
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            aktiv: false,
            uhrzeit: VORGABE,
        }
    }
}

fn zeitplan(ordner: &Path) -> Result<Plan, String> {
    let Some(text) = lies_falls_da(&ordner.join(ZEITPLAN))? else {
        return Ok(Plan::default());
    };
    let unlesbar = || "IBKR-Abgleichszeitplan unlesbar".to_owned();
    let (status, zeit) = text
        .strip_suffix('\n')
        .and_then(|t| t.split_once(';'))
        .ok_or_else(unlesbar)?;
    let aktiv = match status {
        "an" => true,
        "aus" => false,
        _ => return Err(unlesbar()),
    };
    let uhrzeit = lies_uhrzeit(zeit).ok_or_else(unlesbar)?;
    Ok(Plan { aktiv, uhrzeit })
}

#[derive(Default)]
struct Nachweis {
    tage: BTreeSet<Datum>,
    halttage: BTreeSet<Datum>,
    erster_tag: Option<Datum>,
    letzter: Option<(Datum, bool)>,
    letzter_erfolg: Option<Datum>,
    letzter_halt: Option<(Datum, Option<String>)>,
    kontostruktur: Option<(Datum, Option<String>)>,
    ausfuehrungstage: BTreeMap<Datum, (Zeitpunkt, usize)>,
    letzter_ausfuehrungsfehler: Option<(Datum, String)>,
    journalbargeld: Option<Cent>,
    ueberschuss: Cent,
    praxisproben: (Praxisprobe, Praxisprobe),
}

impl Nachweis {
    fn eingerichtet(&self) -> bool {
        self.journalbargeld.is_some()
    }
}

#[derive(Default)]
struct Praxisreihe {
    anzahl: usize,
    beginn: Option<Datum>,
    abbruch: Option<(Datum, &'static str)>,
}

fn im_ausfuehrungsfenster(tag: Datum, zeit: Zeitpunkt) -> bool {
    zeit.frankfurt_tag() == Some(tag)
        && Boerse::Xetra.handelstag(tag)
        && Boerse::Xetra
            .schluss(tag)
            .is_some_and(|schluss| zeit > schluss)
}

fn plan_vor_ausfuehrungsfenster(plan: Plan, jetzt: Zeitpunkt) -> bool {
    plan.aktiv
        && jetzt.frankfurt_tag().is_some_and(|tag| {
            Zeitpunkt::frankfurt(tag, plan.uhrzeit.0, plan.uhrzeit.1, 0)
                .zip(Boerse::Xetra.schluss(tag))
                .is_some_and(|(zeit, schluss)| zeit <= schluss)
        })
}

fn sicherer_grund(code: &str) -> Option<String> {
    let text = match code {
        "gateway" => "Gateway-Abruf fehlgeschlagen",
        "zeitfenster" => "Abrufzeit oder Gateway-Tagesgrenze ungeklärt",
        "daten" => "Broker-Daten fehlen oder sind ungültig",
        "zuordnung" => "Kontraktzuordnung fehlt oder ist ungültig",
        "abgleich" => ABWEICHUNG,
        "bargeld" => BARGELD_ABWEICHUNG,
        "geldbewegung" => GELDBEWEGUNG_ABGLEICH,
        _ => return None,
    };
    Some(text.to_owned())
}

fn struktur(text: &str) -> Option<String> {
    matches!(
        text,
        "Einzelkonto"
            | "Gemeinschaftskonto"
            | "Treuhandkonto"
            | "Organisationskonto"
            | "Partnerschaftskonto"
    )
    .then(|| text.to_owned())
}

fn ausfuehrungsnachweis(tag: Datum, text: &str) -> Option<(Zeitpunkt, usize)> {
    let mut felder = text.split(' ');
    let zeit = Zeitpunkt::lies(felder.next()?)?;
    if !im_ausfuehrungsfenster(tag, zeit) {
        return None;
    }
    let anzahl = felder.next()?.parse::<usize>().ok()?;
    if anzahl > MAX_AUSFUEHRUNGEN {
        return None;
    }
    let mut ids = BTreeSet::new();
    for id in felder {
        if ids.len() == anzahl || !ausfuehrungs_id_gueltig(id) || !ids.insert(id) {
            return None;
        }
    }
    (ids.len() == anzahl).then_some((zeit, anzahl))
}

impl Nachweis {
    fn beobachte(&mut self, tag: Datum, text: &str) {
        let mut teile = text.split(ABGLEICH_FELDTRENNER);
        let Some(anfang) = teile.next() else {
            return;
        };
        let titel = anfang.split_once(". ").map_or(anfang, |(titel, _)| titel);
        if !matches!(titel, ABGLEICH_OK | ABGLEICH_HALT) {
            return;
        }
        if Boerse::Xetra.handelstag(tag) {
            self.erster_tag = Some(self.erster_tag.map_or(tag, |erster| erster.min(tag)));
            if titel == ABGLEICH_OK {
                self.tage.insert(tag);
            }
        }
        let ok = titel == ABGLEICH_OK;
        self.letzter = Some((tag, ok));
        if ok {
            self.letzter_erfolg = Some(tag);
        } else {
            self.halttage.insert(tag);
            self.letzter_halt = Some((tag, None));
        }
        for teil in teile {
            if let Some(text) = teil.strip_prefix(ABGLEICH_KONTOSTRUKTUR) {
                self.kontostruktur = Some((tag, struktur(text)));
            } else if let Some(text) = teil.strip_prefix(ABGLEICH_AUSFUEHRUNGEN) {
                if let Some(beleg) = ausfuehrungsnachweis(tag, text) {
                    self.ausfuehrungstage.insert(tag, beleg);
                } else if let Some(grund) = text.strip_prefix("fehlt ").and_then(sicherer_grund) {
                    self.letzter_ausfuehrungsfehler = Some((tag, grund));
                }
            } else if !ok && let Some(code) = teil.strip_prefix(ABGLEICH_HALTGRUND) {
                self.letzter_halt = Some((tag, sicherer_grund(code)));
            }
        }
    }

    fn praxisreihe(&self, heute: Datum) -> Praxisreihe {
        let mut stand = Praxisreihe::default();
        let mut tag = self
            .erster_tag
            .into_iter()
            .chain(self.halttage.first().copied())
            .min();
        while let Some(datum) = tag.filter(|tag| *tag <= heute) {
            let abbruch = if self.halttage.contains(&datum) {
                Some("Journalhalt")
            } else if self.tage.contains(&datum) {
                stand.beginn.get_or_insert(datum);
                stand.anzahl = stand.anzahl.saturating_add(1).min(PRAXISTAGE);
                None
            } else if datum < heute && stand.beginn.is_some() && Boerse::Xetra.handelstag(datum) {
                // Der heutige Abgleich kann bis zum Frankfurter Tageswechsel noch eintreffen.
                Some("Journalabgleich fehlt")
            } else {
                None
            };
            if let Some(grund) = abbruch {
                stand = Praxisreihe {
                    abbruch: Some((datum, grund)),
                    ..Praxisreihe::default()
                };
            }
            tag = datum.plus_tage(1);
        }
        stand
    }

    fn ausfuehrungsluecken(&self, jetzt: Zeitpunkt) -> (usize, Vec<Datum>) {
        let mut anzahl: usize = 0;
        let mut daten = VecDeque::new();
        let (Some(mut tag), Some(heute)) = (self.erster_tag, jetzt.frankfurt_tag()) else {
            return (anzahl, Vec::new());
        };
        while tag < heute || im_ausfuehrungsfenster(tag, jetzt) {
            if Boerse::Xetra.handelstag(tag) && !self.ausfuehrungstage.contains_key(&tag) {
                anzahl = anzahl.saturating_add(1);
                if daten.len() == LUECKENDATEN {
                    daten.pop_front();
                }
                daten.push_back(tag);
            }
            let Some(folgetag) = tag.plus_tage(1) else {
                break;
            };
            tag = folgetag;
        }
        (anzahl, daten.into())
    }
}

fn nachweis(ordner: &Path, konto: &str) -> Result<Nachweis, depot_journal::JournalFehler> {
    let pfad = ordner.join(JOURNAL);
    if !Journal::eingerichtet(&pfad)? {
        return Ok(Nachweis::default());
    }
    Journal::pruefe_lesend(&pfad, |stand| {
        let ueberschuss = stand
            .ibkr_papier_ueberschuss(konto)
            .map_err(|grund| depot_journal::JournalFehler::Abgelehnt(grund.into()))?;
        let mut n = Nachweis {
            journalbargeld: stand
                .toepfe()
                .get(&depot_kern::TopfId::A)
                .map(depot_kern::Topf::bargeld),
            ueberschuss,
            praxisproben: stand.ibkr_praxisproben(konto),
            ..Nachweis::default()
        };
        for (tag, text) in stand.beobachtungen() {
            n.beobachte(*tag, text);
        }
        Ok(n)
    })?
}

pub(crate) fn journalbargeld(
    wurzel: &Path,
    konto: &str,
) -> Result<Option<Cent>, depot_journal::JournalFehler> {
    nachweis(&wurzel.join("daten/ibkr-papier").join(konto), konto).map(|n| n.journalbargeld)
}

/// Der im eigenen Abgleichszeitplan vorgesehene Termin; Lesen merkt keinen Start vor.
pub(crate) fn naechster_termin(d: &Dienst, heute: Datum) -> Option<(Datum, (u8, u8))> {
    let (_, ordner) = kontopfad(d)?;
    let plan = zeitplan(&ordner).ok()?;
    if !plan.aktiv || !Journal::eingerichtet(&ordner.join(JOURNAL)).ok()? {
        return None;
    }
    let letzter_start = lies_falls_da(&ordner.join(LETZTER_START)).ok()?;
    let letzter_start = match letzter_start.as_deref() {
        Some(text) => Some(Datum::lies(text.strip_suffix('\n')?)?),
        None => None,
    };
    let mut tag = heute;
    for _ in 0..8 {
        if Boerse::Xetra.handelstag(tag) && letzter_start.is_none_or(|letzter| letzter < tag) {
            return Some((tag, plan.uhrzeit));
        }
        tag = crate::zeitplan::tag_danach(tag)?;
    }
    None
}

pub(crate) fn zum_zeitplan_faellig(d: &Dienst, jetzt: Zeitpunkt) -> bool {
    let Some((tag, stunde, minute, ..)) = jetzt.in_frankfurt() else {
        return false;
    };
    if !Boerse::Xetra.handelstag(tag) {
        return false;
    }
    let Some((konto, ordner)) = kontopfad(d) else {
        return false;
    };
    if !zeitplan(&ordner).is_ok_and(|u| u.aktiv && (stunde, minute) >= u.uhrzeit) {
        return false;
    }
    let vermerk = ordner.join(LETZTER_START);
    let heute = format!("{tag}\n");
    if !lies_falls_da(&vermerk).is_ok_and(|alt| {
        alt.is_none_or(|alt| {
            alt.strip_suffix('\n')
                .and_then(Datum::lies)
                .is_some_and(|alt| alt < tag)
        })
    }) {
        return false;
    }
    let Ok(journal) = nachweis(&ordner, &konto) else {
        return false;
    };
    let schon_belegt = journal.tage.contains(&tag)
        && (!im_ausfuehrungsfenster(tag, jetzt) || journal.ausfuehrungstage.contains_key(&tag));
    journal.eingerichtet() && schreibe_ganz(&vermerk, &heute).is_ok() && !schon_belegt
}

fn zurueck(meldung: &str) -> Vec<u8> {
    umleitung(&format!(
        "/einrichtung?ibkrabgleich={meldung}#ibkr-abgleich"
    ))
}

pub(crate) fn speichern(d: &Dienst, felder: &[(String, String)]) -> Vec<u8> {
    let aktiv = feld(felder, "aktiv") == Some("ja");
    let Some(zeit) = feld(felder, "uhrzeit").and_then(lies_uhrzeit) else {
        return zurueck("uhrzeit");
    };
    let status = if aktiv { "an" } else { "aus" };
    let text = format!("{status};{}\n", uhrzeit_text(zeit));

    let z = d.sperre();
    let Some((konto, ordner)) = kontopfad(d) else {
        return zurueck("konto");
    };
    if d.update_offen() || z.neustart || z.auftrag_stand(Art::Update).is_some() {
        return zurueck("belegt");
    }
    if aktiv && !nachweis(&ordner, &konto).is_ok_and(|n| n.eingerichtet()) {
        return zurueck("journal");
    }
    match schreibe_ganz(&ordner.join(ZEITPLAN), &text) {
        Ok(()) => zurueck("gespeichert"),
        Err(_) => zurueck("schreibfehler"),
    }
}

pub(crate) fn starten(d: &Dienst, art: Art, jetzt: Zeitpunkt) -> Vec<u8> {
    let Some((konto, ordner)) = kontopfad(d) else {
        return zurueck("konto");
    };
    if art == Art::IbkrAbgleich && !nachweis(&ordner, &konto).is_ok_and(|n| n.eingerichtet()) {
        return zurueck("journal");
    }
    if d.update_offen() || d.von_hand(art, jetzt).is_err() {
        return zurueck("belegt");
    }
    zurueck("eingereiht")
}

fn nachweise_anzeigen(s: &mut String, n: &Nachweis, jetzt: Zeitpunkt) {
    use depot_lage::{datum_text, html::maskiere};

    match n.letzter_erfolg {
        Some(tag) => {
            let _ = write!(
                s,
                "<p>Letzter erfolgreicher Journalabgleich am {}.</p>",
                datum_text(tag)
            );
        }
        None => s.push_str("<p>Noch kein erfolgreicher Journalabgleich belegt.</p>"),
    }
    if let Some((tag, grund)) = &n.letzter_halt {
        let grund = grund.as_deref().unwrap_or("Grund nicht protokolliert");
        let _ = write!(
            s,
            "<p class=\"offen\">Letzter Halt am {} · {}.</p>",
            datum_text(*tag),
            maskiere(grund)
        );
    }

    s.push_str("<h4>IBKR-Ausführungen</h4>");
    let letzter_abruf = n
        .ausfuehrungstage
        .last_key_value()
        .and_then(|(&tag, &(zeit, anzahl))| {
            let (_, stunde, minute, sekunde, _) = zeit.in_frankfurt()?;
            Some((tag, stunde, minute, sekunde, anzahl))
        });
    match letzter_abruf {
        Some((tag, stunde, minute, sekunde, anzahl)) => {
            let einheit = if anzahl == 1 {
                "sichtbare Ausführungsmeldung"
            } else {
                "sichtbare Ausführungsmeldungen"
            };
            let _ = write!(
                s,
                "<p>Letzter belegter Ausführungsabruf für diesen API-Client am {} · \
                 Stand {stunde:02}:{minute:02}:{sekunde:02} Uhr (Frankfurter Zeit) · {anzahl} {einheit}.</p>",
                datum_text(tag)
            );
        }
        None => {
            s.push_str("<p class=\"offen\">Ausführungsabruf nach Xetra-Schluss nicht belegt.</p>");
        }
    }
    let (luecken, letzte_luecken) = n.ausfuehrungsluecken(jetzt);
    if luecken > 0 {
        let gezeigt = letzte_luecken.len();
        let tage = letzte_luecken
            .into_iter()
            .map(datum_text)
            .collect::<Vec<_>>()
            .join(", ");
        let einheit = if luecken == 1 {
            "Xetra-Handelstag"
        } else {
            "Xetra-Handelstage"
        };
        let zusatz = if luecken > gezeigt {
            format!(" · letzte {gezeigt}")
        } else {
            String::new()
        };
        let _ = write!(
            s,
            "<p class=\"offen\">Fehlender Ausführungsabruf · {luecken} {einheit}{zusatz} ({tage}).</p>"
        );
    }
    if let Some((tag, grund)) = &n.letzter_ausfuehrungsfehler {
        let _ = write!(
            s,
            "<p class=\"offen\">Letzter offener Ausführungsnachweis am {} · {}.</p>",
            datum_text(*tag),
            maskiere(grund)
        );
    }
    s.push_str("<p>Abdeckung des gesamten IBKR-Kontos · nicht belegt.</p>");

    s.push_str("<h4>IBKR-Konto und weitere Nachweise</h4>");
    if let Some((tag, struktur)) = &n.kontostruktur {
        let struktur = struktur.as_deref().unwrap_or("nicht belegt");
        let _ = write!(
            s,
            "<p>Kontostruktur laut IBKR · {} · Abruf am {}.</p>",
            maskiere(struktur),
            datum_text(*tag)
        );
    } else {
        s.push_str("<p>Kontostruktur laut IBKR · nicht belegt.</p>");
    }
    s.push_str(
        "<p>Cash- oder Margin-Konto · nicht belegt.</p>\
         <details><summary>Weitere offene E2-Nachweise</summary><ul>\
         <li>Handelsrechte</li><li>Kommissionen und Kostenquote</li><li>Valuta der Buchungen</li>\
         <li>Teilfüllungen, Korrekturen und Wiederanlauf beim Orderversand</li>\
         <li>Technische Abnahme</li><li>Drei Monate tatsächlicher IBKR-Papierhandel</li>\
         </ul></details>",
    );
}

#[derive(Clone, Copy)]
enum Papierstand<'a> {
    KontoFehlt,
    JournalUnlesbar,
    Gelesen(&'a Nachweis, Option<&'a Praxisreihe>),
}

fn zeige_praxisprobe(s: &mut String, probe: Option<Praxisprobe>) {
    match probe {
        Some(Praxisprobe::Journalbeleg) => {
            s.push_str("Journalbeleg vorhanden · Gateway-Praxis unbestätigt");
        }
        Some(Praxisprobe::Offen) => s.push_str("Ausstehend"),
        Some(Praxisprobe::StornoAusgefuehrt) => {
            s.push_str("<strong class=\"halt\">Halt · Stornoprobe wurde ausgeführt</strong>");
        }
        Some(Praxisprobe::FuellungAngehalten(grund)) => {
            let ursache = match grund {
                Haltgrund::KeineAntwort => "Der Broker hat nicht geantwortet.",
                Haltgrund::Unvollstaendig => "Die Brokerantwort ist unvollständig.",
                Haltgrund::KeinEindeutigerAuftrag => {
                    "Der Auftrag lässt sich beim Broker nicht eindeutig zuordnen."
                }
                Haltgrund::GebuehrAusstehend => "Die Gebühr der Ausführung steht aus.",
                Haltgrund::Korrektur => "Die Ausführungsdaten wurden korrigiert.",
                Haltgrund::Widerspruch => "Die Auftragsdaten widersprechen sich.",
                Haltgrund::StornoprobeAusgefuehrt => "Die Stornoprobe wurde ausgeführt.",
            };
            let _ = write!(
                s,
                "<strong class=\"halt\">Halt · Füllprobe angehalten</strong> · {ursache}"
            );
        }
        None => s.push_str("Aktuell nicht prüfbar"),
    }
}

fn weg_zum_echtgeld(s: &mut String, stand: Papierstand<'_>) {
    s.push_str(
        "<section id=\"echtgeld-nachweise\"><h4>Weg zum Echtgeld</h4><dl>\
                <dt>IBKR-Papierabgleiche in Folge</dt><dd>",
    );
    let (anzahl, proben) = match stand {
        Papierstand::KontoFehlt => (Some(0), Some((Praxisprobe::Offen, Praxisprobe::Offen))),
        Papierstand::JournalUnlesbar => (None, None),
        Papierstand::Gelesen(n, reihe) => (reihe.map(|r| r.anzahl), Some(n.praxisproben)),
    };
    if let Some(anzahl) = anzahl {
        let _ = write!(
            s,
            "{anzahl} von {PRAXISTAGE} aufeinanderfolgenden Xetra-Handelstagen belegt."
        );
    } else {
        s.push_str("Aktuell nicht prüfbar");
    }
    if matches!(stand, Papierstand::KontoFehlt) {
        s.push_str(" <a href=\"/einrichtung#ibkr-papier\">Erst Papierkonto speichern</a>.");
    }
    s.push_str("</dd><dt>Stornoprobe</dt><dd>");
    zeige_praxisprobe(s, proben.map(|p| p.0));
    s.push_str("</dd><dt>Füllprobe</dt><dd>");
    zeige_praxisprobe(s, proben.map(|p| p.1));
    s.push_str(
        "</dd><dt>Technische Abnahme</dt><dd>Ausstehend</dd>\
                <dt>Deine Echtgeldfreigabe</dt><dd>Ausstehend</dd></dl></section>",
    );
}

pub(crate) fn status(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let (aktion, hilfe, nachweise) = pruefungsstand(d, jetzt);
    format!("{aktion}{hilfe}{nachweise}")
}

fn abgleichhilfe(abweichung: bool, aktion: &str, geoeffnet: bool) -> String {
    let schritt = if abweichung {
        "Bargeld oder Bestand weicht vom Journal ab. Prüfe bei unklarer Ursache die Kontoaktivität seit dem letzten erfolgreichen Abgleich im IBKR Client Portal."
    } else {
        "Prüfe den Grund im Abgleichprotokoll. Bei einem Verbindungsfehler melde dich \
         im IB Gateway im Paper-Trading an. Starte dann den <a href=\"#ibkr-abgleich\">Abgleich</a> erneut."
    };
    let offen = if geoeffnet { " open" } else { "" };
    format!(
        "<details id=\"papierabgleich-hilfe\" class=\"papierabgleich-hilfe\"{offen}>\
         <summary>So behebst du den Halt</summary><p>{schritt}</p>{aktion}</details>"
    )
}

pub(crate) fn kontoabdruck(d: &Dienst, konto: &str) -> String {
    depot_kern::abdruck::sha256_hex(format!("{};{konto}", d.token).as_bytes())
}

fn geldbewegung_formular(d: &Dienst, z: &crate::werkbank::Zustand, konto: &str) -> String {
    if z.auftrag_stand(Art::IbkrGeldbewegung).is_some()
        || z.neustart
        || z.auftrag_stand(Art::Update).is_some()
    {
        return auftrag_knopf(
            &d.token,
            z,
            Art::IbkrGeldbewegung,
            "Geldbewegung prüfen",
            false,
        );
    }
    format!(
        "<form id=\"geldbewegung\" method=\"post\" action=\"/ibkr-papier-geldbewegung\" data-aenderungen>\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"kontoabdruck\" value=\"{}\">\
         <div class=\"formularfelder\">\
         <label>Datum <input name=\"datum\" type=\"date\" required></label>\
         <label>Art <select name=\"richtung\" required><option value=\"\">Wählen</option>\
         <option value=\"ein\">Einzahlung</option><option value=\"aus\">Auszahlung</option></select></label>\
         <label>Betrag in EUR <input name=\"betrag\" inputmode=\"decimal\" placeholder=\"125,00\" required></label>\
         <label>IBKR-Belegreferenz <input name=\"referenz\" autocomplete=\"off\" maxlength=\"128\" required></label>\
         </div><button type=\"submit\">Prüfen und übernehmen</button></form>",
        depot_lage::html::maskiere(&d.token),
        kontoabdruck(d, konto),
    )
}

fn euro_betrag(text: &str) -> Option<Cent> {
    let text = text.trim();
    let (euro, bruch) = if let Some((gruppen, bruch)) = text.split_once(',') {
        let mut gruppen = gruppen.split('.');
        let erste = gruppen.next()?;
        let mut euro = erste.to_owned();
        if erste.is_empty() || (gruppen.clone().next().is_some() && erste.len() > 3) {
            return None;
        }
        for gruppe in gruppen {
            if gruppe.len() != 3 {
                return None;
            }
            euro.push_str(gruppe);
        }
        (euro, Some(bruch))
    } else if let Some((euro, bruch)) = text.split_once('.') {
        (euro.to_owned(), Some(bruch))
    } else {
        (text.to_owned(), None)
    };
    if euro.is_empty() || !euro.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let cent = match bruch {
        None => 0,
        Some(bruch) if bruch.len() <= 2 && bruch.bytes().all(|b| b.is_ascii_digit()) => {
            let cent = bruch.parse::<i64>().ok()?;
            if bruch.len() == 1 {
                cent.checked_mul(10)?
            } else {
                cent
            }
        }
        Some(_) => return None,
    };
    Cent::euro(euro.parse().ok()?)?
        .checked_add(Cent(cent))
        .filter(|betrag| *betrag > Cent::NULL)
}

pub(crate) fn geldbewegung_bestaetigen(
    d: &Dienst,
    felder: &[(String, String)],
    jetzt: Zeitpunkt,
) -> Vec<u8> {
    let fehler = crate::seiten::fehler;
    let Some(tag) = feld(felder, "datum")
        .and_then(Datum::lies)
        .filter(|tag| jetzt.frankfurt_tag().is_some_and(|heute| *tag <= heute))
    else {
        return fehler(400, "Trage das Datum vom IBKR-Beleg ein.");
    };
    let Some(betrag) = feld(felder, "betrag").and_then(euro_betrag) else {
        return fehler(
            400,
            "Trage den positiven EUR-Betrag mit höchstens zwei Nachkommastellen ein.",
        );
    };
    let betrag = match feld(felder, "richtung") {
        Some("ein") => betrag,
        Some("aus") => {
            let Some(betrag) = Cent::NULL.checked_sub(betrag) else {
                return fehler(400, "Der EUR-Betrag ist zu groß.");
            };
            betrag
        }
        _ => return fehler(400, "Wähle Einzahlung oder Auszahlung."),
    };
    let Ok(bewegung) =
        IbkrPapierGeldbewegung::neu(tag, betrag, feld(felder, "referenz").unwrap_or_default())
    else {
        return fehler(400, "Prüfe die IBKR-Belegreferenz.");
    };
    if d.update_offen() {
        return fehler(409, "Warte, bis das Update beendet ist.");
    }
    match d.ibkr_geldbewegung(feld(felder, "kontoabdruck").unwrap_or_default(), &bewegung) {
        Ok(()) => umleitung("/einrichtung#papierabgleich-hilfe"),
        Err(grund) => fehler(409, grund),
    }
}

fn neustart_aktion(d: &Dienst, z: &crate::werkbank::Zustand, konto: &str) -> String {
    use depot_journal::ibkr_neustart;
    use depot_kern::messlatte::ibkr::LANGFRIST;
    use depot_lage::html::maskiere;
    let daten = d.wurzel.join("daten");
    if !ibkr_neustart::moeglich(&daten, konto) {
        return String::new();
    }
    if let Some(art) = [Art::IbkrNeustart, Art::IbkrNeustartVorschau]
        .into_iter()
        .find(|&art| z.auftrag_stand(art).is_some())
    {
        return auftrag_knopf(&d.token, z, art, art.name(), false);
    }
    let mut rueckmeldung = String::new();
    if let Some(letzter) = z.verlauf.iter().find(|a| {
        matches!(a.art, Art::IbkrNeustart | Art::IbkrNeustartVorschau)
            && a.nr >= z.ibkr_pruefung_ab_nr
    }) && letzter.erfolg == Some(false)
    {
        if letzter.art == Art::IbkrNeustart
            && letzter
                .protokoll
                .iter()
                .any(|zeile| zeile.ends_with(ibkr_neustart::WECHSEL_BELEGT))
        {
            rueckmeldung = format!(
                "<p class=\"offen\" role=\"status\">{}</p>",
                ibkr_neustart::WECHSEL_BELEGT
            );
        } else {
            return format!(
                "<p class=\"offen\">Bestand oder Journal konnte nicht bestätigt werden. <a href=\"/protokoll?lauf={}\">Ergebnis ansehen</a></p>{}",
                maskiere(&letzter.kennung),
                auftrag_knopf(
                    &d.token,
                    z,
                    Art::IbkrNeustartVorschau,
                    "Bestand erneut prüfen",
                    false
                )
            );
        }
    }
    let Some(a) = ibkr_neustart::angebot(&daten, konto) else {
        return auftrag_knopf(
            &d.token,
            z,
            Art::IbkrNeustartVorschau,
            "Bestand prüfen",
            false,
        );
    };
    format!(
        "{rueckmeldung}<p>Geprüfter IBKR-Bestand: {}. Handelsbudget: {}.</p>\
         <p>DepotSchlopf archiviert das alte Papierjournal. Danach ist ein neuer Abgleich nötig.</p>\
         <form method=\"post\" action=\"/ibkr-papierjournal-neustart\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"abdruck\" value=\"{}\">\
         <button type=\"submit\">Papierjournal neu einrichten</button></form>",
        a.gesamt,
        LANGFRIST.startkapital,
        maskiere(&d.token),
        maskiere(&a.abdruck)
    )
}

pub(crate) fn neustart_bestaetigen(d: &Dienst, felder: &[(String, String)]) -> Vec<u8> {
    let abdruck = feld(felder, "abdruck").unwrap_or_default();
    let daten = d.wurzel.join("daten");
    let angebot = crate::ibkr_papier::konto(d)
        .and_then(|konto| depot_journal::ibkr_neustart::angebot(&daten, &konto));
    if angebot.is_none_or(|a| a.abdruck != abdruck) {
        return crate::seiten::fehler(409, "Prüfe den Papierbestand erneut.");
    }
    if d.update_offen() || d.ibkr_neustart(abdruck).is_err() {
        return zurueck("belegt");
    }
    umleitung("/einrichtung#papierabgleich-hilfe")
}

fn hilfe_anzeigen(
    d: &Dienst,
    z: &crate::werkbank::Zustand,
    konto: &str,
    journalgrund: Option<&str>,
    grund: &str,
    geldbewegung_laeuft: bool,
    geldbewegung_fehlgeschlagen: bool,
) -> String {
    let bargeld = journalgrund == Some(BARGELD_ABWEICHUNG)
        || (grund.starts_with("Abweichung vom IBKR-Papierjournal: [Bargeld {")
            && !grund.contains("},"));
    let abweichung =
        bargeld || journalgrund == Some(ABWEICHUNG) || grund.starts_with(ABWEICHUNG_LAUF);
    let mut hilfe = if abweichung && !geldbewegung_laeuft {
        neustart_aktion(d, z, konto)
    } else {
        String::new()
    };
    if bargeld
        || journalgrund == Some(GELDBEWEGUNG_ABGLEICH)
        || geldbewegung_laeuft
        || !hilfe.is_empty()
    {
        let formular = geldbewegung_formular(d, z, konto);
        if hilfe.is_empty() {
            hilfe = formular;
        } else {
            let _ = write!(
                hilfe,
                "<details id=\"geldbewegung-alternative\" class=\"alternative-geldbewegung\">\
                 <summary>Stattdessen Geldbewegung eintragen</summary>\
                 <p>Wenn du die Storno- und Füllprobe brauchst, richte zuerst das Papierjournal neu ein.</p>\
                 {formular}</details>"
            );
        }
    }
    abgleichhilfe(
        abweichung,
        &hilfe,
        geldbewegung_laeuft || geldbewegung_fehlgeschlagen,
    )
}

fn geldbewegungsfehler(a: &crate::werkbank::Auftrag) -> &'static str {
    let grund = a
        .protokoll
        .iter()
        .rev()
        .find_map(|zeile| zeile.strip_prefix(HALT_IM_PROTOKOLL));
    match grund {
        Some("Die Auszahlung übersteigt den Betrag außerhalb des Handelsbudgets.") => {
            "Die Auszahlung übersteigt den Papierüberschuss. Über das Handelsbudget entscheidest du gesondert."
        }
        Some("Diese IBKR-Belegreferenz ist mit anderen Angaben bereits gebucht.") => {
            "Diese Belegreferenz ist mit anderen Angaben bereits gebucht. Vergleiche Datum und Betrag mit deinem IBKR-Beleg."
        }
        Some("Der Abgleich konnte nicht im Journal belegt werden.") => {
            "Der Abgleichbeleg fehlt. Wiederhole die Prüfung mit denselben Angaben."
        }
        _ => "Die Prüfung der Geldbewegung wurde nicht abgeschlossen.",
    }
}

pub(crate) fn abgleichlauf(a: &crate::werkbank::Auftrag) -> bool {
    a.art == Art::IbkrAbgleich
        || (a.art == Art::IbkrGeldbewegung
            && (a.erfolg == Some(true) || a.protokoll.iter().any(|zeile| zeile == HALT_BELEGT)))
}

fn abgleichergebnis(d: &Dienst, n: &Nachweis, konto: &str) -> (String, String) {
    use depot_lage::html::maskiere;
    let z = d.sperre();
    let letzter_eingriff = z.verlauf.iter().find(|a| {
        matches!(
            a.art,
            Art::IbkrAbgleich | Art::IbkrNeustart | Art::IbkrGeldbewegung
        ) && a.nr >= z.ibkr_pruefung_ab_nr
    });
    let lauf = z
        .verlauf
        .iter()
        .find(|a| abgleichlauf(a) && a.nr >= z.ibkr_pruefung_ab_nr);
    let fehler = lauf.filter(|a| {
        a.erfolg == Some(false)
            && n.letzter
                .is_none_or(|(tag, ok)| !ok || a.start.frankfurt_tag().is_some_and(|d| d > tag))
    });
    if letzter_eingriff.is_some_and(|a| a.art == Art::IbkrNeustart && a.erfolg == Some(true)) {
        let knopf = auftrag_knopf(&d.token, &z, Art::IbkrAbgleich, "Jetzt abgleichen", false);
        return (
            format!("<p role=\"status\">Papierjournal neu eingerichtet.</p>{knopf}"),
            String::new(),
        );
    }
    let journalhalt = n.letzter.is_some_and(|(_, ok)| !ok);
    let geldbewegung_laeuft = z.auftrag_stand(Art::IbkrGeldbewegung).is_some();
    let mut aktion = auftrag_knopf(&d.token, &z, Art::IbkrAbgleich, "Jetzt abgleichen", false);
    let geldbewegung = letzter_eingriff.filter(|a| a.art == Art::IbkrGeldbewegung);
    let geldfehler = geldbewegung.filter(|a| a.erfolg == Some(false));
    if let Some(a) = geldfehler {
        let _ = write!(
            aktion,
            "<p class=\"offen\" role=\"status\">{} <a href=\"/protokoll?lauf={}\">Ergebnis ansehen</a></p>",
            geldbewegungsfehler(a),
            maskiere(&a.kennung)
        );
    }
    if journalhalt || fehler.is_some() || geldbewegung_laeuft {
        let journalgrund = n.letzter_halt.as_ref().and_then(|(_, g)| g.as_deref());
        let grund = fehler
            .and_then(|a| {
                a.protokoll
                    .iter()
                    .rev()
                    .find_map(|zeile| zeile.strip_prefix(HALT_IM_PROTOKOLL))
            })
            .or(journalgrund)
            .unwrap_or("Grund nicht protokolliert");
        if journalhalt || fehler.is_some() {
            let _ = write!(
                aktion,
                "<p class=\"halt\" role=\"status\">Halt · {}</p>",
                maskiere(grund)
            );
        }
        if let Some(a) = fehler {
            let _ = write!(
                aktion,
                "<a href=\"/protokoll?lauf={}\">Abgleichprotokoll öffnen</a>",
                maskiere(&a.kennung)
            );
        }
        let hilfe = hilfe_anzeigen(
            d,
            &z,
            konto,
            journalgrund,
            grund,
            geldbewegung_laeuft,
            geldfehler.is_some(),
        );
        return (aktion, hilfe);
    }
    let (klasse, meldung) = if geldbewegung.is_some_and(|a| a.erfolg == Some(true)) {
        ("gut", "Geldbewegung übernommen. Abgleich erfolgreich.")
    } else if n.letzter.is_some_and(|(_, ok)| ok) {
        ("gut", "Abgleich erfolgreich")
    } else {
        ("leise", "Noch kein Abgleich belegt")
    };
    let _ = write!(
        aktion,
        "<p class=\"{klasse}\" role=\"status\">{meldung}</p>"
    );
    (aktion, String::new())
}

pub(crate) fn pruefungsstand(d: &Dienst, jetzt: Zeitpunkt) -> (String, String, String) {
    let mut s = marke(&d.start);
    let Some((konto, ordner)) = kontopfad(d) else {
        weg_zum_echtgeld(&mut s, Papierstand::KontoFehlt);
        return (
            abgleich_blockiert("Speichere zuerst die Papierkontonummer."),
            String::new(),
            s,
        );
    };
    let Ok(n) = nachweis(&ordner, &konto) else {
        weg_zum_echtgeld(&mut s, Papierstand::JournalUnlesbar);
        return (
            abgleich_blockiert("Das IBKR-Papierjournal ist gerade nicht lesbar."),
            String::new(),
            s,
        );
    };
    let reihe = jetzt.frankfurt_tag().map(|heute| n.praxisreihe(heute));
    weg_zum_echtgeld(&mut s, Papierstand::Gelesen(&n, reihe.as_ref()));
    if !n.eingerichtet() {
        let aktion = auftrag_knopf(
            &d.token,
            &d.sperre(),
            Art::IbkrJournal,
            Art::IbkrJournal.name(),
            false,
        );
        return (aktion, String::new(), s);
    }
    nachweisdetails(d, &n, &ordner, jetzt, &reihe.unwrap_or_default(), &mut s);
    let (aktion, hilfe) = abgleichergebnis(d, &n, &konto);
    (aktion, hilfe, s)
}

fn abgleich_blockiert(grund: &str) -> String {
    format!("<button type=\"button\" disabled>Jetzt abgleichen</button><p>{grund}</p>")
}

fn nachweisdetails(
    d: &Dienst,
    n: &Nachweis,
    ordner: &Path,
    jetzt: Zeitpunkt,
    reihe: &Praxisreihe,
    s: &mut String,
) {
    let _ = write!(
        s,
        "<p>Papierüberschuss außerhalb des Handelsbudgets · {}.</p>",
        n.ueberschuss
    );
    s.push_str("<p>Ein Halt oder ein fehlender Abgleich an einem vergangenen Handelstag setzt den Zähler zurück.</p>");
    if let Some(tag) = reihe.beginn {
        let _ = write!(
            s,
            "<p>Laufende Reihe seit {}.</p>",
            depot_lage::datum_text(tag)
        );
    }
    if let Some((tag, grund)) = reihe.abbruch {
        let _ = write!(
            s,
            "<p>Letzter Abbruch der Reihe am {} · {grund}.</p>",
            depot_lage::datum_text(tag)
        );
    }
    nachweise_anzeigen(s, n, jetzt);
    if let Ok(plan) = zeitplan(ordner)
        && plan.aktiv
    {
        if !d.sperre().zeitplan.an {
            s.push_str("<p>Der automatische Abgleich wartet auf den eingeschalteten DepotSchlopf-Zeitplan.</p>");
        }
        if plan_vor_ausfuehrungsfenster(plan, jetzt) {
            s.push_str(
                "<p class=\"offen\">Der geplante Abgleich liegt vor oder bei Xetra-Schluss. \
                 Für den Ausführungsnachweis starte den Abruf nach Xetra-Schluss und vor Mitternacht (Frankfurter Zeit).</p>",
            );
        }
    }
}

pub(crate) fn einrichtung(d: &Dienst, felder: &[(String, String)]) -> String {
    let Some((_, ordner)) = kontopfad(d) else {
        return String::new();
    };
    let plan = zeitplan(&ordner);
    let werte = plan.as_ref().copied().unwrap_or_default();
    let uhrzeit = uhrzeit_text(werte.uhrzeit);
    let haken = if werte.aktiv { " checked" } else { "" };
    let meldung = match feld(felder, "ibkrabgleich") {
        Some("gespeichert") => "Einstellung zum IBKR-Abgleich gespeichert.",
        Some("eingereiht") => "Auftrag eingereiht. Der Stand erscheint hier.",
        Some("uhrzeit") => "Gib eine gültige Uhrzeit ein.",
        Some("journal") => "Richte zuerst das separate IBKR-Papierjournal ein.",
        Some("konto") => "Speichere zuerst die Papierkontonummer.",
        Some("belegt") => "Warte, bis der laufende Auftrag beendet ist, und versuche es erneut.",
        Some("schreibfehler") => "Die Einstellung konnte lokal nicht gespeichert werden.",
        _ if plan.is_err() => {
            "Die Einstellung ist unlesbar. Speichere den gewünschten Zustand erneut."
        }
        _ => "",
    };
    let meldung = if meldung.is_empty() {
        String::new()
    } else {
        format!("<p role=\"status\">{meldung}</p>")
    };
    format!(
        "<div><h3>IBKR-Abgleichszeitplan</h3>{meldung}\
         <form method=\"post\" action=\"/ibkr-abgleich\" data-aenderungen><input type=\"hidden\" name=\"t\" value=\"{}\">\
         <label><input type=\"checkbox\" name=\"aktiv\" value=\"ja\"{haken}> Automatisch an Xetra-Handelstagen abgleichen</label>\
         <label>Uhrzeit (Frankfurter Zeit) <input type=\"time\" name=\"uhrzeit\" value=\"{uhrzeit}\" required></label>\
         <p class=\"leise\">Für den automatischen Abgleich müssen der DepotSchlopf-Zeitplan eingeschaltet und das Gateway verbunden sein.</p>\
         <button type=\"submit\" data-speichern-hervorheben>Abgleichszeitplan speichern</button></form></div>",
        depot_lage::html::maskiere(&d.token),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Ort(PathBuf);

    impl Ort {
        fn neu() -> Result<Self, String> {
            static NR: AtomicUsize = AtomicUsize::new(0);
            let nr = NR.fetch_add(1, Ordering::Relaxed);
            let pfad = std::env::temp_dir()
                .join(format!("depot-ibkr-abgleich-{}-{nr}", std::process::id()));
            fs::create_dir(&pfad).map_err(|e| e.to_string())?;
            Ok(Self(pfad))
        }
    }

    impl Drop for Ort {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn zeit(text: &str) -> Result<Zeitpunkt, String> {
        Zeitpunkt::lies(text).ok_or_else(|| format!("Testzeit unlesbar: {text}"))
    }

    fn tag(text: &str) -> Result<Datum, String> {
        Datum::lies(text).ok_or_else(|| format!("Testdatum unlesbar: {text}"))
    }

    #[test]
    fn journalbelege_ersetzen_weder_gateway_praxis_noch_die_abnahme() {
        let n = Nachweis {
            praxisproben: (Praxisprobe::Journalbeleg, Praxisprobe::Journalbeleg),
            ..Nachweis::default()
        };
        let reihe = Praxisreihe {
            anzahl: PRAXISTAGE,
            ..Praxisreihe::default()
        };
        let mut html = String::new();
        weg_zum_echtgeld(&mut html, Papierstand::Gelesen(&n, Some(&reihe)));
        assert!(html.contains("5 von 5"));
        assert_eq!(html.matches("Gateway-Praxis unbestätigt").count(), 2);
        assert!(html.contains("<dt>Technische Abnahme</dt><dd>Ausstehend</dd>"));
        assert!(html.contains("<dt>Deine Echtgeldfreigabe</dt><dd>Ausstehend</dd>"));
        assert!(!html.contains("class=\"gut\""));

        html.clear();
        let n = Nachweis {
            praxisproben: (Praxisprobe::StornoAusgefuehrt, Praxisprobe::Offen),
            ..Nachweis::default()
        };
        weg_zum_echtgeld(&mut html, Papierstand::Gelesen(&n, Some(&reihe)));
        assert!(html.contains("class=\"halt\">Halt · Stornoprobe wurde ausgeführt"));
        assert!(html.contains("<dt>Füllprobe</dt><dd>Ausstehend</dd>"));
    }

    #[test]
    fn fuellprobenhalt_zeigt_den_journalgrund_beim_richtigen_schritt() {
        let n = Nachweis {
            praxisproben: (
                Praxisprobe::Journalbeleg,
                Praxisprobe::FuellungAngehalten(Haltgrund::KeineAntwort),
            ),
            ..Nachweis::default()
        };
        let mut html = String::new();
        weg_zum_echtgeld(&mut html, Papierstand::Gelesen(&n, None));
        assert!(html.contains("<dt>Füllprobe</dt><dd><strong class=\"halt\">Halt · Füllprobe angehalten</strong> · Der Broker hat nicht geantwortet.</dd>"));
        assert!(html.contains(
            "<dt>Stornoprobe</dt><dd>Journalbeleg vorhanden · Gateway-Praxis unbestätigt</dd>"
        ));
    }

    #[test]
    fn praxistage_beruecksichtigen_auch_halt_ausserhalb_des_handels() -> Result<(), String> {
        let mut n = Nachweis::default();
        let freitag = tag("2026-12-11")?;
        let samstag = tag("2026-12-12")?;
        let montag = tag("2026-12-14")?;
        n.beobachte(samstag, ABGLEICH_HALT);
        n.beobachte(freitag, ABGLEICH_OK);
        assert_eq!(n.praxisreihe(freitag).anzahl, 1);
        assert_eq!(n.praxisreihe(samstag).anzahl, 0);
        assert_eq!(
            n.praxisreihe(montag).abbruch,
            Some((samstag, "Journalhalt"))
        );
        n.beobachte(montag, ABGLEICH_OK);
        assert_eq!(n.praxisreihe(montag).anzahl, 1);
        assert_eq!(n.praxisreihe(montag).beginn, Some(montag));
        Ok(())
    }

    #[test]
    fn journal_behaelt_halt_und_nullabruf_nach_neuem_lesevorgang() -> Result<(), String> {
        let ort = Ort::neu()?;
        let pfad = ort.0.join(JOURNAL);
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let montag = tag("2026-12-07")?;
        let dienstag = tag("2026-12-08")?;
        let mittwoch = tag("2026-12-09")?;
        let donnerstag = tag("2026-12-10")?;
        {
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            for (tag, text) in [
                (montag, format!("{ABGLEICH_OK}. Alter Saldenbericht")),
                (
                    dienstag,
                    [
                        ABGLEICH_OK.to_owned(),
                        format!("{ABGLEICH_KONTOSTRUKTUR}Partnerschaftskonto"),
                        format!("{ABGLEICH_AUSFUEHRUNGEN}2026-12-08T17:00:00Z 0"),
                    ]
                    .join(ABGLEICH_FELDTRENNER),
                ),
                (
                    mittwoch,
                    format!(
                        "{ABGLEICH_OK}{ABGLEICH_FELDTRENNER}{ABGLEICH_AUSFUEHRUNGEN}fehlt daten"
                    ),
                ),
                (
                    donnerstag,
                    format!("{ABGLEICH_HALT}{ABGLEICH_FELDTRENNER}{ABGLEICH_HALTGRUND}gateway"),
                ),
            ] {
                j.beobachte(tag, &text).map_err(|e| format!("{e:?}"))?;
            }
        }
        let n = nachweis(&ort.0, "DU12345").map_err(|e| format!("{e:?}"))?;
        assert_eq!(n.tage, BTreeSet::from([montag, dienstag, mittwoch]));
        assert_eq!(n.letzter_erfolg, Some(mittwoch));
        assert_eq!(
            n.letzter_halt,
            Some((donnerstag, sicherer_grund("gateway")))
        );
        assert_eq!(
            n.ausfuehrungstage,
            BTreeMap::from([(dienstag, (zeit("2026-12-08T17:00:00Z")?, 0))])
        );
        assert_eq!(
            n.letzter_ausfuehrungsfehler,
            sicherer_grund("daten").map(|g| (mittwoch, g))
        );
        assert_eq!(
            n.kontostruktur,
            Some((dienstag, Some("Partnerschaftskonto".to_owned())))
        );
        assert_eq!(
            n.ausfuehrungsluecken(zeit("2026-12-10T16:30:00Z")?),
            (2, vec![montag, mittwoch])
        );
        assert_eq!(
            n.ausfuehrungsluecken(zeit("2026-12-10T16:36:00Z")?),
            (3, vec![montag, mittwoch, donnerstag])
        );
        assert_eq!(
            n.ausfuehrungsluecken(zeit("2026-12-13T19:00:00Z")?),
            (4, vec![montag, mittwoch, donnerstag, tag("2026-12-11")?])
        );
        Ok(())
    }

    #[test]
    fn nur_eindeutige_ids_im_xetra_fenster_belegen_ausfuehrungen() -> Result<(), String> {
        let normal = tag("2026-12-29")?;
        let kurz = tag("2026-12-30")?;
        let feiertag = tag("2026-12-31")?;
        for (tag, nachweis) in [
            (normal, "2026-12-29T16:35:00Z 0"),
            (normal, "2026-12-29T23:00:00Z 0"),
            (normal, "2026-12-29T17:00:00Z 2 id1 id1"),
            (normal, "2026-12-29T17:00:00Z 1 -id"),
            (normal, "2026-12-29T17:00:00Z 2 id1"),
            (normal, "2026-12-29T17:00:00Z 129"),
            (kurz, "2026-12-30T13:05:00Z 0"),
            (feiertag, "2026-12-31T19:00:00Z 0"),
        ] {
            assert_eq!(ausfuehrungsnachweis(tag, nachweis), None, "{nachweis}");
        }
        assert_eq!(
            ausfuehrungsnachweis(kurz, "2026-12-30T13:06:00Z 2 123.x-5_6 789.3"),
            Some((zeit("2026-12-30T13:06:00Z")?, 2))
        );
        Ok(())
    }

    #[test]
    fn speichert_keine_fremden_haltgruende_oder_kontostrukturen_im_nachweis() -> Result<(), String>
    {
        let tag = tag("2026-12-07")?;
        let mut n = Nachweis::default();
        let text = [
            ABGLEICH_HALT.to_owned(),
            format!("{ABGLEICH_HALTGRUND}Broker meldet DU12345"),
            format!("{ABGLEICH_KONTOSTRUKTUR}<script>"),
            format!("{ABGLEICH_AUSFUEHRUNGEN}fehlt <script>"),
        ]
        .join(ABGLEICH_FELDTRENNER);
        n.beobachte(tag, &text);
        assert_eq!(n.letzter_halt, Some((tag, None)));
        assert_eq!(n.kontostruktur, Some((tag, None)));
        assert_eq!(n.letzter_ausfuehrungsfehler, None);
        Ok(())
    }

    #[test]
    fn aktive_fruehplaene_warnen_am_tatsaechlichen_xetra_schluss() -> Result<(), String> {
        let normal = zeit("2026-12-29T17:00:00Z")?;
        let kurz = zeit("2026-12-30T17:00:00Z")?;
        let plan = Plan {
            aktiv: true,
            uhrzeit: (15, 0),
        };
        assert!(plan_vor_ausfuehrungsfenster(plan, normal));
        assert!(!plan_vor_ausfuehrungsfenster(plan, kurz));
        assert_eq!(Plan::default().uhrzeit, (18, 0));
        assert!(!plan_vor_ausfuehrungsfenster(
            Plan {
                aktiv: true,
                ..Plan::default()
            },
            normal
        ));
        Ok(())
    }
}
