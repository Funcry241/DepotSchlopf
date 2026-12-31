//! Kreislauf im unveränderten gemeinsamen Rahmen. Ausschließlich lesende Momentaufnahme.
use super::{
    Befund, Dienst, HTML, Umwelt, antwort, aufgaben, bereichshalt, bereichsstaende, betriebskopf,
    ibkr_abgleich, instrumente, maskiere, seiten, update_leiste,
};
use crate::{schmuck, werkbank::Art};
use depot_kern::{BeraterId, Zeitpunkt};
use std::fmt::Write as _;

pub(super) fn seite(d: &Dienst, u: &dyn Umwelt, abfrage: &str, jetzt: Zeitpunkt) -> Vec<u8> {
    let echt = abfrage.split('&').any(|p| p == "bereich=echt");
    let profil = if echt { "echt" } else { "papier" };
    let innen = teil(d, u, jetzt, echt);
    let bericht = super::rueckblick(d, jetzt);
    let hash = depot_kern::abdruck::sha256_hex(innen.as_bytes());
    let html = seiten::gemeinsamer_rahmen(
        "/",
        seiten::meldung(abfrage),
        &format!(
            r#"<div id="hauptseite" data-abdruck="{hash}" data-teil="/teil/kreislauf?bereich={profil}">{innen}</div>{bericht}"#
        ),
        d.version.as_deref(),
        &update_leiste(d),
        seiten::meldungs_aktion(abfrage),
    );
    antwort(200, HTML, html.as_bytes())
}

fn zugeordnet(art: Art, echt: bool) -> bool {
    matches!(
        art,
        Art::IbkrEchtKontoart
            | Art::IbkrEchtAbgleich
            | Art::IbkrEchthandel
            | Art::IbkrEchtWiederanlauf
    ) == echt
}

pub(super) fn teil(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, echt: bool) -> String {
    let (papier, real) = bereichsstaende(d, jetzt);
    let bericht = if echt { real } else { papier };
    let (profil, bereich, paktiv, eaktiv) = if echt {
        ("echt", "Echtgeld", "", r#" aria-current="true""#)
    } else {
        ("papier", "Papiergeld", r#" aria-current="true""#, "")
    };
    let ziel = bericht.ziel;
    let satz = maskiere(&bericht.text);
    let todo = aufgaben::kreisaufgabe(d, u, jetzt, bereich);
    let verborgen = if todo.is_some() { "" } else { " hidden" };
    let aufgabe = maskiere(todo.as_deref().unwrap_or("Keine Entscheidung offen."));
    let (winkel, wert, stand) = instrumente::messung(d, jetzt, echt).kreiswert();
    let fehlt = wert == "–";
    let mut zahl = String::new();
    for c in wert.chars() {
        let tag = if c.is_ascii_digit() { "b" } else { "i" };

        let _ = write!(zahl, "<{tag}>{c}</{tag}>");
    }
    if !fehlt {
        zahl.push_str("<i>Pp.</i>");
    }
    let datenlage = crate::lagezeile::lesen(d, jetzt);
    let linie = zeitlinie(if echt { &[] } else { &datenlage.verlauf });
    let termin = maskiere(datenlage.termin.as_deref().unwrap_or("–"));
    let dachs = schmuck::DACHS_FIGUR;
    let maus = schmuck::MAUS_FIGUR;
    let marke = seiten::marke(&d.start);
    let Status {
        zustand,
        schritt,
        name,
        phase,
        arbeit,
        dtext,
        mtext,
        denkt,
    } = status(d, jetzt, echt, &bericht, todo.is_some());
    format!(
        r##"{marke}
<div class="s2" id="kreislauf" data-bereich="{profil}" data-zustand="{zustand}" data-schritt="{schritt}">
 <nav class="s2-wahl" aria-label="Bereich">
  <a class="papier" href="/?bereich=papier"{paktiv}>Papiergeld</a><a class="echt" href="/?bereich=echt"{eaktiv}>Echtgeld</a>
 </nav>
 <div class="s2-band" role="status">
  <span class="s2-lampe" aria-hidden="true"></span><span class="s2-zname">{name}</span>
  <span class="s2-satz">{satz}</span>
  <span class="s2-bereich">{bereich}</span>
 </div>
 <div class="s2-raster">
  <section class="s2-instrument" aria-label="Vorsprung zu EUNL nach Kosten">
   <span class="s2-typenschild">Vorsprung-Messer · EUNL</span>
   <div class="s2-uhr" data-fehlt="{fehlt}" style="--s2-winkel:{winkel}deg">
    <svg class="s2-ringbild" viewBox="0 0 560 560" aria-hidden="true">
<circle class="s2-mulde" cx="280" cy="280" r="206"/>
<path class="s2-seg" data-s="beobachten" d="M156.9 90.5A226 226 0 0 1 403.1 90.5"/><path class="s2-seg" data-s="abwaegen" d="M422.2 104.4A226 226 0 0 1 498.3 338.5"/><path class="s2-seg" data-s="handeln" d="M491.0 361.0A226 226 0 0 1 291.8 505.7"/><path class="s2-seg" data-s="wirkung" d="M268.2 505.7A226 226 0 0 1 69.0 361.0"/><path class="s2-seg" data-s="lernen" d="M61.7 338.5A226 226 0 0 1 137.8 104.4"/>
</svg>
    <div class="s2-lunette" aria-hidden="true"></div>
    <div class="s2-blatt" aria-hidden="true"></div>
    <svg class="s2-skala" viewBox="0 0 560 560" role="img" aria-label="Vorsprung zu EUNL nach Kosten, Skala minus 10 bis plus 10 Prozentpunkte">
<path class="s2-striche" d="M189.6 224.2L171.2 208.7M189.5 209.5L179.6 199.6M197.7 201.9L188.7 191.2M206.6 195.1L198.6 183.7M216.0 189.1L209.0 177.0M230.1 193.1L220.0 171.3M236.2 179.7L231.4 166.6M246.9 176.4L243.2 162.8M257.8 173.9L255.3 160.2M268.8 172.5L267.6 158.5M280.0 182.0L280.0 158.0M291.2 172.5L292.4 158.5M302.2 173.9L304.7 160.2M313.1 176.4L316.8 162.8M323.8 179.7L328.6 166.6M329.9 193.1L340.0 171.3M344.0 189.1L351.0 177.0M353.4 195.1L361.4 183.7M362.3 201.9L371.3 191.2M370.5 209.5L380.4 199.6M370.4 224.2L388.8 208.7"/>
<g class="s2-zahlen"><text x="157.4" y="202.2">−10</text><text x="212.4" y="160.0">−5</text><text x="280.0" y="145.0">0</text><text x="347.6" y="160.0">+5</text><text x="402.6" y="202.2">+10</text></g>
<line class="s2-nadel" x1="280" y1="300" x2="280" y2="152"/>
<circle class="s2-lager" cx="280" cy="300" r="9"/>
</svg>
    <div class="s2-glas" aria-hidden="true"></div>
    <div class="s2-ablesung">
     <span class="s2-zaehlwerk" aria-label="{wert} Prozentpunkte">{zahl}</span>
     <span class="s2-messname">Vorsprung zu EUNL<span class="s2-kosten"> · nach Kosten</span></span>
     <span class="s2-stand">{stand}</span>
    </div>
    <a class="s2-schritt" data-s="beobachten" href="/{profil}/" style="left:50.00%;top:9.64%">Beobachten</a><a class="s2-schritt" data-s="abwaegen" href="/{profil}/gespraeche" style="left:88.38%;top:37.53%">Abwägen</a><a class="s2-schritt" data-s="handeln" href="/{profil}/depot" style="left:73.72%;top:82.65%">Handeln</a><a class="s2-schritt" data-s="wirkung" href="/{profil}/depot" style="left:26.28%;top:82.65%">Wirkung</a><a class="s2-schritt" data-s="lernen" href="/neuroschlopf" style="left:11.62%;top:37.53%">Lernen</a>
   </div>
  </section>
  <div class="s2-rechts">
<section class="s2-platte s2-jetzt"><h2 class="s2-titel">Jetzt · {phase}</h2>
<p class="s2-einsatz"><a href="{ziel}">{arbeit}</a></p>
<div class="s2-figuren" data-denkt="{denkt}"><span class="s2-figur">{dachs}<span class="s2-blase">{dtext}</span></span><span class="s2-figur">{maus}<span class="s2-blase">{mtext}</span></span></div></section>
<section class="s2-platte s2-zeit"><h2 class="s2-titel">Zeitlinie</h2>{linie}<p>Nächster Börsentermin · {termin}</p></section>
<section class="s2-platte s2-fuerdich">    <svg viewBox="0 0 64 64" aria-hidden="true"><rect width="64" height="64" rx="32" fill="#3a2a20"/><circle cx="16" cy="22" r="5" fill="#6d4329"/><circle cx="48" cy="22" r="5" fill="#6d4329"/><ellipse cx="32" cy="36" rx="20" ry="19" fill="#8c5c3c"/><ellipse cx="32" cy="45" rx="12" ry="8.5" fill="#e0bf98"/><circle cx="25" cy="33" r="2.4" fill="#1a120d"/><circle cx="39" cy="33" r="2.4" fill="#1a120d"/><ellipse cx="32" cy="41" rx="3.6" ry="2.6" fill="#24170f"/></svg>
<div><h2 class="s2-titel">Für dich</h2><div class="s2-aufgabe">{aufgabe}</div></div><a class="s2-knopf" href="/aufgaben"{verborgen}>Ansehen</a></section>
<p class="s2-rueckweg"><a href="/einrichtung#startseite">Startseite wechseln</a></p>
</div></div></div>"##
    )
}
struct Status {
    zustand: &'static str,
    schritt: &'static str,
    name: &'static str,
    phase: &'static str,
    arbeit: String,
    dtext: String,
    mtext: String,
    denkt: &'static str,
}
fn status(
    d: &Dienst,
    jetzt: Zeitpunkt,
    echt: bool,
    bericht: &super::Bereichsstand,
    offen: bool,
) -> Status {
    let bereich = if echt { "Echtgeld" } else { "Papiergeld" };
    let daten = d.wurzel.join("daten");
    let ort = if echt {
        daten.join("echt")
    } else {
        daten.clone()
    };
    let halt = bereichshalt::nothalt_aktiv(&daten).unwrap_or(true)
        || bereichshalt::pruefe(&daten, &ort).is_err();
    let tag = jetzt.frankfurt_tag();
    let kurs = !echt && seiten::kurssperre_status(&daten, tag).is_some();
    let anmeldung = crate::ib_gateway_start::anmeldung(d, jetzt);
    let abgleich = ibkr_abgleich::anzeigestand(d);
    crate::mit_live_angaben(d, jetzt, |z, live| {
        let kopf = betriebskopf::Kopf::aus(
            anmeldung,
            abgleich,
            None,
            live.abgleich,
            jetzt.in_frankfurt().map(|(_, h, m, ..)| (h, m)),
            false,
        );
        let lauf = z
            .aktive_auftraege()
            .map(|a| a.art)
            .find(|a| zugeordnet(*a, echt));
        let lage = crate::kreislauf::Lage {
            signale: crate::kreislauf::Signale {
                halt,
                stoerung: matches!(bericht.befund, Befund::Eingriff | Befund::Fehler)
                    || (!echt
                        && (z.lage_veraltet
                            || kopf.gateway_getrennt
                            || kurs
                            || z.automatik_fehler().is_some()
                            || matches!(
                                z.gesamtstatus(),
                                Some(depot_lage::Betrieb::EingriffNoetig(_))
                            ))),
                aufgabe: offen
                    || matches!(bericht.befund, Befund::Handgriff)
                    || live.update_sperre.is_some(),
            },
            lauf,
            eingerichtet: !matches!(bericht.befund, Befund::Aus),
            berater_warten: !echt && !z.berater_warten.is_empty(),
            abschluss_heute: !echt
                && tag.is_some()
                && z.lage
                    .as_ref()
                    .and_then(|l| l.bild.depot.as_ref())
                    .and_then(|d| d.letzter_abschluss)
                    == tag,
        };
        let (zustand, schritt) = lage.anzeige();
        let name = match zustand {
            "halt" => "Halt",
            "stoerung" => "Störung",
            "otter" => "Wartet auf dich",
            "auftrag" => "Auftrag läuft",
            "ruhe" => "Ruhe",
            _ => "Unbelegt",
        };
        let phase = match schritt {
            "beobachten" => "Beobachten",
            "abwaegen" => "Abwägen",
            "handeln" => "Handeln",
            "wirkung" => "Nachbeobachten",
            "lernen" => "Lernen",
            _ => "Status",
        };
        let arbeit = if halt {
            "Haltstatus am Not-Halt prüfen".into()
        } else if echt || z.aktive_auftraege().any(|a| zugeordnet(a.art, true)) {
            lauf.map_or_else(|| format!("{bereich} im Detail"), |a| maskiere(a.name()))
        } else {
            maskiere(&format!(
                "{} {}",
                betriebskopf::taetigkeit(z, tag, kurs, live.update_sperre, &kopf),
                seiten::naechster_text(z, tag)
            ))
        };
        let (dtext, mtext, denkt) = stimmen(z, tag, echt);
        Status {
            zustand,
            schritt,
            name,
            phase,
            arbeit,
            dtext,
            mtext,
            denkt,
        }
    })
}

fn zeitlinie(werte: &[i64]) -> String {
    let Some(letzter) = werte.last() else {
        return "<p>Noch keine Reihe.</p>".into();
    };
    let n = werte.len();
    let text = format!(
        "Papiervergleich · {n}/125 Handelstage · R2 netto gegen EUNL · {}",
        depot_kern::Cent(*letzter)
    );
    if n < 2 {
        return text;
    }
    let max = i128::from(
        werte
            .iter()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap_or(1)
            .max(1),
    );
    let mut pfad = String::new();
    for (i, w) in werte.iter().enumerate() {
        let x = i
            .saturating_mul(1000)
            .checked_div(n.saturating_sub(1))
            .unwrap_or_default();
        let y = 50_i128.saturating_sub(
            i128::from(*w)
                .saturating_mul(46)
                .checked_div(max)
                .unwrap_or_default(),
        );
        let _ = write!(pfad, "{x},{y} ");
    }
    format!(
        r#"<p>{text}</p><svg viewBox="0 0 1000 100" preserveAspectRatio="none" role="img" aria-label="Nettodifferenz in Euro, Mittellinie null"><path class="s2-null" d="M0 50H1000"/><polyline class="s2-linie" points="{pfad}"/></svg>"#
    )
}

fn stimmen(
    z: &crate::werkbank::Zustand,
    tag: Option<depot_kern::Datum>,
    echt: bool,
) -> (String, String, &'static str) {
    let blase = |wer: &str| {
        if echt {
            return String::new();
        }
        z.lage
            .as_ref()
            .and_then(|l| {
                l.bild
                    .gespraech
                    .iter()
                    .find(|b| b.wer == wer && Some(b.datum) <= tag)
            })
            .map_or_else(String::new, |b| maskiere(&schmuck::erster_satz(&b.text)))
    };
    let dtext = blase("Dachs");
    let mtext = blase("Maus");
    let denkt = match (
        !echt && z.berater_warten.contains(&BeraterId::Dachs),
        !echt && z.berater_warten.contains(&BeraterId::Maus),
    ) {
        (true, true) => "beide",
        (true, false) => "dachs",
        (false, true) => "maus",
        _ => "niemand",
    };

    (dtext, mtext, denkt)
}
