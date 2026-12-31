//! Der einzelne Dienst-Arbeiter schreibt den Papiervergleich. Anzeige und Export
//! akzeptieren nur eine vollständige, aus dem Papierjournal reproduzierbare Folge.
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

use crate::analyse::verkaufsbestand::schatten;
use depot_journal::Stand;
use depot_kern::{Boerse, Cent, Datum, Zeitpunkt};
use depot_lage::papiervergleich::{Messung, START, Tag, Wert, messen};

mod auswahl;
mod steuer;
mod tafel;
mod trennschaerfe;
mod urteil;
mod wechsel;

const PRUEFUNG: &str = "Wir zählen nur Xetra-Tage. Auch an reinen US-Handelstagen muss der Papierabschluss vorliegen. Nach 125 Xetra-Handelstagen prüfen wir den mittleren Unterschied der logarithmischen Tagesrenditen einmalig gegen beide Maßstäbe. Einseitiger Test mit Newey-West-Standardfehler (Lag 5). Die Schwelle t > 1,75 wurde für unabhängige normalverteilte Tageswerte bei nominal 5 % kalibriert. Bei zeitlich abhängigen Renditen können Fehlalarme häufiger sein. Wir stoppen, sobald der e-Wert für einen Nachteil gegen R0 oder R3 mindestens 20 erreicht. Diese Risikoschwelle gilt je Vergleich. Für beide zusammen kann die Fehlalarmquote über 5 % liegen. Der Stopp bezieht sich auf das Verhältnis der Wachstumsfaktoren. Die Hauptprüfung der logarithmischen Renditen entfällt dann. Keine Freigabe für Echtgeld.";

const DATEI: &str = "papier/vergleich-v3.tsv";
const KOPF: &str = "DepotSchlopf-Papiervergleich-v3";
const FEHLER: &str = "Papiervergleich nicht lesbar";
const BRUCH: &str = "Die gespeicherten Tage stimmen nicht mit den Belegen überein";
const MODELL: &str = "Modell mit ganzen Stücken, Spread und Tiered-Gebühren. In der Hauptprüfung gelten Schlusswerte vor Steuern. Die Verkaufsprobe wird separat berechnet. R2 nutzt die gemeinsamen Kaufideen mit ihren Limits ab dem Zeitpunkt des Vorschlags. R3 wählt zum Wissensstichtag die drei stärksten Werte über 20 Tage mit Standardlimit. Der Vergleich erfasst Titelauswahl, Limit und Zeitpunkt gemeinsam. R2 priorisiert Zielgewicht, dann erwarteten Ertrag nach Kosten, dann ISIN. Je bis zu drei gleich gewichtete Positionen mit demselben Schutzstopp. Nur die drei bestplatzierten gültigen Werte je Beratung starten die fünf Börsentage neu. Weitere Ziele können freie Plätze füllen. R2 trägt alle gebuchten Papier-KI-Kosten. R2-D und R2-M zeigen nur die Erstmeinungen und Kosten von Dachs bzw. Maus, ohne eigenes Urteil. Tage ohne Erstmeinung zählen als Lücke. Frühere Aufträge und Haltefristen gelten weiter.";

fn kopf(start: Datum) -> String {
    kopf_fuer(start, KOPF, START)
}
fn kopf_fuer(start: Datum, kennung: &str, kapital: Cent) -> String {
    format!(
        "{kennung}\t{start}\t{}\tCent\tModell Tiered und Spread\nTag\tR0\tBar0\tGeb0\tR1\tBar1\tGeb1\tR2\tBar2\tGeb2\tR3\tBar3\tGeb3\tKI\tR2-Start\tR2-R0\tR2-R3\tBelege\n",
        kapital.0
    )
}

fn text(m: &Messung) -> Result<String, &'static str> {
    text_fuer(m, KOPF, START)
}
fn text_fuer(m: &Messung, kennung: &str, kapital: Cent) -> Result<String, &'static str> {
    let mut s = kopf_fuer(m.start, kennung, kapital);
    for t in &m.tage {
        let _ = write!(s, "{}", t.tag);
        for w in [&t.halten, &t.regel, &t.forschung, &t.mechanisch] {
            let _ = write!(s, "\t{}\t{}\t{}", w.netto.0, w.bar.0, w.gebuehren.0);
        }
        let _ = write!(s, "\t{}", t.ki.0);
        for basis in [kapital, t.halten.netto, t.mechanisch.netto] {
            let _ = write!(
                s,
                "\t{}",
                t.forschung.netto.checked_sub(basis).ok_or(BRUCH)?.0
            );
        }
        let _ = writeln!(s, "\t{}", t.gruende.join(" · "));
    }
    Ok(s)
}

fn mit_stichtag(m: &Messung, stand: &Stand) -> Result<String, &'static str> {
    let mut protokoll = text(m)?;
    let Some((tag, _, _)) = stand
        .begruendungen()
        .iter()
        .find(|(_, wer, _)| wer == "EUNL-Quote")
    else {
        return Ok(protokoll);
    };
    if let Some(t) = m.tage.iter().find(|t| t.tag >= *tag) {
        let zeile = format!("\n{}\t", t.tag);
        // Eine bereits geschriebene Tageszeile bleibt unverändert, auch
        // wenn die erste Quote erst nach dem Abschluss ins Journal kommt.
        let beginn = protokoll
            .find(&zeile)
            .ok_or(BRUCH)?
            .checked_add(1)
            .ok_or(BRUCH)?;
        let laenge = protokoll
            .get(beginn..)
            .and_then(|rest| rest.find('\n'))
            .ok_or(BRUCH)?;
        let pos = beginn.checked_add(laenge).ok_or(BRUCH)?;
        protokoll.insert_str(pos, &format!("\n# {tag}\tEUNL-Quote in der Papierberatung"));
    }
    Ok(protokoll)
}

fn lies(protokoll: &File) -> Result<String, &'static str> {
    if protokoll.metadata().map_err(|_| FEHLER)?.len() > 16 * 1024 * 1024 {
        return Err(FEHLER);
    }
    let mut s = String::new();
    protokoll
        .take(16 * 1024 * 1024 + 1)
        .read_to_string(&mut s)
        .map_err(|_| FEHLER)?;
    Ok(s)
}

fn anfang(alt: &str) -> Result<Datum, &'static str> {
    let tag = alt
        .lines()
        .next()
        .and_then(|zeile| zeile.split('\t').nth(1))
        .and_then(Datum::lies)
        .filter(|tag| Boerse::Xetra.handelstag(*tag))
        .ok_or(BRUCH)?;
    if !alt.starts_with(&kopf(tag)) || !alt.ends_with('\n') {
        return Err(BRUCH);
    }
    Ok(tag)
}

// Nach dem Papierabschluss können bis zum Frankfurter Tageswechsel weitere
// KI-Kosten anfallen. Nur frühere Tage gehören ins Protokoll und in die Auswertung.
struct Tagesstand {
    fest: Messung,
    vorlaeufig: Option<Tag>,
}

fn tagesstand(stand: &Stand, start: Datum, jetzt: Zeitpunkt) -> Result<Tagesstand, &'static str> {
    let heute = jetzt.frankfurt_tag().ok_or(FEHLER)?;
    let mut fest = messen(stand, start, jetzt);
    let vorlaeufig = if fest.tage.last().is_some_and(|t| t.tag == heute) {
        fest.tage.pop()
    } else {
        None
    };
    Ok(Tagesstand { fest, vorlaeufig })
}

fn ergaenze(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> Result<(), &'static str> {
    fs::create_dir_all(daten.join("papier")).map_err(|_| FEHLER)?;
    let wechsel = wechsel::beginn(stand, jetzt)?;
    let protokoll = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(daten.join(DATEI))
        .map_err(|_| FEHLER)?;
    ergaenze_datei(protokoll, stand, jetzt, wechsel)
}

fn ergaenze_datei(
    mut protokoll: File,
    stand: &Stand,
    jetzt: Zeitpunkt,
    wechsel: Datum,
) -> Result<(), &'static str> {
    protokoll.try_lock().map_err(|_| FEHLER)?;
    let ergebnis = schreibe_rest(&mut protokoll, stand, jetzt, wechsel);
    // Ein gleichzeitig gestarteter Prozess kann kurz denselben offenen
    // Dateizugriff erben. Die Sperre vor der Rückgabe ausdrücklich lösen.
    protokoll.unlock().map_err(|_| FEHLER)?;
    ergebnis
}

fn schreibe_rest(
    protokoll: &mut File,
    stand: &Stand,
    jetzt: Zeitpunkt,
    wechsel: Datum,
) -> Result<(), &'static str> {
    let alt = lies(protokoll)?;
    let start = if alt.is_empty() {
        wechsel
    } else {
        wechsel::pruefe(wechsel, &alt)?
    };
    let neu = mit_stichtag(&tagesstand(stand, start, jetzt)?.fest, stand)?;
    let rest = neu.strip_prefix(&alt).ok_or(BRUCH)?;
    if !rest.is_empty() {
        protokoll
            .write_all(rest.as_bytes())
            .and_then(|()| protokoll.sync_data())
            .map_err(|_| FEHLER)?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Schreiber {
    zuletzt: Option<(Datum, usize, bool, bool)>,
}

impl Schreiber {
    pub fn aktualisiere(&mut self, daten: &Path, stand: &Stand, zeilen: usize, jetzt: Zeitpunkt) {
        let Some(tag) = jetzt.frankfurt_tag() else {
            return;
        };
        let vorbei = |b: Boerse| b.schluss(tag).is_some_and(|s| s <= jetzt);
        let standort = (tag, zeilen, vorbei(Boerse::Xetra), vorbei(Boerse::Nyse));
        if self.zuletzt == Some(standort)
            || stand.toepfe().is_empty()
            || depot_lage::papiervergleich::auftragswechsel(stand).is_none()
        {
            return;
        }
        // Bei Schreibproblemen bleibt das Urteil offen. Der nächste Durchlauf versucht es erneut.
        if ergaenze(daten, stand, jetzt).is_ok() {
            self.zuletzt = Some(standort);
        }
    }
}

fn lesen(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> Result<Tagesstand, &'static str> {
    let wechsel = wechsel::beginn(stand, jetzt)?;
    let protokoll = File::open(daten.join(DATEI)).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Erster Dienstlauf steht aus"
        } else {
            FEHLER
        }
    })?;
    let alt = lies(&protokoll)?;
    let m = tagesstand(stand, wechsel::pruefe(wechsel, &alt)?, jetzt)?;
    if mit_stichtag(&m.fest, stand)? != alt {
        return Err(BRUCH);
    }
    Ok(m)
}

fn reihen(t: &Tag) -> [(&'static str, &Wert); 4] {
    [
        ("R0 · EUNL halten", &t.halten),
        ("R1 · EUNL nach Regel", &t.regel),
        ("R2 · KI-Auswahl", &t.forschung),
        ("R3 · Kursstärke ohne KI", &t.mechanisch),
    ]
}

fn schaetzung(wert: Option<Cent>) -> String {
    wert.map_or_else(|| "offen".into(), |w| differenz(w, START))
}

fn differenz(wert: Cent, basis: Cent) -> String {
    wert.checked_sub(basis)
        .map_or_else(|| "offen".into(), |w| w.to_string())
}

// Zerlegung des beobachteten Abstands bei denselben Stückzahlen und
// Ausführungspreisen. Keine fiktive Neuanlage ersparter Gebühren.
fn kostenvergleich(t: &Tag) -> Option<String> {
    let netto = t.forschung.netto.checked_sub(t.mechanisch.netto)?;
    let vorteil = t.mechanisch.gebuehren.checked_sub(t.forschung.gebuehren)?;
    let vorher = netto.checked_sub(vorteil)?.checked_add(t.ki)?;
    let gebuehren = match vorteil.cmp(&Cent::NULL) {
        std::cmp::Ordering::Greater => format!("R2 zahlte {vorteil} weniger Ordergebühren"),
        std::cmp::Ordering::Equal => "Beide zahlten gleich hohe Ordergebühren".into(),
        std::cmp::Ordering::Less => {
            let mehr = Cent::NULL.checked_sub(vorteil)?;
            format!("R2 zahlte {mehr} mehr Ordergebühren")
        }
    };
    Some(format!(
        "R2 gegenüber R3 bis {} · Vor Ordergebühren und KI-Kosten {vorher}, einschließlich Spread. {gebuehren}. KI-Kosten für R2 {}. Nettoabstand {netto}.",
        depot_lage::datum_text(t.tag),
        t.ki
    ))
}

fn verkaufsprobe(t: &Tag) -> String {
    let betrag = |w: &Wert| {
        w.nach_verkauf
            .map_or_else(|| "offen".into(), |v| differenz(v, START))
    };
    let r3 = if t.rang_vollstaendig {
        betrag(&t.mechanisch)
    } else {
        "offen".into()
    };
    format!(
        "Seit Start bei Modellverkauf am {} · R1 EUNL-Regel {} · R2 KI {} · R0 EUNL halten {} · R3 Kursstärke {r3}. Nach Modellspread und Gebühren, R2 einschließlich gebuchter KI-Kosten. Vor Steuern. Keine Verkaufsorder.",
        depot_lage::datum_text(t.tag),
        betrag(&t.regel),
        betrag(&t.forschung),
        betrag(&t.halten),
    )
}

fn standtext(m: &Messung) -> String {
    let letzte = m.tage.last().map_or_else(
        || "Noch kein vollständiger Tag".to_owned(),
        |t| {
            format!(
                "{} {} bis {}",
                m.tage.len(),
                if m.tage.len() == 1 {
                    "Handelstag"
                } else {
                    "Handelstage"
                },
                depot_lage::datum_text(t.tag)
            )
        },
    );
    if let Some((tag, grund)) = &m.offen {
        format!("{letzte} · OFFEN am {tag} · {grund}")
    } else if m.tage.last().is_some_and(|t| !t.rang_vollstaendig) {
        format!("{letzte} · R3 offen wegen fehlender Rangbelege")
    } else {
        letzte
    }
}

fn hinweis(t: &Tag) -> String {
    let rang = if t.rang_vollstaendig {
        ""
    } else {
        " R3 fehlen Rangbelege."
    };
    format!(
        "Vorläufig am {} · Bis zum Tageswechsel können KI-Kosten hinzukommen.{rang}",
        depot_lage::datum_text(t.tag)
    )
}

fn einzelzeile(stand: &Stand, start: Datum, t: &Tag, jetzt: Zeitpunkt) -> String {
    use depot_kern::TopfId;
    use depot_lage::papiervergleich::einzel::nachrechnen;
    let reihe = |topf| {
        let Ok(e) = nachrechnen(stand, topf, start, t.tag, jetzt) else {
            return "offen".to_owned();
        };
        let mut text = differenz(e.wert.netto, t.halten.netto);
        if let Some(tag) = e.luecken.last() {
            let _ = write!(
                text,
                " (Tage ohne Erstmeinung: {}, zuletzt {})",
                e.luecken.len(),
                depot_lage::datum_text(*tag)
            );
        }
        text
    };
    format!(
        "Netto gegen R0 bis {} · R2-D {} · R2-M {} · R2 gemeinsam {}",
        depot_lage::datum_text(t.tag),
        reihe(TopfId::A),
        reihe(TopfId::B),
        differenz(t.forschung.netto, t.halten.netto)
    )
}

pub(super) struct Anzeige {
    pub kurz: (String, String),
    pub verlauf: Vec<i64>,
}
pub(super) fn kurz(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> Option<Anzeige> {
    urteil::mit_verlauf(&lesen(daten, stand, jetzt).ok()?.fest)
}

pub(super) fn html(
    daten: &Path,
    stand: &Stand,
    zeilen: &[(depot_journal::Art, String)],
    jetzt: Zeitpunkt,
) -> String {
    let archiv = wechsel::archiv(daten, stand, zeilen, jetzt, None);
    let Tagesstand {
        fest: m,
        vorlaeufig,
    } = match lesen(daten, stand, jetzt) {
        Ok(m) => m,
        Err(e) => {
            return format!(
                "{archiv}<p>Papiervergleich offen · {e}</p>{}",
                schatten::html(stand, zeilen, jetzt, None)
            );
        }
    };
    let status = depot_lage::html::maskiere(&standtext(&m));
    let mut s = format!(
        "{archiv}<h4>Papiervergleich v3 ab {} · {START}</h4><p>{status}</p>",
        depot_lage::datum_text(m.start)
    );
    if let Some(t) = &vorlaeufig {
        let _ = write!(s, "<p>{}</p>", hinweis(t));
    }
    if let Some(t) = vorlaeufig.as_ref().or_else(|| m.tage.last()) {
        let _ = write!(s, "<p>{}</p>", einzelzeile(stand, m.start, t, jetzt));
        s.push_str(
            r#"<table><thead><tr><th>Reihe</th><th class="z">Seit Start</th></tr></thead><tbody>"#,
        );
        let steuer = steuer::verlauf(m.tage.iter().chain(vorlaeufig.as_ref()), true);
        let nach = steuer.get(&t.tag).copied().unwrap_or_default();
        for ((name, w), betrag) in reihen(t).into_iter().zip(nach) {
            let _ = write!(
                s,
                r#"<tr><th scope="row">{name}</th><td class="z">{}</td></tr>"#,
                differenz(w.netto, START)
            );
            let _ = write!(
                s,
                r#"<tr><td>nach Steuern (Schätzung)</td><td class="z">{}</td></tr>"#,
                schaetzung(betrag)
            );
        }
        let _ = write!(
            s,
            "</tbody></table><p>Steuer geschätzt, ohne Gewähr.</p><p>R2 gegenüber R0 {}<br>R2 gegenüber R3 {}<br>KI-Kosten {}</p>",
            differenz(t.forschung.netto, t.halten.netto),
            differenz(t.forschung.netto, t.mechanisch.netto),
            t.ki
        );
        s.push_str("<details><summary>Netto, Bargeld und Gebühren</summary>");
        for (name, w) in reihen(t) {
            let _ = write!(
                s,
                "<p><strong>{name}</strong><br>Netto {}<br>Bargeld {}<br>Gebühren {}</p>",
                w.netto, w.bar, w.gebuehren
            );
        }
        s.push_str("</details>");
    }
    let (urteil, kosten) = urteil::auswertung(&m);
    let _ = write!(
        s,
        "<h4>KI-Mehrwert</h4><p>{}</p>",
        depot_lage::html::maskiere(&urteil)
    );
    for zeile in trennschaerfe::zeilen(&m) {
        let _ = write!(s, "<p>{}</p>", depot_lage::html::maskiere(&zeile));
    }
    let (details, mut t) = depot_lage::papiervergleich::messpaket::mit_tafel(stand, &m, jetzt);
    let verkauf = schatten::html(stand, zeilen, jetzt, Some((&m, &mut t)));
    tafel::html(&mut s, &t);
    s.push_str(&verkauf);
    s.push_str("<details><summary>Kosten, Kaufideen und Echtprofil-Takt</summary>");
    for zeile in details {
        let _ = write!(s, "<p>{}</p>", depot_lage::html::maskiere(&zeile));
    }
    s.push_str("</details>");
    if let Some(text) = kosten {
        let _ = write!(
            s,
            "<details><summary>Wie viel erklären die Kosten?</summary><p>{}</p></details>",
            depot_lage::html::maskiere(&text)
        );
    }
    let _ = write!(
        s,
        "<details><summary>Berechnung und Prüfverfahren</summary><p>{PRUEFUNG}</p><p>{MODELL}</p></details>"
    );
    s
}

pub(super) fn bericht(
    daten: &Path,
    stand: &Stand,
    zeilen: &[(depot_journal::Art, String)],
    jetzt: Zeitpunkt,
    von: Datum,
    bis: Datum,
) -> String {
    let mut s = String::from("\n## Papiervergleich v3 mit 10.000 €\n\n");
    s.push_str(&wechsel::archiv(
        daten,
        stand,
        zeilen,
        jetzt,
        Some((von, bis)),
    ));
    let Tagesstand {
        fest: mut m,
        vorlaeufig,
    } = match lesen(daten, stand, jetzt) {
        Ok(m) => m,
        Err(e) => return format!("{s}OFFEN · {e}\n"),
    };
    if m.start > bis {
        s.push_str("Bis zum Berichtsende hat der Papiervergleich noch nicht begonnen.\n");
        return s;
    }
    // Der Bericht endet für Tabelle, Kosten und Urteil am selben Stichtag.
    // Das Startdatum des Versuchs bleibt unabhängig vom Tabellenanfang.
    m.tage.retain(|t| t.tag <= bis);
    m.offen = m.offen.filter(|(tag, _)| *tag <= bis);
    let im_zeitraum = |t: &&Tag| (von..=bis).contains(&t.tag);
    let heute = vorlaeufig.as_ref().filter(im_zeitraum);
    if let Some(t) = heute {
        let _ = writeln!(s, "{}\n", hinweis(t));
    }
    let tage = m.tage.iter().filter(im_zeitraum).chain(heute);
    if let Some(t) = tage.clone().next_back() {
        let _ = writeln!(s, "{}\n", einzelzeile(stand, m.start, t, jetzt));
    }
    let _ = writeln!(s, "Start {} · {}\n\n{MODELL}\n", m.start, standtext(&m));
    let (urteil, kosten) = urteil::auswertung(&m);
    s.push_str(&crate::analyse::bargeld::vergleich(&m, von));
    let _ = writeln!(s, "{urteil}\n");
    let (details, mut t) = depot_lage::papiervergleich::messpaket::mit_tafel(stand, &m, jetzt);
    let verkauf = schatten::forschung(stand, &m, von, bis, jetzt, &mut t);
    tafel::bericht(&mut s, &t);
    for zeile in trennschaerfe::zeilen(&m).into_iter().chain(details) {
        let _ = writeln!(s, "- {zeile}");
    }
    s.push('\n');
    if let Some(text) = kosten {
        let _ = writeln!(s, "{text}\n");
    }
    let _ = writeln!(s, "{PRUEFUNG}\n");
    s.push_str("| Tag | Reihe | Netto | Seit Start | Bargeld | Gebühren |\n|---|---|---:|---:|---:|---:|\n");
    let steuer = steuer::verlauf(m.tage.iter().chain(heute), false);
    for t in tage.clone() {
        let nach = steuer.get(&t.tag).copied().unwrap_or_default();
        for ((name, w), betrag) in reihen(t).into_iter().zip(nach) {
            let _ = writeln!(
                s,
                "| {} | {name} | {} | {} | {} | {} |",
                t.tag,
                w.netto,
                differenz(w.netto, START),
                w.bar,
                w.gebuehren
            );
            let _ = writeln!(
                s,
                "| {} | {name} nach Steuern (Schätzung) | {} | {} | – | – |",
                t.tag,
                betrag.map_or_else(|| "offen".into(), |v| v.to_string()),
                schaetzung(betrag)
            );
        }
    }
    s.push_str("\nSteuer geschätzt, ohne Gewähr. Export ohne persönlichen Freibetrag.\n\n");
    for t in tage {
        let _ = writeln!(
            s,
            "- {} · KI seit Start {} · R2 gegenüber R0 {} · gegenüber R3 {} · {}",
            t.tag,
            t.ki,
            differenz(t.forschung.netto, t.halten.netto),
            differenz(t.forschung.netto, t.mechanisch.netto),
            t.gruende.join(" · ")
        );
    }
    s.push_str(&verkauf);
    if let Some(letzter) = m.tage.last() {
        auswahl::anhaengen(&mut s, stand, von.max(m.start), bis.min(letzter.tag), jetzt);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{Journal, KursBeleg};
    use depot_kern::{Herkunft, Isin, Kurs, messlatte::ibkr::LANGFRIST};
    use depot_lage::papiervergleich::{ARCHIV_START, WECHSEL, archiv_messen};

    fn tag(t: u8) -> Result<Datum, String> {
        Datum::neu(2026, 12, t).ok_or_else(|| "Datum".into())
    }
    fn zeit(t: u8, h: u8) -> Result<Zeitpunkt, String> {
        Zeitpunkt::frankfurt(tag(t)?, h, 0, 0).ok_or_else(|| "Zeit".into())
    }
    fn kurs(j: &mut Journal, d: u8, cent: i64) -> Result<(), String> {
        kurs_am(j, tag(d)?, cent)
    }
    fn kurs_am(j: &mut Journal, datum: Datum, cent: i64) -> Result<(), String> {
        let schluss = Boerse::Xetra.schluss(datum).ok_or("Schluss")?;
        let etf = Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?;
        let k = Kurs::neu(Cent(cent), "EUR", datum, schluss, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        let b = KursBeleg::neu("alphavantage", schluss, b"Kurs", etf, k)?;
        j.belege_kurs(&b).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    fn beleg(j: &mut Journal, d: u8, cent: i64) -> Result<(), String> {
        kurs(j, d, cent)?;
        j.schliesse_ab(tag(d)?, START, &"a".repeat(64))
            .map_err(|e| format!("{e:?}"))
    }

    #[test]
    fn erstmeinungen_trennen_kosten_auch_ohne_kauf() -> Result<(), String> {
        use depot_journal::KiZweck;
        use depot_kern::{BeraterId, TopfId};
        use depot_lage::papiervergleich::einzel::nachrechnen;
        mit_journal("einzelkosten", |_, j| {
            let datum = tag(18)?;
            let jetzt = zeit(18, 19)?;
            let mut buche = |wer, tokens| -> Result<Cent, String> {
                let a = j
                    .reserviere_fuer(wer, datum, 1, KiZweck::Erstmeinung)
                    .map_err(|e| format!("{e:?}"))?
                    .abrechnung(tokens, 40)
                    .ok_or("Kosten")?;
                j.rechne_ki_ab(&a).map_err(|e| format!("{e:?}"))?;
                Ok(a.kosten())
            };
            let d = buche(BeraterId::Dachs, 12000)?;
            let m = buche(BeraterId::Maus, 110)?;
            assert_ne!(d, m);
            beleg(j, 18, 12000)?;
            let messung = messen(j.stand(), datum, jetzt);
            assert_eq!(messung.tage.first().map(|t| t.ki), d.checked_add(m));
            for (topf, kosten) in [(TopfId::A, d), (TopfId::B, m)] {
                let e = nachrechnen(j.stand(), topf, datum, datum, jetzt)?;
                assert_eq!(e.wert.bar, START);
                assert_eq!(Some(e.wert.netto), START.checked_sub(kosten));
                assert_eq!(e.luecken, [datum]);
            }
            Ok(())
        })
    }

    fn mit_journal(
        lauf: &str,
        probe: impl FnOnce(&Path, &mut Journal) -> Result<(), String>,
    ) -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("m1-{lauf}-{}", std::process::id()));
        fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let pfad = ort.join("journal.txt");
        let pruefung = (|| {
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            probe(&ort, &mut j)
        })();
        fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        pruefung
    }

    #[test]
    fn spaete_quote_haengt_stichtag_einmal_an() -> Result<(), String> {
        mit_journal("spaete-quote", |ort, j| {
            j.begruende(tag(21)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            beleg(j, 21, 12_200)?;
            let jetzt = zeit(22, 9)?;
            ergaenze(ort, j.stand(), jetzt)?;
            let lies = || fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string());
            let alt = lies()?;
            j.begruende(tag(21)?, "EUNL-Quote", "A 7000 Trend | Rückgang")
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), jetzt)?;
            ergaenze(ort, j.stand(), jetzt)?;
            assert_eq!(
                lies()?,
                format!("{alt}# 2026-12-21\tEUNL-Quote in der Papierberatung\n")
            );
            assert_eq!(lesen(ort, j.stand(), jetzt)?.fest.tage.len(), 1);
            Ok(())
        })
    }

    #[test]
    fn v3_markiert_nur_die_erste_ki_quote_nicht_den_statistikhinweis() -> Result<(), String> {
        mit_journal("v3-hinweis", |ort, j| {
            let lies = || fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string());
            j.begruende(tag(21)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            j.begruende(
                tag(21)?,
                "EUNL-Rückfall",
                "A 0 e ≥ 20 am 2026-12-18. Hinweis an beide KIs, keine feste Quote",
            )
            .map_err(|e| format!("{e:?}"))?;
            beleg(j, 21, 12_200)?;
            ergaenze(ort, j.stand(), zeit(22, 9)?)?;
            let vorher = lies()?;
            assert!(!vorher.contains("EUNL-Quote"));

            j.begruende(tag(22)?, "EUNL-Quote", "A 7000 Trend | Rückgang")
                .map_err(|e| format!("{e:?}"))?;
            beleg(j, 22, 12_300)?;
            ergaenze(ort, j.stand(), zeit(22, 19)?)?;
            assert_eq!(lies()?, vorher);
            ergaenze(ort, j.stand(), zeit(23, 9)?)?;
            let erste = lies()?;
            assert!(erste.starts_with(&vorher));
            assert!(erste.ends_with("# 2026-12-22\tEUNL-Quote in der Papierberatung\n"));

            j.begruende(tag(23)?, "EUNL-Quote", "A 3000 Rückgang | Trend")
                .map_err(|e| format!("{e:?}"))?;
            beleg(j, 23, 12_100)?;
            let jetzt = zeit(24, 9)?;
            ergaenze(ort, j.stand(), jetzt)?;
            ergaenze(ort, j.stand(), jetzt)?;
            let danach = lies()?;
            assert!(danach.starts_with(&erste));
            assert_eq!(
                danach.matches("EUNL-Quote in der Papierberatung").count(),
                1
            );
            assert_eq!(lesen(ort, j.stand(), jetzt)?.fest.tage.len(), 3);
            Ok(())
        })
    }

    #[test]
    fn auftrag_wechselt_einmal_und_erhaelt_die_alte_messung() -> Result<(), String> {
        mit_journal("auftrag-eunl", |ort, j| {
            let alt = ort.join("papier/vergleich-v1.tsv");
            fs::create_dir_all(ort.join("papier")).map_err(|e| e.to_string())?;
            beleg(j, 18, 12_000)?;
            let v1 = text_fuer(
                &archiv_messen(j.stand(), tag(18)?, zeit(19, 9)?),
                "DepotSchlopf-Papiervergleich-v1",
                ARCHIV_START,
            )?;
            fs::write(&alt, &v1).map_err(|e| e.to_string())?;
            assert!(ergaenze(ort, j.stand(), zeit(19, 9)?).is_err());
            assert!(!ort.join(DATEI).exists());
            j.begruende(tag(21)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            beleg(j, 21, 12_200)?;
            let jetzt = zeit(22, 9)?;
            ergaenze(ort, j.stand(), jetzt)?;
            j.begruende(tag(23)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(23, 9)?)?;
            let m = lesen(ort, j.stand(), jetzt)?.fest;
            assert_eq!(m.start, tag(21)?);
            assert_eq!(m.tage.len(), 1);
            assert_eq!(fs::read_to_string(&alt).map_err(|e| e.to_string())?, v1);
            assert!(html(ort, j.stand(), j.eintraege(), jetzt).contains("Auftrag geändert"));
            let export = bericht(ort, j.stand(), j.eintraege(), jetzt, tag(18)?, tag(18)?);
            assert!(export.contains("2026-12-18") && !export.contains("2026-12-21"));
            fs::write(ort.join(DATEI), kopf(tag(22)?)).map_err(|e| e.to_string())?;
            assert!(matches!(lesen(ort, j.stand(), jetzt), Err(BRUCH)));
            assert_eq!(ergaenze(ort, j.stand(), jetzt), Err(BRUCH));
            Ok(())
        })
    }

    #[test]
    fn ein_kurs_ersetzt_auch_nach_mitternacht_keinen_abschluss() -> Result<(), String> {
        mit_journal("mitternacht", |ort, j| {
            j.begruende(self::tag(18)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(18, 9)?)?;
            let datum = tag(18)?;
            kurs(j, 18, 12_000)?;
            for jetzt in [zeit(18, 19)?, zeit(19, 9)?] {
                ergaenze(ort, j.stand(), jetzt)?;
                let Tagesstand {
                    fest: m,
                    vorlaeufig,
                } = lesen(ort, j.stand(), jetzt)?;
                assert!(vorlaeufig.is_none());
                assert!(
                    m.tage.is_empty(),
                    "{jetzt}: {} Tage ohne Papierabschluss",
                    m.tage.len()
                );
                assert_eq!(m.offen.map(|(d, _)| d), Some(datum));
            }
            Ok(())
        })
    }

    #[test]
    fn us_tag_braucht_abschluss_aber_keine_eigene_xetra_zeile() -> Result<(), String> {
        mit_journal("us-handel", |ort, j| {
            let us = tag(24)?;
            assert!(!Boerse::Xetra.handelstag(us) && Boerse::Nyse.handelstag(us));
            j.begruende(tag(23)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(23, 9)?)?;
            beleg(j, 23, 12_000)?;
            let vor_schluss = zeit(24, 18)?;
            let schluss = Boerse::Nyse.schluss(us).ok_or("US-Schluss")?;
            assert!(vor_schluss < schluss);
            ergaenze(ort, j.stand(), vor_schluss)?;
            assert!(lesen(ort, j.stand(), vor_schluss)?.fest.offen.is_none());
            assert_eq!(
                lesen(ort, j.stand(), schluss)?.fest.offen.map(|(t, _)| t),
                Some(us)
            );
            let morgens = zeit(28, 9)?;
            ergaenze(ort, j.stand(), morgens)?;
            let vorher = lesen(ort, j.stand(), morgens)?.fest;
            assert_eq!(vorher.tage.len(), 1);
            assert_eq!(vorher.offen, Some((us, "Papierabschluss steht aus".into())));
            j.schliesse_ab(us, START, &"a".repeat(64))
                .map_err(|e| format!("{e:?}"))?;
            beleg(j, 28, 12_100)?;
            let abend = zeit(28, 23)?;
            ergaenze(ort, j.stand(), abend)?;
            let heute = lesen(ort, j.stand(), abend)?;
            assert_eq!(heute.fest.tage.len(), 1);
            assert_eq!(heute.vorlaeufig.map(|t| t.tag), Some(tag(28)?));
            let danach = zeit(29, 9)?;
            ergaenze(ort, j.stand(), danach)?;
            let nachher = lesen(ort, j.stand(), danach)?.fest;
            assert_eq!(nachher.offen, None);
            let tage: Vec<_> = nachher.tage.iter().map(|t| t.tag).collect();
            assert_eq!(tage, [tag(23)?, tag(28)?]);
            Ok(())
        })
    }

    #[test]
    fn spaeterer_abschluss_darf_die_us_luecke_nicht_verdecken() -> Result<(), String> {
        mit_journal("us-luecke", |ort, j| {
            j.begruende(tag(23)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(23, 9)?)?;
            beleg(j, 23, 12_000)?;
            beleg(j, 28, 12_100)?;
            let jetzt = zeit(29, 9)?;
            ergaenze(ort, j.stand(), jetzt)?;
            let m = lesen(ort, j.stand(), jetzt)?.fest;
            assert_eq!(m.tage.len(), 1);
            assert_eq!(m.offen.map(|(t, _)| t), Some(tag(24)?));
            let export = bericht(ort, j.stand(), j.eintraege(), jetzt, tag(23)?, tag(28)?);
            assert!(export.contains("1/125 Handelstage"));
            assert!(export.contains("OFFEN am 2026-12-24"));
            assert!(!export.contains("| 2026-12-28 |"));
            Ok(())
        })
    }

    #[test]
    fn spaete_neurokosten_veraendern_keine_feste_zeile() -> Result<(), String> {
        use depot_journal::neurofrage::{NeuroAuftragId, NeuroErgebnis, NeuroRunde};
        use depot_kern::{BeraterId, modelle::BeraterEinstellung};
        mit_journal("neuro", |ort, j| {
            j.begruende(self::tag(18)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(18, 9)?)?;
            beleg(j, 18, 12_000)?;
            ergaenze(ort, j.stand(), zeit(18, 19)?)?;
            let vorher = fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string())?;
            assert_eq!(vorher, kopf(tag(18)?));
            let wer = BeraterId::Maus;
            let id =
                NeuroAuftragId::neu(&"a".repeat(64), NeuroRunde::Erstfrage).ok_or("Kennung")?;
            let e = j
                .reserviere_neurofrage(&id, wer, tag(18)?, 1, BeraterEinstellung::standard(wer), 1)
                .map_err(|e| format!("{e:?}"))?;
            // Auch nach Mitternacht darf eine bloße Reservierung nicht als Preis zählen.
            let offen = lesen(ort, j.stand(), zeit(19, 0)?)?;
            assert!(offen.fest.tage.is_empty() && offen.vorlaeufig.is_none());
            assert_eq!(
                offen.fest.offen,
                Some((tag(18)?, "KI-Abrechnung offen".into()))
            );
            let nr = e.buchung();
            let rechnung = e.aufruf().abrechnung(12, 3).ok_or("Abrechnung")?;
            assert_eq!(rechnung.kosten(), Cent(1));
            j.belege_neuroergebnis(&NeuroErgebnis::neu(
                id,
                wer,
                nr,
                Err("Testantwort".into()),
                None,
                Some(rechnung),
            ))
            .map_err(|e| format!("{e:?}"))?;
            let abend = zeit(18, 21)?;
            ergaenze(ort, j.stand(), abend)?;
            let m = lesen(ort, j.stand(), abend)?;
            assert!(m.fest.tage.is_empty());
            assert_eq!(m.vorlaeufig.map(|t| t.ki), Some(Cent(1)));
            assert_eq!(
                fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string())?,
                vorher
            );
            for s in [
                html(ort, j.stand(), j.eintraege(), abend),
                bericht(ort, j.stand(), j.eintraege(), abend, tag(18)?, tag(18)?),
            ] {
                assert!(
                    s.contains("Vorläufig") && s.contains("9.999,99 €") && s.contains("0,01 €")
                );
            }
            for jetzt in [zeit(19, 0)?, zeit(19, 10)?] {
                ergaenze(ort, j.stand(), jetzt)?;
                let m = lesen(ort, j.stand(), jetzt)?;
                assert!(m.vorlaeufig.is_none());
                let [t] = m.fest.tage.as_slice() else {
                    return Err("Ein Tag erwartet".into());
                };
                assert_eq!((t.ki, t.forschung.netto), (Cent(1), Cent(999_999)));
            }
            let nachher = fs::read_to_string(ort.join(DATEI)).map_err(|e| e.to_string())?;
            assert!(nachher.starts_with(&vorher));
            assert_eq!(nachher.lines().count(), 3);
            Ok(())
        })
    }

    #[test]
    fn historischer_export_bleibt_am_stichtag_stehen() -> Result<(), String> {
        mit_journal("stichtag", |ort, j| {
            j.begruende(self::tag(18)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(18, 9)?)?;
            beleg(j, 18, 12_000)?;
            let freitag = tag(18)?;
            let montag = tag(21)?;
            let samstag = zeit(19, 9)?;
            ergaenze(ort, j.stand(), samstag)?;
            let vorher = bericht(ort, j.stand(), j.eintraege(), samstag, freitag, freitag);
            assert!(vorher.contains("1/125 Handelstage"));
            let abend = zeit(21, 19)?;
            ergaenze(ort, j.stand(), abend)?;
            // Auch ein offener Montag gehört nicht in den Freitagsbericht.
            assert_eq!(
                bericht(ort, j.stand(), j.eintraege(), abend, freitag, freitag),
                vorher
            );
            beleg(j, 21, 12_100)?;
            let dienstag = zeit(22, 9)?;
            ergaenze(ort, j.stand(), dienstag)?;
            assert_eq!(
                bericht(ort, j.stand(), j.eintraege(), dienstag, freitag, freitag),
                vorher
            );
            // Der Tabellenanfang darf den festen Versuchsbeginn nicht verschieben.
            let ab_montag = bericht(ort, j.stand(), j.eintraege(), dienstag, montag, montag);
            assert!(ab_montag.contains("2/125 Handelstage"));
            assert!(!ab_montag.contains(&format!("| {freitag} |")));
            let davor = bericht(ort, j.stand(), j.eintraege(), dienstag, tag(17)?, tag(17)?);
            assert!(davor.contains("noch nicht begonnen"));
            assert!(!davor.contains("/125 Handelstage"));
            Ok(())
        })
    }

    #[test]
    fn bericht_vor_dem_prueftag_kennt_das_ergebnis_noch_nicht() -> Result<(), String> {
        mit_journal("prueftag", |ort, j| {
            let start = tag(18)?;
            j.begruende(self::tag(18)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(18, 9)?)?;
            let mut datum = start;
            let mut tage = Vec::new();
            while tage.len() < 125 {
                if Boerse::Xetra.handelstag(datum) {
                    kurs_am(j, datum, 12_000)?;
                    tage.push(datum);
                }
                // Auch reine US-Tage brauchen einen Schlussbeleg. Nur Xetra zählt.
                if depot_kern::liste::handelstag(datum) {
                    j.schliesse_ab(datum, START, &"a".repeat(64))
                        .map_err(|e| format!("{e:?}"))?;
                }
                datum = datum.plus_tage(1).ok_or("Kalender")?;
            }
            assert!(j.stand().schlussbeleg(tag(24)?).is_some());
            assert!(!tage.contains(&tag(24)?));
            let prueftag = tage.pop().ok_or("Prüftag")?;
            let davor = tage.pop().ok_or("Vortag")?;
            let jetzt = Zeitpunkt::frankfurt(datum, 9, 0, 0).ok_or("Zeit")?;
            ergaenze(ort, j.stand(), jetzt)?;
            let alt = bericht(ort, j.stand(), j.eintraege(), jetzt, start, davor);
            let ganz = bericht(ort, j.stand(), j.eintraege(), jetzt, start, prueftag);
            assert!(ganz.contains("125/125 Handelstage"));
            assert!(!ganz.contains("Hauptprüfung offen"));
            assert!(alt.contains("124/125 Handelstage"));
            assert!(alt.contains("Hauptprüfung offen"));
            assert!(!alt.contains("125/125 Handelstage"));
            for zeile in ["Seit Start bei Modellverkauf am", "R2 gegenüber R3 bis"] {
                let am = |tag| format!("{zeile} {}", depot_lage::datum_text(tag));
                assert!(alt.contains(&am(davor)), "{zeile}");
                assert!(!alt.contains(&am(prueftag)));
                assert!(ganz.contains(&am(prueftag)));
            }
            Ok(())
        })
    }

    #[test]
    fn feiertag_und_spaeter_start() -> Result<(), String> {
        mit_journal("feiertag-v3", |ort, j| {
            assert!(ergaenze(ort, j.stand(), zeit(18, 18)?).is_err());
            assert!(!ort.join(DATEI).exists());
            j.begruende(tag(25)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(wechsel::beginn(j.stand(), zeit(25, 10)?)?, tag(28)?);
            assert_eq!(wechsel::beginn(j.stand(), zeit(30, 15)?)?, tag(28)?);
            Ok(())
        })
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn weiterer_dateideskriptor_haelt_schreibsperre_nicht_fest() -> Result<(), String> {
        mit_journal("sperre", |ort, j| {
            let pfad = ort.join("vergleich.tsv");
            let oeffnen = || {
                OpenOptions::new()
                    .read(true)
                    .append(true)
                    .create(true)
                    .open(&pfad)
                    .map_err(|e| e.to_string())
            };
            let jetzt = zeit(18, 9)?;
            let datei = oeffnen()?;
            // Wie bei einem parallelen Prozessstart bleibt vorübergehend
            // ein zweiter Verweis auf dieselbe geöffnete Datei bestehen.
            let kopie = datei.try_clone().map_err(|e| e.to_string())?;
            ergaenze_datei(datei, j.stand(), jetzt, tag(18)?)?;
            let zweite = oeffnen()?;
            zweite
                .try_lock()
                .map_err(|e| format!("Sperre nach Rückgabe: {e:?}"))?;
            // Eine fremde Sperre bleibt wirksam.
            assert_eq!(
                ergaenze_datei(oeffnen()?, j.stand(), jetzt, tag(18)?),
                Err(FEHLER)
            );
            drop(kopie);
            Ok(())
        })
    }

    #[test]
    fn neustart_luecke_wiederholung_und_abweichender_beleg() -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-m1-{}", std::process::id()));
        fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let probe = (|| -> Result<(), String> {
            let pfad = ort.join("journal.txt");
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            j.begruende(self::tag(18)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(&ort, j.stand(), zeit(18, 9)?)?;
            let aus = ort.join(DATEI);
            let inhalt = || fs::read_to_string(&aus).map_err(|e| e.to_string());
            assert_eq!(inhalt()?, kopf(tag(18)?));
            ergaenze(&ort, j.stand(), zeit(18, 18)?)?;
            assert!(lesen(&ort, j.stand(), zeit(18, 18)?)?.fest.offen.is_some());
            assert_eq!(inhalt()?, kopf(tag(18)?));
            beleg(&mut j, 18, 12_000)?;
            ergaenze(&ort, j.stand(), zeit(18, 19)?)?;
            assert_eq!(inhalt()?, kopf(tag(18)?));
            drop(j);
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            ergaenze(&ort, j.stand(), zeit(18, 20)?)?;
            assert_eq!(inhalt()?, kopf(tag(18)?));
            ergaenze(&ort, j.stand(), zeit(19, 0)?)?;
            let erster = inhalt()?;
            assert_eq!(erster.lines().count(), 3);
            ergaenze(&ort, j.stand(), zeit(20, 21)?)?;
            assert_eq!(inhalt()?, erster);
            beleg(&mut j, 21, 12_100)?;
            // Das Journal hält eine exklusive Dateisperre. Vor dem unabhängigen
            // Bytevergleich den Stand übernehmen und den Journalzugriff beenden.
            let stand = j.stand().clone();
            let zeilen = j.eintraege().to_vec();
            drop(j);
            let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
            let abend = zeit(21, 19)?;
            ergaenze(&ort, &stand, abend)?;
            assert_eq!(inhalt()?, erster);
            let zwischenstand = lesen(&ort, &stand, abend)?;
            assert_eq!(zwischenstand.fest.tage.len(), 1);
            assert_eq!(zwischenstand.vorlaeufig.map(|t| t.tag), Some(tag(21)?));
            let alt = bericht(&ort, &stand, &zeilen, abend, tag(18)?, tag(18)?);
            assert!(!alt.contains("Vorläufig") && !alt.contains("10.072,78 €"));
            let jetzt = zeit(22, 9)?;
            ergaenze(&ort, &stand, jetzt)?;
            let folge = inhalt()?;
            assert!(folge.starts_with(&erster));
            assert_eq!(folge.lines().count(), 4);
            let anzeige = html(&ort, &stand, &zeilen, jetzt);
            let export = bericht(&ort, &stand, &zeilen, jetzt, tag(18)?, tag(21)?);
            assert_eq!(anzeige.matches("nach Steuern (Schätzung)").count(), 4);
            assert_eq!(export.matches("nach Steuern (Schätzung)").count(), 8);
            assert!(!export.contains("DEPOTSCHLOPF_FREIBETRAG"));
            for text in [
                "R0",
                "R1",
                "R2",
                "R3",
                "10.072,78 €",
                "Tiered",
                "Hauptprüfung offen",
                "2/125 Handelstage",
                "Netto gegen R0",
                "R2-D",
                "R2-M",
                "Tage ohne Erstmeinung: 2",
                "Seit Start bei Modellverkauf",
                "Newey-West",
            ] {
                assert!(anzeige.contains(text) && export.contains(text), "{text}");
            }
            assert_eq!(vorher, fs::read(&pfad).map_err(|e| e.to_string())?);
            fs::write(&aus, folge.trim_end()).map_err(|e| e.to_string())?;
            assert_eq!(ergaenze(&ort, &stand, jetzt), Err(BRUCH));
            assert!(lesen(&ort, &stand, jetzt).is_err());
            assert_eq!(inhalt()?, folge.trim_end());
            Ok(())
        })();
        fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        probe
    }

    #[test]
    fn weniger_gebuehren_koennen_einen_rueckstand_umkehren() -> Result<(), String> {
        let wert = |netto, kosten| Wert {
            steuerbelege: Vec::new(),
            nach_verkauf: None,
            netto: Cent(netto),
            bar: Cent::NULL,
            gebuehren: Cent(kosten),
        };
        let mut t = Tag {
            tag: tag(18)?,
            halten: wert(100_000, 150),
            regel: wert(100_000, 150),
            forschung: wert(94_489, 5_250),
            mechanisch: wert(84_119, 15_750),
            ki: Cent(18),
            gruende: Vec::new(),
            rang_vollstaendig: true,
        };
        let text = kostenvergleich(&t).ok_or("Vergleich")?;
        assert!(text.contains("KI-Kosten -1,12 €") && text.contains("105,00 € weniger"));
        assert!(text.contains("Nettoabstand 103,70 €"));
        std::mem::swap(&mut t.forschung, &mut t.mechanisch);
        t.ki = Cent::NULL;
        let text = kostenvergleich(&t).ok_or("Gegenrichtung")?;
        assert!(text.contains("105,00 € mehr") && text.contains("Nettoabstand -103,70 €"));
        Ok(())
    }

    #[test]
    fn erst_abgerechnete_papierkosten_in_r2_ohne_getrennte_simulation() -> Result<(), String> {
        use depot_journal::KiZweck;
        use depot_kern::BeraterId;

        mit_journal("m2-kosten", |ort, j| {
            let fehler = |e| format!("{e:?}");
            let tag = tag(18)?;
            let jetzt = zeit(18, 19)?;
            j.begruende(self::tag(18)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(18, 9)?)?;
            let beratung = j
                .reserviere_fuer(BeraterId::Maus, tag, 1, KiZweck::Erstmeinung)
                .map_err(|e| format!("{e:?}"))?;
            let aufwand = beratung.abrechnung(110, 40).ok_or("Beratung")?;
            let simulation = j
                .reserviere_fuer(BeraterId::Dachs, tag, 1, KiZweck::Simulation)
                .map_err(|e| format!("{e:?}"))?
                .abrechnung(110, 40)
                .ok_or("Simulation")?;
            assert!(aufwand.kosten() > Cent::NULL && simulation.kosten() > Cent::NULL);
            j.rechne_ki_ab(&simulation).map_err(fehler)?;
            beleg(j, 18, 12_000)?;
            ergaenze(ort, j.stand(), jetzt)?;
            let offen = lesen(ort, j.stand(), jetzt)?.fest;
            assert!(offen.tage.is_empty());
            assert_eq!(offen.offen, Some((tag, "KI-Abrechnung offen".into())));
            j.rechne_ki_ab(&aufwand).map_err(fehler)?;
            ergaenze(ort, j.stand(), jetzt)?;
            let abend = lesen(ort, j.stand(), jetzt)?;
            assert!(abend.fest.tage.is_empty());
            assert_eq!(abend.vorlaeufig.map(|t| t.ki), Some(aufwand.kosten()));
            for ansicht in [
                html(ort, j.stand(), j.eintraege(), jetzt),
                bericht(ort, j.stand(), j.eintraege(), jetzt, tag, tag),
            ] {
                assert!(ansicht.contains("Vorläufig"));
                assert!(ansicht.contains("Noch kein vollständiger Vergleichstag"));
                assert!(!ansicht.contains("1/125 Handelstage"));
            }
            let jetzt = zeit(19, 0)?;
            ergaenze(ort, j.stand(), jetzt)?;
            let tagesstand = lesen(ort, j.stand(), jetzt)?;
            assert!(tagesstand.vorlaeufig.is_none());
            let messung = tagesstand.fest;
            assert_eq!(messung.tage.len(), 1);
            let erster = messung.tage.first().ok_or("Abrechnung fehlt")?;
            assert_eq!(erster.ki, aufwand.kosten());
            assert_eq!(erster.forschung.netto.checked_add(erster.ki), Some(START));
            assert_eq!(erster.mechanisch.netto, START);
            let (text, kosten) = urteil::auswertung(&messung);
            assert!(text.contains("1/125 Handelstage"));
            assert!(text.contains("R2 Verlust") && text.contains("Hauptprüfung offen"));
            let kosten = kosten.ok_or("Kostenvergleich fehlt")?;
            assert!(kosten.contains("KI-Kosten 0,00 €") && kosten.contains("gleich hohe"));
            for zeile in [text, kosten] {
                assert!(html(ort, j.stand(), j.eintraege(), jetzt).contains(&zeile));
                assert!(bericht(ort, j.stand(), j.eintraege(), jetzt, tag, tag).contains(&zeile));
            }
            Ok(())
        })
    }
    #[test]
    fn papierdepot_ab_v2_bleibt_im_kurzen_export_vollstaendig() -> Result<(), String> {
        use depot_kern::{BeraterId, Topf, TopfId};
        mit_journal("papierdepot-v2", |ort, j| {
            let fehler = |e| format!("{e:?}");
            for id in [TopfId::A, TopfId::B] {
                let topf = Topf::neu(id, Cent(500_000)).map_err(|e| format!("{e:?}"))?;
                j.setze_topf(&topf).map_err(fehler)?;
            }
            j.begruende(
                tag(18)?,
                "Papiertag",
                "Auftrag geändert · EUNL nach allen Kosten (V2).",
            )
            .map_err(fehler)?;
            beleg(j, 18, 12_000)?;
            let mut ki = Cent::NULL;
            for wer in [BeraterId::Maus, BeraterId::Dachs] {
                let a = j
                    .reserviere_fuer(wer, tag(21)?, 1, depot_journal::KiZweck::Erstmeinung)
                    .map_err(|e| format!("{e:?}"))?
                    .abrechnung(110, 40)
                    .ok_or("Kosten")?;
                j.rechne_ki_ab(&a).map_err(fehler)?;
                ki = ki.checked_add(a.kosten()).ok_or("Summe")?;
            }
            beleg(j, 21, 12_100)?;
            let z = zeit(22, 9)?;
            let alt = ort.join("papier/vergleich-v2.tsv");
            fs::create_dir_all(ort.join("papier")).map_err(|e| e.to_string())?;
            let gold = text_fuer(
                &archiv_messen(j.stand(), tag(18)?, z),
                "DepotSchlopf-Papiervergleich-v2",
                ARCHIV_START,
            )?;
            fs::write(&alt, &gold).map_err(|e| e.to_string())?;
            let netto = Cent(-8300).checked_sub(ki).ok_or("Abstand")?;
            for aus in [
                html(ort, j.stand(), j.eintraege(), z),
                bericht(ort, j.stand(), j.eintraege(), z, tag(21)?, tag(21)?),
            ] {
                assert!(
                    aus.contains(&format!("Start {} · Nettoabstand {netto}", Cent(1_000_000))),
                    "{aus}"
                );
                assert!(aus.contains(&format!("KI-Kosten {ki} (")));
                assert!(aus.contains("Ordergebühren 0,00 € (0,00 % p.a.)"));
            }
            assert_eq!(fs::read(&alt).map_err(|e| e.to_string())?, gold.as_bytes());
            assert!(!ort.join(DATEI).exists());
            Ok(())
        })
    }

    #[test]
    fn p1_gold() -> Result<(), String> {
        mit_journal("p1-gold", |ort, j| {
            let alt = ort.join("papier/vergleich-v2.tsv");
            fs::create_dir_all(ort.join("papier")).map_err(|e| e.to_string())?;
            j.begruende(
                tag(18)?,
                "Papiertag",
                "Auftrag geändert · EUNL nach allen Kosten (V2).",
            )
            .map_err(|e| format!("{e:?}"))?;
            let a = j
                .reserviere_fuer(
                    depot_kern::BeraterId::Maus,
                    tag(18)?,
                    1,
                    depot_journal::KiZweck::Erstmeinung,
                )
                .map_err(|e| format!("{e:?}"))?
                .abrechnung(110, 40)
                .ok_or("Kosten")?;
            j.rechne_ki_ab(&a).map_err(|e| format!("{e:?}"))?;
            beleg(j, 18, 12000)?;
            beleg(j, 21, 12100)?;
            let z = zeit(22, 9)?;
            let gold = "DepotSchlopf-Papiervergleich-v2\t2026-12-18\t100000\tCent\tModell Tiered und Spread\nTag\tR0\tBar0\tGeb0\tR1\tBar1\tGeb1\tR2\tBar2\tGeb2\tR3\tBar3\tGeb3\tKI\tR2-Start\tR2-R0\tR2-R3\tBelege\n2026-12-18\t99802\t3802\t150\t99802\t3802\t150\t99999\t100000\t0\t100000\t100000\t0\t1\t-1\t197\t-1\tR0 EUNL +8 zu 120,06 € · R1 EUNL +8 zu 120,06 €\n2026-12-21\t100602\t3802\t150\t100602\t3802\t150\t99999\t100000\t0\t100000\t100000\t0\t1\t-1\t-603\t-1\tR1 Halten\n";
            assert_eq!(
                text_fuer(
                    &archiv_messen(j.stand(), tag(18)?, z),
                    "DepotSchlopf-Papiervergleich-v2",
                    ARCHIV_START
                )?,
                gold
            );
            fs::write(&alt, gold).map_err(|e| e.to_string())?;
            assert!(ergaenze(ort, j.stand(), z).is_err());
            assert!(!ort.join(DATEI).exists());
            assert!(html(ort, j.stand(), j.eintraege(), z).contains("99802"));
            j.begruende(tag(22)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            beleg(j, 22, 12000)?;
            beleg(j, 23, 12100)?;
            let z = zeit(24, 9)?;
            ergaenze(ort, j.stand(), z)?;
            let m = lesen(ort, j.stand(), z)?.fest;
            assert_eq!(m.start, tag(22)?);
            assert_eq!(m.tage.len(), 2);
            let [eins, zwei] = m.tage.as_slice() else {
                return Err("Zwei Tage erwartet".into());
            };
            assert_eq!(eins.ki, Cent::NULL);
            assert_eq!(eins.regel.netto, Cent(999_014));
            assert_eq!(zwei.forschung.netto, Cent(1_000_000));
            let vor = text(&m)?;
            ergaenze(ort, j.stand(), z)?;
            for ausgabe in [
                html(ort, j.stand(), j.eintraege(), z),
                bericht(ort, j.stand(), j.eintraege(), z, tag(18)?, tag(23)?),
            ] {
                assert!(ausgabe.contains("99802") && ausgabe.contains("V2"));
                assert!(ausgabe.contains("R2-E · Echtprofil-Takt · Orders 2"));
                assert!(ausgabe.contains("noch zu wenige Tage"));
                assert!(ausgabe.contains("Kaufzeitpunkt") && ausgabe.contains("noch zu früh"));
            }
            assert_eq!(fs::read(&alt).map_err(|e| e.to_string())?, gold.as_bytes());
            assert_eq!(
                fs::read(ort.join(DATEI)).map_err(|e| e.to_string())?,
                vor.as_bytes()
            );
            fs::write(&alt, gold.replace("99802", "99803")).map_err(|e| e.to_string())?;
            assert!(html(ort, j.stand(), j.eintraege(), z).contains("nicht prüfbar"));
            Ok(())
        })
    }

    #[test]
    fn p1_wochenblick_nach_fehlversuch_mit_beiden_beratern() -> Result<(), String> {
        mit_journal("p1-blick", |ort, j| {
            j.begruende(tag(21)?, "Papiertag", WECHSEL)
                .map_err(|e| format!("{e:?}"))?;
            ergaenze(ort, j.stand(), zeit(21, 9)?)?;
            for (d, beginn, ende) in [(21, 0, 2), (22, 2, 4), (23, 4, 6)] {
                let tag = tag(d)?;
                j.begruende(tag, "Schattenberatung", &format!("v1 Beginn 1 {beginn}"))
                    .map_err(|e| format!("{e:?}"))?;
                for (wer, topf) in [
                    (depot_kern::BeraterId::Maus, "B"),
                    (depot_kern::BeraterId::Dachs, "A"),
                ] {
                    let a = j
                        .reserviere_fuer(wer, tag, 1, depot_journal::KiZweck::Erstmeinung)
                        .map_err(|e| format!("{e:?}"))?
                        .abrechnung(110, 40)
                        .ok_or("Kosten")?;
                    j.rechne_ki_ab(&a).map_err(|e| format!("{e:?}"))?;
                    if d == 21 {
                        continue;
                    }
                    j.begruende(tag, "Schattenphase", &format!("v1 1 {topf} Erstmeinung"))
                        .map_err(|e| format!("{e:?}"))?;
                }
                if d != 21 {
                    j.begruende(tag, "Schattenphase", "v1 1 A Gemeinsam")
                        .map_err(|e| format!("{e:?}"))?;
                    let bereit = zeit(d, 12)?.sekunden();
                    j.begruende(
                        tag,
                        "Schattenkandidat",
                        &format!("v2 1 A Gemeinsam DE0005557508 3500 6 9500 - - - {bereit}"),
                    )
                    .map_err(|e| format!("{e:?}"))?;
                    let z = Boerse::Xetra.schluss(tag).ok_or("Zeit")?;
                    let k = Kurs::neu(Cent(9400), "EUR", tag, z, Herkunft::Quelle)
                        .map_err(|e| format!("{e:?}"))?;
                    let id = Isin::neu("DE0005557508").map_err(|e| format!("{e:?}"))?;
                    j.belege_kurs(&KursBeleg::neu("test", z, b"Kurs", id, k)?)
                        .map_err(|e| format!("{e:?}"))?;
                }
                j.begruende(tag, "Schattenberatung", &format!("v1 Ende 1 {ende}"))
                    .map_err(|e| format!("{e:?}"))?;
                beleg(j, d, 12000)?;
            }
            let z = zeit(24, 9)?;
            ergaenze(ort, j.stand(), z)?;
            let s = bericht(ort, j.stand(), j.eintraege(), z, tag(21)?, tag(23)?);
            let zeile = s.lines().find(|l| l.contains("R2-E")).ok_or("R2-E fehlt")?;
            assert!(
                zeile.contains("gemeinsame Beschlüsse 1")
                    && zeile.contains("KI 0,04 €")
                    && zeile.contains("Fehlversuche 1")
                    && zeile.contains("Orders 2")
                    && zeile.contains("KI 1,50 €"),
                "{zeile}"
            );
            Ok(())
        })
    }
}
