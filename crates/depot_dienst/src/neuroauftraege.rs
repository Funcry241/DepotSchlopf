//! Dauerhafte Übergabe lokaler Fälle und asynchrone Abwicklung externer Fragen.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use depot_journal::neurofrage::{
    NeuroAuftragId, NeuroErgebnis, NeuroFrage, NeuroRunde, NeuroUrteilswert, ergebnis_pfad,
};
use depot_journal::{Art, Journal, KiStand, Lesecache, Stand, ki_einstellungen};
use depot_kern::modelle::{KiEinstellungen, NeuroEmpfaenger};
use depot_kern::{BeraterId, Datum};
use depot_lage::blindpruefung::Prueffall;
use depot_lage::{NeuroFragefall, datum_text, html::maskiere};

use crate::werkbank::{Dienst, schreibe_ganz};

const NACHRICHT_MAX: u64 = 40_000;
const BEFUNDE_MAX: usize = 20;
const KURZFRIST: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Fragenstand {
    Journal,
    Tageslimit,
    Vorgemerkt(BeraterId),
    Wartet,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Fragenvorschau {
    tag: Datum,
    einstellungen: KiEinstellungen,
    stand: Fragenstand,
}

impl Fragenvorschau {
    pub(crate) fn stand(self, tag: Option<Datum>, e: KiEinstellungen) -> Option<Fragenstand> {
        (Some(self.tag) == tag
            && self.einstellungen.neuroschlopf == e.neuroschlopf
            && self.einstellungen.neuro_empfaenger == e.neuro_empfaenger)
            .then_some(self.stand)
    }
}

fn sammlung(daten: &Path) -> PathBuf {
    daten.join("neuroschlopf-fragen")
}

fn kurz(wer: BeraterId) -> &'static str {
    match wer {
        BeraterId::Dachs => "dachs",
        BeraterId::Maus => "maus",
    }
}

fn dateiname(frage: &NeuroFrage) -> String {
    format!(
        "{}-{}-{}.frage.json",
        frage.id.fall(),
        kurz(frage.wer),
        frage.id.runde().text(),
    )
}

fn lese(pfad: &Path, maximum: u64) -> Option<String> {
    if !fs::symlink_metadata(pfad).ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    fs::File::open(pfad)
        .ok()?
        .take(maximum.saturating_add(1))
        .read_to_string(&mut text)
        .ok()?;
    (u64::try_from(text.len()).ok()? <= maximum).then_some(text)
}

fn sichern(daten: &Path, frage: &NeuroFrage) -> Result<(), String> {
    let pfad = sammlung(daten).join(dateiname(frage));
    if frage.gueltig() && !pfad.try_exists().map_err(|e| e.to_string())? {
        // Kommandozeile und Hintergrunddienst können dieselbe Frage vormerken.
        let zwischen = pfad.with_file_name(crate::neues_token());
        schreibe_ganz(&zwischen, &frage.text())?;
        let ergebnis = depot_journal::dateiersatz::ersetze(&zwischen, &pfad);
        if ergebnis.is_err() {
            let _ = fs::remove_file(&zwischen);
        }
        ergebnis.map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn textprobe_marke(daten: &Path, frage: &NeuroFrage) -> PathBuf {
    sammlung(daten).join(format!("{}-{}.textprobe", frage.id.fall(), kurz(frage.wer)))
}

#[derive(Default)]
struct TextprobeStand {
    neu: usize,
    widerspruch: usize,
    vorgemerkt: usize,
    ausstehend: usize,
    beantwortet: usize,
    unverwertbar: usize,
    noch_nicht_vorgemerkt: usize,
    nicht_vormerkbar: usize,
}

impl TextprobeStand {
    fn text(
        &self,
        e: KiEinstellungen,
        paare: usize,
        vormerken: bool,
        belegt: Option<usize>,
        pause: Option<&str>,
    ) -> String {
        let aktion = if vormerken {
            format!(
                " · {} neue Aufträge für {}",
                self.neu,
                e.neuro_empfaenger.name()
            )
        } else {
            format!(" · Empfänger {}", e.neuro_empfaenger.name())
        };
        let mut ausgabe = format!(
            "KI-Vorprüfung · {paare} Top-3-Paare ohne Konsens{aktion} · Tageslimit {}.\n\
         Unterschiedliche abschließende Urteile von Maus und Dachs ({}/{paare} Paare ohne Konsens).\n\
         Fragenstatus · {} bereits vorgemerkt · {} Antwort oder Rückfrage ausstehend · \
         {} abschließend beantwortet · {} ohne verwertbares Urteil · {} noch nicht vorgemerkt · \
         {} nicht vormerkbar.",
            e.neuroschlopf,
            self.widerspruch,
            self.vorgemerkt,
            self.ausstehend,
            self.beantwortet,
            self.unverwertbar,
            self.noch_nicht_vorgemerkt,
            self.nicht_vormerkbar
        );
        if let Some(belegt) = belegt {
            let _ = write!(ausgabe, "\nHeute reserviert · {belegt}/{}.", e.neuroschlopf);
        }
        if let Some(grund) = pause {
            let _ = write!(ausgabe, "\nKI-Vorprüfung pausiert · {grund}.");
        }
        ausgabe
    }
}

pub(crate) fn textprobe_fragen<'a>(
    daten: &Path,
    faelle: impl Iterator<Item = &'a Prueffall>,
    vormerken: bool,
) -> Result<String, String> {
    let e = ki_einstellungen::lesen(daten)?;
    let empfaenger = e.neuro_empfaenger.berater();
    let pause = if !crate::neuroschlopf::einstellung(daten)? {
        Some("NeuroSchlopf ausgeschaltet")
    } else if empfaenger.is_empty() {
        Some("Externe Empfänger ausgeschaltet")
    } else if e.neuroschlopf == 0 {
        Some("Tageslimit 0")
    } else {
        None
    };
    let vormerken = vormerken && pause.is_none();
    let beobachtet = if pause.is_some() {
        NeuroEmpfaenger::Beide.berater()
    } else {
        empfaenger
    };
    let mut cache = Lesecache::default();
    let (stand, _) = cache
        .lesen(&daten.join("journal.txt"), 32 * 1024 * 1024)
        .map_err(|_| "Journal für die KI-Vorprüfung gerade nicht lesbar.")?;
    let ki = stand.ki();
    let vorbewertungen = crate::prueftag::vorbewertungen(ki);
    let reserviert: BTreeMap<_, _> = ki
        .neurofragen()
        .iter()
        .map(|v| ((v.id.fall(), kurz(v.wer), v.id.runde()), v.buchung))
        .collect();
    let mut paare = 0_usize;
    let mut status = TextprobeStand::default();
    for fall in faelle {
        paare = paare.saturating_add(1);
        if vorbewertungen
            .get(&fall.kennung)
            .is_some_and(crate::prueftag::Vorbewertung::widerspruch)
        {
            status.widerspruch = status.widerspruch.saturating_add(1);
        }
        for &wer in beobachtet {
            let schluessel = |runde| (fall.kennung.as_str(), kurz(wer), runde);
            if let Some(erstfrage) = reserviert.get(&schluessel(NeuroRunde::Erstfrage)) {
                let letzte = reserviert
                    .get(&schluessel(NeuroRunde::Rueckfrage))
                    .unwrap_or(erstfrage);
                match ki.neuroergebnis(*letzte) {
                    None => status.ausstehend = status.ausstehend.saturating_add(1),
                    Some(e) => match &e.urteil {
                        Some(u) if u.nachfrage.is_some() => {
                            status.ausstehend = status.ausstehend.saturating_add(1);
                        }
                        Some(u) if u.wert != NeuroUrteilswert::Offen => {
                            status.beantwortet = status.beantwortet.saturating_add(1);
                        }
                        _ => status.unverwertbar = status.unverwertbar.saturating_add(1),
                    },
                }
                continue;
            }
            if let Some(frage) = fall.vorpruefung(wer, NeuroRunde::Erstfrage, None) {
                if !vormerken {
                    let pfad = sammlung(daten).join(dateiname(&frage));
                    if pfad.try_exists().map_err(|e| e.to_string())? {
                        status.vorgemerkt = status.vorgemerkt.saturating_add(1);
                    } else if empfaenger.contains(&wer) {
                        status.noch_nicht_vorgemerkt =
                            status.noch_nicht_vorgemerkt.saturating_add(1);
                    }
                    continue;
                }
                sichern(daten, &frage)?;
                match fs::File::create_new(textprobe_marke(daten, &frage)) {
                    Ok(_) => status.neu = status.neu.saturating_add(1),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        status.vorgemerkt = status.vorgemerkt.saturating_add(1);
                    }
                    Err(e) => return Err(e.to_string()),
                }
            } else if empfaenger.contains(&wer) {
                status.nicht_vormerkbar = status.nicht_vormerkbar.saturating_add(1);
            }
        }
    }
    let belegt = crate::jetzt()
        .and_then(depot_kern::Zeitpunkt::frankfurt_tag)
        .map(|heute| ki.neuroaufrufe_am(heute));
    Ok(status.text(e, paare, vormerken, belegt, pause))
}

pub(crate) fn planen(
    daten: &Path,
    e: KiEinstellungen,
    faelle: Vec<NeuroFragefall>,
) -> Result<(), String> {
    for f in faelle {
        let thesen_wer = match f.these_berater {
            "Dachs" => BeraterId::Dachs,
            "Maus" => BeraterId::Maus,
            _ => continue,
        };
        let Some(id) = NeuroAuftragId::neu(&f.schluessel, NeuroRunde::Erstfrage) else {
            continue;
        };
        for &wer in e.neuro_berater() {
            sichern(
                daten,
                &NeuroFrage {
                    id: id.clone(),
                    wer,
                    thesen_wer,
                    these_vom: f.these_vom,
                    these_gueltig_bis: f.these_gueltig_bis,
                    isin: f.isin.clone(),
                    these: f.these.clone(),
                    bisher_zeile: Some(f.ursprung_zeile),
                    beleg_zeile: f.beleg_zeile,
                    quelle: f.quelle.clone(),
                    bisher: Some(f.vorher.clone()),
                    jetzt: f.beleg.clone(),
                    bekannt: f.abruf,
                    nachfrage: None,
                },
            )?;
        }
    }
    Ok(())
}

struct Auftrag {
    pfad: PathBuf,
    frage: NeuroFrage,
    antwort: Option<NeuroErgebnis>,
    textprobe: bool,
}

impl Auftrag {
    fn prioritaet(&self) -> (bool, bool) {
        (self.frage.ist_vorpruefung(), !self.textprobe)
    }

    fn versuch(&self) -> PathBuf {
        self.pfad.with_extension("versuch.txt")
    }

    fn abgerechnet(&self) -> PathBuf {
        abrechnungsmarke(&self.pfad)
    }

    fn rueckfrage(&self) -> Option<NeuroFrage> {
        if self.frage.id.runde() != NeuroRunde::Erstfrage {
            return None;
        }
        let nachfrage = self.antwort.as_ref()?.urteil.as_ref()?.nachfrage.as_ref()?;
        Some(NeuroFrage {
            id: NeuroAuftragId::neu(self.frage.id.fall(), NeuroRunde::Rueckfrage)?,
            nachfrage: Some(nachfrage.clone()),
            ..self.frage.clone()
        })
    }
}

fn abrechnungsmarke(pfad: &Path) -> PathBuf {
    pfad.with_extension("abgerechnet.txt")
}

fn aktive_einstellungen(daten: &Path) -> Option<KiEinstellungen> {
    let e = ki_einstellungen::lesen(daten).ok()?;
    (!e.neuro_berater().is_empty() && matches!(crate::neuroschlopf::einstellung(daten), Ok(true)))
        .then_some(e)
}

#[derive(Clone, Copy)]
enum Suche {
    Alle,
    NurAbrechnung,
}

impl Suche {
    fn fuer_arbeiter(daten: &Path) -> Self {
        if aktive_einstellungen(daten).is_some() {
            Self::Alle
        } else {
            Self::NurAbrechnung
        }
    }

    fn vor_versand(self, daten: &Path) -> Option<KiEinstellungen> {
        // Nach der Suche erneut prüfen. Eine Teilliste bleibt auch bei
        // zwischenzeitlichem Einschalten für Versand und Planung gesperrt.
        match self {
            Self::Alle => aktive_einstellungen(daten),
            Self::NurAbrechnung => None,
        }
    }
}

fn auftraege(daten: &Path, suche: Suche) -> Vec<Auftrag> {
    let mut auftraege: Vec<_> = fs::read_dir(sammlung(daten))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|datei| {
            let name = datei.file_name();
            let name = name.to_str()?.strip_suffix(".frage.json")?;
            if name.len() > 100 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return None;
            }
            let pfad = datei.path();
            let ergebnis = ergebnis_pfad(&pfad);
            if matches!(suche, Suche::NurAbrechnung)
                && (abrechnungsmarke(&pfad).exists() || matches!(ergebnis.try_exists(), Ok(false)))
            {
                return None;
            }
            let frage = NeuroFrage::lies(&lese(&pfad, NACHRICHT_MAX)?)?;
            if datei.file_name() != dateiname(&frage).as_str() {
                return None;
            }
            let antwort = lese(&ergebnis, 8_000)
                .as_deref()
                .and_then(NeuroErgebnis::lies)
                .filter(|e| e.id == frage.id && e.wer == frage.wer);
            if matches!(suche, Suche::NurAbrechnung) && antwort.is_none() {
                return None;
            }
            let textprobe = frage.ist_vorpruefung() && textprobe_marke(daten, &frage).is_file();
            Some(Auftrag {
                pfad,
                frage,
                antwort,
                textprobe,
            })
        })
        .collect();
    auftraege.sort_unstable_by(|a, b| {
        b.frage
            .bekannt
            .cmp(&a.frage.bekannt)
            .then_with(|| a.frage.id.cmp(&b.frage.id))
            .then_with(|| kurz(a.frage.wer).cmp(kurz(b.frage.wer)))
    });
    auftraege
}

fn ist_aktiv(a: &Auftrag, e: KiEinstellungen, tag: Datum) -> bool {
    e.neuro_berater().contains(&a.frage.wer)
        && (a.frage.ist_vorpruefung() || a.frage.these_gueltig_bis >= tag)
}

fn vorpruefung_planen(
    daten: &Path,
    stand: &Stand,
    zeilen: &[(Art, String)],
    e: KiEinstellungen,
    tag: Datum,
    auftraege: &[Auftrag],
) -> Result<(), String> {
    let urteile = crate::belegurteile::lese(daten)
        .map_err(|_| "Die gespeicherten Blindurteile sind nicht lesbar.".to_owned())?;
    let gruppe = crate::prueftag::aus_stand(stand, zeilen, daten, tag, None)?;
    let reserviert: BTreeSet<_> = stand
        .ki()
        .neurofragen()
        .iter()
        .filter(|v| v.id.runde() == NeuroRunde::Erstfrage)
        .map(|v| (v.id.fall(), kurz(v.wer)))
        .collect();
    let ausstehend: BTreeSet<_> = auftraege
        .iter()
        .filter(|a| {
            let f = &a.frage;
            f.ist_vorpruefung()
                && f.id.runde() == NeuroRunde::Erstfrage
                && a.antwort.is_none()
                && !urteile.contains_key(f.id.fall())
                && !reserviert.contains(&(f.id.fall(), kurz(f.wer)))
        })
        .map(|a| kurz(a.frage.wer))
        .collect();
    for fall in gruppe
        .faelle
        .iter()
        .filter(|f| !urteile.contains_key(&f.kennung))
    {
        let mut fragen = e
            .neuro_berater()
            .iter()
            .copied()
            .filter(|wer| {
                !ausstehend.contains(kurz(*wer))
                    && !reserviert.contains(&(fall.kennung.as_str(), kurz(*wer)))
            })
            .filter_map(|wer| fall.vorpruefung(wer, NeuroRunde::Erstfrage, None))
            .peekable();
        if fragen.peek().is_some() {
            // Ein nicht erreichbarer Empfänger hält nur seine eigene Warteschlange an.
            // Reservierungen rechnen jede Frage auf das gleiche Tageslimit wie Korrekturen an.
            for frage in fragen {
                sichern(daten, &frage)?;
            }
            break;
        }
    }
    Ok(())
}

fn bearbeite_offene_frage(
    d: &Dienst,
    auftraege: &[Auftrag],
    gilt: impl Fn(&Auftrag) -> bool,
    merke: &impl Fn(Fragenstand),
    letzter_versuch: &mut BTreeMap<PathBuf, Instant>,
) -> bool {
    let kandidaten = auftraege
        .iter()
        .filter(|a| a.antwort.is_none() && gilt(a) && !a.versuch().exists());
    let wartestand = kandidaten
        .clone()
        .min_by_key(|a| a.prioritaet())
        .map_or(Fragenstand::Wartet, |a| {
            Fragenstand::Vorgemerkt(a.frage.wer)
        });
    merke(wartestand);
    if let Some(a) = kandidaten
        .filter(|a| !letzter_versuch.contains_key(&a.pfad))
        .min_by_key(|a| a.prioritaet())
    {
        letzter_versuch.insert(a.pfad.clone(), Instant::now());
        if let Ok(Some(kind)) = d.neuro_starten(&a.pfad, a.frage.wer, false) {
            merke(Fragenstand::Vorgemerkt(a.frage.wer));
            if d.neuro_verfolgen(kind, KURZFRIST).1 {
                let _ = schreibe_ganz(&a.versuch(), "reserviert\n");
                merke(Fragenstand::Wartet);
            } else {
                merke(wartestand);
            }
        }
        return true;
    }
    false
}

pub(crate) fn arbeite(d: &Dienst) {
    let daten = d.wurzel.join("daten");
    let journal = daten.join("journal.txt");
    let mut letzter_versuch = BTreeMap::<PathBuf, Instant>::new();
    let mut letzte_planung = None::<Instant>;
    let mut cache = Lesecache::default();
    loop {
        thread::sleep(Duration::from_secs(3));
        // Der externe Auftrag belegt die Werkbank nur für seinen Prozess.
        // Auch die Planung und den abschließenden Vermerk zu Ende schreiben.
        let _planung = d
            .neuro_planung
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(tag) = crate::jetzt().and_then(depot_kern::Zeitpunkt::frankfurt_tag) else {
            continue;
        };
        let suche = Suche::fuer_arbeiter(&daten);
        let auftraege = auftraege(&daten, suche);
        letzter_versuch.retain(|_, zeit| zeit.elapsed() < Duration::from_secs(30));
        if let Some(a) = auftraege.iter().find(|a| {
            a.antwort.is_some()
                && !a.abgerechnet().exists()
                && !letzter_versuch.contains_key(&a.abgerechnet())
        }) {
            d.sperre().neuro_fragenstand = None;
            letzter_versuch.insert(a.abgerechnet(), Instant::now());
            if let Ok(Some(kind)) = d.neuro_starten(&a.pfad, a.frage.wer, true)
                && d.neuro_verfolgen(kind, KURZFRIST).0 == Some(0)
            {
                let _ = schreibe_ganz(&a.abgerechnet(), "ja\n");
            }
            continue;
        }
        let Some(e) = suche.vor_versand(&daten) else {
            d.sperre().neuro_fragenstand = None;
            continue;
        };
        let merke = |stand| {
            d.sperre().neuro_fragenstand = Some(Fragenvorschau {
                tag,
                einstellungen: e,
                stand,
            });
        };
        let Ok((stand, zeilen)) = cache.lesen(&journal, 32 * 1024 * 1024) else {
            merke(Fragenstand::Journal);
            continue;
        };
        if stand.seit_abschluss() != 0 {
            merke(Fragenstand::Journal);
            continue;
        }
        if stand
            .ki()
            .neurofragen()
            .iter()
            .filter(|v| v.datum == tag)
            .count()
            >= e.neuroschlopf
        {
            merke(Fragenstand::Tageslimit);
            continue;
        }
        let urteile = crate::belegurteile::lese(&daten).ok();
        let offen = |a: &Auftrag| {
            !a.frage.ist_vorpruefung()
                || a.textprobe
                || urteile
                    .as_ref()
                    .is_some_and(|u| !u.contains_key(a.frage.id.fall()))
        };
        if bearbeite_offene_frage(
            d,
            &auftraege,
            |a| ist_aktiv(a, e, tag) && offen(a),
            &merke,
            &mut letzter_versuch,
        ) {
            continue;
        }
        let mut rueckfrage_vorhanden = false;
        for a in auftraege
            .iter()
            .filter(|a| a.abgerechnet().exists() && ist_aktiv(a, e, tag) && offen(a))
        {
            if let Some(rueckfrage) = a.rueckfrage() {
                let pfad = sammlung(&daten).join(dateiname(&rueckfrage));
                rueckfrage_vorhanden |= !pfad.exists();
                let _ = sichern(&daten, &rueckfrage);
            }
        }
        if !rueckfrage_vorhanden
            && letzte_planung.is_none_or(|zeit| zeit.elapsed() >= Duration::from_secs(30))
        {
            letzte_planung = Some(Instant::now());
            let _ = vorpruefung_planen(&daten, stand, zeilen, e, tag, &auftraege);
        }
    }
}

fn gleiche_frage(a: &NeuroFrage, b: &NeuroFrage) -> bool {
    a.wer != b.wer
        && *b
            == NeuroFrage {
                wer: b.wer,
                ..a.clone()
            }
}

fn anzeige_frage(html: &mut String, f: &NeuroFrage, beide: bool) {
    let empfaenger = if beide {
        "Dachs und Maus"
    } else {
        crate::gespraeche::name(kurz(f.wer))
    };
    // Den Prüfauftrag sinngemäß zeigen. Nur bei historischen Belegen ist
    // „kein Bezug“ eine eigene Antwortmöglichkeit.
    let (art, frage) = if f.ist_vorpruefung() {
        (
            "Vorprüfung",
            "Stärkt oder schwächt dieser Beleg die These, lässt er sie offen oder hat er keinen Bezug dazu?",
        )
    } else {
        (
            "Neuer Beleg",
            "Stärkt oder schwächt der neue Beleg die These oder lässt er sie offen?",
        )
    };
    if let Some(nachfrage) = &f.nachfrage {
        let _ = write!(
            html,
            "<h4>NeuroSchlopf · Rückfrage an {empfaenger} · {art} · {}</h4><p>{}</p>",
            f.isin,
            maskiere(nachfrage)
        );
    } else {
        let _ = write!(
            html,
            "<h4>Frage von NeuroSchlopf an {empfaenger} · {art} · {}</h4><p>{frage}</p>",
            f.isin
        );
    }
}

fn anzeige_fall(html: &mut String, a: &Auftrag, ki: &KiStand, paar: Option<&NeuroFrage>) {
    let f = &a.frage;
    let urheber = crate::gespraeche::name(kurz(f.thesen_wer));
    html.push_str("<article>");
    anzeige_frage(html, f, paar.is_some());
    let _ = write!(
        html,
        "<p><strong>Ursprüngliche These von {urheber} vom {}</strong> · {}</p>",
        datum_text(f.these_vom),
        maskiere(&f.these),
    );
    if let Some((zeile, text)) = f.bisher_zeile.zip(f.bisher.as_deref()) {
        let _ = write!(html, "<p>Bisher · J{zeile} · {}</p>", maskiere(text));
    }
    let fassung = if f.ist_vorpruefung() {
        "Historischer Beleg"
    } else {
        "Jetzt"
    };
    let _ = write!(
        html,
        "<p>{fassung} · J{} · {} · {}</p>",
        f.beleg_zeile,
        maskiere(&f.quelle),
        maskiere(&f.jetzt)
    );
    if let Some(b) = paar {
        let urteil = |frage: &NeuroFrage| {
            ki.neurofragen()
                .iter()
                .find(|v| v.id == frage.id && v.wer == frage.wer)
                .and_then(|v| ki.neuroergebnis(v.buchung))
                .and_then(|e| e.urteil.as_ref())
                .filter(|u| u.nachfrage.is_none())
                .map(|u| u.wert)
        };
        if let (Some(x), Some(y)) = (urteil(f), urteil(b))
            && x == y
        {
            let _ = write!(
                html,
                "<p><strong>Dachs und Maus stimmen überein</strong> · {}</p>",
                bewertungstext(x)
            );
        }
        let mut paar = [f, b];
        paar.sort_by_key(|frage| frage.wer);
        html.push_str("<div class=\"ki-dialog\">");
        for frage in paar {
            html.push_str("<div>");
            anzeige_antwort(html, frage, ki);
            html.push_str("</div>");
        }
        html.push_str("</div>");
    } else {
        anzeige_antwort(html, f, ki);
    }
    html.push_str("</article>");
}

fn anzeige_antwort(html: &mut String, f: &NeuroFrage, ki: &KiStand) {
    let versuch = ki
        .neurofragen()
        .iter()
        .find(|v| v.id == f.id && v.wer == f.wer);
    let name = crate::gespraeche::name(kurz(f.wer));
    let ergebnis = versuch.and_then(|v| ki.neuroergebnis(v.buchung));
    if let Some(urteil) = ergebnis.and_then(|e| e.urteil.as_ref()) {
        let typ = if urteil.nachfrage.is_some() {
            "Vorläufige Antwort"
        } else {
            "Antwort"
        };
        let _ = write!(
            html,
            "<strong>{typ} von {name} · {}</strong><p>{}</p>",
            bewertungstext(urteil.wert),
            maskiere(&urteil.begruendung)
        );
        if let Some(text) = &urteil.nachfrage {
            let _ = write!(
                html,
                "<p><strong>{name} fragt nach</strong> · {}</p>",
                maskiere(text)
            );
        }
        return;
    }
    let _ = write!(html, "<strong>Status für {name}</strong>");
    if let Some(grund) = ergebnis.and_then(|e| e.fehler.as_deref()) {
        let _ = write!(
            html,
            "<p>Keine verwertbare Bewertung · {}</p>",
            maskiere(grund)
        );
    } else if versuch.is_some() {
        html.push_str("<p>Aufruf reserviert · Urteil noch nicht im Journal belegt.</p>");
    } else {
        html.push_str("<p>Keine Übermittlung belegt.</p>");
    }
}

pub(crate) fn bewertungstext(wert: NeuroUrteilswert) -> &'static str {
    match wert {
        NeuroUrteilswert::Staerkt => "Stärkt die These",
        NeuroUrteilswert::Schwaecht => "Schwächt die These",
        NeuroUrteilswert::KeinBezug => "Kein Bezug zur These",
        NeuroUrteilswert::Offen => "Lässt die These offen",
    }
}

fn anzeige_vorpruefung(
    html: &mut String,
    auftraege: &[Auftrag],
    id: &str,
    ki: &KiStand,
    konsens: Option<NeuroUrteilswert>,
) {
    let (mut erste, rueckfragen): (Vec<_>, Vec<_>) = auftraege
        .iter()
        .filter(|a| a.frage.ist_vorpruefung() && a.frage.id.fall() == id)
        .partition(|a| a.frage.id.runde() == NeuroRunde::Erstfrage);
    erste.sort_by_key(|a| a.frage.wer);
    html.push_str("<section>");
    // Nur der Empfänger darf abweichen. Auch neue Felder der Frage werden mitverglichen.
    if let Some((a, weitere)) = erste.split_first()
        && weitere.iter().all(|b| {
            b.frage
                == NeuroFrage {
                    wer: b.frage.wer,
                    ..a.frage.clone()
                }
        })
    {
        let f = &a.frage;
        let urheber = crate::gespraeche::name(kurz(f.thesen_wer));
        anzeige_frage(html, f, !weitere.is_empty());
        let _ = write!(
            html,
            "<div class=\"ki-dialog\">\
             <details open><summary>Ursprüngliche These von {urheber} vom {}</summary><p>{}</p></details>\
             <details open><summary>Historischer Beleg · J{} · {}</summary><p>{}</p></details>\
             </div>",
            datum_text(f.these_vom),
            maskiere(&f.these),
            f.beleg_zeile,
            maskiere(&f.quelle),
            maskiere(&f.jetzt)
        );
        if let Some(wert) = konsens {
            let text = bewertungstext(wert);
            let _ = write!(
                html,
                "<p><strong>KI-Bewertung · Dachs und Maus stimmen überein</strong> · {text}</p>"
            );
        }
        html.push_str("<div class=\"ki-dialog\">");
        for auftrag in erste {
            html.push_str("<article>");
            anzeige_antwort(html, &auftrag.frage, ki);
            html.push_str("</article>");
        }
        html.push_str("</div>");
    } else {
        if !erste.is_empty() {
            html.push_str("<h4>Vorprüfung mit unterschiedlichen Eingaben</h4>");
        }
        for auftrag in erste {
            anzeige_fall(html, auftrag, ki, None);
        }
    }
    for auftrag in rueckfragen {
        anzeige_fall(html, auftrag, ki, None);
    }
    html.push_str("</section>");
}

fn anzeige_auftraege(html: &mut String, auftraege: &[Auftrag], ki: &KiStand) {
    let bewertet = crate::prueftag::vorbewertungen(ki);
    let mut gesehen = BTreeSet::new();
    let mut fragen: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for a in auftraege {
        let f = &a.frage;
        if !f.ist_vorpruefung() && f.id.runde() == NeuroRunde::Erstfrage {
            fragen.entry(f.id.fall()).or_default().push(f);
        }
    }
    let mut paare = BTreeSet::new();
    let mut gesamt = 0_usize;
    for a in auftraege
        .iter()
        .filter(|a| !a.frage.ist_vorpruefung() || gesehen.insert(a.frage.id.fall()))
    {
        let f = &a.frage;
        let paar = if !f.ist_vorpruefung()
            && f.id.runde() == NeuroRunde::Erstfrage
            && let Some([eins, zwei]) = fragen.get(f.id.fall()).map(Vec::as_slice)
            && gleiche_frage(eins, zwei)
        {
            if !paare.insert(f.id.fall()) {
                continue;
            }
            Some(*zwei)
        } else {
            None
        };
        gesamt = gesamt.saturating_add(1);
        if gesamt > BEFUNDE_MAX {
            continue;
        }
        if !a.frage.ist_vorpruefung() {
            anzeige_fall(html, a, ki, paar);
            continue;
        }
        let id = a.frage.id.fall();
        let konsens = bewertet
            .get(id)
            .and_then(crate::prueftag::Vorbewertung::uebereinstimmung);
        anzeige_vorpruefung(html, auftraege, id, ki, konsens);
    }
    if gesamt > BEFUNDE_MAX {
        let _ = write!(
            html,
            "<p class=\"leise\">{BEFUNDE_MAX} von {gesamt} Befunden angezeigt.</p>"
        );
    }
}

pub(crate) fn anzeige(d: &Dienst, daten: &Path) -> String {
    let mut html = String::from(
        "<section class=\"neuro-fragen\"><h3>Externe Fragen von NeuroSchlopf</h3><div class=\"ki-dialog\">\
        <div>Der lokale Vergleich und die Blindbewertung kosten 0 €. \
        Eine Frage an Maus oder Dachs kann API-Kosten verursachen.</div>",
    );
    if let Ok(e) = ki_einstellungen::lesen(daten) {
        let _ = write!(
            html,
            "<div>Gewählte Empfänger: {} · {} externe Aufrufe pro Tag · \
            <a href=\"/papier/einrichtung#ki-einstellungen\">KI-Einstellungen</a></div>",
            e.neuro_empfaenger.name(),
            e.neuroschlopf
        );
    }
    html.push_str("</div>");
    if let Some(wer) = d.neuro_wartet() {
        let _ = write!(
            html,
            "<p><strong>NeuroSchlopf wartet auf {}</strong></p>",
            crate::gespraeche::name(kurz(wer))
        );
    }
    let auftraege = auftraege(daten, Suche::Alle);
    if auftraege.is_empty() {
        html.push_str("<p>Für diesen Journalstand ist noch keine externe Frage belegt.</p>");
    } else if Journal::pruefe_im_hintergrund(
        &daten.join("journal.txt"),
        32 * 1024 * 1024,
        &mut || Ok(()),
        |stand, _, _, _, _| {
            anzeige_auftraege(&mut html, &auftraege, stand.ki());
        },
    )
    .is_err()
    {
        html.push_str("<p>Das Journal ist gerade nicht stabil lesbar.</p>");
    }
    html.push_str("</section>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::modelle::NeuroEmpfaenger;

    fn beispiel(nr: usize, wer: BeraterId) -> Result<NeuroFrage, String> {
        let tag = Datum::lies("2026-11-20").ok_or("Datum fehlt")?;
        Ok(NeuroFrage {
            id: NeuroAuftragId::neu(&format!("{nr:064x}"), NeuroRunde::Erstfrage)
                .ok_or("Fallkennung fehlt")?,
            wer,
            thesen_wer: BeraterId::Dachs,
            these_vom: tag,
            these_gueltig_bis: tag,
            isin: depot_kern::Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?,
            these: "Beispielthese".into(),
            bisher_zeile: None,
            beleg_zeile: 1,
            quelle: "Testquelle".into(),
            bisher: None,
            jetzt: "Beispielbeleg".into(),
            bekannt: depot_kern::Zeitpunkt::frankfurt(tag, 9, 0, 0).ok_or("Zeit fehlt")?,
            nachfrage: None,
        })
    }

    #[test]
    fn in_ruhe_nur_belegte_offene_abrechnungen_in_bisheriger_reihenfolge()
    -> Result<(), Box<dyn std::error::Error>> {
        let daten = std::env::temp_dir().join(format!("neuro-ruhe-{}", crate::neues_token()));
        fs::create_dir_all(sammlung(&daten))?;
        for nr in 1..=6 {
            let frage = beispiel(nr, BeraterId::Dachs)?;
            let pfad = sammlung(&daten).join(dateiname(&frage));
            fs::write(&pfad, frage.text())?;
            if nr == 1 {
                continue;
            }
            let mut antwort = NeuroErgebnis::neu(
                frage.id,
                frage.wer,
                nr,
                Err("Keine Antwort".into()),
                None,
                None,
            );
            match nr {
                2 => fs::write(pfad.with_extension("abgerechnet.txt"), "ja\n")?,
                3 => antwort.wer = BeraterId::Maus,
                4 => antwort.id = beispiel(1, BeraterId::Dachs)?.id,
                _ => {}
            }
            fs::write(ergebnis_pfad(&pfad), antwort.text())?;
        }
        let ruhe = Suche::fuer_arbeiter(&daten);
        let offen = auftraege(&daten, ruhe);
        let buchungen: Vec<_> = offen
            .iter()
            .filter_map(|a| Some(a.antwort.as_ref()?.buchung))
            .collect();
        assert_eq!(offen.len(), 2);
        assert_eq!(buchungen, [5, 6]);
        assert_eq!(auftraege(&daten, Suche::Alle).len(), 6);

        let profil = ki_einstellungen::pfad(&daten);
        let aktiv = KiEinstellungen {
            neuro_empfaenger: NeuroEmpfaenger::Dachs,
            ..KiEinstellungen::default()
        };
        fs::write(&profil, ki_einstellungen::als_text(aktiv))?;
        assert!(matches!(Suche::fuer_arbeiter(&daten), Suche::NurAbrechnung));
        fs::write(daten.join("neuroschlopf.txt"), "an\n")?;
        assert!(ruhe.vor_versand(&daten).is_none());
        let voll = Suche::fuer_arbeiter(&daten);
        assert_eq!(voll.vor_versand(&daten), Some(aktiv));
        assert_eq!(auftraege(&daten, voll).len(), 6);
        fs::write(&profil, "ungueltig")?;
        assert!(voll.vor_versand(&daten).is_none());
        assert_eq!(auftraege(&daten, Suche::fuer_arbeiter(&daten)).len(), 2);
        fs::remove_dir_all(daten)?;
        Ok(())
    }

    #[test]
    fn befundgrenze_zaehlt_vorpruefungen_beider_kis_als_ein_paar() -> Result<(), String> {
        let mut auftraege = Vec::new();
        for nr in 1..=BEFUNDE_MAX.saturating_add(2) {
            for wer in NeuroEmpfaenger::Beide.berater() {
                auftraege.push(Auftrag {
                    pfad: PathBuf::new(),
                    antwort: None,
                    textprobe: false,
                    frage: beispiel(nr, *wer)?,
                });
            }
        }
        let mut html = String::new();
        anzeige_auftraege(&mut html, &auftraege, &KiStand::default());
        assert_eq!(
            html.matches(
                "<h4>Frage von NeuroSchlopf an Dachs und Maus · Vorprüfung · DE0007164600</h4>"
            )
            .count(),
            BEFUNDE_MAX
        );
        assert_eq!(
            html.matches("<article>").count(),
            BEFUNDE_MAX.saturating_mul(2)
        );
        assert_eq!(html.matches("Beispielthese").count(), BEFUNDE_MAX);
        assert_eq!(html.matches("Beispielbeleg").count(), BEFUNDE_MAX);
        assert!(html.contains("20 von 22 Befunden angezeigt."));

        html.clear();
        auftraege.truncate(BEFUNDE_MAX.saturating_mul(2));
        anzeige_auftraege(&mut html, &auftraege, &KiStand::default());
        assert!(!html.contains("Befunden angezeigt"));
        auftraege.truncate(2);
        for a in &mut auftraege {
            a.frage.bisher_zeile = Some(2);
            a.frage.bisher = Some("Altbeleg".into());
        }
        html.clear();
        anzeige_auftraege(&mut html, &auftraege, &KiStand::default());
        assert_eq!(html.matches("Altbeleg").count(), 1);
        assert_eq!(html.matches("Keine Übermittlung belegt").count(), 2);
        assert!(!html.contains("stimmen überein"));
        auftraege.first_mut().ok_or("Frage fehlt")?.frage.jetzt = "Anderer Beleg".into();
        html.clear();
        anzeige_auftraege(&mut html, &auftraege, &KiStand::default());
        assert_eq!(html.matches("Altbeleg").count(), 2);
        assert!(html.contains("Anderer Beleg"));
        Ok(())
    }

    #[test]
    fn vorgemerkter_empfaenger_gilt_nur_fuer_den_tag_und_die_externe_einstellung()
    -> Result<(), &'static str> {
        let tag = Datum::lies("2026-11-20").ok_or("Datum fehlt")?;
        let einstellungen = KiEinstellungen {
            neuro_empfaenger: NeuroEmpfaenger::Dachs,
            ..KiEinstellungen::default()
        };
        let vorschau = Fragenvorschau {
            tag,
            einstellungen,
            stand: Fragenstand::Vorgemerkt(BeraterId::Dachs),
        };
        assert!(matches!(
            vorschau.stand(Some(tag), einstellungen),
            Some(Fragenstand::Vorgemerkt(BeraterId::Dachs))
        ));
        assert!(vorschau.stand(tag.plus_tage(1), einstellungen).is_none());
        assert!(
            vorschau
                .stand(Some(tag), KiEinstellungen::default())
                .is_none()
        );
        assert!(
            vorschau
                .stand(
                    Some(tag),
                    KiEinstellungen {
                        neuroschlopf: 0,
                        ..einstellungen
                    },
                )
                .is_none()
        );
        Ok(())
    }
}
