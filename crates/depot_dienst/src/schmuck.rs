//! Betriebsanzeige in der Navigation.

use depot_kern::BeraterId;

pub(crate) const HERZ: &str = r#"<span id="herz" data-zustand="offen" role="button" tabindex="0" aria-pressed="false" aria-label="Dienststatus wird geprüft" title="Dienststatus wird geprüft"><svg viewBox="0 0 32 32" focusable="false" aria-hidden="true">
<circle class="herz-ring" cx="16" cy="16" r="14"/>
<path d="M16 25 7.6 17C2 11.1 10 5.1 16 11.7 22 5.1 30 11.1 24.4 17Z"/>
<path class="herz-pause" d="M14 14v5m4-5v5"/>
<path class="herz-warnung" d="M16 13v4m0 3v.1"/>
</svg></span>"#;

pub(crate) const STIL: &str = "
#herz{display:inline-flex;vertical-align:middle;align-items:center;margin-inline-end:6px;color:var(--offen)}
#herz svg{width:1.25em;height:1.25em;fill:currentColor}
#herz[data-zustand=gut]{color:var(--gut)}
#herz[data-zustand=halt]{color:var(--halt)}
#herz .herz-ring,#herz .herz-pause,#herz .herz-warnung{display:none;fill:none;stroke-width:2;stroke-linecap:round}
#herz[data-zustand=offen] .herz-pause,#herz[data-zustand=halt] .herz-warnung{display:inline;stroke:var(--flaeche)}
#herz[data-zustand=halt] .herz-ring{display:inline;stroke:currentColor}
.kopffiguren{display:flex;gap:clamp(4px,1vw,12px)}
.kopffigur{min-width:0;color:var(--text)}
.kopffigur svg{width:36px;height:36px;overflow:visible;fill:currentColor}
.kopffigur summary:focus-visible{outline:2px solid currentColor;outline-offset:2px}
.helfer-stern,.otter-pfote{display:none}
.kopffiguren[data-denkt=helfer] .helfer-stern{display:inline;fill:var(--offen)}
.kopffigur .figur-auge{transform-box:fill-box;transform-origin:center;transform:scaleY(.45)}
.kopffiguren:is([data-denkt=dachs],[data-denkt=beide]) .dachs,
.kopffiguren:is([data-denkt=maus],[data-denkt=beide]) .maus{color:var(--text)}
.kopffiguren:is([data-denkt=dachs],[data-denkt=beide]) .dachs svg,
.kopffiguren:is([data-denkt=maus],[data-denkt=beide]) .maus svg,
.kopffiguren[data-otter=dran] .kopf-otter svg{transform:translateY(-2px)}
.kopffiguren:is([data-denkt=dachs],[data-denkt=beide]) .dachs .figur-auge,
.kopffiguren:is([data-denkt=maus],[data-denkt=beide]) .maus .figur-auge,
.kopffiguren[data-otter=dran] .kopf-otter .figur-auge{transform:none}
.kopffiguren[data-otter=dran] .otter-pfote{display:inline;stroke:var(--text);stroke-width:1}
@media(prefers-reduced-motion:no-preference){
  .kopffigur svg,.kopffigur .figur-auge{transition:transform .18s ease-out}
}
@media(max-width:600px){.kopffigur svg{width:28px;height:28px}}
.handelskarten{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,18rem),1fr));gap:16px;align-items:start;margin-block:16px}
.handelskarte{--figur-akzent:#877968;min-width:0;padding:clamp(14px,2.2vw,22px);
  border:1px solid var(--linie);border-radius:14px;background:var(--flaeche);
  background:color-mix(in srgb,var(--figur-akzent) 8%,var(--flaeche))}
.handelskarte[data-berater=maus]{--figur-akzent:#a38aab}
.handelskarte header{display:flex;align-items:center;gap:12px}
.handelskarte h4{margin:0;font-size:1.125rem}
.handelskarte-figur{display:grid;place-items:center;width:46px;height:46px;border-radius:50%;
  background:color-mix(in srgb,var(--figur-akzent) 20%,var(--grund));color:var(--text)}
.handelskarte-figur svg{width:32px;height:32px;fill:currentColor}
.handelskarte-netto,.handelskarte-vergleich{display:grid;gap:3px;margin-top:14px}
.handelskarte-netto>span,.handelskarte-vergleich>span,.handelskarte small{color:var(--leise)}
.handelskarte-netto strong{font-size:clamp(1.45rem,3vw,2rem);line-height:1.2;font-variant-numeric:tabular-nums}
.handelskarte-vergleich{border-top:1px solid var(--linie);padding-top:12px;min-height:6.5em}
.handelskarte-skala{position:relative;height:8px;margin-block:6px;background:var(--grund);border-radius:8px}
.handelskarte-skala::after{content:'';position:absolute;left:50%;top:-3px;bottom:-3px;
  width:1px;background:var(--leise);transform:translateX(-50%)}
.handelskarte-skala span{position:absolute;height:100%;width:var(--laenge);border-radius:8px}
.handelskarte-skala [data-richtung=plus]{left:50%;background:var(--gut)}
.handelskarte-skala [data-richtung=minus]{right:50%;background:var(--halt)}
.handelskarte details{margin-top:12px}
[data-wert]{font-variant-numeric:tabular-nums}
[data-wert].steigt{--wertfarbe:var(--gut)}
[data-wert].faellt{--wertfarbe:var(--halt)}
[data-wert].steigt,[data-wert].faellt{animation:wert-hinweis 1.2s ease-out}
@keyframes wert-hinweis{from{background:color-mix(in srgb,var(--wertfarbe) 20%,transparent)}to{background:transparent}}
@media(prefers-reduced-motion:reduce){[data-wert].steigt,[data-wert].faellt{animation-timing-function:step-end}}
";

pub(crate) const DACHS_FIGUR: &str = r##"<svg viewBox="0 0 100 100" aria-hidden="true" focusable="false" class="werkzeichen">
<circle cx="50" cy="50" r="48" fill="#233331" stroke="#dcdbc9" stroke-width="3"/>
<g fill="#f3efdb" stroke-linecap="round" stroke-linejoin="round">
<path d="M17 33C11 17 26 15 34 22Q50 12 66 22C74 15 89 17 83 33Q91 47 89 60L83 57L85 65L74 63L76 68Q65 73 59 84Q50 92 41 84Q35 73 24 68L26 63L15 65L17 57L11 60Q9 47 17 33Z"/>
<path fill="#192524" d="M22 32Q18 19 30 25L27 29Q44 35 45 74Q40 64 29 56Q16 46 22 32ZM78 32Q82 19 70 25L73 29Q56 35 55 74Q60 64 71 56Q84 46 78 32Z"/>
<path fill="#192524" d="M41 76Q50 71 59 76Q59 82 50 84Q41 82 41 76Z"/>
<path class="figur-auge" d="M24 45Q32 42 36 49Q29 52 24 45Z"/>
<path class="figur-auge" d="M76 45Q68 42 64 49Q71 52 76 45Z"/>
<path class="helfer-stern" d="M87 0L91 9L101 12L91 16L87 26L83 16L73 12L83 9Z" stroke="#1b2624" stroke-width="3"/>
</g></svg>"##;

pub(crate) const MAUS_FIGUR: &str = r##"<svg viewBox="0 0 100 100" aria-hidden="true" focusable="false" class="werkzeichen">
<circle cx="50" cy="50" r="48" fill="#293b3a" stroke="#dcdbc9" stroke-width="3"/>
<g fill="#f3efdb" stroke-linecap="round" stroke-linejoin="round">
<path d="M16 44C1 27 26 7 41 25Q50 21 59 25C74 7 99 27 84 44L78 48Q81 61 68 66L55 79Q50 84 45 79L32 66Q19 61 22 48Z"/>
<path fill="#aa8050" d="M24 42C4 32 27 13 36 29Q28 33 24 42ZM76 42C96 32 73 13 64 29Q72 33 76 42Z"/>
<g fill="#212b2b">
<ellipse class="figur-auge" cx="36" cy="50" rx="4.3" ry="5.6"/><ellipse class="figur-auge" cx="64" cy="50" rx="4.3" ry="5.6"/>
<path d="M43 69Q50 65 57 69Q56 75 50 77Q44 75 43 69Z"/>
</g>
<path stroke="#f3efdb" stroke-width="3.1" d="M13 57L25 60M16 72L29 69M87 57L75 60M84 72L71 69"/>
<path stroke="#283432" stroke-width="2.4" d="M25 60L39 64M29 69L39 67M75 60L61 64M71 69L61 67"/>
</g></svg>"##;

pub(crate) fn figuren() -> String {
    format!(
        r##"<div id="kopffiguren" class="kopffiguren" data-denkt="niemand" data-otter="ruht">
<details class="kopffigur dachs"><summary>{DACHS_FIGUR}<span class="tierstand"><b>Dachs</b><span data-tier="dachs">–</span><small></small></span><i class="glas" aria-hidden="true"></i></summary><span class="kopfblase" id="kopf-dachs"></span></details>
<details class="kopffigur maus"><summary>{MAUS_FIGUR}<span class="tierstand"><b>Maus</b><span data-tier="maus">–</span><small></small></span><i class="glas" aria-hidden="true"></i></summary><span class="kopfblase" id="kopf-maus"></span></details>
<details class="kopffigur kopf-otter"><summary><svg viewBox="0 0 100 100" aria-hidden="true" focusable="false" class="werkzeichen">
<circle cx="50" cy="50" r="48" fill="#203431" stroke="#dcdbc9" stroke-width="3"/>
<g fill="#f3efdb" stroke-linecap="round" stroke-linejoin="round">
<path fill="#be8b55" d="M19 48Q9 32 26 33Q34 22 50 22Q66 22 74 33Q91 32 81 48C94 65 68 81 50 81C32 81 6 65 19 48Z"/>
<path fill="#f3efdb" d="M15.6 54Q26 57 34 53Q50 42 66 53Q74 57 84.4 54C86.2 68 65 81 50 81C35 81 13.8 68 15.6 54Z"/>
<g fill="#1b2422">
<circle class="figur-auge" cx="33" cy="44" r="4.5"/><circle class="figur-auge" cx="67" cy="44" r="4.5"/>
<path d="M39 54Q50 49 61 54Q61 61 50 63Q39 61 39 54Z"/>
</g>
<path stroke="#182521" fill="none" stroke-width="3.2" d="M50 60V65Q45 73 38 66M50 65Q55 73 62 66"/>
<path stroke="#f3efdb" stroke-width="2.6" d="M9 55L18 57M10 68L20 66M91 55L82 57M90 68L80 66"/>
<path stroke="#574833" stroke-width="2.5" d="M18 57L33 60M20 66L33 64M82 57L67 60M80 66L67 64"/>
<g class="otter-pfote">
<path fill="#c38e53" stroke="#1c2a28" stroke-width="3" d="M64 88L70 75Q64 68 67 62Q69 59 72 61L72 56Q73 50 78 53Q79 43 85 47L87 50Q95 45 95 56L94 66Q92 75 84 77L80 88Z"/>
<path fill="#352a20" d="M74 67Q79 59 85 63Q92 71 84 70Q79 69 76 71Q71 71 74 67Z"/>
<g fill="#352a20" stroke="none"><circle cx="76" cy="58.5" r="2.1"/><circle cx="82.8" cy="55" r="2.3"/><circle cx="89.5" cy="57.5" r="2.1"/></g>
</g>
</g></svg><span class="tierstand"><b>Otter</b><span data-tier="otter">–</span><small></small></span><i class="glas" aria-hidden="true"></i></summary><span class="kopfblase" id="kopf-otter"></span></details></div>"##
    )
}

pub(crate) fn aussagen(
    z: &crate::werkbank::Zustand,
    heute: Option<depot_kern::Datum>,
    update_freigabe_offen: bool,
) -> String {
    use depot_lage::html::maskiere;
    let beitraege = z
        .lage
        .as_ref()
        .map_or(&[][..], |lage| lage.bild.gespraech.as_slice());
    let art = z.laufend.as_ref().map(|a| a.art);
    let wartet = |wer| {
        art.filter(|_| z.berater_warten.contains(&wer))
            .or_else(|| (z.neuro_wartet() == Some(wer)).then_some(crate::werkbank::Art::NeuroFrage))
    };
    let dachs_wartet = wartet(BeraterId::Dachs);
    let maus_wartet = wartet(BeraterId::Maus);
    let gemini = z
        .aktive_auftraege()
        .find(|a| a.art == crate::werkbank::Art::Gemini)
        .map(|a| a.art);
    let denkt = denkt(dachs_wartet.is_some(), maus_wartet.is_some(), gemini);
    let papier_freigabe_offen = z.lage.as_ref().is_some_and(|l| l.bild.papierfreigabe_offen);
    let (otter, satz) = match (update_freigabe_offen, papier_freigabe_offen) {
        (true, true) => (
            "dran",
            "Update- und Papierfreigabe warten auf deine Entscheidung.",
        ),
        (true, false) => ("dran", "Update-Freigabe wartet auf deine Entscheidung."),
        (false, true) => ("dran", "Papierfreigabe wartet auf deine Entscheidung."),
        (false, false) => ("ruht", "Keine Entscheidung offen."),
    };
    let (dachs, dachs_titel) = beitrag(beitraege, heute, "Dachs", dachs_wartet);
    let (maus, maus_titel) = beitrag(beitraege, heute, "Maus", maus_wartet);
    format!(
        "<span hidden data-figuren data-denkt=\"{denkt}\" data-otter=\"{otter}\" \
         data-dachs=\"{}\" data-dachs-titel=\"{}\" data-maus=\"{}\" data-maus-titel=\"{}\" data-otter-satz=\"{}\"></span>",
        maskiere(&dachs),
        maskiere(&dachs_titel),
        maskiere(&maus),
        maskiere(&maus_titel),
        maskiere(satz)
    )
}

fn denkt(dachs: bool, maus: bool, art: Option<crate::werkbank::Art>) -> &'static str {
    match (dachs, maus) {
        (true, true) => "beide",
        (true, false) => "dachs",
        (false, true) => "maus",
        (false, false) if art == Some(crate::werkbank::Art::Gemini) => "helfer",
        (false, false) => "niemand",
    }
}

fn beitrag(
    beitraege: &[depot_lage::Beitrag],
    heute: Option<depot_kern::Datum>,
    wer: &str,
    wartet: Option<crate::werkbank::Art>,
) -> (String, String) {
    if let Some(art) = wartet {
        return (format!("Anfrage läuft · {}", art.name()), wer.into());
    }
    beitraege
        .iter()
        .find(|b| b.wer == wer && heute.is_some_and(|tag| b.datum <= tag))
        .map_or_else(
            || ("Heute noch nichts gesagt.".into(), wer.into()),
            |b| {
                (
                    format!(
                        "Letzter Beitrag · {} · {}",
                        depot_lage::datum_text(b.datum),
                        erster_satz(&b.text)
                    ),
                    format!("{wer}, {}", depot_lage::datum_text(b.datum)),
                )
            },
        )
}

pub(crate) fn erster_satz(text: &str) -> String {
    let text = text.trim();
    let ende = text.char_indices().find_map(|(i, c)| {
        let danach = i.saturating_add(c.len_utf8());
        (matches!(c, '.' | '!' | '?') && text.get(danach..)?.starts_with(char::is_whitespace))
            .then_some(danach)
    });
    let satz = ende.and_then(|i| text.get(..i)).unwrap_or(text);
    if satz.chars().count() > 140 {
        satz.chars().take(139).chain(std::iter::once('…')).collect()
    } else {
        satz.to_owned()
    }
}

#[cfg(test)]
mod figuren_tests {
    use super::*;
    use crate::werkbank::Art;

    #[test]
    fn figuren_unterscheiden_die_offenen_berateranfragen() {
        assert_eq!(denkt(false, false, Some(Art::Papier)), "niemand");
        assert_eq!(denkt(true, false, Some(Art::Papier)), "dachs");
        assert_eq!(denkt(true, true, Some(Art::Papier)), "beide");
        assert_eq!(denkt(false, true, Some(Art::Papier)), "maus");
        assert_eq!(denkt(false, false, Some(Art::Gemini)), "helfer");
        let figuren = figuren();
        for verboten in ["href", "url(", "http", "data:"] {
            assert!(!figuren.contains(verboten));
        }
        assert!(figuren.len() < 6144);
    }

    #[test]
    fn jedes_werkzeichen_hat_einen_eigenen_lesbaren_status() {
        let html = figuren();
        assert_eq!(html.matches("<summary>").count(), 3);
        for tier in ["dachs", "maus", "otter"] {
            let kennung = format!(r#"data-tier="{tier}""#);
            assert_eq!(html.matches(&kennung).count(), 1);
        }
        for feld in html.split("<summary>").skip(1) {
            let titel = feld.split("</summary>").next().unwrap_or_default();
            assert_eq!(titel.matches("data-tier=").count(), 1);
            assert_eq!(titel.matches(r#"class="werkzeichen""#).count(), 1);
            assert_eq!(titel.matches(r#"class="glas""#).count(), 1);
            assert_eq!(titel.matches(r#"class="figur-auge""#).count(), 2);
        }
        assert_eq!(html.matches(r#"class="helfer-stern""#).count(), 1);
        assert_eq!(html.matches(r#"class="otter-pfote""#).count(), 1);
    }

    #[test]
    fn sprechblase_zeigt_den_ersten_satz_bis_140_zeichen() {
        assert_eq!(erster_satz("Kauf SAP. Grund: Zahlen."), "Kauf SAP.");
        let satz = erster_satz(&format!("{}🙂weiter", "ä".repeat(138)));
        assert_eq!(satz.chars().count(), 140);
        assert!(satz.ends_with("🙂…"));
        assert_eq!(
            beitrag(&[], None, "Maus", None).0,
            "Heute noch nichts gesagt."
        );
        assert_eq!(
            beitrag(&[], None, "Maus", Some(Art::Papier)).0,
            "Anfrage läuft · Papiertag"
        );
    }
}
