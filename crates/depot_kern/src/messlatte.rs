//! Festgeschriebene Messlatte für den internen Papierhandel und separates IBKR-Profil.

use crate::Cent;

pub const MINDEST_TAGE: usize = 60;
pub const MINDEST_VORSPRUNG_BP: i64 = 0;
pub const HOECHSTER_RUECKGANG_BP: i64 = 1_500;
pub const HOECHSTER_AUSFALL_BP: i64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ergebnis {
    Traegt,
    NochNicht,
    Verfehlt,
    NichtBewertbar,
}

pub fn bewertung(
    tage: usize,
    vorsprung: Option<i64>,
    rueckgang: Option<i64>,
    ausfall: Option<i64>,
) -> Ergebnis {
    let (Some(v), Some(r), Some(a)) = (vorsprung, rueckgang, ausfall) else {
        return Ergebnis::NichtBewertbar;
    };
    if v < MINDEST_VORSPRUNG_BP || r >= HOECHSTER_RUECKGANG_BP || a > HOECHSTER_AUSFALL_BP {
        Ergebnis::Verfehlt
    } else if tage < MINDEST_TAGE {
        Ergebnis::NochNicht
    } else {
        Ergebnis::Traegt
    }
}

/// Größter Rückgang mit Startgeld als erstem Höchststand und Aufrundung in Basispunkten.
pub fn rueckgang_bp(verlauf: &[Option<Cent>], start: Cent) -> Option<i64> {
    let fehlt = verlauf.iter().filter(|w| w.is_none()).count();
    if verlauf.is_empty() || fehlt.saturating_mul(10) > verlauf.len() || start.0 <= 0 {
        return None;
    }
    let mut hoch = start;
    let mut max = 0;
    for wert in verlauf.iter().flatten().copied() {
        hoch = hoch.max(wert);
        let nenner = i128::from(hoch.0);
        let zaehler = i128::from(hoch.0)
            .checked_sub(i128::from(wert.0))?
            .checked_mul(10_000)?;
        let bp = zaehler
            .checked_add(nenner.checked_sub(1)?)?
            .checked_div(nenner)?;
        max = max.max(i64::try_from(bp).ok()?);
    }
    Some(max)
}

/// Anteil ausgefallener und begonnener Tage an allen Handelstagen, in Basispunkten.
pub fn ausfall_bp(ausfaelle: usize, tage: usize) -> Option<i64> {
    let zaehler = ausfaelle.checked_mul(10_000)?;
    let bp = zaehler
        .checked_add(tage.checked_sub(1)?)?
        .checked_div(tage)?;
    i64::try_from(bp).ok()
}

/// Das in #357 freigegebene Profil für den Langfrist-Bereich am IBKR-Papierkonto
/// und die spätere Echtgeldstufe. Der Kodex bindet diese Datei an die Festschreibung.
pub mod ibkr {
    /// F1/F4 für offene Echtkäufe. Bei ausbleibender Antwort erneut prüfen,
    /// bei fehlendem Kurs den eigenen Rest mit Profilrecht stornieren.
    /// Bei abgerissenem Bestandsabruf zuerst anhalten. Ein Storno setzt
    /// immer eine erneute eindeutige Zuordnung voraus und löst keine Reserve.
    pub const fn restschutz_abstand_s(fehler: u32) -> i64 {
        match fehler {
            0 | 1 => 60,
            2 => 120,
            3 => 240,
            _ => 300,
        }
    }

    pub const RESTSCHUTZ_FRIST_S: i64 = 300;
    pub const RESTSCHUTZ_WARNUNG_FEHLER: u32 = 3;
    pub const RESTSCHUTZ_WARNUNG_S: i64 = 900;

    use crate::Cent;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct KiTakt {
        pub ki_pflichtblick_woechentlich: bool,
        pub ki_gruendlich_monatlich: bool,
        pub ki_ausserhalb_des_takts_nur_bei_anlass: bool,
        pub ki_anfragen_pro_tag_max: u8,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Schutz {
        pub halt_tagesverlust_bp: u16,
        pub notbremse_hochstand_bp: u16,
        pub notbremse_storniert_kauforders: bool,
        pub notbremse_verkauf_nur_nach_bestaetigung: bool,
        pub schutzstopp_beim_broker: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Vergleich {
        pub etf_kaufen_und_halten_nach_kosten: bool,
        pub estr_daneben_berichten: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Echtgeldkriterien {
        pub papiermonate_min_nach_technischer_abnahme: u8,
        pub regelverletzungen_max: u8,
        pub mehrkosten_max_bp: u16,
        pub abgleiche_muessen_stimmen: bool,
        pub identitaetspruefung: bool,
        pub separate_echtgeldfreigabe: bool,
        pub aufstockung_nach_echtmonaten_min: u8,
    }

    /// Alle Prozentwerte sind Basispunkte, alle Geldbeträge Eurocent.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Profil {
        pub startkapital: Cent,
        pub langfrist: Cent,
        pub sicher: Cent,
        pub kurzfrist: Cent,
        pub gebuehrenpuffer: Cent,
        pub kaufpuffer_bp: u16,
        pub kontoart: &'static str,
        pub margin_erlaubt: bool,
        pub waehrung: &'static str,
        pub tarif: &'static str,
        pub routing: &'static str,
        pub etf_isin: &'static str,
        pub aktien_isins: &'static [&'static str],
        pub positionen_max: u8,
        pub etf_anteil_max_bp: u16,
        pub aktienanteil_max_bp: u16,
        pub ordergebuehr_max: Cent,
        pub gebuehrenquote_max_bp: u16,
        pub mindestorder: Cent,
        pub orders_je_jahr_max_ohne_erstkauf: u8,
        pub erstkauforders_max: u8,
        pub orders_im_ersten_monat_max: u8,
        pub umschichtung_min_bp: u16,
        pub verkaufserloes_nur_nach_gutschrift: bool,
        pub handelsbudget_jahr_ohne_erstkauf_bp: u16,
        pub handelsbudget_jahr_ohne_erstkauf: Cent,
        pub ki_budget_monat_gemeinsam: Cent,
        pub ki_budget_jahr_gemeinsam: Cent,
        pub ki_und_gebuehrenbudget_jahr_bp: u16,
        pub ki_und_gebuehrenbudget_jahr: Cent,

        pub ki_takt: KiTakt,
        pub schutz: Schutz,
        pub vergleich: Vergleich,
        pub echtgeldkriterien: Echtgeldkriterien,
    }

    pub const PAPIER_LANGFRIST: Profil = Profil {
        startkapital: Cent(100_000),
        langfrist: Cent(100_000),
        sicher: Cent(0),
        kurzfrist: Cent(0),
        gebuehrenpuffer: Cent(3_000),
        kaufpuffer_bp: 100,
        kontoart: "Cash",
        margin_erlaubt: false,
        waehrung: "EUR",
        tarif: "Tiered",
        routing: "SmartRouting",
        etf_isin: "IE00B4L5Y983", // EUNL
        // Feste Liste aus #357. Änderungen an der allgemeinen Beobachtungsliste wirken hier nicht mit.
        aktien_isins: &[
            "DE0007164600", // SAP
            "DE0007236101", // Siemens
            "DE0008404005", // Allianz
            "DE0005557508", // Deutsche Telekom
            "DE000BASF111", // BASF
            "DE0007100000", // Mercedes-Benz
            "DE0008430026", // Münchener Rück
            "DE0005810055", // Deutsche Börse
            "DE0006231004", // Infineon
            "DE0005190003", // BMW
        ],
        positionen_max: 3,
        etf_anteil_max_bp: 6_000,
        aktienanteil_max_bp: 3_000,
        ordergebuehr_max: Cent(218),
        gebuehrenquote_max_bp: 100,
        mindestorder: Cent(22_000),
        orders_je_jahr_max_ohne_erstkauf: 24,
        erstkauforders_max: 3,
        orders_im_ersten_monat_max: 2,
        umschichtung_min_bp: 500,
        verkaufserloes_nur_nach_gutschrift: true,
        handelsbudget_jahr_ohne_erstkauf_bp: 400,
        handelsbudget_jahr_ohne_erstkauf: Cent(4_000),
        ki_budget_monat_gemeinsam: Cent(150),
        ki_budget_jahr_gemeinsam: Cent(1_800),
        ki_und_gebuehrenbudget_jahr_bp: 650,
        ki_und_gebuehrenbudget_jahr: Cent(6_500),

        ki_takt: KiTakt {
            ki_pflichtblick_woechentlich: true,
            ki_gruendlich_monatlich: true,
            ki_ausserhalb_des_takts_nur_bei_anlass: true,
            ki_anfragen_pro_tag_max: 1,
        },
        schutz: Schutz {
            halt_tagesverlust_bp: 500,
            notbremse_hochstand_bp: 2_000,
            notbremse_storniert_kauforders: true,
            notbremse_verkauf_nur_nach_bestaetigung: true,
            schutzstopp_beim_broker: false,
        },
        vergleich: Vergleich {
            etf_kaufen_und_halten_nach_kosten: true,
            estr_daneben_berichten: true,
        },
        echtgeldkriterien: Echtgeldkriterien {
            papiermonate_min_nach_technischer_abnahme: 0,
            regelverletzungen_max: 0,
            mehrkosten_max_bp: 2_000,
            abgleiche_muessen_stimmen: true,
            identitaetspruefung: true,
            separate_echtgeldfreigabe: true,
            aufstockung_nach_echtmonaten_min: 12,
        },
    };

    /// R30. Der Prüfvermerk ist eine Bestätigung des Projektkontos.
    /// Ob die benannten Beteiligten tatsächlich unabhängig sind, muss es prüfen.
    /// Die technische Prüfung erkennt gleiche Namen, keine weiteren Identitäten.
    pub fn abnahmevermerk_passt(text: &str, commit: &str) -> bool {
        const FUSSZEILE: &str = "\n\n---\n_Generated by [Claude Code](https://claude.ai/code)_";
        if !matches!(commit.len(), 40 | 64)
            || !commit
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return false;
        }
        let zeile = text
            .strip_suffix(FUSSZEILE)
            .or_else(|| text.strip_suffix('\n')?.strip_suffix(FUSSZEILE))
            .unwrap_or(text);
        let Some(rollen) = zeile
            .strip_prefix("DepotSchlopf-Abnahme-v2 | Autor: ")
            .and_then(|s| s.strip_suffix(commit))
            .and_then(|s| s.strip_suffix(" | unabhängig ohne Einwand | "))
        else {
            return false;
        };
        let Some((autor, pruefer)) = rollen.split_once(" | Prüfer: ") else {
            return false;
        };
        matches!((pruefname(autor), pruefname(pruefer)), (Some(a), Some(p)) if a != p)
    }

    /// Kurze Projekt- oder Personennamen. Keine freien Zusatzfelder oder
    /// unsichtbaren Zeichen. Trennzeichen und Schreibweise unterscheiden keine Rollen.
    fn pruefname(name: &str) -> Option<String> {
        let buchstabe = |c: char| c.is_ascii_alphabetic() || "ÄÖÜäöüßẞ".contains(c);
        if name.len() > 80 || !buchstabe(name.chars().next()?) {
            return None;
        }
        let mut schluessel = String::new();
        for teil in name.split([' ', '-']) {
            if teil.is_empty() || !teil.chars().all(|c| buchstabe(c) || c.is_ascii_digit()) {
                return None;
            }
            schluessel.push_str(teil);
        }
        Some(
            schluessel
                .to_lowercase()
                .replace('ä', "ae")
                .replace('ö', "oe")
                .replace('ü', "ue")
                .replace('ß', "ss"),
        )
    }

    /// R30. Der persönliche Geldabdruck bindet die vollständigen Git-Einträge
    /// dieser Dateien. Die technische Prüfung umfasst weiterhin den ganzen Stand.
    pub fn geldrelevanter_pfad(pfad: &str) -> bool {
        matches!(
            pfad,
            "Cargo.lock"
                | "Cargo.toml"
                | "kodex/festschreibung.txt"
                | "crates/depot_sammler/src/ibkr.rs"
                | "crates/depot_dienst/src/werkbank.rs"
                | "crates/depot_dienst/src/werkbank/restschutz.rs"
        ) || pfad.ends_with("/Cargo.toml")
            || [
                "crates/depot_auftrag/",
                "crates/depot_journal/",
                "crates/depot_regelwerk/",
                "crates/depot_kern/",
                "crates/depot_sammler/src/ibkr/",
            ]
            .iter()
            .any(|ordner| pfad.starts_with(ordner))
    }

    /// D14/D15. Die zehn Vergleichswerte bleiben ausschließlich im Papierprofil.
    pub const LANGFRIST: Profil = Profil {
        aktien_isins: &[],
        aktienanteil_max_bp: 0,
        etf_anteil_max_bp: 9_700,
        positionen_max: 1,
        erstkauforders_max: 1,
        ..PAPIER_LANGFRIST
    };
    /// Ausschließlich für neue Modellrechnungen. Bestehende Belege bleiben an LANGFRIST gebunden.
    pub const PLAN_PAPIER: Profil = Profil {
        startkapital: Cent(1_000_000),
        langfrist: Cent(1_000_000),
        gebuehrenpuffer: Cent(30_000),
        handelsbudget_jahr_ohne_erstkauf_bp: 40,
        ki_und_gebuehrenbudget_jahr_bp: 65,
        ..PAPIER_LANGFRIST
    };

    /// Echtprofil nur mit passendem Journal und eigener Betragsfreigabe.
    pub const PLAN_ECHT: Profil = Profil {
        startkapital: PLAN_PAPIER.startkapital,
        langfrist: PLAN_PAPIER.langfrist,
        gebuehrenpuffer: PLAN_PAPIER.gebuehrenpuffer,
        handelsbudget_jahr_ohne_erstkauf_bp: PLAN_PAPIER.handelsbudget_jahr_ohne_erstkauf_bp,
        ki_und_gebuehrenbudget_jahr_bp: PLAN_PAPIER.ki_und_gebuehrenbudget_jahr_bp,
        ..LANGFRIST
    };
    pub const ERSTKAUF_MAX: Cent = Cent(600);
    pub const VERKAUF_MAX: Cent = Cent(600);

    pub fn echtprofil(betrag: Cent) -> Option<&'static Profil> {
        [&LANGFRIST, &PLAN_ECHT]
            .into_iter()
            .find(|p| p.startkapital == betrag)
    }

    pub fn kaufprofil(betrag: Cent, erster: bool) -> Option<Profil> {
        let mut p = *echtprofil(betrag)?;
        if erster && betrag == PLAN_ECHT.startkapital {
            p.ordergebuehr_max = ERSTKAUF_MAX;
        }
        Some(p)
    }

    #[test]
    fn nur_genau_passende_betraege() {
        assert_eq!(echtprofil(Cent(100_000)), Some(&LANGFRIST));
        assert_eq!(echtprofil(Cent(1_000_000)), Some(&PLAN_ECHT));
        for wert in [0, 100_001, 999_999, 1_000_001] {
            assert!(echtprofil(Cent(wert)).is_none());
        }
    }

    /// Technische Vorprüfung ohne Verbindung zu Journal, Freigabe oder Versand.
    #[derive(Debug, Clone, Copy)]
    pub struct Entwurf {
        pub erstkauf_gebuehr_vorgeschlagen: Cent,
        pub erstkauf_freigegeben: bool,
    }

    pub const ENTWURF: Entwurf = Entwurf {
        erstkauf_gebuehr_vorgeschlagen: ERSTKAUF_MAX,
        erstkauf_freigegeben: false,
    };

    #[derive(Debug, PartialEq, Eq)]
    pub enum Vorbereitung {
        Neu,
        NeueBindungNoetig,
        Gesperrt,
    }

    /// Unbelegte Historie, ausstehende Aufträge und frühere Orders sperren den Übergang.
    pub fn vorbereiten(journal: Option<Cent>, orderfrei_belegt: bool) -> Vorbereitung {
        match journal {
            None if orderfrei_belegt => Vorbereitung::Neu,
            Some(betrag) if orderfrei_belegt && betrag == LANGFRIST.startkapital => {
                Vorbereitung::NeueBindungNoetig
            }
            _ => Vorbereitung::Gesperrt,
        }
    }

    impl Entwurf {
        /// Reine Was-wäre-wenn-Rechnung für dieselbe kumulierte Gebühr aller Teilfüllungen.
        pub fn modell_passt(&self, isin: &str, bisherige_orders: u64, gebuehr: Cent) -> bool {
            let maximum = if bisherige_orders == 0 {
                self.erstkauf_gebuehr_vorgeschlagen
            } else {
                PLAN_ECHT.ordergebuehr_max
            };
            isin == PLAN_ECHT.etf_isin && gebuehr >= Cent::NULL && gebuehr <= maximum
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geldabdruck_bindet_restschutz_und_aufruf() {
        for pfad in [
            "crates/depot_dienst/src/werkbank.rs",
            "crates/depot_dienst/src/werkbank/restschutz.rs",
        ] {
            assert!(ibkr::geldrelevanter_pfad(pfad));
        }
    }

    #[test]
    fn ibkr_positivliste_deckt_nur_die_freigegebenen_xetra_werte_ab() -> Result<(), String> {
        use crate::{Boerse, Isin, liste};

        let profil = ibkr::PAPIER_LANGFRIST;
        let liste = liste::beobachtungsliste()?;
        let aktien: std::collections::BTreeSet<_> = profil.aktien_isins.iter().copied().collect();
        assert_eq!(aktien.len(), profil.aktien_isins.len());
        for isin in aktien {
            assert!(!liste::ETF_ISIN.contains(&isin));
            assert!(
                liste
                    .iter()
                    .any(|wert| wert.boerse == Boerse::Xetra && wert.isin.als_str() == isin)
            );
        }
        let etf = Isin::neu(profil.etf_isin).map_err(|e| format!("{e:?}"))?;
        assert!(
            liste
                .iter()
                .any(|wert| wert.kuerzel == "EUNL.DEX" && wert.isin == etf)
        );
        Ok(())
    }

    #[test]
    fn m3_rueckgang_1500() {
        let v = [500_000, 520_000, 442_000, 480_000].map(|n| Some(Cent(n)));
        let r = rueckgang_bp(&v, Cent(500_000));
        assert_eq!(r, Some(1_500));
        assert_eq!(bewertung(60, Some(0), r, Some(0)), Ergebnis::Verfehlt);
    }

    #[test]
    fn m3_rueckgang_1499() {
        let v = [500_000, 520_000, 442_100, 480_000].map(|n| Some(Cent(n)));
        let r = rueckgang_bp(&v, Cent(500_000));
        assert_eq!(r, Some(1_499));
        assert_eq!(bewertung(60, Some(0), r, Some(0)), Ergebnis::Traegt);
    }

    #[test]
    fn rueckgang_zaehlt_startgeld_als_hoechststand() {
        assert_eq!(
            rueckgang_bp(&[Some(Cent(400_000))], Cent(500_000)),
            Some(2_000)
        );
    }

    #[test]
    fn zu_viele_unbewertbare_tage() {
        let mut v = vec![Some(Cent(500_000)); 17];
        v.extend([None; 3]);
        assert_eq!(rueckgang_bp(&v, Cent(500_000)), None);
    }

    #[test]
    fn m4_ausfaelle_500() {
        assert_eq!(ausfall_bp(5, 100), Some(500));
        assert_eq!(
            bewertung(100, Some(0), Some(0), ausfall_bp(5, 100)),
            Ergebnis::Traegt
        );
    }

    #[test]
    fn m4_ausfaelle_501() {
        assert_eq!(ausfall_bp(51, 1000), Some(510));
        assert_eq!(ausfall_bp(51, 1019), Some(501));
        assert_eq!(
            bewertung(100, Some(0), Some(0), ausfall_bp(51, 1019)),
            Ergebnis::Verfehlt
        );
    }

    #[test]
    fn m1_zu_frueh() {
        assert_eq!(
            bewertung(59, Some(0), Some(0), Some(0)),
            Ergebnis::NochNicht
        );
    }

    #[test]
    fn m1_genau() {
        assert_eq!(bewertung(60, Some(0), Some(0), Some(0)), Ergebnis::Traegt);
    }

    #[test]
    fn vorsprung_null_reicht() {
        assert_eq!(bewertung(60, Some(0), Some(0), Some(0)), Ergebnis::Traegt);
        assert_eq!(
            bewertung(60, Some(-1), Some(0), Some(0)),
            Ergebnis::Verfehlt
        );
    }
}

#[test]
fn plan_ist_getrennt_und_erhoeht_keine_kostengrenze() {
    use ibkr::{LANGFRIST, PLAN_ECHT, PLAN_PAPIER};
    assert_eq!(LANGFRIST.startkapital, Cent(100_000));
    assert_ne!(LANGFRIST, PLAN_ECHT);
    assert_eq!(PLAN_ECHT.etf_anteil_max_bp, 9700);
    assert!(PLAN_ECHT.aktien_isins.is_empty());
    assert_eq!(PLAN_ECHT.aktienanteil_max_bp, 0);
    assert_eq!(PLAN_ECHT.positionen_max, 1);
    assert_eq!(PLAN_ECHT.erstkauforders_max, 1);
    for p in [PLAN_PAPIER, PLAN_ECHT] {
        assert_eq!(p.startkapital, Cent(1_000_000));
        assert_eq!(p.langfrist, p.startkapital);
        assert_eq!(p.schutz, LANGFRIST.schutz);
        assert_eq!(p.echtgeldkriterien, LANGFRIST.echtgeldkriterien);
        assert!(!p.margin_erlaubt && p.echtgeldkriterien.separate_echtgeldfreigabe);
        assert_eq!(p.ordergebuehr_max, Cent(218));
        assert_eq!(p.ki_budget_monat_gemeinsam, Cent(150));
        assert_eq!(
            p.startkapital
                .anteil_bp_ab(i64::from(p.handelsbudget_jahr_ohne_erstkauf_bp)),
            Some(Cent(4000))
        );
        assert_eq!(
            p.startkapital
                .anteil_bp_ab(i64::from(p.ki_und_gebuehrenbudget_jahr_bp)),
            Some(Cent(6500))
        );
    }
}

#[test]
fn entwurf_ist_keine_freigabe() {
    use ibkr::{ENTWURF, PLAN_ECHT, Vorbereitung, vorbereiten};
    let plan = ENTWURF;
    assert!(!plan.erstkauf_freigegeben);
    let id = PLAN_ECHT.etf_isin;
    assert!(plan.modell_passt(id, 0, Cent(600)));
    assert!(!plan.modell_passt(id, 0, Cent(601)));
    assert!(!plan.modell_passt("DE0005557508", 0, Cent(100)));
    assert!(plan.modell_passt(id, 1, Cent(218)));
    assert!(!plan.modell_passt(id, 1, Cent(219)));
    assert!(!plan.modell_passt(id, 2, Cent(600)));
    assert_eq!(vorbereiten(None, true), Vorbereitung::Neu);
    assert_eq!(
        vorbereiten(Some(Cent(100_000)), true),
        Vorbereitung::NeueBindungNoetig
    );
    assert_eq!(
        vorbereiten(Some(Cent(100_000)), false),
        Vorbereitung::Gesperrt
    );
    assert_eq!(
        vorbereiten(Some(Cent(200_000)), true),
        Vorbereitung::Gesperrt
    );
}
