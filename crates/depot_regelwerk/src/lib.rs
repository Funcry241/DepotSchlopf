//! DepotSchlopf – Regelwerk.
//!
//! Das Regelwerk entscheidet. Es ist eine reine Funktion ohne Netz- und Dateizugriff und der
//! einzige Ort, an dem ein [`GenehmigterAuftrag`] entstehen kann. Die KIs liefern nur Zielgewichte.

// Die harten Lints stehen auf `forbid`: Der Compiler lehnt jede lokale Ausnahme ab, auch eine
// hinter `cfg_attr` (R26, Befund 1·G01). Die Liste haelt der Kodex fest.
#![forbid(
    unsafe_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

pub mod auftrag;
pub mod daten;
pub mod entscheidung;
pub mod geldmarkt;
pub mod langfrist;
pub mod papierprobe;
pub mod waechter;

pub use auftrag::{
    Anlass, Auftrag, AuftragsKennung, GenehmigterAuftrag, Kennungsvergabe, RegelBeleg, Richtung,
};
pub use daten::{DatenFehler, Tageswerte, pruefe_kurse, waehle_morgenwerte, waehle_tageswerte};
pub use entscheidung::{
    Befund, Eingabe, Entscheidung, VerwerfGrund, Wiederholung, entscheide, entscheide_ersatzkauf,
    entscheide_mit_kaufbudget, entscheide_tausch, entscheide_wiederholung, frist_auftraege,
    stopp_auftraege,
};
pub use waechter::{WaechterBefund, notbremse_auftraege, waechter};

/// D14/D15. Puffer und Ordergebühr gehen dem ETF-Einsatz vor.
pub fn echtkauf_passt(isin: &depot_kern::Isin, limit: depot_kern::Cent, stueck: u64) -> bool {
    kauf_passt(&depot_kern::messlatte::ibkr::LANGFRIST, isin, limit, stueck)
}

pub fn kauf_passt(
    p: &depot_kern::messlatte::ibkr::Profil,
    isin: &depot_kern::Isin,
    limit: depot_kern::Cent,
    stueck: u64,
) -> bool {
    isin.als_str() == p.etf_isin
        && limit.0 > 0
        && limit.mal_stueck(stueck).is_some_and(|wert| {
            wert >= p.mindestorder
                && depot_kern::Grenzen::standard()
                    .gebuehren()
                    .fuer(wert)
                    .is_some_and(|g| g <= p.ordergebuehr_max)
                && wert
                    .anteil_bp_ab(i64::from(p.gebuehrenquote_max_bp))
                    .is_some_and(|max| max >= p.ordergebuehr_max)
                && p.startkapital
                    .anteil_bp_ab(i64::from(p.etf_anteil_max_bp))
                    .is_some_and(|max| wert <= max)
                && wert
                    .checked_add(p.ordergebuehr_max)
                    .and_then(|v| v.checked_add(p.gebuehrenpuffer))
                    .is_some_and(|v| v <= p.startkapital)
        })
}

#[test]
fn echt_nur_etf_mit_puffer_aktien_bleiben_im_papier() -> Result<(), String> {
    use depot_kern::{
        Cent, Isin,
        messlatte::ibkr::{LANGFRIST as p, PAPIER_LANGFRIST},
    };
    assert_eq!(
        p.echtgeldkriterien
            .papiermonate_min_nach_technischer_abnahme,
        0
    );
    assert!(p.aktien_isins.is_empty());
    let isin = |s| Isin::neu(s).map_err(|e| format!("{e:?}"));
    let etf = isin(p.etf_isin)?;
    for s in PAPIER_LANGFRIST.aktien_isins {
        assert!(!echtkauf_passt(&isin(s)?, Cent(25_000), 1));
    }
    assert!(echtkauf_passt(&etf, Cent(96_782), 1));
    assert!(!echtkauf_passt(&etf, Cent(96_783), 1));
    assert!(!echtkauf_passt(&etf, Cent(21_999), 1));
    assert!(!echtkauf_passt(&etf, Cent(i64::MAX), u64::MAX));
    Ok(())
}
