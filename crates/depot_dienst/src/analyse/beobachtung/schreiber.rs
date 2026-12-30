//! Beobachtung außerhalb des Handelsjournals. Rohstand am Tag selbst festhalten,
//! Nettostand erst nach Frankfurter Tageswechsel mit allen Papierbuchungen.
mod abend;
pub(super) mod lieferung;
mod s4;
#[cfg(test)]
mod s4probe;
use super::{Art, Boerse, Cent, Datum, Folge, Phase, Stand, Verfahren, WEGE, beginn, rechnung};
use depot_kern::{Zeitpunkt, abdruck::sha256_hex};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
};

const FEHLER: &str = "Paarbeleg fehlt oder ist unlesbar";
const BRUCH: &str = "Abweichender oder verspäteter Paarbeleg";
const MAX: u64 = 128 * 1024;
type Ergebnis<T> = Result<T, &'static str>;

fn lies(pfad: &Path) -> Ergebnis<String> {
    let meta = pfad.symlink_metadata().map_err(|_| FEHLER)?;
    if !meta.is_file() || meta.len() > MAX {
        return Err(FEHLER);
    }
    let mut text = String::new();
    fs::File::open(pfad)
        .and_then(|f| f.take(MAX.saturating_add(1)).read_to_string(&mut text))
        .map_err(|_| FEHLER)?;
    if text.lines().count() != 1 || !text.ends_with('\n') || text.len() > 131_072 {
        return Err(FEHLER);
    }
    Ok(text.trim_end().to_owned())
}

// Eine vorhandene, auch nur teilweise geschriebene Zeile niemals ersetzen.
fn binde(pfad: &Path, wert: &str, schreiben: bool) -> Ergebnis<()> {
    binde_mit(pfad, wert, schreiben, &[])
}

fn binde_mit(
    pfad: &Path,
    wert: &str,
    schreiben: bool,
    quellen: &[(String, Datum, String)],
) -> Ergebnis<()> {
    if schreiben && !pfad.try_exists().map_err(|_| FEHLER)? {
        let ordner = pfad.parent().ok_or(FEHLER)?;
        let daten = ordner
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .ok_or(FEHLER)?;
        let name = ordner.file_name().and_then(|n| n.to_str()).ok_or(FEHLER)?;
        let beleg = pfad.file_name().and_then(|n| n.to_str()).ok_or(FEHLER)?;
        let tag = if beleg == "start.fix" {
            wert.split_ascii_whitespace().nth(2)
        } else {
            beleg.split_once('.').map(|x| x.0)
        }
        .and_then(Datum::lies)
        .ok_or(FEHLER)?;
        let basis = format!("papier/bewaehrung/{name}/");
        let originale: Vec<_> = quellen
            .iter()
            .map(|(n, d, t)| {
                let pfad = if n.starts_with("lokale-ki/") {
                    n.clone()
                } else {
                    format!("{basis}{n}")
                };
                (pfad, *d, format!("{t}\n"))
            })
            .collect();
        depot_journal::lernstand::binde(daten, &format!("{basis}{beleg}"), tag, wert, &originale)
            .map_err(|_| FEHLER)?;
    }
    if lies(pfad)? != wert {
        return Err(BRUCH);
    }
    Ok(())
}

fn schluss(eintraege: &[(Art, String)], bis: Datum) -> BTreeMap<Datum, String> {
    eintraege
        .iter()
        .filter_map(|(art, inhalt)| {
            if *art != Art::Abschluss {
                return None;
            }
            let datum = Datum::lies(inhalt.split_once(';')?.0)?;
            (datum <= bis).then(|| (datum, inhalt.clone()))
        })
        .collect()
}

fn eingang(pfad: &Path, tag: Datum, jetzt: Option<Zeitpunkt>, soll: &str) -> Ergebnis<String> {
    let fix = pfad.join(format!("{tag}.roh"));
    let ende = Boerse::Xetra.schluss(tag).ok_or(BRUCH)?;
    if let Some(zeit) = jetzt.filter(|z| z.frankfurt_tag() == Some(tag) && *z >= ende)
        && !fix.try_exists().map_err(|_| FEHLER)?
    {
        let roh = soll;
        binde(&fix, &format!("{zeit} {roh}"), true)?;
    }
    let text = lies(&fix)?;
    let (ab, inhalt) = text.split_once(' ').ok_or(BRUCH)?;
    let zeit = Zeitpunkt::lies(ab).ok_or(BRUCH)?;
    if zeit.frankfurt_tag() != Some(tag) || zeit < ende || inhalt != soll {
        return Err(BRUCH);
    }
    Ok(text)
}

struct Lauf<'a> {
    stand: &'a Stand,
    tage: &'a BTreeMap<Datum, String>,
    bis: Datum,
    jetzt: Option<Zeitpunkt>,
    pfad: &'a Path,
    name: &'a str,
    art: Verfahren,
}

impl Lauf<'_> {
    fn start(&self) -> Ergebnis<String> {
        let fix = self.pfad.join("start.fix");
        if let Some(zeit) = self.jetzt
            && !fix.try_exists().map_err(|_| FEHLER)?
        {
            let tag = zeit.frankfurt_tag().ok_or(BRUCH)?;
            let plan = lies(&self.pfad.join("start.in"))?;
            if !plan.starts_with(&format!("{} {tag} Start ", self.name))
                || !Boerse::Xetra.handelstag(tag)
                || zeit >= Zeitpunkt::frankfurt(tag, 9, 0, 0).ok_or(BRUCH)?
            {
                return Err(BRUCH);
            }
            let (kern, option) = abend::trenne(&plan, self.art)?;
            if option.is_some() {
                s4::regel(kern)?;
            }
            let felder: Vec<_> = kern.split_ascii_whitespace().skip(2).collect();
            let start = beginn(tag, self.art, &felder).ok_or(BRUCH)?;
            if self.art == Verfahren::Lernteil && start.varianten < 2 {
                return Err(BRUCH);
            }
            Folge::neu(start).ok_or(BRUCH)?;
            binde_mit(
                &fix,
                &format!("{zeit} {plan}"),
                true,
                &[("start.in".into(), tag, plan)],
            )?;
        }
        lies(&fix)
    }

    fn vorgabe<'a>(&self, text: &'a str) -> Ergebnis<(Zeitpunkt, Datum, &'a str, Option<&'a str>)> {
        let (zeit, rest) = text.split_once(' ').ok_or(BRUCH)?;
        let zeit = Zeitpunkt::lies(zeit).ok_or(BRUCH)?;
        let tag = zeit.frankfurt_tag().ok_or(BRUCH)?;
        let plan = rest
            .strip_prefix(&format!("{} {tag} ", self.name))
            .ok_or(BRUCH)?;
        if zeit >= Zeitpunkt::frankfurt(tag, 9, 0, 0).ok_or(BRUCH)? || tag > self.bis {
            return Err(BRUCH);
        }
        let (plan, option) = abend::trenne(plan, self.art)?;
        if option.is_some() {
            s4::regel(plan)?;
            binde(&self.pfad.join("start.in"), rest, false)?;
        }
        Ok((zeit, tag, plan, option))
    }

    fn folge(&self) -> Ergebnis<Vec<(Art, String)>> {
        let text = self.start()?;
        let (zeit, tag, plan, option) = self.vorgabe(&text)?;
        let mut bestand = s4::Paar::neu(plan, option.is_some())?;
        let start = beginn(
            tag,
            self.art,
            &plan.split_ascii_whitespace().collect::<Vec<_>>(),
        )
        .ok_or(BRUCH)?;
        if self.art == Verfahren::Lernteil && start.varianten < 2 {
            return Err("S4-Varianten fehlen");
        }
        let mut folge = Folge::neu(start).ok_or(BRUCH)?;
        let mut werte = (start.kapital, start.kapital);
        let mut quellen = BTreeSet::new();
        let mut faelle = BTreeSet::new();
        let mut aus = Vec::new();
        let mut datum = tag;
        let mut vorher = tag;
        let mut beendet = false;
        let mut kette = sha256_hex(text.as_bytes());
        let letzter = if option.is_some() && self.jetzt.is_some() {
            depot_journal::lernstand::ausfall::letzter_abschluss(
                self.pfad.ancestors().nth(3).ok_or(BRUCH)?,
            )
            .map_err(|_| BRUCH)?
        } else {
            None
        };
        while datum <= self.bis {
            if Boerse::Xetra.handelstag(datum) {
                let jetzt = self.jetzt.filter(|_| Some(datum) > letzter);
                let heute = jetzt.is_some_and(|t| t.frankfurt_tag() == Some(datum));
                let (zeile, basis, ki) = if datum == tag {
                    (plan.to_owned(), text.clone(), Cent::NULL)
                } else {
                    let kopf = format!("{} {datum} {} ", self.name, folge.abdruck());
                    let lieferung = lieferung::Tag {
                        stand: self.stand,
                        pfad: self.pfad,
                        datum,
                        kopf: &kopf,
                        versionen: start.versionen,
                        kapital: werte,
                    };
                    let wahl = option
                        .map(|art| {
                            abend::plan(&lieferung, art, zeit, jetzt, folge.ausfall_erlaubt())
                        })
                        .transpose()?;
                    if heute && jetzt < Boerse::Xetra.schluss(datum) {
                        lieferung.bindung(jetzt, wahl.as_ref())?;
                        break;
                    }
                    let roh = if let Some(plan) = &wahl {
                        s4::paar(&lieferung, jetzt, plan, &mut bestand)?
                    } else {
                        let soll = lieferung.liefere(jetzt, &mut quellen)?;
                        eingang(self.pfad, datum, jetzt, &soll)?
                    };
                    if heute {
                        break;
                    }
                    let daten = roh
                        .split_once(' ')
                        .and_then(|(_, r)| r.strip_prefix(&kopf))
                        .ok_or(BRUCH)?;
                    let ki = rechnung::papierkosten(self.stand, vorher, datum)
                        .ok_or("KI-Kosten offen")?;
                    let paar = rechnung::abschluss(datum, self.art, werte, ki, daten, &mut faelle)
                        .ok_or("Kosten, Fälle oder Rang offen")?;
                    bestand.deckung(paar.alt, paar.neu)?;
                    werte = (paar.alt, paar.neu);
                    let (zeile, rueckfall) = netto(&mut folge, paar, wahl.as_ref(), bestand.div)?;
                    beendet = rueckfall;
                    (zeile, roh, ki)
                };
                let beleg = self.tage.get(&datum).ok_or("Papierabschluss fehlt")?;
                let satz = format!("{zeile} {}", folge.abdruck());
                kette = sha256_hex(format!("{kette}|{beleg}|{basis}|{}|{satz}", ki.0).as_bytes());
                let pfad = self.pfad.join(format!("{datum}.netto"));
                let darf = jetzt.is_some_and(|t| {
                    t.frankfurt_tag()
                        .is_some_and(|d| d == datum || Boerse::Xetra.bezugstag(d) == Some(datum))
                });
                binde(&pfad, &format!("{datum} {satz} {} {kette}", ki.0), darf)?;
                aus.push((
                    Art::Begruendung,
                    format!("{datum};Bewaehrung-{};{satz}", self.name),
                ));
                aus.push((Art::Abschluss, beleg.clone()));
                if beendet {
                    break;
                }
                vorher = datum;
            }
            datum = datum.plus_tage(1).ok_or(BRUCH)?;
        }
        Ok(aus)
    }
}

fn netto(
    folge: &mut Folge,
    paar: super::Abschluss,
    wahl: Option<&abend::Plan>,
    div: (Cent, Cent),
) -> Ergebnis<(String, bool)> {
    let (zeile, wechsel) = if let Some(abend::Plan::Ausfall(quelle)) = wahl {
        let satz = format!(
            "{quelle}|alt={}|neu={}|div_alt={}|div_neu={}",
            paar.alt.0, paar.neu.0, div.0.0, div.1.0
        );
        folge.ausfall(paar, &satz)?;
        (satz, None)
    } else {
        let rang = paar
            .rang
            .map_or_else(|| "-".into(), |(a, b)| format!("{a}:{b}"));
        (
            format!("Netto {} {} {} {rang}", paar.alt.0, paar.neu.0, paar.faelle),
            folge.buche(paar)?,
        )
    };
    Ok((zeile, wechsel.is_some_and(|w| w.phase == Phase::Zurueck)))
}

pub(super) fn lesen(
    daten: &Path,
    stand: &Stand,
    eintraege: &[(Art, String)],
    bis: Datum,
    name: &str,
    art: Verfahren,
) -> Ergebnis<String> {
    let pfad = daten.join("papier/bewaehrung").join(name);
    if !pfad.try_exists().map_err(|_| FEHLER)? {
        return super::auswerten(eintraege, bis, name, art);
    }
    let quelle = format!("Bewaehrung-{name}");
    if eintraege
        .iter()
        .any(|(a, w)| *a == Art::Begruendung && w.split(';').nth(1) == Some(quelle.as_str()))
    {
        return Err("Mehrere Paarquellen");
    }
    let tage = schluss(eintraege, bis);
    let lauf = Lauf {
        stand,
        tage: &tage,
        bis,
        jetzt: None,
        pfad: &pfad,
        name,
        art,
    };
    super::werte_folge(&lauf.folge()?, bis, name, art, true)
}

#[derive(Default)]
pub(crate) struct Schreiber {
    zuletzt: Option<i64>,
}
impl Schreiber {
    pub(crate) fn aktualisiere(
        &mut self,
        daten: &Path,
        stand: &Stand,
        eintraege: &[(Art, String)],
        jetzt: Zeitpunkt,
    ) {
        let Some(bis) = jetzt.frankfurt_tag() else {
            return;
        };
        let schritt = jetzt.sekunden().div_euclid(300);
        if self.zuletzt == Some(schritt) {
            return;
        }
        self.zuletzt = Some(schritt);
        let ordner = daten.join("papier/bewaehrung");
        if !ordner.is_dir() {
            return;
        }
        let mut tage = None;
        for (name, art, _) in WEGE {
            let pfad = ordner.join(name);
            if pfad.is_dir()
                && anstehend(&pfad, bis, jetzt)
                && depot_journal::lernstand::pruefe(daten, name).is_ok()
            {
                let lauf = Lauf {
                    stand,
                    tage: tage.get_or_insert_with(|| schluss(eintraege, bis)),
                    bis,
                    jetzt: Some(jetzt),
                    pfad: &pfad,
                    name,
                    art,
                };
                // Ein Fehler bleibt beim lesenden Export als offene Folge sichtbar.
                let _ = lauf.folge();
            }
        }
    }
}

// Ohne neue Eingabe oder fälligen Abschluss weder Journal noch Historie durchlaufen.
fn anstehend(pfad: &Path, tag: Datum, jetzt: Zeitpunkt) -> bool {
    if !pfad.join("start.fix").is_file() {
        return pfad.join("start.in").is_file()
            && Zeitpunkt::frankfurt(tag, 9, 0, 0).is_some_and(|t| jetzt < t);
    }
    let hat = |d: Datum, endung: &str| pfad.join(format!("{d}.{endung}")).is_file();
    if pfad.ends_with("S4")
        && lies(&pfad.join("start.fix")).is_ok_and(|s| s.contains(" S4-v1:"))
        && [Some(tag), Boerse::Xetra.bezugstag(tag)]
            .into_iter()
            .flatten()
            .any(|d| hat(d, "fix") && !hat(d, "roh") && !hat(d, "netto") && s4::fenster(d, jetzt))
    {
        return true;
    }
    if Boerse::Xetra
        .bezugstag(tag)
        .is_some_and(|d| !hat(d, "netto") && (hat(d, "roh") || starttag(pfad, d)))
    {
        return true;
    }
    if !Boerse::Xetra.handelstag(tag) || hat(tag, "roh") || hat(tag, "netto") {
        return false;
    }
    if !hat(tag, "fix") && abend::nachholen(pfad, tag, jetzt) {
        return true;
    }
    if Zeitpunkt::frankfurt(tag, 9, 0, 0).is_some_and(|t| jetzt < t) {
        return !hat(tag, "fix") && (hat(tag, "plan") || abend::vorhanden(pfad, tag));
    }
    Boerse::Xetra.schluss(tag).is_some_and(|t| jetzt >= t)
        && (starttag(pfad, tag) || (hat(tag, "fix") && hat(tag, "alt") && hat(tag, "neu")))
}
fn starttag(pfad: &Path, tag: Datum) -> bool {
    lies(&pfad.join("start.fix"))
        .is_ok_and(|s| s.split_ascii_whitespace().nth(2).and_then(Datum::lies) == Some(tag))
}
