//! Gleicht das lokale Journal für ein IBKR-Papierkonto mit einem vollständigen Abruf ab.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_abruf;
use depot_journal::konto::{Abweichung, Kontoauszug, abweichungen};
use depot_journal::papierabgleich::{Papierabgleich, wiederanlauf_abdruck};
use depot_journal::{IbkrPapierGeldbewegung, Journal, Stand};
use depot_kern::ibkr_papier::{
    ABGLEICH_AUSFUEHRUNGEN, ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_HALTGRUND,
    ABGLEICH_KONTOSTRUKTUR, ABGLEICH_OK,
};
use depot_kern::messlatte::ibkr::PAPIER_LANGFRIST as LANGFRIST;
use depot_kern::{Cent, Datum, Isin, Topf, TopfId, Zeitpunkt};
use depot_regelwerk::Richtung;

mod abendbericht;

use super::{
    Auszug, abruf_mit_beleg, ausfuehrungen, fehlerausgang, gateway_anmeldung_noetig, hole,
    papierbereich, saldo_text,
};

pub(super) fn ordner(wurzel: &Path, konto: &str) -> PathBuf {
    wurzel.join("daten").join("ibkr-papier").join(konto)
}

fn ausgang(ergebnis: Result<(), String>) -> ExitCode {
    match ergebnis {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[IBKR-Papier] Halt: {e}");
            fehlerausgang(&e)
        }
    }
}

pub fn einrichten(wurzel: &Path) -> ExitCode {
    ausgang((|| {
        let papier = papierbereich(wurzel)?;
        let _sperre = depot_journal::ibkr_neustart::sperren(&papier)?;
        let konto = papier.konto();
        let ordner = ordner(wurzel, konto);
        std::fs::create_dir_all(&ordner).map_err(|_| "Journalordner nicht verfügbar.")?;
        let pfad = ordner.join("journal.txt");
        if !Journal::eingerichtet(&pfad).map_err(|_| "Journal nicht prüfbar.")? {
            Journal::einrichten(&pfad).map_err(|_| "Journal nicht eingerichtet.")?;
        }
        let mut journal = Journal::oeffnen(&pfad).map_err(|_| "Journal nicht verfügbar.")?;
        if !journal.stand().toepfe().is_empty() {
            bereich(journal.stand())?;
            journal.stand().ibkr_papier_ueberschuss(konto)?;
            println!("[IBKR-Papier] Journal bereits eingerichtet.");
            return Ok(());
        }
        eroeffne(&mut journal, konto, &hole(&papier)?)?;
        println!(
            "[IBKR-Papier] Separates Journal eingerichtet. Handelsbudget: {}.",
            LANGFRIST.startkapital
        );
        Ok(())
    })())
}

pub fn neustart(wurzel: &Path, bestaetigt: Option<&str>) -> ExitCode {
    use depot_journal::ibkr_neustart;
    ausgang((|| {
        let papier = papierbereich(wurzel)?;
        let _sperre = ibkr_neustart::sperren(&papier)?;
        let auszug = hole(&papier)?;
        let gesamt = startbestand(&auszug)?;
        if let Some(abdruck) = bestaetigt {
            ibkr_neustart::neu_einrichten(&papier, gesamt, abdruck, |journal| {
                eroeffne(journal, papier.konto(), &auszug).map_err(str::to_owned)
            })?;
            println!(
                "[IBKR-Papier] Altjournal archiviert. Jetzt ist ein neuer Papierabgleich nötig."
            );
        } else {
            ibkr_neustart::vorschau(&papier, gesamt)?;
            println!("[IBKR-Papier] Bestand bestätigt. Die Vorschau ist bereit.");
        }
        Ok(())
    })())
}

pub(super) fn startbestand(a: &Auszug) -> Result<Cent, &'static str> {
    let gesamt = a.salden.gesamt;
    if !a.positionen.is_empty() || !a.orders.is_empty() {
        return Err("Für den Journalstart müssen Positionen und offene Orders leer sein.");
    }
    if gesamt < LANGFRIST.startkapital {
        return Err("Der EUR-Bestand reicht für das Handelsbudget von 1.000 € nicht aus.");
    }
    if a.salden.verfuegbar.is_none_or(|wert| wert < gesamt) {
        return Err("Das EUR-Bargeld ist nicht vollständig als verfügbar belegt.");
    }
    Ok(gesamt)
}

fn eroeffne(journal: &mut Journal, konto: &str, a: &Auszug) -> Result<(), &'static str> {
    journal
        .eroeffne_ibkr_papier(konto, startbestand(a)?)
        .map_err(|_| "Eröffnungsbestand konnte nicht dauerhaft belegt werden.")
}

fn bereich(stand: &Stand) -> Result<&Topf, &'static str> {
    stand
        .toepfe()
        .get(&TopfId::A)
        .filter(|_| stand.toepfe().len() == 1)
        .ok_or("Das IBKR-Papierjournal braucht genau einen Langfristbereich.")
}

pub(super) fn kontrakte(text: &str) -> Result<BTreeMap<i32, Isin>, &'static str> {
    let mut werte = BTreeSet::new();
    let mut karte = BTreeMap::new();
    for zeile in text.lines().filter(|z| !z.trim().is_empty()) {
        let mut felder = zeile.split_whitespace();
        let id = felder
            .next()
            .and_then(|k| k.parse::<i32>().ok())
            .filter(|id| *id > 0)
            .ok_or("Ungültige IBKR-Kontraktkennung.")?;
        let isin = felder
            .next()
            .and_then(|i| Isin::neu(i).ok())
            .ok_or("Ungültige ISIN in der Kontraktzuordnung.")?;
        if felder.next().is_some()
            || !(LANGFRIST.aktien_isins.contains(&isin.als_str())
                || isin.als_str() == LANGFRIST.etf_isin)
            || !werte.insert(isin.clone())
            || karte.insert(id, isin).is_some()
        {
            return Err("Kontraktzuordnung doppelt, außerhalb des Langfristprofils oder ungültig.");
        }
    }
    Ok(karte)
}

#[derive(Debug)]
struct Vergleichsfehler {
    meldung: String,
    nur_bargeld: bool,
}

impl From<&'static str> for Vergleichsfehler {
    fn from(meldung: &'static str) -> Self {
        Self {
            meldung: meldung.into(),
            nur_bargeld: false,
        }
    }
}

impl From<Vergleichsfehler> for String {
    fn from(fehler: Vergleichsfehler) -> Self {
        fehler.meldung
    }
}

fn vergleiche(
    stand: &Stand,
    konto: &str,
    a: &Auszug,
    karte: &BTreeMap<i32, Isin>,
    neuer_ueberschuss: Option<Cent>,
) -> Result<(), Vergleichsfehler> {
    bereich(stand)?;
    let ueberschuss = neuer_ueberschuss.unwrap_or(stand.ibkr_papier_ueberschuss(konto)?);
    let pilot = stand.pilotauftragskennung(konto)?;
    let isin_von = |id| {
        karte
            .get(id)
            .ok_or("Für einen Broker-Kontrakt fehlt die ISIN.")
    };
    let bestand = a
        .positionen
        .iter()
        .map(|(id, n)| Ok((isin_von(id)?.clone(), *n)))
        .collect::<Result<BTreeMap<_, _>, &str>>()?;
    let mut offene = BTreeSet::new();
    for o in &a.orders {
        let nummer = if let Some(p) = pilot.filter(|p| p.referenz == o.referenz) {
            if u64::try_from(o.dauerhafte_id).ok() != Some(p.broker_id)
                || u64::try_from(o.kontrakt).ok() != Some(p.kontrakt)
            {
                return Err("Broker-ID oder Kontrakt des Pilotauftrags weicht ab.".into());
            }
            p.nr
        } else {
            o.referenz
                .parse::<u64>()
                .ok()
                .filter(|n| *n != 0 && n.to_string() == o.referenz)
                .filter(|n| pilot.is_none_or(|p| p.nr != *n))
                .ok_or("Offene Order hat keine eindeutige DepotSchlopf-Referenz.")?
        };
        let soll = stand
            .auftrag(nummer)
            .filter(|l| l.zustand.beim_broker())
            .ok_or("Gateway meldet eine offene Order ohne Journalbeleg.")?;
        let richtung = match soll.beleg.richtung {
            Richtung::Kauf => "Kauf",
            Richtung::Verkauf => "Verkauf",
        };
        if &soll.beleg.isin != isin_von(&o.kontrakt)?
            || soll.beleg.stueck != o.stueck
            || richtung != o.richtung
            || !offene.insert(nummer)
        {
            return Err("Eine offene Order weicht vom Journalbeleg ab.".into());
        }
    }

    let konto = Kontoauszug {
        bargeld: a
            .salden
            .gesamt
            .checked_sub(ueberschuss)
            .ok_or("Bargeld nach Abzug des Papierüberschusses nicht darstellbar.")?,
        bestand,
        offene,
        ..Kontoauszug::default()
    };
    let fehler = abweichungen(stand, &konto);
    if !fehler.is_empty() {
        return Err(Vergleichsfehler {
            meldung: format!("Abweichung vom IBKR-Papierjournal: {fehler:?}"),
            // Bei einer Auszahlung kann der alte Überschuss das aktuelle Bargeld übersteigen.
            nur_bargeld: a.salden.gesamt >= Cent::NULL
                && matches!(
                    fehler.as_slice(),
                    [Abweichung::Bargeld { .. }]
                        | [Abweichung::SaldoNegativ(_), Abweichung::Bargeld { .. }]
                ),
        });
    }

    Ok(())
}

pub fn geldbewegung(
    wurzel: &Path,
    konto: &str,
    tag: &str,
    betrag: &str,
    referenz: &str,
) -> ExitCode {
    let bewegung = (|| {
        let tag = Datum::lies(tag).ok_or("Das Datum der Geldbewegung ist ungültig.")?;
        let cent = betrag
            .parse::<i64>()
            .map(Cent)
            .map_err(|_| "Der EUR-Betrag der Geldbewegung ist ungültig.")?;
        IbkrPapierGeldbewegung::neu(tag, cent, referenz)
    })();
    match bewegung {
        Ok(bewegung) => abgleichen(wurzel, Some((konto, &bewegung))),
        Err(grund) => ausgang(Err(grund.into())),
    }
}

struct Geldbewegungsvorschau<'a> {
    bewegung: &'a IbkrPapierGeldbewegung,
    neuer_ueberschuss: Option<Cent>,
}

fn geldbewegung_vorbereiten<'a>(
    stand: &Stand,
    konto: &str,
    heute: Datum,
    eingabe: Option<(&str, &'a IbkrPapierGeldbewegung)>,
) -> Result<Option<Geldbewegungsvorschau<'a>>, &'static str> {
    let Some((erwartet, bewegung)) = eingabe else {
        return Ok(None);
    };
    if erwartet != konto {
        return Err("Das Papierkonto hat sich geändert. Bitte öffne die Geldbewegung erneut.");
    }
    if bewegung.tag() > heute {
        return Err("Das Datum der Geldbewegung liegt in der Zukunft.");
    }
    Ok(Some(Geldbewegungsvorschau {
        bewegung,
        neuer_ueberschuss: stand.ibkr_papier_geldbewegung_vorschau(konto, bewegung)?,
    }))
}

pub fn abgleichen(
    wurzel: &Path,
    geldbewegung: Option<(&str, &IbkrPapierGeldbewegung)>,
) -> ExitCode {
    ausgang(abgleich(wurzel, Anlass::Regulaer(geldbewegung)))
}

pub fn abgleichen_dienststart(wurzel: &Path, abdruck: &str) -> ExitCode {
    let Err(grund) = abgleich(wurzel, Anlass::Dienststart(abdruck)) else {
        return ExitCode::SUCCESS;
    };
    let code = fehlerausgang(&grund);
    if gateway_anmeldung_noetig(&grund) {
        eprintln!("[IBKR-Papier] Gateway-Anmeldung nötig.");
        if code == ExitCode::FAILURE {
            return ExitCode::from(ibkr_abruf::EXIT_WIEDERANLAUF_GATEWAY);
        }
    } else {
        eprintln!("[IBKR-Papier] Papierabgleich nach Neustart fehlgeschlagen: {grund}");
    }
    code
}

#[derive(Clone, Copy)]
enum Anlass<'a> {
    Regulaer(Option<(&'a str, &'a IbkrPapierGeldbewegung)>),
    Dienststart(&'a str),
}

impl Anlass<'_> {
    fn basis_euro(self, befund: super::basiswaehrung::Befund) -> Result<bool, &'static str> {
        // Der reguläre EUR-Auszug wird separat geprüft. Eine zusätzliche
        // BASE-Wiederholung belegt weder die Währung noch eine Geldbewegung.
        if matches!(self, Self::Regulaer(None) | Self::Dienststart(_))
            && befund == super::basiswaehrung::Befund::BaseWiederholt
        {
            println!(
                "[IBKR-Papier] Gleicher BASE-Saldo mehrfach gemeldet. Die Basiswährung bleibt unbestätigt."
            );
            return Ok(false);
        }
        befund.streng()
    }
}

type Ausfuehrungsnachweis = Result<ausfuehrungen::Nachweis, ausfuehrungen::Fehler>;

fn abgleich(wurzel: &Path, anlass: Anlass<'_>) -> Result<(), String> {
    let papier = papierbereich(wurzel)?;
    abgleich_mit_kennungsnachfrage(
        anlass,
        || {
            if papierbereich(wurzel)? != papier {
                return Err("Papierkonto hat sich geändert.".into());
            }
            abgleich_mit_abruf(
                wurzel,
                anlass,
                crate::jetzt,
                |aktuell, wiederanlauf| {
                    if aktuell != &papier {
                        return Err("Papierkonto hat sich geändert.");
                    }
                    let (client, auszug, struktur) =
                        abruf_mit_beleg(wurzel, aktuell, false, true, wiederanlauf)?;
                    let eur = anlass
                        .basis_euro(super::basiswaehrung::abrufen(&client, aktuell.konto())?)?;
                    Ok((client, auszug, struktur, eur))
                },
                ausfuehrungen::lesen,
                |zeile| eprintln!("{zeile}"),
            )
        },
        || {
            if let Anlass::Dienststart(abdruck) = anlass {
                pruefe_wiederanlauf(&papier, abdruck)?;
            }
            depot_journal::bereichshalt::pruefe(papier.daten(), papier.daten())?;
            super::pilotstand::fehlende_kennung_abgleichen(wurzel, &papier)?;
            Ok(())
        },
    )
}

fn abgleich_mit_kennungsnachfrage(
    anlass: Anlass<'_>,
    abgleich: impl Fn() -> Result<(), String>,
    nachfrage: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    use depot_journal::ibkr_auftrag::PILOTKENNUNG_FEHLT;

    let ergebnis = abgleich();
    if matches!(anlass, Anlass::Regulaer(Some(_)))
        || !ergebnis.as_ref().is_err_and(|grund| {
            grund == PILOTKENNUNG_FEHLT
                || grund == "Pilotauftrag muss vor dem Kontoabgleich geklärt werden."
        })
    {
        return ergebnis;
    }
    // Der erste vollständige Abgleich hat den alten Erfolg bereits entwertet.
    // Eine fehlende Kennung wird höchstens einmal nachgefragt, dann folgt ein neuer Vollabruf.
    if let Err(grund) = nachfrage() {
        eprintln!("[IBKR-Papier] Kennungsnachfrage fehlgeschlagen: {grund}");
        return ergebnis;
    }
    abgleich()
}

fn pruefe_wiederanlauf(papier: &Bereich<Papier>, abdruck: &str) -> Result<(), String> {
    depot_journal::bereichshalt::pruefe(papier.daten(), papier.daten())?;
    if Bereich::<Papier>::laden(papier.daten()).as_ref() != Ok(papier)
        || wiederanlauf_abdruck(papier)? != abdruck
    {
        return Err("Papierkonto oder Dienstgeneration hat sich geändert.".into());
    }
    Ok(())
}

fn vergleiche_mit_kontrakten(
    ordner: &Path,
    stand: &Stand,
    konto: &str,
    auszug: &Auszug,
    vorschau: Option<Cent>,
    fehlercode: &mut &'static str,
) -> Result<(), String> {
    *fehlercode = "zuordnung";
    let text = match std::fs::read_to_string(ordner.join("kontrakte.txt")) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(_) => return Err("Kontraktzuordnung unlesbar.".into()),
    };
    let karte = kontrakte(&text)?;
    *fehlercode = "abgleich";
    vergleiche(stand, konto, auszug, &karte, vorschau).map_err(|fehler| {
        if fehler.nur_bargeld {
            *fehlercode = "bargeld";
        }
        fehler.meldung
    })
}

fn beobachte_regulaer(
    journal: &mut Journal,
    tag: Datum,
    beleg: &str,
    vergleich: &Result<(), String>,
    geldbewegung: bool,
) -> Result<(), String> {
    journal.beobachte(tag, beleg).map_err(|_| {
        vergleich.as_ref().err().map_or_else(
            || "Der Abgleich konnte nicht im Journal belegt werden.".into(),
            |e| format!("{e} Der Halt konnte nicht im Journal belegt werden."),
        )
    })?;
    if geldbewegung && vergleich.is_err() {
        println!("[IBKR-Papier] Abgleichhalt im Journal belegt.");
    }
    Ok(())
}

fn abendabschluss(
    wurzel: &Path,
    buch: Journal,
    abschluss: Result<(), String>,
) -> Result<(), String> {
    let berichte = abendbericht::belegte_tage(buch.stand().beobachtungen());
    drop(buch);
    if abendbericht::uebergebe(&wurzel.join("daten"), berichte).is_err() {
        eprintln!(
            "[IBKR-Papier] Handy-Postausgang nicht verfügbar. Der nächste Abgleich versucht die Übergabe erneut."
        );
    }
    abschluss?;
    println!("[IBKR-Papier] Abgleich ohne Abweichung, im Journal belegt.");
    Ok(())
}

fn salden_text(auszug: &Auszug, eur: bool) -> String {
    let basis = if eur {
        depot_journal::ibkr_kontobestaetigung::BASIS_EUR
    } else {
        ""
    };
    format!(
        "Abgerechnetes Bargeld: {}. Verfügbare Mittel: {}.{basis}",
        saldo_text(auszug.salden.abgerechnet),
        saldo_text(auszug.salden.verfuegbar),
    )
}

fn abgleich_mit_abruf<Sitzung>(
    wurzel: &Path,
    anlass: Anlass<'_>,
    jetzt: impl FnOnce() -> Option<Zeitpunkt>,
    abruf: impl Fn(
        &Bereich<Papier>,
        bool,
    ) -> Result<(Sitzung, Auszug, &'static str, bool), &'static str>,
    ausfuehrungen_lesen: impl FnOnce(&Sitzung, &Bereich<Papier>, Datum) -> Ausfuehrungsnachweis,
    zusatzdiagnose: impl FnOnce(&str),
) -> Result<(), String> {
    let papier = papierbereich(wurzel)?;
    let konto = papier.konto();
    let (geldbewegung, wiederanlauf) = match anlass {
        Anlass::Regulaer(bewegung) => (bewegung, None),
        Anlass::Dienststart(abdruck) => (None, Some(abdruck)),
    };
    if let Some(erwartet) = wiederanlauf {
        pruefe_wiederanlauf(&papier, erwartet)?;
    }
    let _sperre = depot_journal::ibkr_neustart::sperren(&papier)?;
    // Der Startversuch braucht einen vollständigen Abruf, bevor das Journal geöffnet
    // (gegebenenfalls repariert) oder der neue Abgleichbeginn vermerkt wird.
    let vorab = wiederanlauf
        .map(|erwartet| {
            let auszug = abruf(&papier, true)?;
            pruefe_wiederanlauf(&papier, erwartet)?;
            Ok::<_, String>(auszug)
        })
        .transpose()?;
    let ordner = ordner(wurzel, konto);
    let pfad = ordner.join("journal.txt");
    let mut buch = Journal::oeffnen(&pfad).map_err(|_| "Journal nicht verfügbar.")?;
    let beginn = jetzt().ok_or("Uhrzeit nicht verfügbar.")?;
    let tag = beginn.frankfurt_tag().ok_or("Datum nicht verfügbar.")?;
    let bewegung = geldbewegung_vorbereiten(buch.stand(), konto, tag, geldbewegung)?;
    let vorschau = bewegung.as_ref().and_then(|b| b.neuer_ueberschuss);
    let mut abgleich = match wiederanlauf {
        Some(abdruck) => Papierabgleich::beginne_wiederanlauf(&papier, &mut buch, tag, abdruck)?,
        None => Papierabgleich::beginne(&papier, &mut buch, tag)?,
    };
    bereich(abgleich.journal().stand())?;
    let mut ueberschuss = abgleich.journal().stand().ibkr_papier_ueberschuss(konto)?;
    let nach_schluss = ausfuehrungen::nach_schluss(tag, beginn);
    let mut saldenbericht = None;
    let mut kontostruktur = None;
    let mut ausfuehrungen = None;
    let mut fehlercode = "gateway";
    let vergleich: Result<(), String> = (|| {
        let (client, auszug, struktur, eur) = match vorab {
            Some(abruf) => abruf,
            None => abruf(&papier, false)?,
        };
        kontostruktur = Some(struktur);
        saldenbericht = Some(salden_text(&auszug, eur));
        if nach_schluss {
            ausfuehrungen = Some(ausfuehrungen_lesen(&client, &papier, tag));
        }
        vergleiche_mit_kontrakten(
            &ordner,
            abgleich.journal().stand(),
            konto,
            &auszug,
            vorschau,
            &mut fehlercode,
        )?;
        if bewegung.is_some()
            && let Some(Err(grund)) = ausfuehrungen
        {
            return Err(grund.text().into());
        }
        if let Some((bewegung, nachher)) = bewegung.as_ref().zip(vorschau) {
            fehlercode = "geldbewegung";
            abgleich.bestaetige_geldbewegung(bewegung.bewegung)?;
            ueberschuss = nachher;
        }
        Ok(())
    })();
    if let Some(bericht) = &saldenbericht {
        println!("[IBKR-Papier] {bericht}");
    }
    println!("[IBKR-Papier] Papierüberschuss außerhalb des Handelsbudgets: {ueberschuss}.");
    let beleg = abgleichbeleg(
        vergleich.is_err().then_some(fehlercode),
        saldenbericht.as_deref(),
        kontostruktur,
        nach_schluss,
        ausfuehrungen.as_ref(),
    );
    let ausfuehrungsergebnis =
        ausfuehrungen::abgleich_ergebnis(ausfuehrungen.as_ref(), wiederanlauf.is_some());
    let abschluss = if wiederanlauf.is_some() {
        let ergebnis = wiederanlauf_ergebnis(vergleich, ausfuehrungsergebnis, zusatzdiagnose);
        abgleich.beende_wiederanlauf(tag, &beleg, ergebnis.is_ok())?;
        ergebnis
    } else {
        beobachte_regulaer(
            abgleich.journal(),
            tag,
            &beleg,
            &vergleich,
            bewegung.is_some(),
        )?;
        vergleich
            .and(ausfuehrungsergebnis)
            .and_then(|()| abgleich.abschliessen())
    };
    abendabschluss(wurzel, buch, abschluss)
}

fn wiederanlauf_ergebnis(
    vergleich: Result<(), String>,
    ausfuehrungsergebnis: Result<(), String>,
    zusatzdiagnose: impl FnOnce(&str),
) -> Result<(), String> {
    // Der Fehlerausgang meldet den führenden Fehler. Der zweite braucht eine eigene Zeile.
    if vergleich.is_err()
        && let Err(grund) = &ausfuehrungsergebnis
    {
        zusatzdiagnose(&format!("[IBKR-Papier] Ausführungsabruf: {grund}"));
    }
    vergleich.and(ausfuehrungsergebnis)
}

fn abgleichbeleg(
    halt: Option<&str>,
    saldenbericht: Option<&str>,
    kontostruktur: Option<&str>,
    nach_schluss: bool,
    ausfuehrungen: Option<&Ausfuehrungsnachweis>,
) -> String {
    let mut beleg = belegtext(
        halt,
        saldenbericht,
        kontostruktur,
        nach_schluss,
        ausfuehrungen,
    );
    if nach_schluss {
        abendbericht::ergaenze_beleg(&mut beleg, halt.is_some(), ausfuehrungen);
    }
    beleg
}

fn belegtext(
    halt: Option<&str>,
    saldenbericht: Option<&str>,
    kontostruktur: Option<&str>,
    nach_schluss: bool,
    ausfuehrungen: Option<&Ausfuehrungsnachweis>,
) -> String {
    let mut text = if halt.is_some() {
        ABGLEICH_HALT
    } else {
        ABGLEICH_OK
    }
    .to_owned();
    if let Some(salden) = saldenbericht {
        let _ = write!(text, ". {salden}");
    }
    if let Some(struktur) = kontostruktur {
        let _ = write!(
            text,
            "{ABGLEICH_FELDTRENNER}{ABGLEICH_KONTOSTRUKTUR}{struktur}"
        );
    }
    if let Some(grund) = halt {
        let _ = write!(text, "{ABGLEICH_FELDTRENNER}{ABGLEICH_HALTGRUND}{grund}");
    }
    if nach_schluss {
        let _ = write!(text, "{ABGLEICH_FELDTRENNER}{ABGLEICH_AUSFUEHRUNGEN}");
        match ausfuehrungen {
            Some(Ok(beleg)) => {
                let _ = write!(text, "{} {}", beleg.zeit, beleg.ids.len());
                for id in &beleg.ids {
                    let _ = write!(text, " {id}");
                }
            }
            Some(Err(grund)) => {
                let _ = write!(text, "fehlt {}", grund.code());
            }
            None => {
                let _ = write!(text, "fehlt {}", halt.unwrap_or("abgleich"));
            }
        }
    }
    text
}

#[cfg(test)]
mod pilot_tests;

#[cfg(test)]
mod wiederanlauf_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ibkr::{OffeneOrder, Salden};

    #[test]
    fn belegt_null_ausfuehrungen_und_fehler_getrennt_vom_kontoabgleich() -> Result<(), &'static str>
    {
        let zeit = depot_kern::Zeitpunkt::lies("2026-11-20T17:00:00Z").ok_or("Zeit fehlt")?;
        let auszug = Ok(ausfuehrungen::Nachweis {
            zeit,
            ids: BTreeSet::new(),
            geschaefte: Some((0, 0)),
        });
        assert_eq!(
            belegtext(None, None, Some("Einzelkonto"), true, Some(&auszug)),
            format!(
                "{ABGLEICH_OK} | IBKR-Papier-Kontostruktur: Einzelkonto | IBKR-Papier-Ausführungen: {zeit} 0"
            )
        );
        assert_eq!(
            belegtext(Some("abgleich"), None, None, true, Some(&auszug)),
            format!(
                "{ABGLEICH_HALT} | IBKR-Papier-Halt: abgleich | IBKR-Papier-Ausführungen: {zeit} 0"
            )
        );
        assert_eq!(
            belegtext(
                None,
                None,
                None,
                true,
                Some(&Err(ausfuehrungen::Fehler::Gateway))
            ),
            format!("{ABGLEICH_OK} | IBKR-Papier-Ausführungen: fehlt gateway")
        );
        assert_eq!(
            belegtext(Some("gateway"), None, None, false, None),
            format!("{ABGLEICH_HALT} | IBKR-Papier-Halt: gateway")
        );
        Ok(())
    }

    #[test]
    fn nur_gesamtbargeld_positionen_und_orders_muessen_uebereinstimmen() -> Result<(), String> {
        let ordner = std::env::temp_dir().join(format!("depot-ibkr-test-{}", std::process::id()));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let ergebnis = (|| {
            let pfad = ordner.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut journal = Journal::oeffnen(&pfad).map_err(fehler)?;
            let start = LANGFRIST.startkapital;
            journal
                .setze_topf(&Topf::neu(TopfId::A, start).map_err(|e| format!("{e:?}"))?)
                .map_err(fehler)?;
            let mut a = Auszug {
                salden: Salden {
                    gesamt: start,
                    abgerechnet: Some(start),
                    verfuegbar: Some(start),
                },
                positionen: BTreeMap::new(),
                orders: Vec::new(),
            };
            let karte = kontrakte("123 DE0007164600")?;
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte, None).is_ok());
            a.salden.gesamt = Cent::NULL;
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte, None).is_err());
            a.salden.gesamt = start;
            a.salden.abgerechnet = None;
            a.salden.verfuegbar = Some(Cent::NULL);
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte, None).is_ok());
            a.positionen.insert(123, 1);
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte, None).is_err());
            a.positionen.clear();
            a.orders.push(OffeneOrder {
                dauerhafte_id: 4,
                referenz: "7".into(),
                kontrakt: 123,
                richtung: "Kauf",
                stueck: 1,
            });
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte, None).is_err());
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(ordner);
        ergebnis
    }

    #[test]
    fn kontraktzuordnung_muss_eindeutig_und_freigegeben_sein() {
        assert!(kontrakte("123 DE0007164600").is_ok());
        assert!(kontrakte("123 DE0007164600\n124 DE0007164600").is_err());
        assert!(kontrakte("123 US0378331005").is_err());
    }

    #[test]
    fn eroeffnung_begrenzt_handelsbudget_und_gleicht_brokersaldo_centgenau_ab() -> Result<(), String>
    {
        let konto = "DU12345";
        let ordner =
            std::env::temp_dir().join(format!("depot-ibkr-eroeffnung-{}", std::process::id()));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let ergebnis = (|| {
            let pfad = ordner.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut journal = Journal::oeffnen(&pfad).map_err(fehler)?;
            let mut abruf = Auszug {
                salden: Salden {
                    gesamt: Cent(350_000),
                    abgerechnet: None,
                    verfuegbar: Some(Cent(349_999)),
                },
                positionen: BTreeMap::new(),
                orders: Vec::new(),
            };
            assert!(eroeffne(&mut journal, konto, &abruf).is_err());
            abruf.salden.verfuegbar = Some(Cent(350_000));
            abruf.positionen.insert(123, 1);
            assert!(eroeffne(&mut journal, konto, &abruf).is_err());
            abruf.positionen.clear();
            abruf.orders.push(OffeneOrder {
                dauerhafte_id: 1,
                referenz: "fremd".into(),
                kontrakt: 123,
                richtung: "Kauf",
                stueck: 1,
            });
            assert!(eroeffne(&mut journal, konto, &abruf).is_err());
            abruf.orders.clear();
            eroeffne(&mut journal, konto, &abruf)?;
            drop(journal);

            let journal = Journal::oeffnen(&pfad).map_err(fehler)?;
            let stand = journal.stand();
            assert_eq!(bereich(stand)?.bargeld(), LANGFRIST.startkapital);
            assert_eq!(stand.ibkr_papier_ueberschuss(konto)?, Cent(250_000));
            let karte = BTreeMap::new();
            vergleiche(stand, konto, &abruf, &karte, None)?;
            assert!(vergleiche(stand, "DU54321", &abruf, &karte, None).is_err());
            assert!(vergleiche(stand, "U12345", &abruf, &karte, None).is_err());
            for geaendert in [Cent(349_999), Cent(350_001)] {
                abruf.salden.gesamt = geaendert;
                assert!(vergleiche(stand, konto, &abruf, &karte, None).is_err());
            }
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(ordner);
        ergebnis
    }

    #[test]
    fn geldbewegung_erklaert_nur_einzige_centgenaue_bargeldabweichung() -> Result<(), String> {
        let konto = "DU12345";
        let ordner =
            std::env::temp_dir().join(format!("depot-ibkr-geldbewegung-{}", std::process::id()));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let ergebnis = (|| {
            let pfad = ordner.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut journal = Journal::oeffnen(&pfad).map_err(fehler)?;
            journal
                .eroeffne_ibkr_papier(konto, Cent(350_000))
                .map_err(fehler)?;
            let stand = journal.stand();
            let tag = Datum::lies("2026-12-07").ok_or("Datum fehlt.")?;
            let vortag = tag.plus_tage(-1).ok_or("Vortag fehlt.")?;
            let karte = kontrakte("123 DE0007164600")?;
            let mut auszug = Auszug {
                salden: Salden {
                    gesamt: Cent(350_000),
                    abgerechnet: None,
                    verfuegbar: None,
                },
                positionen: BTreeMap::new(),
                orders: Vec::new(),
            };
            for (betrag, kontostand, falscher_stand) in [
                (Cent(10_000), Cent(360_000), Cent(360_001)),
                (Cent(-150_000), Cent(200_000), Cent(199_999)),
            ] {
                let bewegung = IbkrPapierGeldbewegung::neu(tag, betrag, "IBKR-123")?;
                assert!(
                    geldbewegung_vorbereiten(stand, konto, vortag, Some((konto, &bewegung)))
                        .is_err()
                );
                assert!(
                    geldbewegung_vorbereiten(stand, konto, tag, Some(("DU54321", &bewegung)))
                        .is_err()
                );
                let vorschau =
                    geldbewegung_vorbereiten(stand, konto, tag, Some((konto, &bewegung)))?
                        .and_then(|b| b.neuer_ueberschuss);
                auszug.salden.gesamt = falscher_stand;
                assert!(vergleiche(stand, konto, &auszug, &karte, vorschau).is_err());
                auszug.salden.gesamt = kontostand;
                assert!(
                    vergleiche(stand, konto, &auszug, &karte, None).is_err_and(|e| e.nur_bargeld)
                );
                vergleiche(stand, konto, &auszug, &karte, vorschau)?;
                auszug.positionen.insert(123, 1);
                assert!(
                    vergleiche(stand, konto, &auszug, &karte, vorschau)
                        .is_err_and(|e| !e.nur_bargeld)
                );
                auszug.positionen.clear();
                auszug.orders.push(OffeneOrder {
                    dauerhafte_id: 4,
                    referenz: "7".into(),
                    kontrakt: 123,
                    richtung: "Kauf",
                    stueck: 1,
                });
                assert!(
                    vergleiche(stand, konto, &auszug, &karte, vorschau)
                        .is_err_and(|e| !e.nur_bargeld)
                );
                auszug.orders.clear();
            }
            assert_eq!(stand.ibkr_papier_ueberschuss(konto)?, Cent(250_000));
            assert_eq!(bereich(stand)?.bargeld(), LANGFRIST.startkapital);
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(ordner);
        ergebnis
    }
}
