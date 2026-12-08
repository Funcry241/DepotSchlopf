use depot_lage::html::maskiere;

pub(crate) fn seite(token: &str) -> String {
    let token = maskiere(token);
    let inhalt = format!(
        r#"<section id="hello-probe" data-token="{token}">
             <p id="hello-aktion">Testfreigabe für DepotSchlopf</p>
             <button id="hello-knopf" class="primaer" type="button" disabled>Mit Windows Hello bestätigen</button>
             <p id="hello-status" role="status">Windows Hello wird vorbereitet …</p>
             <noscript><p>Für die Windows-Hello-Probe ist JavaScript erforderlich.</p></noscript>
           </section>
           <script src="/app.js" defer></script>"#
    );
    crate::seiten::echt_unterseite(None, "/echt/windows-hello", "Windows-Hello-Probe", &inhalt)
}
