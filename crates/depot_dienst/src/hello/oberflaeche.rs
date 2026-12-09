use depot_lage::html::maskiere;

pub(crate) fn seite(token: &str, commit: Option<&str>) -> String {
    let token = maskiere(token);
    let inhalt = format!(
        r#"<section id="hello-probe" data-token="{token}">
             <div class="formularfelder">
               <label>Verfahren
                 <select id="hello-verfahren" disabled>
                   <option value="windows-hello">Windows Hello</option>
                   <option value="sicherheitsschluessel">FIDO2-Sicherheitsschlüssel</option>
                 </select>
               </label>
             </div>
             <p id="hello-aktion">Testfreigabe für DepotSchlopf</p>
             <p id="hello-pin" hidden>Falls gefragt: PIN für den Sicherheitsschlüssel festlegen.</p>
             <button id="hello-knopf" class="primaer" type="button" disabled>Mit Windows Hello bestätigen</button>
             <p id="hello-status" role="status">Testanfrage wird vorbereitet …</p>
             <noscript><p>Für die Freigabeprobe ist JavaScript erforderlich.</p></noscript>
           </section>"#
    );
    crate::seiten::echt_unterseite(
        None,
        "/echt/windows-hello",
        "Freigabe testen",
        &inhalt,
        commit,
    )
}
