"use strict";
let pflanzenSchalten = null;
let halTonSchalten = null;
(function () {
  // Nur die Ansichtspräferenz. Der Dienst wählt beim ersten GET den richtigen Inhalt.
  try {
    if (location.pathname === "/") {
      const wahl = new URLSearchParams(location.search).get("startseite");
      if (wahl === "klassisch" || wahl === "kreislauf") {
        const dauer = wahl === "kreislauf" ? 31536000 : 0;
        document.cookie = "depot_startseite_47410=kreislauf; Path=/; SameSite=Strict; Max-Age=" + dauer;
      }
    }
  } catch (_) {}
  var gehtWeg = false;
  var andererStart = false;
  var bearbeitet = new WeakSet();
  var normalerSpeichertext = new WeakMap();
  var felder = "input:not([type=hidden]),select";
  function formulare() { return Array.from(document.querySelectorAll("form[data-aenderungen]")); }
  function auswahlGeaendert(select) {
    var optionen = Array.from(select.options);
    var standard = optionen.find(function (o) { return o.defaultSelected; }) || optionen[0];
    return !!standard && select.value !== standard.value;
  }
  function istGeaendert(f) {
    return f.dataset.entwurf === "ja" || Array.from(f.querySelectorAll(felder)).some(function (i) {
      if (!bearbeitet.has(i) || (i.type === "password" && i.matches(":autofill"))) { return false; }
      if (i.type === "select-one") { return auswahlGeaendert(i); }
      return i.type === "checkbox" ? i.checked !== i.defaultChecked : i.value !== i.defaultValue;
    });
  }
  function offen(ausser) { return formulare().some(function (f) { return f !== ausser && istGeaendert(f); }); }
  function textSetzen(element, text) {
    if (element.textContent !== text) { element.textContent = text; }
  }
  function kostenvorschau(f, neu) {
    var status = f.querySelector("[data-kostenstand]");
    textSetzen(status, neu ? "Kostenvorschau für ungespeicherte Änderungen." : "Kostenschätzung für gespeicherte Einstellungen.");
    var dachsNeu = auswahlGeaendert(f.elements["dachs-modell"]);
    var mausNeu = auswahlGeaendert(f.elements["maus-modell"]);
    f.querySelectorAll("[data-kostenlimit]").forEach(function (zeile) {
      var feld = zeile.dataset.kostenlimit;
      var input = f.elements[feld];
      var modus = feld === "neuro-aufrufe" ? f.elements["neuro-empfaenger"].value : "standard";
      var anderesProfil = (dachsNeu && (feld === "dachs-aufrufe" || modus === "dachs" || modus === "beide")) ||
        (mausNeu && (feld === "maus-aufrufe" || modus === "maus" || modus === "beide"));
      var basis = zeile.querySelector("[data-kostenbasis]");
      if (basis) { basis.hidden = anderesProfil; }
      var anzahl = Number(input.value);
      var werte = /^[0-9]+$/.test(input.value) && input.validity.valid && (!anderesProfil || anzahl === 0)
        ? JSON.parse(zeile.getAttribute("data-kosten-" + modus))[anzahl] : null;
      zeile.querySelectorAll("[data-kosten-zeit]").forEach(function (zelle, i) {
        zelle.hidden = !werte;
        textSetzen(zelle, werte ? werte[i] : "");
      });
      zeile.querySelector("[data-kosten-unbekannt]").hidden = !!werte;
    });
  }
  function zeige(f) {
    var neu = istGeaendert(f);
    f.classList.toggle("ungespeichert", neu);
    var status = f.querySelector("[data-speicherstand]");
    var zeitplan = f.id === "zeitplan-formular";
    if (status && zeitplan) { textSetzen(status, neu ? "Noch nicht gespeichert." : "Keine Änderungen."); }
    else if (status) { textSetzen(status, neu ? "Noch nicht gespeichert. Bitte unten speichern, damit deine Änderungen gelten." : "Keine ungespeicherten Änderungen in diesem Formular."); }
    var knopf = f.querySelector("[data-speichern-hervorheben]");
    if (knopf) {
      if (!normalerSpeichertext.has(knopf)) { normalerSpeichertext.set(knopf, knopf.textContent); }
      knopf.classList.toggle("primaer", neu);
      // Am Zeitplan muss „Nur speichern“ vom Einschalten unterscheidbar bleiben.
      if (!zeitplan) { textSetzen(knopf, neu ? "Änderungen speichern" : normalerSpeichertext.get(knopf)); }
    }
    if (f.dataset.kiEinstellungen !== undefined) { kostenvorschau(f, neu); }
  }
  ["input", "change"].forEach(function (ereignis) {
    document.addEventListener(ereignis, function (e) {
      var f = e.target.closest("form[data-aenderungen]");
      if (f) { bearbeitet.add(e.target); zeige(f); }
    });
  });
  document.addEventListener("invalid", function (e) {
    var f = e.target.closest("form[data-aenderungen]");
    var status = f && f.querySelector("[data-speicherstand]");
    if (status) { status.textContent = "Noch nicht gespeichert. Bitte prüfe das markierte Feld. Deine übrigen Eingaben bleiben stehen."; }
  }, true);
  window.addEventListener("beforeunload", function (e) {
    if (!gehtWeg && offen()) { e.preventDefault(); e.returnValue = ""; }
  });
  // Die geprüfte Kombination bleibt das einzige übertragene Feld.
  document.querySelectorAll("form[data-ki-einstellungen] select[name$='-modell']").forEach(function (wahl) {
    var gruppen = Array.from(wahl.querySelectorAll("optgroup"));
    var modell = document.createElement("select"), tiefe = document.createElement("select");
    var info = document.createElement("small");
    var name = wahl.getAttribute("aria-label").split(" ")[0];
    modell.setAttribute("aria-label",name+" Modell");
    tiefe.setAttribute("aria-label",name+" Denktiefe");
    gruppen.forEach(function (gruppe, i) {
      var aktiv = gruppe.contains(wahl.selectedOptions[0]);
      modell.add(new Option(gruppe.label, String(i), aktiv, aktiv));
    });
    function stufen() {
      var gruppe = gruppen[modell.selectedIndex];
      var alt = tiefe.value || wahl.value.split(":")[1];
      tiefe.replaceChildren();
      Array.from(gruppe.children).forEach(function (o) {
        var wert = o.value.split(":")[1];
        tiefe.add(new Option(o.textContent.split(" · ").pop(),wert,o.defaultSelected,wert===alt));
      });
      if (tiefe.value !== alt) { tiefe.add(new Option("Denktiefe wählen","",false,true),0); tiefe.value=""; }
      tiefe.required=true;
      info.textContent = "Je Standardaufruf höchstens "+gruppe.dataset.grenze;
    }
    function uebernehmen() {
      var option = Array.from(gruppen[modell.selectedIndex].children).find(function (o) {
        return o.value.split(":")[1] === tiefe.value;
      });
      wahl.value = option ? option.value : "";
      wahl.dispatchEvent(new Event("input",{bubbles:true}));
    }
    modell.addEventListener("change",function () { stufen(); uebernehmen(); });
    tiefe.addEventListener("change",uebernehmen);
    stufen();
    wahl.hidden=true;
    wahl.after(modell,tiefe,info);
  });
  formulare().forEach(zeige);
  // Delegiert, da Live auch laufende Protokolle regelmäßig ersetzt.
  document.addEventListener("click", async function (e) {
    var b = e.target.closest("[data-protokoll-kopieren]");
    if (!b) { return; }
    var block = b.closest("details");
    var log = block.querySelector("pre");
    var status = block.querySelector("[role=status]");
    try {
      await navigator.clipboard.writeText(log.textContent);
      status.textContent = "Kopiert.";
    } catch (_) {
      var auswahl = window.getSelection();
      if (auswahl && log.isConnected) {
        var bereich = document.createRange();
        bereich.selectNodeContents(log);
        auswahl.removeAllRanges();
        auswahl.addRange(bereich);
        status.textContent = "Text markiert. Drücke Strg+C zum Kopieren.";
      } else {
        status.textContent = "Bitte markiere und kopiere den Text von Hand.";
      }
    }
  });
  async function estrImport(form, knopf) {
    var datei = form.querySelector('input[type="file"]').files[0];
    var status = form.querySelector('[role="status"]');
    if (!datei || knopf.disabled) { return; }
    if (datei.size > Number(form.dataset.estrImport)) {
      status.className = "offen";
      status.textContent = "Die CSV ist größer als 2 MiB.";
      return;
    }
    knopf.disabled = true;
    status.textContent = "CSV wird geprüft …";
    try {
      var r = await fetch(form.action, {
        method: "POST",
        headers: { "Content-Type": "text/csv", "X-DepotSchlopf-Token": form.elements.t.value },
        body: datei
      });
      status.className = r.ok ? "gut" : "offen";
      status.textContent = (r.headers.get("content-type") || "").startsWith("text/plain")
        ? await r.text() : "Import abgelehnt. Öffne die Einrichtung erneut.";
      if (r.ok) { form.reset(); }
    } catch (_) {
      status.className = "offen";
      status.textContent = "Der Dienst ist nicht erreichbar. Versuche den Import erneut.";
    } finally {
      knopf.disabled = false;
    }
  }
  async function kiSpeichern(form, knopf) {
    if (knopf.disabled) { return; }
    var status = form.querySelector("[data-speicherstand]");
    var daten = new URLSearchParams(new FormData(form));
    var eingaben = Array.from(form.querySelectorAll(felder)).filter(function (i) { return !i.disabled; });
    knopf.disabled = true;
    eingaben.forEach(function (i) { i.disabled = true; });
    textSetzen(status, "KI-Einstellungen werden gespeichert …");
    var fehler = "KI-Einstellungen konnten nicht gespeichert werden. Deine Eingaben bleiben stehen.";
    try {
      var antwort = await fetch(form.action, { method: "POST", body: daten });
      if (antwort.ok && antwort.redirected) {
        var ziel = new URL(antwort.url);
        ziel.hash = "ki-einstellungen";
        gehtWeg = true;
        window.location.replace(ziel.href);
        return;
      }
      if (antwort.status === 409) { fehler = "Das Update läuft. Speichere deine Änderungen danach erneut."; }
    } catch (_) {
      gehtWeg = false;
      fehler = "Der Dienst antwortet nicht. Deine Eingaben bleiben stehen.";
    }
    eingaben.forEach(function (i) { i.disabled = false; });
    knopf.disabled = false;
    textSetzen(status, fehler);
  }
  function haltstand(html) {
    if (html.match(/data-start="[^"]*"/g)?.length !== 1) { return null; }
    var marken = html.match(/data-nothalt="[^"]*"/g);
    if (marken?.length !== 1) { return null; }
    return /data-nothalt="(gesetzt|frei|offen)"/.exec(marken[0])?.[1];
  }
  function zeigeHalt(stand) {
    // Der Beleg nach dem Klick kann vor der nächsten Frontantwort ankommen.
    var marke = document.querySelector(".frontwerte > [data-nothalt]");
    if (marke?.dataset && marke.dataset.nothalt !== stand) { marke.dataset.nothalt = stand; if (zentrale) { meldetafel(0); } }
    var ausgabe = document.querySelector("[data-pilz] output");
    if (stand !== "gesetzt" && ausgabe?.textContent?.startsWith("Halt bestätigt")) {
      ausgabe.textContent = stand === "frei" ? "" : "Halt unbestätigt";
    }
  }
  // Nur eine nach dem Belegabruf gestartete Front kann diesen Beleg überholen.
  var haltLeseprobe = null;
  function haltBestaetigen(probe) {
    // Kommt der Beleg zuerst, wartet er auf die bereits gestartete Front.
    if (probe !== haltLeseprobe || probe.folge !== standFolge || probe.wartet || !probe.beleg) { return; }
    haltLeseprobe = null;
    zeigeHalt("gesetzt");
    probe.beleg.textContent = "Halt bestätigt. Bereits gesendete Aufträge bleiben im Abgleich.";
    standFolge += 1;
  }
  async function nothalt(form) {
    var ausgabe = form.querySelector("output");
    var knopf = form.querySelector("button");
    if (knopf.disabled) { return; }
    knopf.disabled = true;
    haltLeseprobe = null;
    ausgabe.textContent = "Halt unbestätigt";
    var a = new AbortController();
    var frist = setTimeout(function () { a.abort(); }, 6000);
    var folge = standFolge;
    var probe;
    try {
      var r = await fetch("/not-halt", {method:"POST", credentials:"same-origin", mode:"same-origin", redirect:"manual",
        body:new URLSearchParams(new FormData(form)), signal:a.signal});
      if (!(r.type === "opaqueredirect" || r.ok)) { return; }
      if (folge !== standFolge || pausiert || neuladen || andererStart || herzVerbindung) { return; }
      probe = { folge, wartet: false, beleg: null };
      haltLeseprobe = probe;
      var t = await lade("/teil/not-halt");
      if (start && kennung(t) === start && haltstand(t) === "gesetzt") {
        probe.beleg = ausgabe;
        haltBestaetigen(probe);
      }
    } catch (_) { /* Keine Bestätigung ohne Rückmeldung. */ }
    finally {
      if (probe && haltLeseprobe === probe && !probe.beleg) { haltLeseprobe = null; }
      clearTimeout(frist);
      knopf.disabled = false;
    }
  }
  // Nur suchen. Das Ergebnis kommt mit dem normalen Anzeigetakt, auch auf der Aufgabenseite.
  var suchauftrag = null;
  async function updateSuchen(form, knopf) {
    if (suchauftrag || !knopf || knopf.disabled) { return; }
    var ziel = form.closest("[data-teil]");
    var daten = new URLSearchParams(new FormData(form));
    if (!ziel || daten.size !== 2 || !daten.get("t") || daten.get("art") !== "update_pruefen") { return; }
    daten.set("antwort", "kurz");
    var auftrag = {ziel:ziel, sendet:true};
    suchauftrag = auftrag;
    // Die bisherige Freigabe schon vor der ersten Antwort aus der Bedienung nehmen.
    var aktion = form.closest(".updatefelder, #update-entscheidung")
      ?.querySelector('a[href^="/bestaetigen?art=update&"], form[action="/update-freigabe"]');
    if (aktion) { aktion.inert = true; }
    if (document.activeElement === knopf) {
      form.closest(".updatesuche")?.focus({preventScroll:true});
    }
    knopf.disabled = true;
    knopf.setAttribute("aria-busy", "true");
    knopf.textContent = "Wird gesendet …";
    var steuerung = new AbortController();
    var frist = setTimeout(() => steuerung.abort(), 6000);
    var meldung = "Suche unbestätigt";
    try {
      var r = await fetch("/ausfuehren", {method:"POST", mode:"same-origin", credentials:"same-origin",
        redirect:"error", body:daten, signal:steuerung.signal});
      var antwort = await r.text();
      if (r.ok && antwort === "eingereiht") { meldung = "Suche eingereiht"; }
      if (r.status === 409 && antwort === "belegt") { meldung = "Nicht eingereiht"; }
    } catch (_) { /* Bei unklarem Empfang nie selbst erneut senden. */ }
    finally {
      clearTimeout(frist);
      auftrag.sendet = false;
      knopf.removeAttribute("aria-busy");
      knopf.textContent = meldung;
      // Ausschließlich ein nach der Antwort gelesener Teil darf Aktionen wieder anbieten.
    }
  }
  // Doppelklicks: Ein abgesendetes Formular sperrt seinen Knopf. Der Dienst lehnt doppelte
  // Aufträge ohnehin ab; so sieht man sofort, dass der Klick angekommen ist.
  document.addEventListener("submit", function (e) {
    if (e.target.dataset.fenster !== undefined) {
      e.preventDefault();
      var ausgabe = e.target.querySelector("output");
      var anfrage = new URLSearchParams(new FormData(e.target));
      anfrage.set("bereich",e.submitter.value);
      ausgabe.textContent = "Zuordnung wird geprüft …";
      fetch("/ib-gateway/fenster",{method:"POST",body:anfrage,redirect:"error",mode:"same-origin"})
        .then(function(r){ausgabe.textContent = r.ok ? "Fenster gefunden." : "Fenster nicht eindeutig zuordenbar. Prüfe das angemeldete Konto.";})
        .catch(function(){ausgabe.textContent = "Fenster nicht bestätigt.";});
      return;
    }
    if (e.target.dataset.pilz !== undefined) { e.preventDefault(); void nothalt(e.target); return; }
    if (e.target.dataset.kiBudget !== undefined || e.target.dataset.jahresrahmenForm !== undefined) { return; }
    if (e.target.dataset.qwenStopp !== undefined &&
        !window.confirm("Qwen-4-Download abbrechen? Bereits geladene Teile bleiben für die Fortsetzung erhalten.")) {
      e.preventDefault(); return;
    }
    if (andererStart) { e.preventDefault(); return; }
    if (e.target.matches?.('.updatesuche > form[action="/ausfuehren"]')) {
      if (e.defaultPrevented) { return; }
      e.preventDefault();
      void updateSuchen(e.target, e.target.querySelector("button[type=submit]"));
      return;
    }
    if (e.target.dataset.estrImport !== undefined) {
      e.preventDefault();
      void estrImport(e.target, e.submitter || e.target.querySelector("button[type=submit]"));
      return;
    }
    if (offen(e.target) && !window.confirm("In einem anderen Formular stehen noch ungespeicherte Änderungen. Sie werden bei dieser Aktion verworfen. Trotzdem fortfahren?")) {
      e.preventDefault(); return;
    }
    // Ein Download lässt die Seite offen; der Exportknopf bleibt benutzbar.
    if (e.target.dataset.download !== undefined) { return; }
    var b = e.submitter || e.target.querySelector("button[type=submit]");
    if (e.target.dataset.kiEinstellungen !== undefined) {
      e.preventDefault();
      void kiSpeichern(e.target, b);
      return;
    }
    if (b) {
      if (b.disabled) { e.preventDefault(); return; }
      if (b.dataset.gesendet !== undefined || e.target.dataset.uebermittlung !== undefined) { e.preventDefault(); return; }
      if (e.defaultPrevented) { return; }
      e.target.dataset.uebermittlung = "ja";
      b.setAttribute?.("aria-busy","true");
      gehtWeg = true;
      b.dataset.gesendet = b.textContent;
      setTimeout(function () { b.disabled = true; b.textContent = "wird gesendet …"; }, 0);
    }
  }, true);
  // Eine Verbindungsprüfung gilt für jede Seite, auch Bestätigung und Protokoll.
  var banner = document.getElementById("getrennt");
  var herz = document.getElementById("herz");
  // Nur die Zeit der letzten Übersicht bleibt lokal. Keine Kontodaten oder Protokolle.
  // Gemeinsamer Lesestand. Nur Nummern, Zeitpunkte und Ergebnisabdrücke speichern, nie Depotwerte.
  var gesehen = (function () {
    var lokal = new Map();
    function stand(key, bis) {
      var alt = Number(localStorage.getItem(key));
      if (!Number.isSafeInteger(alt) || alt < 0) { alt = 0; }
      if (Number.isSafeInteger(bis) && bis > alt) {
        localStorage.setItem(key, String(bis));
        return bis;
      }
      return alt;
    }
    function fach(titel, quittieren) {
      var name = titel.dataset.fach, wert = titel.dataset.stand;
      if (!/^(papier|echt|gemeinsam)\/[a-z0-9-]+$/.test(name)) { return; }
      var abdruck = name === "papier/muster" || name === "papier/entscheidungen";
      var nr = abdruck ? wert : Number(wert);
      if (abdruck ? !/^[0-9a-f]{12}$/.test(wert) : !Number.isSafeInteger(nr) || nr < 0) { return; }
      var key = "depot.gesehen/" + name;
      var alt = lokal.get(key);
      try {
        var gespeichert = localStorage.getItem(key);
        if (gespeichert !== null) {
          alt = abdruck ? (/^[0-9a-f]{12}$/.test(gespeichert) ? gespeichert : undefined) : stand(key);
        }
      } catch (_) { /* Ohne Browserspeicher gilt der Sitzungsstand. */ }
      if (alt === undefined || quittieren) {
        alt = abdruck ? nr : Math.max(alt || 0, nr);
        try { localStorage.setItem(key, String(alt)); } catch (_) { /* Nur Sitzung. */ }
      }
      lokal.set(key, alt);
      titel.toggleAttribute("data-neu", !titel.parentElement.open && (abdruck ? nr !== alt : nr > alt));
    }
    function pruefen(teil) {
      teil.querySelectorAll("details > summary[data-fach][data-stand]").forEach(t => fach(t, false));
    }
    return {stand, fach, pruefen};
  })();
  // Nur eine echte Bedienung quittiert. Die Wiederherstellung von details.open
  // beim Fragmentwechsel löst ebenfalls toggle aus, aber keinen Klick.
  document.addEventListener("click", function (e) {
    var titel = e.target.closest?.("summary[data-fach][data-stand]");
    if (!e.isTrusted || !titel || titel.parentElement.open) { return; }
    var vorher = titel.dataset.stand;
    requestAnimationFrame(function () {
      if (titel.isConnected && titel.parentElement.open && titel.dataset.stand === vorher) {
        gesehen.fach(titel, true);
      }
    });
  });
  document.addEventListener("toggle", function (e) {
    if (e.target.localName === "details" && !e.target.open) {
      var titel = e.target.querySelector(":scope > summary[data-fach][data-stand]");
      if (titel) { gesehen.fach(titel, false); }
    }
  }, true);
  var besuchVorNeustart = null;
  function besuchMerken() {
    if (besuchVorNeustart === null) { return; }
    try { sessionStorage.setItem("depot.uebersicht.neustart", String(besuchVorNeustart)); } catch (_) {}
  }
  function besuchsbericht() {
    var feld = document.querySelector("details[data-besuch]");
    if (!feld?.dataset?.besuch) { return; }
    var jetzt = Number(feld.dataset.besuch), alt = 0;
    try {
      alt = gesehen.stand("depot.uebersicht.seit");
      var bisher = null;
      try {
        bisher = sessionStorage.getItem("depot.uebersicht.neustart");
        sessionStorage.removeItem("depot.uebersicht.neustart");
      } catch (_) {}
      if (bisher != null) { alt = Number(bisher); }
      else { gesehen.stand("depot.uebersicht.seit", jetzt); }
      besuchVorNeustart = alt;
    } catch (_) { return; }
    if (!(alt > 0 && alt <= jetzt)) { return; }
    var laeufe = Array.from(feld.querySelectorAll("li[data-ende]"));
    var neu = laeufe.filter(li => Number(li.dataset.ende) > alt);
    var titel = feld.querySelector("summary");
    titel.textContent = "Seit dem letzten Besuch · " + (neu.length === 1 ? "1 neuer Abschluss" : neu.length + " neue Abschlüsse") + " im Verlauf";
    neu.forEach(li => { li.prepend("Neu · "); });
  }
  besuchsbericht();
  gesehen.pruefen(document);

  // Versteckte, rein lokale Anzeige. Verbindungswarnungen gehen immer vor.
  // Auge und Logo pulsieren im selben Takt; beim Einschalten spricht HAL einen Satz.
  function auge(feld) {
    if (!feld?.addEventListener) { return; }
    var klicks = 0, anfang = 0, ton = null, aktiv = false, sperre = false;
    var wurzel = document.documentElement, basis = null, runde = 0, beutelstand = {};
    var saetze = null, stimme = null, warten = null;
    var tonAn = false;
    function stumm() {
      verstummen();
      ton?.close().catch(() => {}); ton = null;
    }
    halTonSchalten = an => {
      tonAn = an;
      if (!an) { stumm(); }
    };
    function klang() {
      if (document.hidden || !window.AudioContext) { return; }
      try {
        ton?.close().catch(() => {});
        ton = new window.AudioContext();
        var o = ton.createOscillator(), g = ton.createGain(), t = ton.currentTime;
        o.frequency.value = 196;
        g.gain.setValueAtTime(0,t);
        g.gain.linearRampToValueAtTime(.07,t+.07);
        g.gain.linearRampToValueAtTime(0,t+.65);
        o.connect(g); g.connect(ton.destination);
        var kontext = ton;
        o.onended = () => { if (ton === kontext) { ton = null; kontext.close().catch(() => {}); } };
        o.start(t); o.stop(t+.66);
      } catch (_) { /* Ton ist optional. */ }
    }
    // Neu eingesetzte Teile übernehmen den Takt des Einschaltens.
    function takt(event) {
      if (event && !/^hal(puls|glut)$/.test(event.animationName)) { return; }
      if (basis === null || !document.getAnimations) { return; }
      for (var a of document.getAnimations()) {
        if (/^hal(puls|glut)$/.test(a.animationName) && a.startTime !== basis) { a.startTime = basis; }
      }
    }
    function sprache(liste) {
      var nav = window.navigator || {};
      for (var l of nav.languages || [nav.language]) {
        var h = String(l || "").toLowerCase().split("-")[0];
        if (h === "no" || h === "nn") { h = "nb"; }
        if (liste[h]) { return h; }
      }
      return "de";
    }
    // Mischbeutel: jeder Satz einmal, nie derselbe zweimal hintereinander.
    function naechster(sp, n) {
      var schluessel = "depot.hal.beutel." + sp, stand = beutelstand[sp];
      if (!stand) { try { stand = JSON.parse(window.localStorage.getItem(schluessel)); } catch (_) {} }
      stand = stand || {};
      var beutel = Array.isArray(stand.b) ? stand.b.filter(i => Number.isInteger(i) && i >= 0 && i < n) : [];
      if (!beutel.length) {
        beutel = Array.from({length:n}, (_, i) => i);
        for (var i = n - 1; i > 0; i--) { var j = Math.floor(Math.random() * (i + 1)); [beutel[i], beutel[j]] = [beutel[j], beutel[i]]; }
        if (n > 1 && beutel[0] === stand.z) { beutel.push(beutel.shift()); }
      }
      var satz = beutel.shift();
      beutelstand[sp] = {b:beutel, z:satz};
      try { window.localStorage.setItem(schluessel, JSON.stringify(beutelstand[sp])); } catch (_) {}
      return satz;
    }
    function waehleStimme(kandidaten) {
      var alle = window.speechSynthesis.getVoices().filter(v => v.localService);
      for (var k of kandidaten) {
        var passend = alle.filter(v => new RegExp("^" + k + "([-_]|$)", "i").test(v.lang));
        if (passend.length) { return passend.find(v => /stefan|conrad|david|mark|george|guy|\bmale\b|männlich/i.test(v.name)) || passend[0]; }
      }
      return null;
    }
    function verstummen() {
      runde++;
      if (warten) { clearTimeout(warten); warten = null; }
      if (stimme) { stimme = null; try { window.speechSynthesis.cancel(); } catch (_) {} }
      feld.removeAttribute?.("data-spricht");
    }
    // Die Sätze werden erst beim ersten Einschalten geladen.
    function sprechen() {
      var nummer = runde;
      function bereit() {
        return tonAn && nummer === runde && aktiv && !sperre && !document.hidden && feld.dataset.zustand === "gut";
      }
      if (!bereit() || !window.speechSynthesis || !window.SpeechSynthesisUtterance || !window.fetch) { return; }
      saetze = saetze || window.fetch("/hal.json").then(a => a.ok ? a.json() : null).catch(() => null);
      saetze.then(daten => {
        if (!daten?.saetze) { saetze = null; return; }
        if (!bereit()) { return; }
        var sp = sprache(daten.saetze), liste = daten.saetze[sp];
        var v = waehleStimme(daten.stimme?.[sp] || [sp]);
        if (!v || !liste?.length) { return; }
        // Erst brummt das Auge, dann spricht es.
        warten = setTimeout(() => {
          warten = null;
          if (!bereit() || window.speechSynthesis.speaking || window.speechSynthesis.pending) { return; }
          var text = new window.SpeechSynthesisUtterance(liste[naechster(sp, liste.length)]);
          text.voice = v; text.lang = v.lang; text.pitch = .3; text.rate = .85;
          text.onstart = () => { if (stimme === text) { feld.setAttribute("data-spricht", ""); } };
          text.onend = text.onerror = () => { if (stimme === text) { stimme = null; feld.removeAttribute?.("data-spricht"); takt(); } };
          stimme = text;
          try { window.speechSynthesis.speak(text); } catch (_) { text.onerror(); }
        }, 700);
      }).catch(() => { /* Stimme ist optional. */ });
    }
    function druck() {
      if (feld.dataset.zustand !== "gut") { return; }
      var zeit = Date.now();
      if (!klicks || zeit - anfang > 1300) { anfang = zeit; klicks = 0; }
      if (++klicks < 3) { return; }
      klicks = 0;
      aktiv = !aktiv;
      feld.toggleAttribute("data-auge", aktiv);
      feld.setAttribute("aria-pressed", String(aktiv));
      wurzel?.toggleAttribute("data-hal", aktiv);
      if (aktiv) {
        basis = document.timeline?.currentTime ?? null;
        // Nur neu gestartete Animationen synchronisieren, keine DOM-Überwachung.
        document.addEventListener?.("animationstart", takt);
        window.requestAnimationFrame?.(() => takt());
        if (tonAn) { klang(); sprechen(); }
      } else {
        document.removeEventListener?.("animationstart", takt); basis = null;
        stumm();
      }
    }
    feld.addEventListener("click", druck);
    feld.addEventListener("keydown", e => {
      if (e.key === "Enter" || e.key === " ") { e.preventDefault(); if (!e.repeat) { druck(); } }
    });
    document.addEventListener?.("visibilitychange", () => {
      if (aktiv && document.hidden) {
        stumm();
      }
    });
    return function(gesperrt) {
      if (aktiv && gesperrt && !sperre) { verstummen(); }
      // Den Sperrton steuert ausschließlich die Signalleuchte.
      sperre = gesperrt;
    };
  }
  var augensignal = auge(herz);
  var dienstBereit = false;
  var herzVerbindung = null;
  function zeigeHerz() {
    if (!herz) { return; }
    var zustand = herzVerbindung || (dienstBereit ? "gut" : "offen");
    var text = zustand === "gut" ? "Dienst erreichbar" : "Dienststatus wird geprüft";
    if (zustand === "halt") {
      text = updateWartetSeit === null ? "Verbindung unterbrochen" : "Neustart noch nicht bestätigt";
    }
    if (herz.getAttribute("data-zustand") !== zustand) { herz.setAttribute("data-zustand", zustand); }
    if (herz.getAttribute("aria-label") !== text) { herz.setAttribute("aria-label", text); }
    if (herz.getAttribute("title") !== text) { herz.setAttribute("title", text); }
  }
  // Nur Anzeige und Navigation. Die Platte hat keine eigene Freigabeaktion.
  function signal(a) {
    var id = a.dataset.meldung;
    if (["gateway-konten", "echt-versand", "papier-halt"].includes(id)) { return "halt"; }
    if (["echt-erstfreigabe", "gateway", "echt-gateway", "update-entscheidung", "echt-schluessel"].includes(id)) { return "frage"; }
    return a.dataset.signal || "hinweis";
  }
  function vorrang(a) {
    return ["halt", "fehler", "frage", "arbeit", "fertig", "hinweis"].indexOf(signal(a));
  }
  var frageZurueckgestellt = false;
  function meldestelle() {
    var knopf = document.querySelector(".otter-verlauf");
    if (!knopf?.closest) { return null; }
    var karte = document.createElement("aside");
    karte.className = "otter-karte";
    karte.setAttribute("role", "dialog");
    karte.setAttribute("aria-labelledby", "otter-titel");
    karte.hidden = true;
    var kurz = document.createElement("button");
    kurz.type = "button";
    kurz.className = "otter-kurz";
    kurz.hidden = true;
    document.body.append(karte, kurz);
    var zuletzt = "", offenAls = "", rueckkehr, inhalt = "", weg = new Set();
    var speicher = "otter-spaeter";
    try { weg = new Set(JSON.parse(sessionStorage.getItem(speicher) || "[]")); } catch (_) {}
    function merken() {
      try { sessionStorage.setItem(speicher, JSON.stringify(Array.from(weg))); } catch (_) {}
    }
    function schliessen() {
      karte.hidden = true;
      if (karte.contains(document.activeElement)) {
        (rueckkehr?.isConnected ? rueckkehr : document.querySelector(".otter-verlauf"))?.focus({preventScroll:true});
      }
      offenAls = "";
    }
    function platz() {
      if (karte.hidden) { return; }
      // Den Not-Halt einschließlich der abgesetzten Variante immer aussparen.
      var r = document.querySelector("#not-halt form")?.getBoundingClientRect();
      var oben = 8, unten = innerHeight - 8;
      if (r && r.top < unten && r.bottom > oben) {
        if (innerHeight - r.bottom >= r.top) { oben = r.bottom + 8; }
        else { unten = r.top - 8; }
      }
      var grenze = Math.max(0, unten - oben) + "px";
      if (karte.style.maxHeight !== grenze) { karte.style.maxHeight = grenze; }
      var position = Math.max(oben, (oben + unten - karte.offsetHeight) / 2) + "px";
      if (karte.style.top !== position) { karte.style.top = position; }
    }
    function zeile(tag, text) {
      var element = document.createElement(tag);
      element.textContent = text;
      return element;
    }
    function zeige(feld, liste, halt, manuell) {
      var erste = liste[0];
      var art = halt ? "halt" : erste ? signal(erste) : "ruhe";
      var titel = halt ? "Not-Halt aktiv" : erste?.querySelector("b")?.textContent || "Otter";
      var text = halt ? "Neue Aufträge beider Bereiche sind gestoppt. Prüfe den Grund vor einer Wiederaufnahme." :
        erste?.querySelector("span")?.textContent || erste?.textContent || "Keine fällige Aufgabe";
      var id = halt ? "not-halt" : erste?.dataset.meldung || "";
      var update = ["lauf-pakete","update-entscheidung","lauf-fehler","lauf-wechsel"].includes(id);
      function kennung(name, zustand) {
        var version = ["lauf-pakete","update-entscheidung","lauf-fehler","lauf-wechsel"].includes(name);
        return [name, zustand, version ? feld.dataset.angebot : ""].join("/");
      }
      var merkmal = kennung(id, art);
      var dringend = ["halt","fehler","frage"].includes(art);
      var taste = feld.querySelector(".otter-verlauf");
      taste.title = "Meldungen und Verlauf · " + liste.length + " aktuell";
      taste.onclick = kurz.onclick = function(e) {
        rueckkehr = e.currentTarget;
        zeige(feld, liste, halt, true);
      };
      kurz.hidden = !erste && !halt;
      kurz.dataset.signal = art;
      textSetzen(kurz, titel + " · " + text);
      if (zuletzt !== merkmal && offenAls === "frage") { schliessen(); }
      zuletzt = merkmal;
      if (document.body.hasAttribute("data-ungeklaert")) { schliessen(); return; }
      // Nur feste Meldungsarten und öffentliche Versionskennungen merken.
      // Erst nach belegtem Ende erneut fragen. Vorrangwechsel und Leselücken zählen nicht.
      if (weg.size && !liste.some(a => a.dataset.meldung === "lesefehler")) {
        var aktiv = new Set(liste.map(a => kennung(a.dataset.meldung, signal(a))));
        if (halt) { aktiv.add(merkmal); }
        var vorher = weg.size;
        for (var alt of weg) { if (!aktiv.has(alt)) { weg.delete(alt); } }
        if (vorher !== weg.size) { merken(); }
      }
      var bekannt = weg.has(merkmal);
      frageZurueckgestellt = false;
      if (!manuell && !offenAls) {
        if (!dringend || bekannt) { return; }
        if (gehtWeg || offen() ||
            document.querySelector("dialog[open],[aria-modal=true]") ||
            (art !== "halt" && (location.pathname === "/bestaetigen" ||
             location.pathname === "/desktop-dialog" || location.pathname.startsWith("/aufgaben") ||
             (update && location.hash === "#update" && id !== "lauf-pakete")))) { frageZurueckgestellt = true; return; }
        rueckkehr = document.activeElement;
      }
      if (manuell) { offenAls = "verlauf"; }
      else if (!offenAls) { offenAls = "frage"; }
      var alle = offenAls === "verlauf";
      var historie = feld.querySelector(".otter-historie");
      var stand = [offenAls, merkmal, text, feld.querySelector(".meldungen").textContent, historie?.innerHTML, liste.map(a => a.href).join("|")].join("|");
      if (!karte.hidden && inhalt === stand) { return; }
      inhalt = stand;
      var ende = zeile("button", dringend ? "Später" : "Schließen");
      ende.type = "button";
      ende.onclick = function() {
        if (dringend) {
          weg.add(merkmal);
          merken();
        }
        schliessen();
      };
      var kopf = zeile("h2", alle ? "Meldungen und Verlauf" : titel);
      kopf.id = "otter-titel";
      karte.dataset.signal = art;
      karte.replaceChildren(zeile("strong", dringend ? "OTTER · BITTE PRÜFEN" : "OTTER · SCHALTWARTE"), kopf);
      if (halt || !alle || !liste.length) { karte.append(zeile("p", text)); }
      for (var link of (alle ? liste : halt ? [] : liste.slice(0,1))) {
        var ziel = zeile("a", alle ? [link.querySelector("b")?.textContent, link.querySelector("span")?.textContent].filter(Boolean).join(" · ") :
          id === "update-entscheidung" ? "Update prüfen" : "Details öffnen");
        ziel.href = link.href;
        ziel.onclick = schliessen;
        karte.append(ziel);
      }
      if (alle && historie?.childElementCount) {
        var chronik = historie.cloneNode(true);
        chronik.hidden = false;
        karte.append(zeile("h3", "Letzte Aufträge"), chronik);
      }
      if (!alle && liste.length > 1) {
        var mehr = zeile("button", "Alle Meldungen (" + liste.length + ")");
        mehr.type = "button";
        mehr.onclick = function(){ zeige(feld,liste,halt,true); };
        karte.append(mehr);
      }
      karte.append(ende);
      karte.hidden = false;
      platz();
      if (manuell) { ende.focus({preventScroll:true}); }
      if (art !== "halt" && (manuell || art === "frage")) { leuchten(karte,6000,art === "frage"); }
    }
    window.addEventListener("resize", platz);
    window.addEventListener("scroll", platz, {passive:true});
    document.addEventListener("keydown", function(e) {
      if (e.key === "Escape" && !karte.hidden && !e.defaultPrevented) { karte.lastElementChild.click(); }
    });
    return {zeige,schliessen,platz};
  }
  var lichtAus = function () {};
  var nachZeichnen = function () {};
  var schutz = "#not-halt,#bereichshalt,#einzelhalt,.profilwahl,.profilkopf,[data-pilz]";
  function leuchten(ziel, dauer, aufgabe) {
    lichtAus();
    if (!ziel?.getClientRects?.().length || ziel.closest(schutz) || ziel.querySelector("#not-halt")) { return; }
    var rand = document.createElement("div");
    rand.className = "sprunglicht";
    rand.setAttribute("aria-hidden", "true");
    var zeit = Math.round(dauer * (0.8 + Math.random() * 0.4));
    rand.style.setProperty("--lauf", zeit + "ms");
    rand.style.setProperty("--winkel", Math.round(Math.random() * 360) + "deg");
    rand.style.setProperty("--runden", (zeit / 1000) + "turn");
    var knopf = Array.from(ziel.querySelectorAll("button:enabled,input:enabled,select:enabled,textarea:enabled,a[href],summary"))
      .find(el => !el.closest(schutz) && el.getClientRects().length);
    if (ziel.matches?.("h1,h2,h3,h4,summary") && knopf?.matches?.("a,summary")) { knopf = null; }
    // Ein Klappbereich und sein Titel bilden ein gemeinsames Sprungziel.
    if (ziel.matches?.("details") && knopf?.matches?.("summary")) { knopf = null; }
    if (knopf) { knopf.classList.add("sprungknopf"); }
    ziel.setAttribute("data-ziel", "");
    var ende = new AbortController();
    var opt = {capture:true, passive:true, signal:ende.signal};
    var puls = knopf?.animate?.([{opacity:1},{opacity:.84},{opacity:1}], {duration:1050,iterations:2});
    var frist = setTimeout(aus, aufgabe ? 30000 : zeit + 450);
    function aus() {
      clearTimeout(frist);
      puls?.cancel();
      ende.abort();
      rand.remove();
      ziel.removeAttribute("data-ziel");
      knopf?.classList.remove("sprungknopf");
      beobachter?.disconnect();
      lichtAus = nachZeichnen = function () {};
    }
    function zeichnen() {
      if (ende.signal.aborted) { return; }
      if (!ziel.getClientRects().length) { aus(); return; }
      var r = ziel.getBoundingClientRect();
      // Außen 2 px Weiß und 4 px Licht. Am Fensterrand abschneiden,
      // niemals eine fehlende Kante nach innen auf die Schrift schieben.
      var breite = document.documentElement.clientWidth;
      var oben = Math.max(0, r.top - 6), links = Math.max(0, r.left - 6);
      var h = Math.min(innerHeight, r.bottom + 6) - oben;
      var b = Math.min(breite, r.right + 6) - links;
      rand.hidden = r.bottom <= 0 || r.right <= 0 || r.top >= innerHeight || r.left >= breite || h <= 0 || b <= 0;
      if (!rand.hidden) {
        var platz = [r.top, breite - r.right, innerHeight - r.bottom, r.left];
        var kanten = platz.map(px => Math.min(4, Math.max(0, px - 2)) + "px");
        Object.assign(rand.style, {top:oben+"px",left:links+"px",width:b+"px",height:h+"px",
          padding:kanten.join(" "),borderRadius:platz.some(px => px < 6) ? "0" : ""});
        rand.style.setProperty("--mass", Math.ceil(Math.hypot(b,h)+4)+"px");
      }
    }
    var beobachter = window.ResizeObserver && new ResizeObserver(zeichnen);
    beobachter?.observe(ziel);
    lichtAus = aus;
    nachZeichnen = zeichnen;
    document.body.append(rand);
    zeichnen();
    window.addEventListener("resize", zeichnen, opt);
    window.addEventListener("scroll", zeichnen, opt);
    ["click","pointerdown","wheel","touchstart","keydown","pagehide"].forEach(art => window.addEventListener(art, aus, opt));
  }
  var zentrale = meldestelle();
  var gewaehlteMeldung = "";
  // Ein Auftrag kann zwischen zwei Meldungen beginnen und enden.
  var letzterAbschluss;
  function taktlicht(feld, gesperrt) {
    var daten = feld.dataset;
    if (daten?.abschluss === undefined) { return; }
    var neu = letzterAbschluss !== undefined && daten.abschluss !== letzterAbschluss;
    letzterAbschluss = daten.abschluss;
    if (gesperrt || daten.faellig !== "0" || daten.luecke !== "false") {
      delete daten.licht;
    } else if (daten.taktlicht === "lauf") {
      daten.licht = "lauf";
    } else if (neu && daten.abschluss && daten.abschluss !== "0" && !document.hidden &&
               !globalThis.matchMedia?.("(prefers-reduced-motion: reduce), (forced-colors: active)").matches) {
      daten.licht = "impuls";
    } else if (daten.licht !== "impuls" || !daten.abschluss || daten.abschluss === "0") {
      daten.licht = daten.taktlicht;
    }
  }
  document.addEventListener("animationend", function (e) {
    if (e.animationName !== "nachglut") { return; }
    var feld = e.target.closest(".otterlampe");
    if (feld?.dataset.licht === "impuls") { feld.dataset.licht = feld.dataset.taktlicht; }
  });
  function meldetafel(schritt) {
    var feld = document.querySelector(".otterlampe");
    if (!feld?.querySelectorAll) { return; }
    var liste = Array.from(feld.querySelectorAll("[data-meldung]"));
    liste.sort(function(a,b) { return vorrang(a) - vorrang(b); });
    var haltAktiv = document.querySelector(".frontwerte > [data-nothalt]")?.dataset?.nothalt === "gesetzt";
    var rang = liste.length ? vorrang(liste[0]) : 5;
    if (feld.dataset) {
      if (haltAktiv || rang < 2) { feld.dataset.vorrang = "rot"; }
      else if (rang === 2 || Number(feld.dataset.faellig) > 0) { feld.dataset.vorrang = "frage"; }
      else { delete feld.dataset.vorrang; }
    }
    taktlicht(feld, haltAktiv || rang < 3);
    augensignal?.(haltAktiv || liste.some(a => signal(a) === "halt"));
    if (zentrale && feld.querySelector(".otter-verlauf")) {
      zentrale.zeige(feld,liste,haltAktiv,false);
    }
    var index = liste.findIndex(function (a) { return a.dataset.meldung === gewaehlteMeldung; });
    var erste = liste[0]?.dataset.meldung || "";
    var dringend = liste.length && vorrang(liste[0]) < 5;
    if (index < 0 || (!schritt && dringend && letzteErste !== erste)) { index = 0; }
    letzteErste = erste;
    if (feld.dataset) { feld.dataset.signal = haltAktiv ? "halt" : "ruhe"; }
    if (!liste.length) { gewaehlteMeldung = ""; return; }
    index = (index + schritt + liste.length) % liste.length;
    gewaehlteMeldung = liste[index].dataset.meldung;
    if (feld.dataset && !haltAktiv) { feld.dataset.signal = signal(liste[index]); }
    liste.forEach(function (a, i) { if (a.hidden !== (i !== index)) { a.hidden = i !== index; } });
    var tasten = feld.querySelector(".blaettern");
    if (tasten) {
      if (tasten.hidden) { tasten.hidden = false; }
      tasten.onclick = function (e) {
        var taste = e.target.closest("[data-richtung]");
        if (taste) { meldetafel(Number(taste.dataset.richtung)); }
      };
    }
  }
  // Verschiedene HTTP-Antworten können eine Versionsgrenze überspannen.
  // Entwarnungen erst zeigen, wenn Aufgaben und Kopf zusammenpassen.
  var kopfGeplant = false;
  function aufgabenAbgleichen() {
    var lampe = document.querySelector(".otterlampe");
    if (!lampe?.dataset?.aufgabenbild) { return false; }
    var gemischt = Array.from(document.querySelectorAll("[data-aufgabenbild]")).some(
      feld => feld.dataset.aufgabenbild !== lampe.dataset.aufgabenbild);
    var fehlt = document.querySelector('.aufgabenliste > [data-teil][hidden], [data-lesepause] #offene-aufgaben');
    var unklar = gemischt || !!fehlt;
    if (document.body.hasAttribute("data-aufgabenwechsel") !== unklar) {
      document.body.toggleAttribute("data-aufgabenwechsel", unklar);
      // Auch die Liste allein kann die Prüfung im Kopf auslösen oder beenden.
      kopfVormerken();
    }
    var link = document.querySelector('.lagezeile a[href="/aufgaben"]');
    var n = Number(lampe.dataset.faellig);
    if (link) {
      var luecke = lampe.dataset.luecke === "true";
      var status = lampe.dataset.aufgabenstatus;
      var fehler = luecke && status !== "lesen" && status !== "frage";
      var art = fehler ? "fehler" : unklar ? "lesen" : n > 0 ? "frage" : luecke ? "lesen" : "frei";
      if (link.dataset.aufgabenstatus !== art) { link.dataset.aufgabenstatus = art; }
      textSetzen(link, art === "fehler" ? "Aufgaben unvollständig · prüfen" :
        art === "lesen" ? "Daten werden aktualisiert" : luecke ? "Offene Aufgaben ansehen" :
        n === 0 ? "Für dich ist nichts offen" : n === 1 ? "1 Aufgabe für dich" : n + " Aufgaben für dich");
    }
    return gemischt;
  }
  // Bei langsamen Teilantworten noch vor dem nächsten Bild prüfen. Treffen
  // die Teile gemeinsam ein, genügt eine Prüfung am Ende des Abrufs.
  var aufgabenGemischt = aufgabenAbgleichen(), aufgabenProbe = 0, aufgabenNeu = false;
  function aufgabenAktualisieren() {
    if (!aufgabenNeu) { return; }
    aufgabenNeu = false;
    aufgabenGemischt = aufgabenAbgleichen();
  }
  function aufgabenGeaendert() {
    if (aufgabenNeu) { return; }
    aufgabenNeu = true;
    if (mitTakt) { requestAnimationFrame(aufgabenAktualisieren); }
    else { aufgabenAktualisieren(); }
  }
  var letzteErste = "";
  meldetafel(0);

  function kopfaussagen() {
    var ziel = document.getElementById("kopffiguren");
    var daten = document.querySelector('#mehr [data-figuren], #betriebsleiste [data-figuren]');
    if (!ziel || !daten) { return; }
    var blind = document.querySelector("[data-blindentscheidung]");
    var denkt = daten.getAttribute("data-denkt");
    var tafel = document.querySelector(".otterlampe");
    var zahl = Number(tafel?.dataset?.faellig || 0);
    var pose = blind || zahl ? "dran" : daten.getAttribute("data-otter");
    if (ziel.getAttribute("data-denkt") !== denkt) { ziel.setAttribute("data-denkt", denkt); }
    if (ziel.getAttribute("data-otter") !== pose) { ziel.setAttribute("data-otter", pose); }
    ["dachs", "maus", "otter"].forEach(function (wer) {
      var blase = document.getElementById("kopf-" + wer);
      if (!blase) { return; }
      var satz = daten.getAttribute("data-" + (wer === "otter" ? "otter-satz" : wer)) || "";
      if (wer === "otter" && blind) {
        satz = "Eine Blindbewertung wartet auf dein Urteil." +
          (daten.getAttribute("data-otter") === "dran" ? " " + satz : "");
      }
      var stand = ziel.querySelector?.('[data-tier="' + wer + '"]');
      if (stand) {
        var feld = stand.closest("details");
        var zeit = stand.nextElementSibling;
        if (wer === "otter") {
          var luecke = tafel?.dataset?.luecke === "true" || (tafel?.dataset?.aufgabenbild && document.body.hasAttribute("data-aufgabenwechsel"));
          textSetzen(stand, pose === "dran" ? "Gefragt" : luecke ? "Wird geprüft" : "Ruht");
          var licht = pose === "dran" ? "an" : "aus";
          textSetzen(zeit, zahl ? zahl + (zahl === 1 ? " Aufgabe" : " Aufgaben") : "");
          var auftraege = Array.from(tafel?.querySelectorAll("[data-meldung] span") || [], function (a) { return a.textContent; });
          if (auftraege.length) {
            satz = (blind || daten.getAttribute("data-otter") === "dran" ? satz + " " : "") + auftraege.join(" · ");
          } else if (luecke && pose !== "dran") {
            satz = "Der Aufgabenstand wird geprüft.";
          }
        } else {
          var einsatz = document.querySelector('[data-einsatz="' + wer + '"]');
          var aktiv = einsatz ? einsatz.dataset.aktiv === "true" : denkt === wer || denkt === "beide";
          licht = aktiv ? "an" : "aus";
          textSetzen(stand, aktiv ? "Aktiv" : "Ruht");
          textSetzen(zeit, einsatz?.dataset.zeit ? (aktiv ? "Seit " : "Zuletzt ") + einsatz.dataset.zeit : "");
        }
        if (feld.dataset.licht !== licht) { feld.dataset.licht = licht; }
      }
      if (blase.textContent !== satz) { blase.textContent = satz; }
      var titel = daten.getAttribute("data-" + wer + "-titel");
      if (titel && blase.getAttribute("title") !== titel) { blase.setAttribute("title", titel); }
    });
  }
  // Zeitgleich zurückgegebene Kopf- und Klappendaten vor dem Zeichnen zusammenführen.
  function kopfVormerken() {
    if (kopfGeplant) { return; }
    kopfGeplant = true;
    Promise.resolve().then(function () {
      try {
        if (!pausiert && !neuladen) {
          aufgabenAktualisieren();
          kopfaussagen();
        }
      } finally { kopfGeplant = false; }
    });
  }
  if (!kopfGeplant) { kopfaussagen(); }
  var marke = document.querySelector("[data-start]");
  var start = marke ? marke.getAttribute("data-start") : null;
  var neuladen = false;
  var updateErwartetSeit = new URL(window.location.href).searchParams.get("m") === "update" ? Date.now() : null;
  var updateWartetSeit = null;
  var updateFrist = 180000;
  var pausiert = false;
  var generation = 0;
  var timer = new Set();
  var anfragen = new Set();
  function planeAbruf(f, ms) {
    if (pausiert || neuladen) { return; }
    var id = setTimeout(function () { timer.delete(id); f(); }, ms);
    timer.add(id);
    return id;
  }
  // Nur sichtbare Kontaktalter und die Wartezeit der Sicherung laufen lokal.
  // Das Freigeben des Knopfs bleibt beim nächsten Stand aus dem Dienst.
  var zeitfelder = new Set(), zeitBeobachter, zeitTimer;
  function zeitenAnzeigen() {
    if (zeitTimer !== undefined) {
      clearTimeout(zeitTimer);
      timer.delete(zeitTimer);
      zeitTimer = undefined;
    }
    if (pausiert || document.hidden || !zeitfelder.size) { return; }
    var ms = Date.now(), jetzt = Math.floor(ms / 1000), naechsteZeit = Infinity;
    for (var feld of zeitfelder) {
      var wert = feld.dataset.zeit, zeit = Number(wert), text = "–";
      if (/^-?[0-9]+$/.test(wert) && Number.isSafeInteger(zeit)) {
        if (feld.dataset.zeitart === "rest" && zeit > jetzt) {
          var rest = zeit - jetzt;
          text = "Erneut sichern in " + rest + (rest === 1 ? " Sekunde." : " Sekunden.");
          naechsteZeit = jetzt + 1;
        } else if (feld.dataset.zeitart === "alter" && zeit <= jetzt) {
          var alter = jetzt - zeit;
          var schritt = alter < 3600 ? 60 : alter < 86400 ? 3600 : 86400;
          var anzahl = Math.floor(alter / schritt);
          text = alter < 60 ? "gerade eben" : "vor " + anzahl +
            (schritt === 60 ? " min" : schritt === 3600 ? " h" : anzahl === 1 ? " Tag" : " Tagen");
          naechsteZeit = Math.min(naechsteZeit, jetzt + schritt - alter % schritt);
        }
      }
      textSetzen(feld, text);
    }
    if (Number.isFinite(naechsteZeit)) {
      zeitTimer = planeAbruf(zeitenAnzeigen, naechsteZeit * 1000 - ms);
    }
  }
  function zeitfelderEinlesen() {
    zeitBeobachter?.disconnect();
    zeitBeobachter = null;
    zeitfelder.clear();
    var felder = document.querySelectorAll("[data-zeitart]");
    if (felder.length && typeof IntersectionObserver !== "undefined") {
      var beobachter = new IntersectionObserver(function (eintraege) {
        if (beobachter !== zeitBeobachter) { return; }
        for (var eintrag of eintraege) {
          if (eintrag.isIntersecting) { zeitfelder.add(eintrag.target); }
          else { zeitfelder.delete(eintrag.target); }
        }
        zeitenAnzeigen();
      });
      zeitBeobachter = beobachter;
      felder.forEach(function (feld) { beobachter.observe(feld); });
    } else {
      for (var feld of felder) {
        if (!feld.closest("details:not([open]),[hidden]")) { zeitfelder.add(feld); }
      }
    }
    zeitenAnzeigen();
  }
  // HTTP/1.1 hat im Browser oft nur sechs Plätze je Ziel. Neben einem
  // Ereigniskanal höchstens vier laufende Leseabrufe über alle Fenster.
  // Der Not-Halt und sein Beleg warten nie auf eine solche Sperre.
  var sperren = null, leseplatz = 0;
  if (/^https?:/.test(window.location.href)) {
    try { sperren = navigator.locks; } catch (_) {}
  }
  var teilwechsel = Symbol("Teilstand gewechselt");
  async function lade(url, staende) {
    var steuerung = new AbortController();
    anfragen.add(steuerung);
    var frist = setTimeout(function () { steuerung.abort(); }, 5000);
    var begonnen = false;
    async function abrufen() {
      begonnen = true;
      var headers = {"X-Anzeigetakt":"1"};
      if (staende) {
        headers["X-Teile"] = staende;
        if (start) { headers["X-Teilstart"] = start; }
      }
      var r = await fetch(url, { cache: "no-store", headers, credentials: "same-origin", signal: steuerung.signal });
      if (staende && r.status === 409) {
        if (r.headers?.get("content-type")?.startsWith("text/plain")) {
          // Ein neuer Dienst entwertet auch beim Öffnen einer Klappe den bisherigen Beleg.
          if ((await r.text()) === "Dienst neu gestartet") { unsicher(true); throw teilwechsel; }
        } else if ((await r.json()).wechsel === true) { throw teilwechsel; }
      }
      if (!r.ok) { throw new Error(String(r.status)); }
      return await r.text();
    }
    try {
      if (sperren && url !== "/teil/not-halt") {
        var platz = (Math.floor(performance.timeOrigin || 0) + leseplatz++) % 4;
        try { return await sperren.request("DepotSchlopf-Lesen-" + platz, { signal: steuerung.signal }, abrufen); }
        catch (e) {
          if (begonnen || steuerung.signal.aborted) { throw e; }
          // Gesperrte Browserfunktion. Nur noch Einzelabrufe ohne Dauerkanal.
          sperren = null;
          schliesseKanal();
        }
      }
      return await abrufen();
    } finally {
      clearTimeout(frist);
      anfragen.delete(steuerung);
    }
  }
  function kennung(t) {
    var m = /data-start="([^"]*)"/.exec(t);
    return m ? m[1] : null;
  }
  // Nur die Rückmeldung zum angenommenen Update verfolgen, auch nach Dienstwechsel.
  var auftragsfeld = document.querySelector(".meldung.updateauftrag");
  var auftragsNr = new URL(window.location.href).searchParams.get("update_nr");
  var auftragsStand = "";
  // Außerhalb des erneuerten Teilstücks bleiben Meldung und Quittierung erhalten.
  var updateTitel = window.HTMLElement && document.querySelector("#update > h2");
  var updatePlatz = null;
  if (updateTitel && auftragsfeld) {
    var verweis = auftragsfeld.nextElementSibling;
    updatePlatz = document.createElement("div");
    updatePlatz.className = "update-stand";
    updateTitel.after(updatePlatz);
    updatePlatz.append(auftragsfeld);
    if (verweis?.matches(".meldungs-aktion")) { updatePlatz.append(verweis); }
  }
  function auftragSchliessen() {
    var ziel = new URL(window.location.href);
    ziel.searchParams.delete("update_nr");
    ziel.searchParams.delete("m");
    window.history.replaceState(window.history.state, "", ziel.pathname + ziel.search + ziel.hash);
    // Auch nach Zeilenumbruch oder Zoom beim Schließen keinen Platz entziehen.
    if (updatePlatz) { updatePlatz.style.minHeight = updatePlatz.getBoundingClientRect().height + "px"; }
    var aktion = auftragsfeld.nextElementSibling;
    if (aktion?.matches(".meldungs-aktion")) { aktion.remove(); }
    auftragsfeld.remove();
    auftragsfeld = null;
  }
  function auftragZeigen() {
    if (!auftragsfeld) { return; }
    var marker = /^[1-9][0-9]*$/.test(auftragsNr)
      ? document.querySelector('[data-update-nr="' + auftragsNr + '"]') : null;
    var stand = marker?.dataset.stand || "unbekannt";
    if (stand === auftragsStand || auftragsStand === "fertig" || auftragsStand === "fehler") { return; }
    auftragsStand = stand;
    var [farbe, text] = {
      wartet: ["offen", "Auftrag eingereiht"],
      laeuft: ["ausfuehrung", "Auftrag wird ausgeführt"],
      pruefung: ["ausfuehrung", "Auftrag wird ausgeführt – Neustart wird geprüft"],
      fertig: ["gut", "Auftrag erfolgreich abgeschlossen"],
      fehler: ["halt", "Auftrag fehlgeschlagen"],
      pause: ["offen", "Update nicht eingespielt. Den Grund findest du im Protokoll."],
      unbekannt: ["offen", "Abschluss unklar. Bitte prüfe das Protokoll."]
    }[stand];
    auftragsfeld.className = "meldung updateauftrag " + farbe;
    auftragsfeld.textContent = text;
    if (stand === "fertig") {
      setTimeout(auftragSchliessen, 5000);
    } else if (stand === "fehler" || stand === "pause" || stand === "unbekannt") {
      var ok = document.createElement("button");
      ok.type = "button";
      ok.textContent = "Zur Kenntnis genommen";
      ok.addEventListener("click", auftragSchliessen);
      auftragsfeld.append(" ", ok);
    }
  }
  auftragZeigen();
  function wiederverbindungsziel() {
    // Ein Update braucht seine Auftragsnummer auch nach dem Neustart.
    var ziel = new URL(window.location.href);
    if (!auftragsfeld) { ziel.searchParams.delete("m"); }
    return ziel.pathname + ziel.search + ziel.hash;
  }
  function zeigeUpdateWartezeit() {
    var jetzt = Date.now();
    var wartet = jetzt - updateWartetSeit < updateFrist;
    herzVerbindung = wartet ? "offen" : "halt";
    zeigeHerz();
    if (wartet) {
      banner.setAttribute("data-update-wartet", "");
      banner.textContent = "Die neue Version startet gerade. Du musst nichts tun. Die Seite lädt sich von selbst neu.";
    } else {
      banner.removeAttribute("data-update-wartet");
      banner.textContent = "Neustart noch nicht bestätigt. Öffne per Rechtsklick auf das Symbol neben der Uhr das Startprotokoll (daten/start.log). Fehlt das Symbol auch im Überlauf, starte DepotSchlopf.cmd erneut.";
    }
    banner.hidden = false;
  }
  var mitTakt = document.body?.hasAttribute?.("data-takt");
  // Das Verbindungsbanner nutzt das Meldefeld. Kein Versetzen des Not-Halts.
  var frontfeld = mitTakt && document.querySelector(".kopfrahmen > .frontwerte");
  if (frontfeld && banner) {
    var rahmen = document.createElement("div");
    rahmen.className = "anzeigerahmen";
    frontfeld.before(rahmen);
    rahmen.append(frontfeld, banner);
    banner.setAttribute("role", "alert");
  }
  var standFolge = 0;
  var budgetNachStart = null;
  var letzterLesefehler = null, guteLesungen = 0, gegenlesen = false, leseprobe = 0;
  function pruefeAnzeige(vollstaendig) {
    var jetzt = performance.now();
    if (!vollstaendig) {
      // Fehler sofort zeigen. Bei raschem Wechsel erst nach zwei guten Lesungen entwarnen.
      gegenlesen = gegenlesen || (guteLesungen === 1 && letzterLesefehler !== null && jetzt - letzterLesefehler <= 6000);
      guteLesungen = 0;
      letzterLesefehler = jetzt;
      unsicher(true);
    } else if (gegenlesen) {
      gegenlesen = false;
      guteLesungen = 1;
      // Auch bei unveränderter Version die Teile noch einmal prüfen.
      leseprobe += 1;
    } else {
      guteLesungen = Math.min(2, guteLesungen + 1);
      unsicher(false);
    }
  }
  var verbindungUnsicher = null;
  function unsicher(istEs) {
    if (!mitTakt) { return; }
    if (!istEs && verbindungUnsicher === false) {
      if (frageZurueckgestellt) { meldetafel(0); }
      return;
    }
    verbindungUnsicher = istEs;
    var halt = document.querySelector("[data-pilz] output");
    if (istEs && halt?.textContent?.startsWith("Halt bestätigt")) { halt.textContent = "Halt unbestätigt"; }
    document.body.toggleAttribute("data-ungeklaert", istEs);
    if (istEs) { haltLeseprobe = null; standFolge += 1; zentrale?.schliessen(); }
    else if (zentrale) { meldetafel(0); }
  }
  // Nur eine Aktualisierung gleichzeitig. Bei mehreren Meldungen reicht der
  // jüngste Stand, denn jede Meldung enthält die vollständigen Versionsnummern.
  var kanal = null, taktTimer = null, laeuft = false, naechster = null;
  var erneutAb = 0;
  function planeTakt(ms) {
    clearTimeout(taktTimer);
    timer.delete(taktTimer);
    taktTimer = planeAbruf(verbindung, ms);
  }
  function schliesseKanal() {
    var alt = kanal;
    kanal = null;
    naechster = null;
    if (alt) {
      alt.quelle?.close();
      alt.funk.close();
      alt.warten.abort();
      alt.freigeben?.();
    }
  }
  function oeffneKanal() {
    if (!mitTakt || kanal || pausiert || neuladen || Date.now() < erneutAb ||
        typeof EventSource !== "function" || !sperren || typeof BroadcastChannel !== "function") { return; }
    // Ein sichtbares Fenster hält den Anschluss. Die anderen warten auf
    // dieselbe Sperre und empfangen nur den Takt, keine Formulare oder Inhalte.
    var name = "DepotSchlopf-Takt";
    var neu = { warten: new AbortController() };
    function ausfall() {
      if (neu !== kanal) { return; }
      // Nur die laufende Gegenprobe verwerfen. Der HTTP-Takt prüft den Dienststart.
      haltLeseprobe = null;
      schliesseKanal();
      erneutAb = Date.now() + 15000;
      if (!laeuft) { planeTakt(0); }
    }
    function vormerken(e) {
      if (neu !== kanal || pausiert || neuladen || typeof e.data !== "string") { return; }
      // Der alte Beleg darf die bereits gemeldete Unterbrechung nicht überholen.
      if ((start && kennung(e.data) !== start) || e.data.includes('data-bereit="nein"')) { unsicher(true); }
      naechster = e.data;
      if (!laeuft) { planeTakt(0); }
    }
    try {
      neu.funk = new BroadcastChannel(name);
      kanal = neu;
      neu.funk.onmessage = function (e) { if (!neu.quelle) { vormerken(e); } };
      sperren.request(name, { signal: neu.warten.signal }, function () {
        if (neu !== kanal || pausiert || neuladen) { return; }
        try { neu.quelle = new EventSource("/teil/ereignisse"); }
        catch (_) { ausfall(); return; }
        neu.quelle.onmessage = function (e) {
          if (neu !== kanal) { return; }
          neu.funk.postMessage(e.data);
          vormerken(e);
        };
        neu.quelle.onerror = ausfall;
        return new Promise(function (freigeben) { neu.freigeben = freigeben; });
      }).catch(ausfall);
    } catch (_) { ausfall(); }
  }
  // TENTAKEL meldet sich auch ohne neue Version des Statuspanels.
  function zeigeTentakel(t) {
    const gpu = /data-gpu="(grau|gut|bernstein|blau|rot)\|([^"]+)"/.exec(t);
    if (!gpu) { return; }
    const [, farbe, wert] = gpu;
    const lampe = document.getElementById("statuslampe-tentakel");
    const anzeige = lampe?.querySelector(".statuslampe-wert");
    if (anzeige) {
      const licht = {grau:"neutral", gut:"gut", bernstein:"wartet", blau:"blau", rot:"fehler"};
      const klasse = "statuslampe statuslampe--" + licht[farbe];
      if (lampe.className !== klasse) { lampe.className = klasse; }
      if (anzeige.textContent !== wert) { anzeige.textContent = wert; }
    }
    document.querySelectorAll(".tentakel").forEach(feld => {
      const licht = feld.querySelector(".glas");
      const text = feld.querySelector("span");
      if (licht && licht.className !== "glas " + farbe) { licht.className = "glas " + farbe; }
      if (text && text.textContent !== wert) { text.textContent = wert; }
    });
  }
  async function verbindung() {
    var g = generation;
    var fehler = false;
    laeuft = true;
    try {
      var t = naechster;
      naechster = null;
      if (t === null) {
        // Beim Beitritt kann das nächste Lebenszeichen noch ausstehen.
        // Selbst nachfragen, aber bis zur Übernahme weiter mithören.
        if (kanal?.quelle) {
          schliesseKanal();
          erneutAb = Date.now() + 15000;
        }
        try { t = await lade(mitTakt ? "/teil/takt" : "/teil/status"); }
        catch (e) {
          if (!mitTakt || e.message !== "404" || g !== generation) { throw e; }
          t = await lade("/teil/status"); // Rückfall auf einen früheren Dienst.
        }
      }
      if (g !== generation || pausiert) { return; }
      var neu = kennung(t);
      if (!neu) { throw new Error("Startkennung fehlt"); }
      // Ältere Rückfallstände kennen nur data-start; sie bleiben erreichbar.
      if (t.indexOf('data-update-laeuft="ja"') !== -1 && updateErwartetSeit === null) {
        updateErwartetSeit = Date.now();
      }
      pflanzenSchalten?.(t.includes('data-pflanzen="an"'));
      var bereit = t.indexOf('data-bereit="nein"') === -1;
      if (!bereit) {
        unsicher(true);
        if (updateWartetSeit === null) { updateWartetSeit = Date.now(); }
        zeigeUpdateWartezeit();
        return;
      }
      if (t.indexOf('data-update-laeuft="nein"') !== -1) {
        updateErwartetSeit = null;
      }
      herzVerbindung = null;
      dienstBereit = true;
      zeigeHerz();
      var updateBestaetigt = updateWartetSeit !== null;
      updateWartetSeit = null;
      if (banner.hasAttribute("data-update-wartet")) { banner.removeAttribute("data-update-wartet"); }
      if (andererStart || updateBestaetigt || (start && neu !== start)) {
        unsicher(true);
        andererStart = true;
        var ziel = wiederverbindungsziel();
        if (offen()) {
          banner.textContent = "DepotSchlopf wurde neu gestartet. Deine ungespeicherten Eingaben stehen noch hier. Prüfe sie vor dem Neuladen. Zum Speichern braucht diese Seite die neue Verbindung.";
          banner.setAttribute("data-update-wartet", "");
          banner.hidden = false;
          document.getElementById("neuverbinden-link").href = ziel;
          document.getElementById("neuverbinden").hidden = false;
        } else if (!neuladen) {
          banner.hidden = true;
          besuchMerken();
          // Derselbe Anker kann bei replace() eine Navigation im selben Dokument sein.
          if (ziel === window.location.pathname + window.location.search + window.location.hash) {
            if (updateTitel && window.location.hash === "#update") {
              // Nur die Position im aktuellen Verlaufseintrag, keine Formularwerte.
              try {
                history.replaceState({...history.state, updateOben: updateTitel.parentElement.getBoundingClientRect().top}, "");
              } catch (_) {}
            }
            window.location.reload();
          } else {
            window.location.replace(ziel);
          }
          neuladen = true;
        }
      } else {
        start = neu;
        zeigeTentakel(t);
        if (!banner.hidden) { banner.hidden = true; }
        if (mitTakt) {
          var v = /data-version="([0-9]+)-([0-9]+)-([0-9]+)"/.exec(t);
          if (!v) { throw new Error("Anzeigestand fehlt"); }
          v.teile = teilversionen(/data-teilversionen="([^"]+)"/.exec(t)?.[1]);
          v.depot = /data-depot="([0-9]+)"/.exec(t)?.[1];
          klappenStand = v;
          // Unveränderte oder geschlossene Teile brauchen kein eigenes Promise.
          var offenTeile = [];
          for (var hole of teile) {
            var abruf = hole(v);
            if (abruf !== true) { offenTeile.push(abruf); }
          }
          var ok = offenTeile.length ? await Promise.all(offenTeile) : [];
          if (g === generation) {
            aufgabenAktualisieren();
            // Nur die beteiligten Teile nachlesen. Depot und Protokolle bleiben unberührt.
            if (aufgabenGemischt) { aufgabenProbe += 1; }
            // Eine während des Aufbaus gewechselte Quelle wird beim nächsten
            // Takt nachgelesen. Sie bestätigt oder entwertet keinen Haltbeleg.
            if (!ok.every(Boolean)) { pruefeAnzeige(false); }
            else if (!ok.includes(teilwechsel)) { pruefeAnzeige(true); }
            if (budgetNachStart) { budgetNachStart(); }
          }
        }
      }
    } catch (_) {
      if (g !== generation || pausiert) { return; }
      fehler = true;
      unsicher(true);
      if (updateWartetSeit === null && updateErwartetSeit !== null) {
        updateWartetSeit = updateErwartetSeit;
      }
      if (updateWartetSeit !== null) { zeigeUpdateWartezeit(); return; }
      banner.removeAttribute("data-update-wartet");
      herzVerbindung = "halt";
      zeigeHerz();
      banner.textContent = "Verbindung zu DepotSchlopf unterbrochen. Die Seite verbindet sich automatisch neu. Prüfe bei Bedarf das Startprotokoll (daten/start.log) über das Symbol neben der Uhr.";
      banner.hidden = false;
    } finally {
      if (g === generation) {
        laeuft = false;
        if (fehler) { schliesseKanal(); }
        else { oeffneKanal(); }
        // Ohne Lebenszeichen wieder aktiv beim Dienst nachfragen.
        planeTakt(naechster !== null ? 0 : fehler ? 5000 : kanal ? 3000 : 2000);
      }
    }
  }
  // Erst alle Höhen lesen, dann scrollen. Dazwischen kein Layout durch Schreibzugriffe.
  function konsolePosition(d, vorher) {
    if (!d.open) { return null; }
    var pre = d.querySelector("pre.konsole");
    if (!pre) { return null; }
    var oben = vorher == null || vorher.unten ? Math.max(0, pre.scrollHeight - pre.clientHeight) : vorher.scrollTop;
    return pre.scrollTop === oben ? null : function () { pre.scrollTop = oben; };
  }
  konsolenSetzen(document.querySelectorAll("details[open]"));
  document.addEventListener("toggle", function (e) {
    var d = e.target;
    if (!(d instanceof HTMLDetailsElement) || !d.open || d.dataset.konsoleGeoeffnet) { return; }
    d.dataset.konsoleGeoeffnet = "ja";
    konsolePosition(d, null)?.();
  }, true);
  // Nur geänderte Knoten anfassen. Der Browser behält dadurch Fokus,
  // Textauswahl, Scrollposition und laufende Animationen der übrigen Anzeige.
  document.addEventListener("animationend", animationFertig);
  document.addEventListener("animationcancel", animationFertig);
  function passt(alt, neu) {
    return alt && neu && alt.nodeName === neu.nodeName && alt.namespaceURI === neu.namespaceURI &&
      alt.id === neu.id && alt.dataset?.schluessel === neu.dataset?.schluessel &&
      alt.dataset?.meldung === neu.dataset?.meldung && alt.dataset?.nr === neu.dataset?.nr;
  }
  // Nur bei versetzten Zeilen suchen. Die feste Grenze hält auch einen
  // vollständigen Listenwechsel linear, inklusive trennender Textknoten.
  function abstand(start, anker) {
    if (!anker.id && !anker.dataset?.schluessel && !anker.dataset?.meldung && !anker.dataset?.nr) { return 0; }
    var kandidat = start.nextSibling;
    for (var i = 1; kandidat && i <= 64; i++, kandidat = kandidat.nextSibling) {
      if (passt(kandidat, anker)) { return i; }
    }
    return 0;
  }
  // Erst ein bestätigter Teilstand darf den Ausgangswert liefern. Auch nach
  // einem Kanalwechsel entscheidet die Lückenlosigkeit, nicht die Verbindung.
  function wertFolgt(alt, neu) {
    return !!alt && !!neu && alt !== neu && BigInt(neu.slice(1)) === BigInt(alt.slice(1)) + 1n;
  }
  var statisch = new Map(), statikTimer;
  function statikEnde() {
    var jetzt = performance.now(), bis = Infinity;
    statisch.forEach(function (ende, feld) {
      if (!feld.isConnected || ende <= jetzt) {
        statisch.delete(feld);
        markeEntfernen(feld);
      } else { bis = Math.min(bis, ende); }
    });
    statikTimer = bis === Infinity ? undefined : setTimeout(statikEnde, Math.ceil(bis - jetzt));
  }
  function markeEntfernen(feld) {
    delete feld.dataset.wechsel;
    delete feld.dataset.differenz;
  }
  function animationFertig(e) {
    if (e.animationName === "wertwechsel" && e.target.dataset.wechsel === "kurz") { markeEntfernen(e.target); }
  }
  function aenderung(alt, neu) {
    var a = alt.dataset, b = neu.dataset;
    if (b?.roh == null || a?.roh == null || a.roh === b.roh || document.hidden) { return; }
    var id = a.schluessel;
    if (!id || id !== b.schluessel ||
        alt.closest("table,form,button,.halt,.offen,.warnung,[role=alert],.statuslampe,.otterlampe,[data-nothalt],#offene-aufgaben,.aufgabenbefund,#technischer-laufabschluss,[data-frueherer-wert]") ||
        neu.closest(".halt,.offen,.warnung,[role=alert],[data-frueherer-wert]")) { return; }
    var delta = Number(b.tagesdelta);
    if (Number.isSafeInteger(delta) && delta !== 0) {
      var betrag = (Math.abs(delta) / 100).toLocaleString("de-DE", {minimumFractionDigits:2, maximumFractionDigits:2});
      neu.dataset.differenz = (delta > 0 ? "↑ " : "↓ ") + betrag + " € zum Vortag";
    }
    if (globalThis.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
      neu.dataset.wechsel = "fest";
      statisch.set(alt, performance.now() + 5000);
      if (statikTimer === undefined) { statikTimer = setTimeout(statikEnde, 5000); }
    } else { neu.dataset.wechsel = "kurz"; }
  }
  function angleichen(ziel, quelle, vergleichen) {
    var alt = ziel.firstChild;
    var neu = quelle.firstChild;
    // Bei komplett neuen Listen nicht für jede Zeile erneut vorausschauen.
    var suche = true;
    while (neu) {
      if (!alt) {
        // Den ganzen Rest mit einer Einfügung ins sichtbare Dokument übernehmen.
        var restNeu = document.createDocumentFragment();
        while (neu) {
          var folge = neu.nextSibling;
          restNeu.appendChild(neu);
          neu = folge;
        }
        ziel.appendChild(restNeu);
        return;
      }
      var danach = neu.nextSibling;
      if (alt.isEqualNode(neu)) {
        if (alt.nodeType === 1) { suche = true; }
        alt = alt.nextSibling;
        neu = danach;
        continue;
      }
      var gleich = passt(alt, neu);
      if (!gleich) {
        var davor = passt(alt, danach) ? 1 : suche && abstand(neu, alt);
        if (davor) {
          var block = document.createDocumentFragment();
          while (davor-- > 0) {
            danach = neu.nextSibling;
            block.appendChild(neu);
            neu = danach;
          }
          ziel.insertBefore(block, alt);
          continue;
        }
        var entfallen = passt(alt.nextSibling, neu) ? 1 : suche && abstand(alt, neu);
        if (entfallen) {
          while (entfallen-- > 0) {
            var weg = alt;
            alt = alt.nextSibling;
            weg.remove();
          }
          continue;
        }
      }
      if (alt.nodeType === 1 && neu.nodeType === 1) { suche = gleich; }
      var weiter = alt.nextSibling;
      if (!gleich || alt.matches?.("form,input,select,textarea,button,template")) {
        // Geänderte Aktionen samt Token und Formularzustand gemeinsam übernehmen.
        alt.replaceWith(neu);
      } else if (alt.nodeType !== 1) {
        alt.nodeValue = neu.nodeValue;
      } else {
        if (vergleichen && neu.dataset?.roh != null) {
          if (alt.dataset.wechsel && alt.dataset.roh === neu.dataset.roh && alt.dataset.schluessel === neu.dataset.schluessel) {
            neu.dataset.wechsel = alt.dataset.wechsel;
            if (alt.dataset.differenz) { neu.dataset.differenz = alt.dataset.differenz; }
          } else { aenderung(alt, neu); }
        }
        var klappe = alt.localName === "details";
        for (var a of Array.from(alt.attributes)) {
          if (klappe && (a.name === "open" || a.name === "data-konsole-geoeffnet")) { continue; }
          if (!neu.hasAttributeNS(a.namespaceURI, a.localName)) { alt.removeAttributeNode(a); }
        }
        for (var b of neu.attributes) {
          if (klappe && b.name === "open") { continue; }
          if (alt.getAttributeNS(b.namespaceURI, b.localName) !== b.value) {
            alt.setAttributeNS(b.namespaceURI, b.name, b.value);
          }
        }
        angleichen(alt, neu, vergleichen);
      }
      neu = danach;
      alt = weiter;
    }
    while (alt) {
      var rest = alt.nextSibling;
      if (alt.id !== "zappel-schreiber" || ziel.id !== "taetigkeit") { alt.remove(); }
      alt = rest;
    }
  }
  // Nur im aktuellen Dokument. Nie Kontodaten, Formulare oder Freigaben speichern.
  var lesezeit = new Intl.DateTimeFormat("de-DE", {
    timeZone:"Europe/Berlin", day:"2-digit", month:"2-digit", year:"numeric",
    hour:"2-digit", minute:"2-digit", second:"2-digit"
  });
  var lesesekunde, lesetext;
  function zeitmarke() {
    var jetzt = Date.now(), sekunde = Math.floor(jetzt / 1000);
    if (sekunde !== lesesekunde) {
      lesetext = lesezeit.format(jetzt);
      lesesekunde = sekunde;
    }
    return lesetext;
  }
  function messwerteBehalten(ziel, neu) {
    function schnappschuss(tabelle) {
      var werte = new Map();
      for (var dt of tabelle.querySelectorAll("dt")) {
        var name = dt.textContent;
        if (!werte.has(name)) { werte.set(name, dt.nextElementSibling); }
      }
      return werte;
    }
    if (!ziel.dataset?.ablesung || !neu.querySelectorAll || !ziel.querySelector) { return; }
    var vorher = ziel.dataset.ablesung;
    function historisch(alt, feld) {
      if (!alt || !feld || !/^(OFFEN|–)$/.test(feld.textContent.trim()) ||
          !/[0-9]/.test(alt.textContent)) { return; }
      var hinweis = document.createElement("small");
      hinweis.className = "messdatum";
      var zeit = alt.dataset.fruehererWert || vorher;
      hinweis.textContent = "Zuletzt gelesen " + zeit;
      feld.dataset.fruehererWert = zeit;
      feld.dataset.zahl = alt.dataset.zahl || alt.textContent.trim();
      feld.textContent = feld.dataset.zahl;
      if (feld.matches("strong") && feld.nextElementSibling?.matches("small")) {
        feld.nextElementSibling.replaceWith(hinweis);
      } else {
        feld.append(hinweis);
      }
    }
    // Keine Werte zwischen Bereichen, Zählperioden oder unterschiedlichen Skalen übertragen.
    for (var skala of neu.querySelectorAll("details.vumeter[id]")) {
      var alt = ziel.querySelector("details.vumeter#" + CSS.escape(skala.id));
      var neuKopf = skala.querySelector("summary");
      var altKopf = alt?.querySelector("summary");
      if (!neuKopf?.querySelector("svg .aus") || !altKopf?.querySelector(".nadel") ||
          altKopf.querySelector("svg .aus, svg .depotrendite") || !altKopf.querySelector("b")) { continue; }
      var ursache = neuKopf.querySelector("b")?.textContent || "Vergleich offen";
      neuKopf.querySelector("svg").replaceWith(altKopf.querySelector("svg").cloneNode(true));
      var wert = altKopf.querySelector("b").cloneNode(true);
      var zeit = wert.dataset.fruehererWert || vorher;
      wert.dataset.fruehererWert = zeit;
      wert.querySelector(".messdatum")?.remove();
      var stand = document.createElement("span");
      stand.className = "messdatum";
      stand.textContent = "Zuletzt gelesen " + zeit + " · " + ursache;
      wert.append(stand);
      neuKopf.querySelector("b")?.replaceWith(wert);
    }
    // Nur bei einer Lücke nachschlagen. Pro Tabelle einmal indizieren,
    // bei gleichen Namen wie bisher den ersten Treffer nehmen.
    for (var tafel of neu.querySelectorAll(".zaehlwerk")) {
      var bereich = tafel.closest(".depotblick")?.id;
      var altTafel = ziel.querySelector((bereich ? "#" + CSS.escape(bereich) + " " : "") + ".zaehlwerk");
      var monat = tafel.querySelector(".monatskopf span")?.textContent;
      if (!monat || monat !== altTafel?.querySelector(".monatskopf span")?.textContent) { continue; }
      let zaehler;
      for (var fach of tafel.querySelectorAll("dt")) {
        var fachwert = fach.nextElementSibling;
        if (fachwert?.textContent !== "OFFEN") { continue; }
        zaehler ??= schnappschuss(altTafel);
        var vorheriges = zaehler.get(fach.textContent);
        if (vorheriges?.querySelector("[data-walzen]")) {
          var kopie = vorheriges.cloneNode(true);
          if (!kopie.dataset.fruehererWert) {
            kopie.dataset.fruehererWert = vorher;
            // Ein fachlicher Stand und die Lesezeit teilen sich ein Datumsfeld.
            var zeittext = kopie.querySelector(".messdatum");
            if (!zeittext) {
              zeittext = document.createElement("span");
              zeittext.className = "messdatum";
              kopie.append(zeittext);
            }
            zeittext.append((zeittext.textContent ? " · Gelesen " : "Zuletzt gelesen ") + vorher);
          }
          fachwert.replaceWith(kopie);
        }
      }
    }
    for (var art of ["papier","echt"]) {
      var klasse = ".lage-" + art + "[href^='/" + art + "/depot'] strong";
      var betrag = neu.querySelector(klasse);
      if (betrag?.textContent.trim() !== "–") { historisch(ziel.querySelector(klasse), betrag); }
      var selector = "#blick-" + art + " .depotwerte";
      var bisher = ziel.querySelector(selector);
      var jetzt = neu.querySelector(selector);
      if (bisher && jetzt) {
        let depotwerte;
        for (var zeile of jetzt.querySelectorAll("dt")) {
          var feld = zeile.nextElementSibling;
          if (!feld || !/^(OFFEN|–)$/.test(feld.textContent.trim())) { continue; }
          depotwerte ??= schnappschuss(bisher);
          historisch(depotwerte.get(zeile.textContent), feld);
        }
      }
    }
  }
  function teilErneuern(ziel, html, vergleichen) {
    var vorlage = document.createElement("template");
    vorlage.innerHTML = html;
    messwerteBehalten(ziel, vorlage.content);
    if (!ziel.firstChild) { ziel.appendChild(vorlage.content); return; }
    // Bei einer Leselücke dürfen ausfallende Aufgaben den nächsten Knopf
    // nicht nach oben ziehen. Nur die Höhe übernehmen, nie alte Aktionen.
    var luecke = (ziel.dataset?.teil === "/teil/aufgabenliste" || ziel.dataset?.teil === "/teil/aufgaben" ||
      ziel.dataset?.teil === "/teil/gemeinsam") && vorlage.content.querySelector?.(".aufgabenbefund .offen");
    var alt = luecke && ziel.querySelector(".aufgabenbefund");
    var hoehe = alt?.parentElement?.getBoundingClientRect().height;
    if (ziel.dataset?.teil === "/teil/aufgabenliste" && ziel.style?.minBlockSize) {
      ziel.style.removeProperty("min-block-size");
    }
    angleichen(ziel, vorlage.content, vergleichen);
    if (hoehe) {
      var befund = ziel.querySelector(".aufgabenbefund");
      if (befund) {
        befund.parentElement.style.minBlockSize = hoehe + "px";
      }
    }
  }
  function lesemarke(band, bis) {
    if (!band) { return; }
    var meldung = band.querySelector("output");
    var key = "chronik/" + band.dataset.streifen;
    try {
      var marke = gesehen.stand(key);
      if (bis && Number.isSafeInteger(bis) && bis <= Number(band.dataset.bis)) {
        marke = gesehen.stand(key, bis);
      }
      var kante = false;
      band.querySelectorAll("li[data-nr]").forEach(function (z) {
        var alt = Number(z.dataset.nr) <= marke;
        z.classList.toggle("abgerissen", alt && !kante);
        z.classList.toggle("gelesen", alt);
        if (alt) { kante = true; }
      });
      meldung.textContent = marke ? "Auf diesem Gerät bis #" + marke + " gelesen" : "Noch keine Lesemarke";
    } catch (_) { meldung.textContent = "Lesemarke nicht verfügbar. Dein Browser blockiert die Speicherung."; }
  }
  document.addEventListener("click", async function (ev) {
    var knopf = ev.target.closest?.("[data-gelesen], [data-frueher]");
    if (!knopf) { return; }
    var band = knopf.closest("[data-streifen]");
    if (!band || !band.isConnected) { return; }
    if (knopf.dataset.gelesen) { lesemarke(band, Number(knopf.dataset.gelesen)); return; }
    var g = generation;
    knopf.disabled = true;
    try {
      var alt = await lade(band.closest("[data-teil]").dataset.teil + "&bis=" + knopf.dataset.frueher);
      if (g !== generation || (start && kennung(alt) !== start) || !band.isConnected) { return; }
      var probe = document.createElement("template");
      probe.innerHTML = alt;
      var vor = probe.content.querySelector("[data-streifen]");
      if (!vor || vor.dataset.streifen !== band.dataset.streifen || vor.dataset.bis !== knopf.dataset.frueher) {
        throw new Error("Anderer Stand");
      }
      band.querySelector("ol").append(...vor.querySelectorAll("li"));
      var weiter = vor.querySelector("[data-frueher]");
      if (weiter) { knopf.dataset.frueher = weiter.dataset.frueher; }
      else { knopf.remove(); }
      lesemarke(band);
    } catch (_) { band.querySelector("output").textContent = "Ältere Einträge konnten nicht gelesen werden."; }
    finally { knopf.disabled = false; }
  });
  window.addEventListener("storage", function (e) {
    if (e.key?.startsWith("depot.gesehen/")) { gesehen.pruefen(document); }
    if (e.key?.startsWith("chronik/")) { lesemarke(document.querySelector("[data-streifen]")); }
  });
  // Die drei Bereichszähler bleiben für ältere Dienste und nicht separat
  // gezählte Teile gültig. Teilversionen nie als ungenaue JS-Zahlen lesen.
  var letzteTabelle, letzteTeile;
  function teilversionen(text) {
    if (!text) { return null; }
    if (text === letzteTabelle) { return letzteTeile; }
    var tabelle = new Map();
    for (var paar of text.split(",")) {
      var m = /^([a-z-]+(?:[?]profil=[a-z]+)?):([0-9]+)$/.exec(paar);
      if (!m || tabelle.has(m[1])) { return null; }
      tabelle.set(m[1], "t" + m[2]);
    }
    letzteTabelle = text;
    letzteTeile = tabelle;
    return tabelle;
  }
  var meta = mitTakt && document.querySelector('meta[name="erststand"]');
  var erststand = meta?.content?.split("-");
  var ersteTeile = teilversionen(meta?.dataset?.teilversionen);
  var sammlung = null;
  function sammle(url, hash) {
    // Das Gegenstück im Dienst nimmt höchstens zwölf verschiedene Felder an.
    if (!sammlung || (sammlung.felder.size >= 12 && !sammlung.felder.has(url))) {
      var felder = new Map();
      sammlung = {felder:felder, antwort:Promise.resolve().then(async function () {
        if (sammlung?.felder === felder) { sammlung = null; }
        var kopf = Array.from(felder, function (p) { return p.join(":"); }).join(",");
        return JSON.parse(await lade("/teil/staende", kopf));
      })};
    }
    sammlung.felder.set(url, hash);
    return sammlung.antwort;
  }
  // Öffnen ist kein Verbindungswechsel. Vor dem ersten Stand oder bei einem
  // anstehenden Ereignis liest der reguläre Takt die sichtbaren Felder mit.
  var klappenStand = null, klappenFelder = [];
  function klappenTakt(fach) {
    if (!klappenStand || pausiert || neuladen || verbindungUnsicher || naechster !== null) { return; }
    for (var feld of klappenFelder) {
      if (!fach || feld.fach === fach) { feld.hole(klappenStand); }
    }
  }
  var teile = Array.from(document.querySelectorAll("[data-teil]")).map(function (ziel) {
    var url = ziel.getAttribute("data-teil");
    var depot = url.startsWith("/teil/depot?");
    var papierpruefungen = url === "/teil/papierpruefungen";
    var statuspanel = url.split("?")[0] === "/teil/statuspanel";
    var fach = mitTakt && ziel.closest?.("[data-lesefach]");
    var liste = url === "/teil/aufgabenliste";
    var aufgaben = url === "/teil/aufgaben";
    var echtstand = url === "/teil/echtstand" || url === "/teil/echt-gateway";
    var abrufNr = 0;
    var uebersicht = url === "/teil/gemeinsam";
    var front = url === "/teil/front";
    var instrument = url.startsWith("/teil/instrumente?");
    var lage = url.startsWith("/teil/lage?");
    var aufgabenteil = front || uebersicht || liste || aufgaben;
    var messfeld = instrument || lage || uebersicht || depot;
    function instrumentGesperrt(t) {
      return instrument && t.includes("<!--INSTRUMENT-NACHLESEN-->");
    }
    function lesepause() {
      if (ziel.dataset.lesepause === undefined) {
        ziel.dataset.lesepause = "";
        if (uebersicht) { aufgabenGeaendert(); }
      }
      letzteVersion = null;
      wertStand = undefined;
    }
    function bestaetigt() {
      if (!messfeld || !ziel.dataset) { return; }
      if (ziel.dataset.lesepause !== undefined) { delete ziel.dataset.lesepause; if (uebersicht) { aufgabenGeaendert(); } }
      var zeit = zeitmarke();
      if (ziel.dataset.ablesung !== zeit) { ziel.dataset.ablesung = zeit; }
    }
    // Beim Aufbau große Depotabschnitte nur einmal in HTML umwandeln.
    var zuletzt = mitTakt ? ziel.innerHTML : null;
    if (messfeld && (mitTakt ? zuletzt : ziel.innerHTML)?.trim()) {
      if ((depot && !ziel.querySelector("[data-depot-stand]")) || (mitTakt && instrumentGesperrt(zuletzt))) { lesepause(); }
      else { bestaetigt(); }
    }
    var gruppe = erststand && /^\/teil\/(gemeinsam|kreislauf|live|kopf|update-hinweis|quellen|ibkr-depot|neuroschlopf-lokal|neuroschlopf-aktivitaet|sicherung|journal|instrumente|statuspanel|klappe)(\?|$)/.test(url);
    var abdruck = ziel.dataset?.abdruck || "";
    // Das Papierdepot hat eine eigene Version. Bereits der erste Takt muss
    // sie mit dem tatsächlich dargestellten Stand vergleichen.
    var bereit = erststand && !depot && !fach && ziel.dataset?.lesepause === undefined && (!(statuspanel || url === "/teil/klappe") || kennung(zuletzt))
      && (!front || haltstand(zuletzt)) && (!liste || zuletzt.includes('id="aufgaben-alle"'));
    var name = url.startsWith("/teil/kreislauf?") ? "gemeinsam" : lage ? "lage" : url.slice("/teil/".length);
    var index = statuspanel && url.endsWith("=papier") ? 1 : statuspanel && url.endsWith("=echt") ? 2 : 3;
    var letzteVersion = bereit ? "0/0/0/0/" + (ersteTeile?.get(name) || erststand[index - 1]) : null;
    var wertStand, wertGeneration;
    function belegt(nummer) {
      wertStand = nummer;
      wertGeneration = generation;
    }
    function nummer(v) {
      if (depot && v?.depot) { return "t" + v.depot; }
      return v?.teile?.get(name);
    }
    var klappenFeld = mitTakt && (fach || statuspanel || url === "/teil/klappe");
    var laufend = null;
    if (klappenFeld) { klappenFelder.push({fach, hole}); }
    return hole;
    function hole(v) {
      if (fach && (!mehr?.open || !fach.open)) { return true; }
      if (mitTakt && (statuspanel || url === "/teil/klappe") && !mehr?.open) { return true; }
      var folge = standFolge;
      var probe = generation + "/" + folge + "/" + leseprobe + "/" + (aufgabenteil ? aufgabenProbe : 0) + "/";
      var version = v ? probe + (v.teile?.get(name) || v[index]) : null;
      if (depot && v) {
        if (!v.depot) { lesepause(); return true; }
        version += "/" + v.depot;
      }
      var suche = suchauftrag?.ziel === ziel ? suchauftrag : null;
      if (!suche && version && letzteVersion === version) { belegt(nummer(v)); return true; }
      // Treffen Öffnung und Takt zusammen, teilen sie sich denselben Abruf.
      if (laufend && laufend.version === version) { return laufend.abruf; }
      // Nach einer Pause, einer Gegenprobe oder einem gemischten Aufgabenstand
      // braucht der Browser wieder die vollständige Ausgabe.
      var neuLesen = v?.teile && (!letzteVersion?.startsWith(probe) || suche);
      var abruf = aktualisieren(hole, v, folge, version, suche, neuLesen ? "" : abdruck);
      if (klappenFeld) { laufend = {version, abruf}; }
      return abruf;
    }
    async function aktualisieren(hole, v, folge, version, suche, vorher) {
      var g = generation;
      var fehler = false;
      try {
        if (suche?.sendet) { return true; }
        var abfrage = url;
        if (depot) {
          var stand = ziel.querySelector("[data-depot-stand]");
          if (stand && v?.depot && stand.dataset.depotStand === v.depot) { letzteVersion = version; belegt(nummer(v)); bestaetigt(); return true; }
          if (stand) { abfrage += "&stand=" + encodeURIComponent(stand.dataset.depotStand); }
        }
        var gegenprobe = front && haltLeseprobe;
        if (gegenprobe) { gegenprobe.wartet = true; }
        var nr = ++abrufNr;
        var daten;
        if ((gruppe || (erststand && lage)) && v) {
          daten = (await sammle(url, vorher))[url];
          if (!daten && vorher) {
            if (g === generation && folge === standFolge && nr === abrufNr) { letzteVersion = version; belegt(nummer(v)); bestaetigt(); }
            return true;
          }
        }
        var t = daten ? daten[1] : await lade(abfrage);
        // Ein vor dem Klick gestarteter Abruf darf die gesperrten Knöpfe nicht ersetzen.
        if (suchauftrag?.ziel === ziel && suche !== suchauftrag) { return true; }
        if ((klappenFeld || echtstand || aufgaben || url === "/teil/update") && nr !== abrufNr) { return true; }
        if (g !== generation || pausiert || neuladen) { return; }
        // Bei belegtem Journal kann die Antwort leer sein. Nur die angeforderte
        // Version bestätigt die Ablesung, sonst beim nächsten Takt nachlesen.
        if (depot && v) {
          var marken = t.match(/data-depot-stand="[^"]*"/g);
          if (marken?.length !== 1 || marken[0] !== 'data-depot-stand="' + v.depot + '"') {
            throw new Error("Depotstand nicht bestätigt");
          }
        }
        // Eine inzwischen bestätigte Betätigung löst einen neuen Abruf aus.
        if ((front || klappenFeld) && folge !== standFolge) { return true; }
        if (liste) {
          if (!t.includes('id="aufgaben-alle"')) { throw new Error("Aufgaben nicht lesbar"); }
          if (ziel.hidden) { ziel.hidden = false; aufgabenGeaendert(); }
        }
        var neu = kennung(t);
        if (suche && (!neu || neu !== start || !t.includes(aufgaben ? 'data-aufgabenbild="' : 'class="updatefelder"'))) {
          throw new Error("Suchstand nicht bestätigt");
        }
        if (mitTakt && (aufgaben || echtstand || uebersicht || statuspanel || front) && !neu) { throw new Error("Unbestätigter Anzeigestand"); }
        // Der zentrale Verbindungstest wartet auf die Bestätigung und lädt genau einmal neu.
        if (start && neu && neu !== start) {
          // Ein direkt geöffneter Teil läuft auch außerhalb der gemeinsamen Taktprüfung.
          if (klappenFeld) { unsicher(true); }
          return false;
        }
        // Eine vorübergehende Sperre ist kein bestätigter Leerstand.
        if (mitTakt && neu && instrumentGesperrt(t)) { lesepause(); return true; }
        if (mitTakt && ((uebersicht && !t.includes('class="uebersicht"')) ||
            (instrument && (!neu || !t.includes('class="vumeter"') ||
             (!t.includes('class="zaehlwerk"') && ziel.querySelector(".zaehlwerk")))) ||
            (lage && !t.includes('class="lage-papier"')))) {
          throw new Error("Unvollständige Messung");
        }
        var halt = front && mitTakt && haltstand(t);
        if (front && mitTakt && !halt) { throw new Error("Haltstand fehlt"); }
        // Selbst bei gleichem Ergebnis muss das lokal gesperrte Formular erneuert werden.
        if ((!depot || t) && (suche || t !== zuletzt)) {
          var fokus = document.activeElement;
          if (aufgaben && ((fokus && ziel.contains(fokus) && fokus.matches("input, select, textarea, button"))
              || Array.from(ziel.querySelectorAll("form[data-aenderungen]")).some(istGeaendert))) { return true; }
          var geldbewegung = papierpruefungen && ziel.querySelector("form#geldbewegung");
          if (geldbewegung && (geldbewegung.contains(fokus) || istGeaendert(geldbewegung))) { return true; }
          var fokusImTeil = (front || echtstand || liste || uebersicht || fokus?.id === "updatesuche" || url.startsWith("/teil/instrumente") || papierpruefungen
            || url === "/teil/quellen" || url === "/teil/live" || statuspanel || fach) && fokus && ziel.contains(fokus);
          var fokusId = fokusImTeil ? fokus.id : "";
          var gatewayFokus = url === "/teil/echt-gateway" && fokusImTeil
            ? Array.from(ziel.querySelectorAll("summary,button")).indexOf(fokus) : -1;
          var klappengruppe = statuspanel && fokusImTeil && fokus.closest(".statusklappe")
            ? fokus.closest(".statuspanel-gruppe") : null;
          var haltlampe = klappengruppe && klappengruppe.querySelector(".statuslampe[id]");
          var protokolle = new Map();
          ziel.querySelectorAll("details[id]").forEach(function (d) {
            var pre = d.open && d.querySelector("pre.konsole");
            protokolle.set(d.id, {
              offen: d.open,
              geoeffnet: d.dataset.konsoleGeoeffnet,
              position: pre && d.open ? {
                unten: pre.scrollHeight - pre.scrollTop - pre.clientHeight < 20,
                scrollTop: pre.scrollTop
              } : null
            });
          });
          teilErneuern(ziel, t, wertGeneration === generation && wertFolgt(wertStand, nummer(v)));
          if (url === "/teil/klappe" || url === "/teil/sicherung") { zeitfelderEinlesen(); }
          if (suche) { suchauftrag = null; }
          if (url === "/teil/update") { auftragZeigen(); }
          nachMessen?.(url);
          if (aufgabenteil || lage) { aufgabenGeaendert(); }
          if (fach) { lesemarke(ziel.querySelector("[data-streifen]")); }
          if (front) { meldetafel(0); }
          if (front || url.split("?")[0] === "/teil/kopf" || url === "/teil/klappe") { kopfVormerken(); }
          zuletzt = t;
          var klappen = ziel.querySelectorAll("details[id]");
          klappen.forEach(function (d) {
            var vorher = protokolle.get(d.id);
            if (vorher && d.open !== vorher.offen) { d.open = vorher.offen; }
            if (!d.dataset.konsoleGeoeffnet && (d.open || (vorher && vorher.geoeffnet))) { d.dataset.konsoleGeoeffnet = "ja"; }
          });
          if (klappen.length || ziel.querySelector("summary[data-fach]")) { gesehen.pruefen(ziel); }
          konsolenSetzen(klappen, protokolle);
          if ((fokusId || haltlampe || gatewayFokus >= 0) && document.activeElement === document.body) {
            var ersatz = fokusId ? document.getElementById(fokusId) : null;
            if (gatewayFokus >= 0) {
              ersatz = ziel.querySelectorAll("summary,button")[gatewayFokus];
              if (!ersatz || ersatz.matches(":disabled")) { ersatz = ziel.querySelector("summary"); }
            }
            if ((liste || uebersicht) && !ersatz) { ersatz = document.getElementById("aufgaben-alle"); }
            if (front && (!ersatz || ersatz.hidden)) { ersatz = ziel.querySelector(".otterlampe a:not([hidden])"); }
            if (haltlampe && (!ersatz || !ersatz.getClientRects().length)) {
              var neueLampe = document.getElementById(haltlampe.id);
              ersatz = neueLampe && neueLampe.querySelector("summary");
            }
            if (ersatz && ziel.contains(ersatz) && !ersatz.matches(":disabled, [aria-disabled='true']") && ersatz.getClientRects().length) {
              ersatz.focus({preventScroll:true});
            }
          }
        }
        // Auch bei unverändertem HTML kann inzwischen der Taster betätigt worden sein.
        if (gegenprobe && gegenprobe === haltLeseprobe) {
          if (halt === "gesetzt") { gegenprobe.wartet = false; haltBestaetigen(gegenprobe); }
          else { haltLeseprobe = null; }
        }
        if (halt) { zeigeHalt(halt); }
        bestaetigt();
        abdruck = daten ? daten[0] : "";
        letzteVersion = version;
        belegt(nummer(v));
        return true;
      } catch (ursache) {
        if (ursache === teilwechsel) { return teilwechsel; }
        if ((klappenFeld || echtstand) && nr !== abrufNr) { return true; }
        if ((front || klappenFeld) && folge !== standFolge) { return true; }
        fehler = true;
        if (liste && g === generation) { ziel.hidden = true; letzteVersion = null; aufgabenGeaendert(); }
        if (messfeld && g === generation && folge === standFolge && ziel.dataset) {
          lesepause();
          // Reine Messfelder entwerten keine unabhängig geprüfte Not-Halt-Anzeige.
          if ((instrument || lage || uebersicht) && !andererStart && ziel.dataset.ablesung) { return true; }
        }
        return !aufgaben && !echtstand && !uebersicht && !statuspanel && !url.startsWith("/teil/front") && !url.startsWith("/teil/instrumente");
      }
      finally {
        if (klappenFeld && nr === abrufNr) { laufend = null; }
        if (!mitTakt && g === generation) { planeAbruf(hole, fehler || aufgaben ? 5000 : 2000); }
      }
    }
  });
  function konsolenSetzen(klappen, protokolle) {
    var schreiben = [];
    klappen.forEach(function (d) {
      var vorher = protokolle?.get(d.id);
      var setzen = konsolePosition(d, vorher && vorher.position);
      if (setzen) { schreiben.push(setzen); }
    });
    schreiben.forEach(function (setzen) { setzen(); });
  }
  if (typeof IntersectionObserver !== "undefined" && mitTakt) {
    var pilz = document.querySelector("#not-halt");
    if (pilz) {
      // Unter dem Taster kann noch Text sichtbar sein, wenn der Taster selbst schon fehlt.
      // Die Grenze direkt vor der Schalttafel bleibt beim Umsetzen des Tasters am selben Ort.
      var oberkante = document.getElementById("update-hinweis") || pilz;
      new IntersectionObserver(function (eintraege) {
        var eintrag=eintraege[eintraege.length-1];
        pilz.classList.toggle("abgesetzt", !eintrag.isIntersecting && eintrag.boundingClientRect.bottom < 0);
        zentrale?.platz();
      }).observe(oberkante);
    }
  }
  var ersterDialog = document.querySelector(".gespraechsliste aside a[href]");
  if (ersterDialog?.setAttribute) {
    var markiert = null;
    function markiereGespraech() {
      var hash = window.location.hash;
      var link = /^#gespraech-[0-9]+$/.test(hash) &&
        document.querySelector('.gespraechsliste aside a[href="' + hash + '"]');
      var aktiv = link || ersterDialog;
      if (aktiv === markiert) { return; }
      markiert?.removeAttribute("aria-current");
      aktiv.setAttribute("aria-current", "location");
      markiert = aktiv;
    }
    window.addEventListener("hashchange", markiereGespraech);
    markiereGespraech();
  }
  var mehr = mitTakt && document.querySelector("details#mehr");
  if (mehr && mehr.tagName === "DETAILS") {
    // Der Dienst braucht vor dem Seitenaufbau nur die Stellung, keine Kontodaten.
    function klappeMerken(auf) {
      try {
        document.cookie = "depotschlopf_mehr=auf; Path=/; SameSite=Strict; Max-Age=" + (auf ? 31536000 : 0);
      } catch (_) {}
    }
    // Die alte Einstellung gilt ab dem nächsten Seitenaufruf. Auch bei gesperrten
    // Cookies oder einem Standwechsel niemals eine leere Klappe nachträglich öffnen.
    try {
      if (localStorage.getItem("bedienklappe") === "auf" && !mehr.open) { klappeMerken(true); }
    } catch (_) {}
    // Auch ein schon im HTML gesetztes open kann ein toggle auslösen.
    // Der Erststand braucht dann keine zweite Abrufrunde.
    var mehrZuletzt = mehr.open;
    mehr.addEventListener("toggle", function () {
      if (mehr.open === mehrZuletzt) { return; }
      mehrZuletzt = mehr.open;
      try { localStorage.setItem("bedienklappe", mehr.open ? "auf" : "zu"); } catch (_) {}
      klappeMerken(mehr.open);
      if (typeof IntersectionObserver === "undefined") { zeitfelderEinlesen(); }
      if (mehr.open) { klappenTakt(); }
    });
    mehr.querySelectorAll("[data-lesefach]").forEach(function (fach) {
      fach.addEventListener("toggle", function () {
        if (fach.open && mehr.open) { klappenTakt(fach); }
      });
    });
  }
  // Nur ausdrückliche Navigation markieren. Ein Live-Takt darf den Blick nicht zurückholen.
  var warteZiel = null;
  ["wheel","pointerdown","touchstart","keydown","pagehide"].forEach(art => {
    window.addEventListener(art, () => clearTimeout(warteZiel), {capture:true, passive:true});
  });
  function aufklappen(wechsel, nachladen) {
    var id = window.location.hash?.slice(1);
    if (!id) { return; }
    try { id = decodeURIComponent(id); } catch (_) {}
    var ziel = document.getElementById(id);
    if (!ziel?.scrollIntoView || ziel.matches?.("input[type=hidden],script,style")) {
      if (!nachladen && window.HTMLElement) {
        clearTimeout(warteZiel);
        warteZiel = setTimeout(function () {
          if (aufklappen(wechsel,true)) { return; }
          var info = document.createElement("div");
          info.className = "sprungfehler";
          info.setAttribute("role","status");
          info.textContent = "Ziel nicht gefunden";
          document.body.append(info);
          setTimeout(() => info.remove(), 3000);
        }, 1500);
      }
      return;
    }
    for (var el = ziel; el; el = el.parentElement) { if (el.tagName === "DETAILS") { el.open = true; } }
    if (id === "bereichshalt") { document.querySelector("#einzelhalt")?.setAttribute("open",""); }
    var kopf = document.querySelector(".live-kopf") || document.getElementById("betriebsleiste");
    var oben = 0;
    if (kopf && !kopf.contains?.(ziel) && getComputedStyle(kopf).position === "sticky") {
      oben = Math.ceil(kopf.getBoundingClientRect().height + 8);
      ziel.style.scrollMarginTop = oben + "px";
    } else { ziel.style?.removeProperty("scroll-margin-top"); }
    var r = ziel.getBoundingClientRect?.();
    var unten = r && (document.querySelector("#not-halt.abgesetzt")?.getBoundingClientRect().top || innerHeight);
    var sichtbar = r && r.top >= oben && r.bottom <= unten && r.left >= 0 && r.right <= innerWidth;
    var gruppe = ziel.closest?.(".aufgabengruppe");
    if (sichtbar && gruppe) {
      var ausschnitt = gruppe.getBoundingClientRect();
      sichtbar = r.top >= ausschnitt.top && r.bottom <= ausschnitt.bottom;
    }
    var weg = r ? Math.abs(r.top + r.height / 2 - (oben + unten) / 2) : 0;
    if (id === "update" && updateTitel && r) {
      // Der Verlauf kann wachsen. Die Bedienung bleibt an der Oberkante.
      if (Math.abs(r.top - oben) > 1) { ziel.scrollIntoView({block:"start", inline:"nearest"}); }
    } else if (!sichtbar) {
      ziel.scrollIntoView({block:r && r.height < unten-oben ? "center" : "start", inline:"nearest"});
    }
    if (r && !ziel.closest(schutz) && !ziel.querySelector("#not-halt")) {
      if (ziel.tabIndex < 0 && !ziel.hasAttribute("tabindex")) { ziel.tabIndex = -1; }
      ziel.focus({preventScroll:true});
      if (!nachladen || !ziel.hasAttribute("data-ziel")) {
        leuchten(ziel, wechsel ? 6000 : sichtbar ? 2000 : Math.min(6000,3000+weg),
          location.pathname.startsWith("/aufgaben") || ziel.closest(".aufgabenliste,[data-signal=frage]"));
      }
    }
    return true;
  }
  function navigation(wechsel) {
    lichtAus();
    clearTimeout(warteZiel);
    aufklappen(wechsel,false);
  }
  window.addEventListener("hashchange", () => navigation(false));
  if (window.HTMLElement) {
    document.addEventListener("click", function (e) {
      var link = e.target.closest("a[href]");
      if (!link || e.defaultPrevented || e.button || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey ||
          link.target || link.hasAttribute("download") || link.origin !== location.origin) { return; }
      if (link.pathname === location.pathname && link.search === location.search && link.hash) {
        // Nur ein echter Ankersprung setzt :target für den sichtbaren Gesprächsfaden.
        if (link.href !== location.href && link.closest(".gespraechsliste")) { return; }
        e.preventDefault();
        var alt = location.href;
        if (link.href !== alt) {
          history.pushState(history.state,"",link.href);
          window.dispatchEvent(new HashChangeEvent("hashchange",{oldURL:alt,newURL:location.href}));
        } else { navigation(false); }
      } else if (!link.hash) {
        try { sessionStorage.setItem("sprungseite","ja"); } catch (_) {}
      }
    });
    document.addEventListener("toggle", function (e) {
      if (e.target.open && e.target.matches("dialog,details") && e.target.contains(document.activeElement)
          && !document.querySelector("[data-ziel]")) { leuchten(e.target,2000,false); }
    },true);
    try {
      var seite = sessionStorage.getItem("sprungseite");
      sessionStorage.removeItem("sprungseite");
      if (!location.hash && seite === "ja") {
        // Das Markenlogo im Kopf kann selbst ein h1 sein.
        var anfang = document.querySelector("main > h1, #teil h1, #teil h2") || document.getElementById("teil");
        if (anfang) {
          var lage = anfang.getBoundingClientRect();
          if (lage.top < 0 || lage.top >= innerHeight || (lage.height <= innerHeight && lage.bottom > innerHeight)) {
            anfang.scrollIntoView({block:"start"});
          }
          anfang.tabIndex = -1;
          anfang.focus({preventScroll:true});
          leuchten(anfang,6000,location.pathname.startsWith("/aufgaben"));
        }
      }
    } catch (_) {}
  }
  // Erst nach dem nativen Ankersprung messen. Bei eigener Bedienung nie nachziehen.
  function bisZurBedienung() {
    var sprung = new AbortController();
    ["wheel", "pointerdown", "touchstart", "keydown", "hashchange", "pagehide"].forEach(function (art) {
      window.addEventListener(art, () => sprung.abort(), {capture:true, passive:true, signal:sprung.signal});
    });
    return sprung;
  }
  var bestaetigung = window.HTMLElement &&
    document.querySelector('form[action="/ausfuehren"] input[name="art"][value="update"]');
  var updateZurueck = updateTitel && window.location.hash === "#update" && Number.isFinite(history.state?.updateOben);
  if (updateZurueck || (bestaetigung && !window.location.hash)) {
    var einstieg = bisZurBedienung();
    if (updateZurueck) {
      var {updateOben, ...rest} = history.state;
      history.replaceState(rest, "");
    }
    window.addEventListener("pageshow", function () {
      if (updateZurueck) {
        einstieg.abort();
        window.scrollBy(0, updateTitel.parentElement.getBoundingClientRect().top - updateOben);
        return;
      }
      var zeile = bestaetigung.form.querySelector(".aktionszeile");
      if (!zeile) { einstieg.abort(); return; }
      function zeigen() {
        if (zeile.getBoundingClientRect().bottom > innerHeight) {
          zeile.scrollIntoView({block:"nearest", inline:"nearest"});
        }
      }
      zeigen();
      // Auch ein verspäteter Verbindungshinweis darf die Bestätigung nicht verdrängen.
      if (window.ResizeObserver) {
        var beobachter = new ResizeObserver(zeigen);
        beobachter.observe(document.body);
        einstieg.signal.addEventListener("abort", () => beobachter.disconnect());
      }
    }, {once:true,signal:einstieg.signal});
  } else if (aufklappen(true,false) && mitTakt) {
    var sprung = bisZurBedienung();
    sprung.signal.addEventListener("abort", () => { budgetNachStart = null; });
    budgetNachStart = function () { sprung.abort(); aufklappen(true,true); };
  }
  // Nur feste Namen und Messwerte. Keine Texte, Konten, URLs oder freien DOM-Kennungen.
  function zappelSchreiber() {
    var key = "depot-layout-1";
    var bereiche = [".kopfrahmen",".lagezeile",".uebersicht",".frontwerte",".instrumente",
      "#betriebsleiste","#teil","#update-hinweis",".aufgabenliste","#not-halt"];
    var teileNamen = ["front","lage","instrumente","kopf","gemeinsam","update-hinweis","live",
      "aufgabenliste","aufgaben","echt-gateway","echtstand","depot","statuspanel","klappe",
      "kreislauf","update","sicherung","papierpruefungen","quellen","sonstige"];
    var vorher = new Map(), beobachtet = new Set();
    var lokal = true, daten = [], geplant = false, fach, liste, kopie;
    // Nur feste Kennungen. Weder Ziele noch Tastencodes oder Suchparameter aufzeichnen.
    var anlaesse = ["Eingabe","Scrollen","Aufklappen","Zuklappen","Bereichswechsel","Fenstergröße"];
    var seit = [], erneuert = [], neu = [], schreibtermin;
    function maske(zeiten, jetzt) {
      return zeiten.reduce((m,t,i) => jetzt-t <= 500 ? m | (1 << i) : m, 0);
    }
    function teilnummer(url) {
      var pfad = url?.split("?")[0];
      return teileNamen.findIndex(name => pfad === "/teil/"+name);
    }
    function aktuell(a) {
      return a[0] > Date.now()-86400000 && a[0] <= Date.now();
    }
    function lesen() {
      try {
        var alt = JSON.parse(localStorage.getItem(key) || "[]");
        if (lokal && Array.isArray(alt)) {
          daten = alt.slice(-80).filter(a => Array.isArray(a) && (a.length === 6 || a.length === 9) &&
            a.every(Number.isSafeInteger) && aktuell(a) && bereiche[a[1]]);
        }
      } catch (_) { lokal = false; }
    }
    function speichern() {
      try { localStorage.setItem(key,JSON.stringify(daten)); } catch (_) { lokal = false; }
    }
    function analyse() {
      var gruppen = [], anfang;
      for (var [zeit,n,t,y,h,b,kontext,teile,art] of daten.filter(aktuell)) {
        if (!gruppen.length || zeit < anfang || zeit-anfang > 1000) {
          anfang = zeit;
          gruppen.unshift([new Date(zeit).toLocaleTimeString("de-DE")+"."+String(zeit%1000).padStart(3,"0")]);
        }
        var hinweise = anlaesse.filter((_,i) => kontext & (1 << i));
        if (kontext === undefined) { hinweise.push("Altbestand"); }
        else if (!(kontext & 1)) { hinweise.unshift("⚠ ohne erkannte Eingabe"); }
        if (art & 1) { hinweise.push("Not-Halt wechselt die Position"); }
        if (art & 2) { hinweise.push("Browser: Unterelement"); }
        if (art & 4) { hinweise.push("Browser: Bereich"); }
        if (art & 8) { hinweise.push("Browser meldet Eingabe"); }
        if (teile) { hinweise.push("erneuert: "+teileNamen.filter((_,i) => teile & (1 << i)).join(", ")); }
        gruppen[0].push("+"+(zeit-anfang)+" ms · "+bereiche[n]+
          (teileNamen[t] ? " · "+teileNamen[t] : "")+" · Δy "+y+" · Δh "+h+" · "+b+" px · "+hinweise.join(" · "));
      }
      return gruppen.map(g => g.join("\n")).join("\n\n") || "Keine Verschiebung ab 4 px in den beobachteten Bereichen. Beim Not-Halt messen wir den Einbauplatz.";
    }
    function anzeigen() {
      if (!fach?.open) { return; }
      liste.textContent = (lokal ? "" : "Speicherung nur bis zum Seitenwechsel.\n") + analyse();
    }
    function einbauen() {
      var ort = document.getElementById("taetigkeit");
      if (!ort || ort.contains(fach || null)) { return; }
      if (!fach) {
        fach = document.createElement("details");
        fach.id = "zappel-schreiber";
        var titel = document.createElement("summary");
        titel.textContent = "Zappel-Schreiber · Verschiebungen ab 4 px";
        var text = document.createElement("p");
        text.textContent = "Die letzten 80 Messungen dieses Browsers innerhalb von 24 Stunden. Position (Δy), Höhe (Δh) und Fensterbreite in Pixeln. Gruppen bis 1 s. Ereignisse der letzten 500 ms sind Hinweise, keine Ursachenbelege.";
        liste = document.createElement("pre");
        var loeschen = document.createElement("button");
        loeschen.type = "button";
        loeschen.textContent = "Messungen löschen";
        loeschen.onclick = function () {
          neu = []; daten = []; speichern(); anzeigen(); meldung.textContent = "";
        };
        kopie = document.createElement("button");
        kopie.type = "button";
        kopie.textContent = "Zappel-Analyse kopieren";
        var meldung = document.createElement("span");
        meldung.setAttribute("role","status");
        kopie.onclick = async function () {
          abschliessen();
          lesen();
          try {
            await navigator.clipboard.writeText(text.textContent+"\n"+analyse());
            meldung.textContent = " Kopiert.";
          } catch (_) {
            anzeigen();
            window.getSelection()?.selectAllChildren(liste);
            meldung.textContent = " Bitte markierten Text manuell kopieren.";
          }
        };
        fach.append(titel,text,liste,loeschen,kopie,meldung);
        fach.addEventListener("toggle", function () { abschliessen(); lesen(); anzeigen(); });
      }
      ort.append(fach);
    }
    function notiere(el,n,y,h,art) {
      y = Math.round(y); h = Math.round(h);
      if (Math.max(Math.abs(y),Math.abs(h)) < 4 || document.hidden) { return; }
      var jetzt = performance.now();
      neu.push([Date.now(),n,teilnummer(el.closest("[data-teil]")?.dataset.teil),y,h,innerWidth,
        maske(seit,jetzt) | (art & 8 ? 1 : 0),maske(erneuert,jetzt),art]);
      // Schreibzugriffe bündeln, niemals die Gegenbewegung herausfiltern.
      if (neu.length > 80) { neu.shift(); }
      if (!schreibtermin) { schreibtermin = setTimeout(abschliessen,200); }
    }
    function abschliessen() {
      clearTimeout(schreibtermin);
      schreibtermin = null;
      if (!neu.length) { return; }
      lesen();
      daten = daten.concat(neu).filter(aktuell).sort((a,b) => a[0]-b[0]).slice(-80);
      neu = [];
      speichern();
      anzeigen();
    }
    function messen() {
      geplant = false;
      if (document.hidden) { return; }
      einbauen();
      var sichtbar = new Set();
      bereiche.forEach(function (name,n) {
        var el = document.querySelector(name);
        if (!el) { vorher.delete(n); return; }
        sichtbar.add(el);
        if (!beobachtet.has(el)) { groesse.observe(el); }
        var r = el.getBoundingClientRect();
        var pos = getComputedStyle(el).position;
        var y = pos === "fixed" || pos === "sticky" ? 0 : r.top + scrollY;
        var alt = vorher.get(n);
        var abgesetzt = name === "#not-halt" && el.matches(".abgesetzt, .banner:not([hidden]) ~ main #not-halt");
        if (alt) { notiere(el,n,y-alt.y,r.height-alt.h,alt.abgesetzt !== abgesetzt ? 1 : 0); }
        vorher.set(n,{y:y,h:r.height,abgesetzt:abgesetzt});
      });
      beobachtet.forEach(el => { if (!sichtbar.has(el)) { groesse.unobserve(el); } });
      beobachtet = sichtbar;
      nachZeichnen();
    }
    function plane() {
      if (!geplant && !document.hidden) { geplant = true; requestAnimationFrame(messen); }
    }
    var groesse = new ResizeObserver(plane);
    lesen();
    if (lokal) { speichern(); }
    messen();
    window.addEventListener("pagehide",abschliessen);
    document.addEventListener("visibilitychange",function () {
      if (document.hidden) { abschliessen(); } else { plane(); }
    });
    function merke(i) { seit[i] = performance.now(); }
    for (var typ of ["pointerdown","click","keydown","wheel","touchmove"]) {
      window.addEventListener(typ,function (e) {
        if (e.isTrusted) { merke(0); }
      },{capture:true,passive:true});
    }
    window.addEventListener("scroll",function () { merke(1); },{passive:true});
    document.addEventListener("toggle",function (e) {
      if (e.target.tagName === "DETAILS") { merke(e.target.open ? 2 : 3); }
    },true);
    window.addEventListener("hashchange",function () { merke(4); });
    window.addEventListener("resize",function () { merke(5); plane(); });
    window.addEventListener("storage",function (e) { if (e.key === key) { if (e.newValue === "[]" || !e.newValue) { neu = []; } lesen(); anzeigen(); } });
    if (window.PerformanceObserver?.supportedEntryTypes?.includes("layout-shift")) {
      new PerformanceObserver(function (liste) {
        if (document.hidden) { return; }
        liste.getEntries().forEach(function (eintrag) {
          for (var quelle of eintrag.sources || []) {
            var ort = quelle.node?.closest?.(bereiche.join(","));
            var n = ort ? bereiche.findIndex(name => ort.matches(name)) : -1;
            if (n >= 0) {
              var a = quelle.previousRect, b = quelle.currentRect;
              notiere(quelle.node,n,b.y-a.y,b.height-a.height,
                (ort === quelle.node ? 4 : 2) | (eintrag.hadRecentInput ? 8 : 0));
            }
          }
        });
      }).observe({type:"layout-shift"});
    }
    return function (url) {
      var i = teilnummer(url);
      erneuert[i < 0 ? teileNamen.length-1 : i] = performance.now();
      plane();
    };
  }
  var nachMessen = window.ResizeObserver && window.requestAnimationFrame ? zappelSchreiber() : null;
  function starte() {
    zeitfelderEinlesen();
    // Der Dienst schickt beim Anmelden sofort den aktuellen Takt. Bei einer
    // neuen Seite mit Erststand sparen wir so den vorgeschalteten Einzelabruf.
    // Nach einer Pause oder mitten im Update weiterhin direkt nachprüfen.
    if (erststand && start && generation === 0 && updateErwartetSeit === null && !auftragsfeld) {
      oeffneKanal();
    }
    // Die erste Nachricht oder ein Fehler löst die Prüfung sofort aus.
    // Bleibt die Verbindung stumm, übernimmt der normale Taktabruf.
    planeTakt(kanal ? 500 : 0);
    if (!mitTakt) { teile.forEach(function (f) { planeAbruf(f, 2000); }); }
  }
  function pause() {
    if (pausiert) { return; }
    unsicher(true);
    pausiert = true;
    klappenStand = null;
    schliesseKanal();
    laeuft = false;
    generation += 1;
    timer.forEach(function (id) { clearTimeout(id); });
    timer.clear();
    anfragen.forEach(function (a) { a.abort(); });
  }
  function fortsetzen() {
    if (!pausiert || document.hidden) { return; }
    pausiert = false;
    generation += 1;
    starte();
  }
  document.addEventListener("visibilitychange", function () {
    if (document.hidden) { pause(); } else { fortsetzen(); }
  });
  window.addEventListener("pagehide", pause);
  window.addEventListener("pageshow", function (e) {
    gehtWeg = false;
    document.querySelectorAll("button[data-gesendet]").forEach(function (b) {
      b.textContent = b.dataset.gesendet;
      delete b.dataset.gesendet;
      b.removeAttribute?.("aria-busy");
      if (b.form) { delete b.form.dataset.uebermittlung; }
      b.disabled = false;
    });
    formulare().forEach(zeige);
    if (e.persisted) { fortsetzen(); }
  });
  if (document.hidden) { pause(); } else { starte(); }
})();

// Die Referenzansicht zeigt den gemessenen Lauf des separaten Lernkerns.
(async function neuroLernlauf() {
  const bereich = document.querySelector("[data-messung]");
  if (!bereich?.dataset?.messung) { return; }
  const feld = (id) => document.getElementById(id);
  const zahl = (wert) => wert.toLocaleString("de-DE", { maximumSignificantDigits: 5 });
  const stand = feld("lernstand");
  stand.textContent = "Messwerte werden geladen …";
  try {
    const antwort = await fetch(bereich.dataset.messung);
    if (!antwort.ok) { throw new Error("Messwerte nicht lesbar"); }
    const lauf = await antwort.json();
    const netz = lauf.model;
    const training = lauf.train_report;
    const schichten = [netz.input_size, netz.hidden_width, netz.hidden_width, netz.output_size];
    const gewichte = schichten.slice(1).reduce((summe, anzahl, i) => summe + anzahl * schichten[i], 0);
    const bias = schichten.slice(1).reduce((summe, anzahl) => summe + anzahl, 0);
    feld("lernnetz").textContent = "Neuro2026 v" + lauf.version + " · " + schichten.join(" → ") +
      " Neuronen. Die beiden inneren Schichten verwenden SiLU, der Ausgang ist linear. Beim Training verändert das Netz " +
      (gewichte + bias) + " Parameter (" + gewichte + " Gewichte und " + bias + " Biaswerte).";
    zeichneLernnetz(feld("lernaufbau"), schichten);
    feld("lernplan").textContent = training.samples + " Trainingspaare · " + training.epochs +
      " Epochen · AdamW auf der CPU · Startwert " + lauf.seed + ".";
    feld("lernfehler").textContent = "Auf dem vollständigen Trainingssatz fiel der mittlere quadratische Fehler von " +
      zahl(training.initial_loss) + " auf " + zahl(training.final_loss) + ".";
    feld("lernvergleich").textContent = "Mittlere absolute Abweichung auf " + lauf.test_rows.length +
      " untrainierten Zwischenwerten: " + zahl(lauf.scores.mae) + ". Die einfache Regel „immer den Trainingsmittelwert " +
      zahl(lauf.baseline.value) + " vorhersagen“ erreichte " + zahl(lauf.baseline.scores.mae) + ".";
    feld("lernladen").textContent = "Nach Speichern und Laden änderte sich eine Vorhersage um höchstens " +
      zahl(lauf.reload.max_abs_difference) + " (Toleranz " + zahl(lauf.reload.tolerance) + ").";
    const auswahl = feld("lernpunkt");
    for (const fall of lauf.test_rows) {
      auswahl.add(new Option(fall.features.map(zahl).join(" × ")));
    }
    function zeigeVorhersage() {
      const fall = lauf.test_rows[auswahl.selectedIndex];
      feld("lernantwort").textContent = "Sollwert " + zahl(fall.target) + " · Vorhersage " + zahl(fall.prediction) +
        " · absoluter Fehler " + zahl(Math.abs(fall.target - fall.prediction)) + ".";
    }
    auswahl.addEventListener("change", zeigeVorhersage);
    zeigeVorhersage();
    zeichneLernkurve(feld("lernkurve"), training.metrics);
    bereich.hidden = false;
    stand.hidden = true;
  } catch (_) {
    stand.textContent = "Die Laufansicht konnte die Messwerte nicht anzeigen. Du kannst die Originalmesswerte oben öffnen.";
  }
})();

function svgElement(svg, name, merkmale, text) {
  const e = document.createElementNS("http://www.w3.org/2000/svg", name);
  for (const [schluessel, wert] of Object.entries(merkmale)) { e.setAttribute(schluessel, wert); }
  if (text !== undefined) { e.textContent = text; }
  svg.append(e);
}

function zeichneLernnetz(svg, groessen) {
  const gruppen = groessen.map((anzahl, schicht) => Array.from({length:anzahl}, (_, i) => ({
    x:45 + 130 * schicht, y:94 + (i - (anzahl - 1) / 2) * (schicht === 0 ? Math.min(55, 165 / Math.max(anzahl - 1, 1)) : Math.min(11, 165 / Math.max(anzahl - 1, 1)))
  })));
  const linien = [];
  for (let schicht = 1; schicht < gruppen.length; schicht++) {
    for (const von of gruppen[schicht - 1]) {
      for (const bis of gruppen[schicht]) { linien.push("M" + von.x + " " + von.y + "L" + bis.x + " " + bis.y); }
    }
  }
  svgElement(svg, "path", {d:linien.join(" "), fill:"none", stroke:"currentColor", opacity:0.13});
  const namen = ["Eingaben", "SiLU", "SiLU", "Ausgang"];
  gruppen.forEach((punkte, i) => {
    for (const punkt of punkte) {
      svgElement(svg, "circle", {cx:punkt.x, cy:punkt.y, r:4, fill:"var(--nav-akzent)"});
    }
    svgElement(svg, "text", {x:punkte[0].x, y:203, fill:"currentColor", "text-anchor":"middle", "font-size":13},
      namen[i] + " · " + punkte.length);
  });
}

(function depotLernlauf() {
  for (const netz of document.querySelectorAll("[data-netzschichten]")) {
    zeichneLernnetz(netz, JSON.parse(netz.dataset.netzschichten));
  }
  const bereich = document.querySelector("[data-depotmodell]");
  if (!bereich?.dataset?.depotmodell) { return; }
  const lauf = JSON.parse(bereich.dataset.depotmodell);
  const format = (n) => n.toLocaleString("de-DE", {maximumSignificantDigits: 4});
  bereich.querySelector("[data-trainingsfehler]").textContent = lauf.paare + " Trainingspaare · " +
    lauf.fehler.length + " Epochen · Fehler vor dem Training " + format(lauf.anfang) +
    " · danach " + format(lauf.ende);
  const kurve = bereich.querySelector("svg");
  const hoehe = Math.max(...lauf.fehler) || 1;
  const x = (i) => 68 + i / Math.max(lauf.fehler.length - 1, 1) * 500;
  const y = (fehler) => 175 - fehler / hoehe * 150;
  for (const wert of [0, hoehe / 2, hoehe]) {
    svgElement(kurve, "line", {x1:68, y1:y(wert), x2:568, y2:y(wert), stroke:"currentColor", opacity:0.25});
    svgElement(kurve, "text", {x:58, y:y(wert) + 4, "text-anchor":"end", fill:"currentColor", "font-size":13}, format(wert));
  }
  svgElement(kurve, "polyline", {points:lauf.fehler.map((wert, i) => x(i) + "," + y(wert)).join(" "),
    fill:"none", stroke:"var(--nav-akzent)", "stroke-width":2.5});
  svgElement(kurve, "circle", {cx:x(0), cy:y(lauf.fehler[0]), r:3, fill:"var(--nav-akzent)"});
  svgElement(kurve, "text", {x:68, y:196, "text-anchor":"middle", fill:"currentColor", "font-size":13}, "1");
  if (lauf.fehler.length > 1) {
    svgElement(kurve, "text", {x:568, y:196, "text-anchor":"middle", fill:"currentColor", "font-size":13}, lauf.fehler.length);
  }
  svgElement(kurve, "text", {x:318, y:196, "text-anchor":"middle", fill:"currentColor", "font-size":13}, "Epoche");
})();

function zeichneLernkurve(svg, epochen) {
  const werte = epochen.map((m) => Math.log10(m.mean_loss));
  const unten = Math.floor(Math.min(...werte));
  const oben = Math.ceil(Math.max(...werte));
  const y = (wert) => 175 - (wert - unten) / (oben - unten) * 155;
  const x = (i) => 68 + i / (epochen.length - 1) * 500;
  for (let stufe = unten; stufe <= oben; stufe++) {
    svgElement(svg, "line", {x1:68, y1:y(stufe), x2:568, y2:y(stufe), stroke:"currentColor", opacity:"0.25"});
    svgElement(svg, "text", {x:58, y:y(stufe) + 4, "text-anchor":"end", fill:"currentColor", "font-size":13},
      (10 ** stufe).toLocaleString("de-DE", { maximumSignificantDigits: 2 }));
  }
  svgElement(svg, "polyline", {points:werte.map((wert, i) => x(i) + "," + y(wert)).join(" "),
    fill:"none", stroke:"var(--nav-akzent)", "stroke-width":2.5});
  for (const i of [0, Math.floor(epochen.length / 2) - 1, epochen.length - 1]) {
    svgElement(svg, "text", {x:x(i), y:196, "text-anchor":"middle", fill:"currentColor", "font-size":13}, epochen[i].epoch);
  }
  svgElement(svg, "text", {x:425, y:196, fill:"currentColor", "font-size":13}, "Epoche");
}

const windowsHello = (function () {
  function hexZuBytes(wert, maxBytes) {
    if (typeof wert !== "string" || wert.length % 2 !== 0 || wert.length > maxBytes * 2 || !/^[0-9a-f]+$/.test(wert)) {
      throw new Error("Ungültige Windows-Hello-Anfrage");
    }
    return Uint8Array.from(wert.match(/../g), paar => Number.parseInt(paar, 16));
  }

  function bytesZuHex(wert) {
    return Array.from(new Uint8Array(wert), byte => byte.toString(16).padStart(2, "0")).join("");
  }

  function verfuegbar() {
    return window.isSecureContext && window.location.origin === "http://localhost:47410" &&
      window.PublicKeyCredential && navigator.credentials;
  }

  async function senden(pfad, token, felder) {
    const antwort = await fetch(pfad, {
      method: "POST",
      mode: "same-origin",
      credentials: "omit",
      redirect: "error",
      body: new URLSearchParams({ t: token, ...felder })
    });
    if (!antwort.ok) {
      const hinweis = (antwort.headers.get("content-type") || "").startsWith("text/plain")
        ? (await antwort.text()).trim().slice(0, 320) : "";
      throw new Error(hinweis || "Die Windows-Hello-Anfrage wurde abgelehnt.");
    }
    return antwort;
  }

  function vorbereiteNachweis(daten, name, anzeige, { rs256 = false, authenticatorAttachment = "platform" } = {}) {
    const challenge = hexZuBytes(daten.challenge, 32);
    if (challenge.length !== 32) { throw new Error("Ungültige Challenge"); }
    if (daten.art === "registrieren") {
      const algorithmen = [{ type: "public-key", alg: -7 }];
      if (rs256) { algorithmen.push({ type: "public-key", alg: -257 }); }
      return { registrieren: true, authenticatorAttachment, optionen: {
        challenge,
        rp: { id: "localhost", name: anzeige },
        user: { id: challenge, name, displayName: anzeige },
        pubKeyCredParams: algorithmen,
        authenticatorSelection: {
          authenticatorAttachment,
          residentKey: "discouraged",
          userVerification: "required"
        },
        attestation: "none"
      } };
    }
    if (daten.art === "bestaetigen") {
      const schluessel = { type: "public-key", id: hexZuBytes(daten.kennung, 1024) };
      if (authenticatorAttachment === "platform") { schluessel.transports = ["internal"]; }
      return { registrieren: false, authenticatorAttachment, optionen: {
        challenge,
        rpId: "localhost",
        userVerification: "required",
        allowCredentials: [schluessel]
      } };
    }
    throw new Error("Ungültige Windows-Hello-Aktion");
  }

  async function nachweis({ registrieren, authenticatorAttachment, optionen }) {
    const credential = registrieren
      ? await navigator.credentials.create({ publicKey: optionen })
      : await navigator.credentials.get({ publicKey: optionen });
    if (!credential || credential.type !== "public-key" ||
        (credential.authenticatorAttachment && credential.authenticatorAttachment !== authenticatorAttachment)) {
      throw new Error("Antwort des gewählten Verfahrens fehlt.");
    }
    const antwort = credential.response;
    const felder = {
      clientdaten: bytesZuHex(antwort.clientDataJSON),
      kennung: bytesZuHex(credential.rawId)
    };
    if (registrieren) {
      felder.attestierung = bytesZuHex(antwort.attestationObject);
    } else {
      felder.authentifikatordaten = bytesZuHex(antwort.authenticatorData);
      felder.signatur = bytesZuHex(antwort.signature);
    }
    return felder;
  }

  return { verfuegbar, senden, vorbereiteNachweis, nachweis };
})();

(function windowsHelloProbe() {
  const bereich = document.getElementById("hello-probe");
  if (!bereich?.dataset?.token) { return; }
  const knopf = document.getElementById("hello-knopf");
  const aktion = document.getElementById("hello-aktion");
  const status = document.getElementById("hello-status");
  const verfahren = document.getElementById("hello-verfahren");
  const pin = document.getElementById("hello-pin");
  const proben = {
    "windows-hello": {
      pfad: "/echt/windows-hello",
      name: "hello-probe",
      anzeige: "DepotSchlopf Hello-Probe",
      authenticatorAttachment: "platform",
      knopf: "Mit Windows Hello bestätigen",
      keinVerfahren: "Windows Hello bietet kein passendes Verfahren."
    },
    sicherheitsschluessel: {
      pfad: "/echt/sicherheitsschluessel",
      name: "sicherheitsschluessel-probe",
      anzeige: "DepotSchlopf Sicherheitsschlüssel-Probe",
      authenticatorAttachment: "cross-platform",
      knopf: "Mit Sicherheitsschlüssel bestätigen",
      keinVerfahren: "Der Sicherheitsschlüssel bietet kein passendes Verfahren."
    }
  };
  let anfrage = null;

  function sperren(aktiv) {
    knopf.disabled = aktiv;
    verfahren.disabled = aktiv;
  }

  async function vorbereiten(meldung = "", klasse = "") {
    const probe = proben[verfahren.value];
    anfrage = null;
    sperren(true);
    pin.hidden = true;
    aktion.textContent = "Testfreigabe für DepotSchlopf";
    status.className = klasse;
    status.textContent = meldung || "Testanfrage wird vorbereitet …";
    try {
      const antwort = await windowsHello.senden(`${probe.pfad}/anfrage`, bereich.dataset.token, {});
      const daten = await antwort.json();
      anfrage = {
        ...windowsHello.vorbereiteNachweis(daten, probe.name, probe.anzeige, {
          rs256: true,
          authenticatorAttachment: probe.authenticatorAttachment
        }),
        probe
      };
      aktion.textContent = anfrage.registrieren
        ? "Testschlüssel für DepotSchlopf einrichten" : "Testfreigabe für DepotSchlopf bestätigen";
      pin.hidden = !anfrage.registrieren || probe.authenticatorAttachment !== "cross-platform";
      status.textContent = meldung;
      knopf.textContent = probe.knopf;
    } catch (_) {
      status.className = "offen";
      status.textContent = [meldung, "Testanfrage konnte nicht geladen werden."].filter(Boolean).join(" ");
      knopf.textContent = "Testanfrage neu laden";
    } finally {
      sperren(false);
    }
  }

  async function bestaetigen() {
    if (knopf.disabled) { return; }
    if (!anfrage) { await vorbereiten(); return; }
    const vorhaben = anfrage;
    anfrage = null;
    sperren(true);
    status.className = "";
    status.textContent = "Der Sicherheitsdialog wird geöffnet …";
    try {
      const felder = await windowsHello.nachweis(vorhaben);
      await windowsHello.senden(`${vorhaben.probe.pfad}/antwort`, bereich.dataset.token, felder);
      await vorbereiten(vorhaben.registrieren ? "Testschlüssel eingerichtet." : "Testfreigabe bestätigt.", "gut");
    } catch (fehler) {
      const schritt = vorhaben.registrieren ? "Die Registrierung" : "Die Bestätigung";
      let meldung = `${schritt} konnte nicht geprüft werden.`;
      if (fehler?.name === "NotAllowedError") {
        meldung = `${schritt} wurde abgebrochen oder das gewählte Verfahren ist gerade nicht verfügbar.`;
      } else if (vorhaben.registrieren && fehler?.name === "NotSupportedError") {
        meldung = vorhaben.probe.keinVerfahren;
      }
      await vorbereiten(meldung, "offen");
    }
  }

  if (!windowsHello.verfuegbar()) {
    status.className = "offen";
    status.textContent = "Öffne die Probe auf diesem Rechner mit einem Browser, der WebAuthn unterstützt.";
    return;
  }

  knopf.addEventListener("click", bestaetigen);
  verfahren.addEventListener("change", () => {
    if (!verfahren.disabled) { void vorbereiten(); }
  });
  void vorbereiten();
})();

function kiBudgetNachweis(daten, art, verfahren, kennung = null) {
  if (!["windows-hello", "sicherheitsschluessel"].includes(verfahren) ||
      daten?.art !== art || daten.verfahren !== verfahren ||
      (kennung && daten.kennung !== kennung)) {
    throw new Error("Die Sicherheitsanfrage passt nicht zur Auswahl.");
  }
  const authenticatorAttachment = verfahren === "sicherheitsschluessel" ? "cross-platform" : "platform";
  return {
    ...windowsHello.vorbereiteNachweis(daten, "ki-budget", "DepotSchlopf KI-Budget", {
      rs256: true,
      authenticatorAttachment
    }),
    kennung
  };
}

(function erstfreigabe() {
  const formular = document.querySelector("form[data-erstfreigabe]");
  if (!formular) { return; }
  const { t, freigabe, bindung } = formular.elements;
  const knopf = formular.querySelector("button[type=submit]");
  const status = formular.querySelector("[role=status]");
  if (!t || !freigabe || !bindung || !knopf || !status) { return; }
  if (!windowsHello.verfuegbar()) {
    status.textContent = "Öffne die Erstfreigabe über http://localhost:47410/aufgaben/erstfreigabe.";
    return;
  }
  knopf.disabled = false;
  status.textContent = "";
  formular.addEventListener("submit", async event => {
    event.preventDefault();
    if (knopf.disabled) { return; }
    knopf.disabled = freigabe.disabled = true;
    const id = freigabe.value;
    status.textContent = "Programmstand und Konto werden erneut geprüft.";
    try {
      const antwort = await windowsHello.senden("/echt/erstfreigabe/anfrage", t.value, {
        freigabe: id, bindung: bindung.value
      });
      const daten = await antwort.json();
      const aufgabe = kiBudgetNachweis(daten, "bestaetigen", "sicherheitsschluessel", id);
      status.textContent = "Bestätige den automatischen Handel mit deinem Sicherheitsschlüssel.";
      const nachweis = await windowsHello.nachweis(aufgabe);
      if (!formular.isConnected || id !== freigabe.value || nachweis.kennung !== id) {
        throw new Error("Die Auswahl hat sich geändert. Öffne die Erstfreigabe erneut.");
      }
      await windowsHello.senden("/echt/erstfreigabe/antwort", t.value, nachweis);
      window.location.reload();
    } catch (fehler) {
      status.textContent = fehler?.name === "NotAllowedError" ? "Bestätigung abgebrochen." :
        fehler?.message || "Die Erstfreigabe konnte nicht bestätigt werden.";
      knopf.disabled = freigabe.disabled = false;
    }
  });
})();

(function jahresrahmen() {
  const bereich = document.querySelector("section[data-jahresrahmen]");
  if (bereich?.dataset?.jahresrahmen === undefined) { return; }
  const formular = bereich.querySelector("form[data-jahresrahmen-form]");
  const aktuell = bereich.querySelector("[data-jahresrahmen-aktuell]");
  const vorschau = bereich.querySelector("[data-jahresrahmen-vorschau]");
  const status = bereich.querySelector("[data-jahresrahmen-status]");
  const bestaetigen = bereich.querySelector("[data-jahresrahmen-bestaetigen]");
  const vorbereiten = formular?.querySelector("button[type=submit]");
  const pfad = formular?.getAttribute("action");
  if (!vorschau || !status || !bestaetigen || !vorbereiten ||
      !["/papier/jahresrahmen/anfrage", "/echt/jahresrahmen/anfrage"].includes(pfad)) { return; }
  const { t, orders, gebuehren, gesamt, freigabe } = formular.elements;
  const eingaben = [orders, gebuehren, gesamt, freigabe];
  if (!t || eingaben.some(feld => !feld)) { return; }

  const antwortPfad = pfad.replace(/\/anfrage$/, "/antwort");
  const verfuegbar = Boolean(windowsHello.verfuegbar());
  let anfrage = null;
  let inArbeit = false;
  let aenderungen = 0;

  function melden(text, klasse = "") {
    status.className = klasse;
    status.textContent = text;
  }

  function ohneFuehrendeNullen(wert) {
    return wert.replace(/^0+(?=[0-9])/, "");
  }

  function cent(eingabe) {
    const teile = /^([0-9]+)(?:[,.]([0-9]{1,2}))?$/.exec(eingabe.trim());
    if (!teile) { return null; }
    return ohneFuehrendeNullen(teile[1] + (teile[2] ?? "").padEnd(2, "0"));
  }

  function eingabeabdruck() {
    return JSON.stringify([
      aenderungen, formular.getAttribute("action"), t.value,
      document.querySelector("[data-start]")?.getAttribute("data-start"),
      ...eingaben.map(feld => feld.value)
    ]);
  }

  function pruefeEingabestand(abdruck) {
    if (!bereich.isConnected || eingabeabdruck() !== abdruck) {
      throw new Error("Prüfe den Jahresrahmen erneut. Die Eingaben oder der Dienststand haben sich geändert.");
    }
  }

  function aktualisieren() {
    vorbereiten.disabled = inArbeit || !verfuegbar || !freigabe.value;
    bestaetigen.disabled = inArbeit || !anfrage;
    bestaetigen.hidden = vorschau.hidden = !anfrage;
    vorschau.textContent = anfrage?.meldung ?? "";
  }

  function arbeite(aktiv) {
    inArbeit = aktiv;
    eingaben.forEach(feld => { feld.disabled = aktiv; });
    aktualisieren();
  }

  function geaendert() {
    aenderungen += 1;
    if (anfrage) {
      anfrage = null;
      melden("Prüfe den geänderten Jahresrahmen erneut.", "offen");
    }
    aktualisieren();
  }

  formular.addEventListener("input", geaendert);
  formular.addEventListener("change", geaendert);
  formular.addEventListener("submit", async function (ereignis) {
    ereignis.preventDefault();
    if (vorbereiten.disabled || inArbeit) { return; }
    anfrage = null;
    aktualisieren();
    const orderzahl = orders.value.trim();
    const gebuehrenCent = cent(gebuehren.value);
    const gesamtCent = cent(gesamt.value);
    if (!/^[0-9]+$/.test(orderzahl) || gebuehrenCent === null || gesamtCent === null) {
      melden("Gib die Orderzahl als ganze Zahl und die Beträge mit höchstens zwei Nachkommastellen ein.", "offen");
      return;
    }
    const token = t.value;
    const felder = {
      orders: ohneFuehrendeNullen(orderzahl), gebuehren: gebuehrenCent, gesamt: gesamtCent,
      freigabe: freigabe.value
    };
    const abdruck = eingabeabdruck();
    arbeite(true);
    melden("Jahresrahmen wird geprüft …");
    try {
      const antwort = await windowsHello.senden(pfad, token, felder);
      const daten = await antwort.json();
      pruefeEingabestand(abdruck);
      if (typeof daten?.meldung !== "string" || !daten.meldung.trim()) {
        throw new Error("Die Vorschau des Jahresrahmens fehlt.");
      }
      anfrage = {
        abdruck, token, meldung: daten.meldung,
        nachweis: kiBudgetNachweis(daten, "bestaetigen", "sicherheitsschluessel", felder.freigabe)
      };
      melden("");
    } catch (fehler) {
      melden(fehler?.message || "Der Jahresrahmen konnte nicht geprüft werden.", "offen");
    } finally {
      arbeite(false);
    }
  });

  bestaetigen.addEventListener("click", async function () {
    if (inArbeit || bestaetigen.disabled || !anfrage) { return; }
    const vorhaben = anfrage;
    arbeite(true);
    try {
      pruefeEingabestand(vorhaben.abdruck);
      melden("Der Sicherheitsdialog wird geöffnet …");
      const felder = await windowsHello.nachweis(vorhaben.nachweis);
      pruefeEingabestand(vorhaben.abdruck);
      if (felder.kennung !== vorhaben.nachweis.kennung) {
        throw new Error("Die Bestätigung stammt von einem anderen Schlüssel.");
      }
      const antwort = await windowsHello.senden(antwortPfad, vorhaben.token, felder);
      const daten = (antwort.headers.get("content-type") || "").startsWith("application/json")
        ? await antwort.json() : { meldung: await antwort.text() };
      if (aktuell && typeof daten?.aktueller_rahmen === "string" && daten.aktueller_rahmen.trim()) {
        aktuell.textContent = daten.aktueller_rahmen;
      }
      const meldung = daten?.meldung;
      melden(typeof meldung === "string" && meldung.trim() ? meldung.trim() : "Jahresrahmen gespeichert.", "gut");
    } catch (fehler) {
      melden(fehler?.name === "NotAllowedError"
        ? "Die Bestätigung wurde abgebrochen oder der Schlüssel ist gerade nicht verfügbar."
        : fehler?.message || "Der Jahresrahmen konnte nicht gespeichert werden.", "offen");
    } finally {
      anfrage = null;
      arbeite(false);
    }
  });

  if (!verfuegbar) {
    melden("Öffne den Jahresrahmen auf diesem Rechner mit einem Browser, der WebAuthn unterstützt.", "offen");
  }
  aktualisieren();
})();

(function kiBudgets() {
  const bereich = document.getElementById("ki-budget");
  if (!bereich?.dataset?.token) { return; }
  const formular = bereich.querySelector("form[data-ki-budget]");
  const vorbereiten = document.getElementById("ki-budget-vorbereiten");
  const bestaetigen = document.getElementById("ki-budget-bestaetigen");
  const vorschlag = document.getElementById("ki-budget-vorschlag");
  const status = document.getElementById("ki-budget-status");
  const verfahren = document.getElementById("ki-budget-verfahren");
  const pin = document.getElementById("ki-budget-pin");
  const freigabe = document.getElementById("ki-budget-freigabe");
  const eingaben = Array.from(formular.querySelectorAll("input"));
  const berater = Array.from(formular.querySelectorAll("[data-budget-berater]"));
  const deckel = Number(bereich.dataset.deckel);
  const schluessel = bereich.dataset.schluessel === "true";
  const format = new Intl.NumberFormat("de-DE", { style: "currency", currency: "EUR" });
  let anfrage = null;
  let inArbeit = false;

  function melden(text, klasse = "") {
    status.className = klasse;
    status.textContent = text;
  }

  function cent(eingabe) {
    const wert = eingabe.value.trim();
    if (!/^[0-9]{1,2}(?:[,.][0-9]{1,2})?$/.test(wert)) { return null; }
    const [euro, nachkomma = ""] = wert.split(/[,.]/);
    return Number(euro) * 100 + Number(nachkomma.padEnd(2, "0"));
  }

  function restePruefen() {
    let gueltig = Boolean(freigabe?.value);
    for (const zeile of berater) {
      const [papier, echt] = Array.from(zeile.querySelectorAll("input"), cent);
      const rest = zeile.querySelector("[data-budget-rest]");
      if (papier === null || echt === null || papier + echt > deckel) {
        gueltig = false;
        rest.textContent = papier === null || echt === null ? "–" : "Monatslimit überschritten";
      } else {
        rest.textContent = format.format((deckel - papier - echt) / 100);
      }
    }
    vorbereiten.disabled = inArbeit || !gueltig;
    return gueltig;
  }

  function eingabeabdruck() {
    return JSON.stringify([verfahren?.value, freigabe?.value, ...eingaben.map(eingabe => eingabe.value)]);
  }

  function vorschlagLoeschen() {
    anfrage = null;
    bestaetigen.disabled = true;
    bestaetigen.hidden = true;
    vorschlag.hidden = true;
    vorschlag.textContent = "";
  }

  function arbeite(aktiv) {
    inArbeit = aktiv;
    eingaben.forEach(eingabe => { eingabe.disabled = aktiv; });
    if (verfahren) { verfahren.disabled = aktiv; }
    if (freigabe) { freigabe.disabled = aktiv; }
    if (schluessel) { restePruefen(); }
    else { vorbereiten.disabled = aktiv; }
  }

  if (!windowsHello.verfuegbar()) {
    melden("Öffne die Budgetaufteilung mit einem Browser, der WebAuthn unterstützt.", "offen");
    return;
  }

  formular.addEventListener("input", function () {
    if (pin) { pin.hidden = verfahren.value !== "sicherheitsschluessel"; }
    if (anfrage) {
      vorschlagLoeschen();
      melden("Prüfe die geänderte Aufteilung erneut.");
    } else {
      melden("");
    }
    if (schluessel) { restePruefen(); }
  });

  formular.addEventListener("submit", async function (ereignis) {
    ereignis.preventDefault();
    if (inArbeit || vorbereiten.disabled || (schluessel && !restePruefen())) { return; }
    vorschlagLoeschen();
    const abdruck = eingabeabdruck();
    const felder = Object.fromEntries(eingaben.map(eingabe => [eingabe.name, String(cent(eingabe))]));
    if (verfahren) { felder.verfahren = verfahren.value; }
    if (freigabe) { felder.freigabe = freigabe.value; }
    const auswahl = verfahren?.value ?? freigabe?.selectedOptions[0]?.dataset.verfahren;
    arbeite(true);
    melden(schluessel ? "Aufteilung wird geprüft …" : "Schlüsselregistrierung wird vorbereitet …");
    try {
      const antwort = await windowsHello.senden("/echt/ki-budget/anfrage", bereich.dataset.token, felder);
      const daten = await antwort.json();
      if (typeof daten.meldung !== "string" || !daten.meldung.trim() || eingabeabdruck() !== abdruck) {
        throw new Error("Prüfe die Aufteilung erneut.");
      }
      const extern = daten.verfahren === "sicherheitsschluessel";
      anfrage = {
        ...kiBudgetNachweis(daten, schluessel ? "bestaetigen" : "registrieren", auswahl, felder.freigabe),
        abdruck
      };
      vorschlag.textContent = daten.meldung;
      vorschlag.hidden = false;
      bestaetigen.textContent = extern ? "Mit Sicherheitsschlüssel bestätigen" : "Mit Windows Hello bestätigen";
      bestaetigen.hidden = false;
      bestaetigen.disabled = false;
      melden("");
    } catch (fehler) {
      melden(fehler.message || "Die Anfrage konnte nicht geprüft werden.", "offen");
    } finally {
      arbeite(false);
    }
  });

  bestaetigen.addEventListener("click", async function () {
    if (inArbeit || bestaetigen.disabled || !anfrage) { return; }
    const vorhaben = anfrage;
    anfrage = null;
    bestaetigen.disabled = true;
    if (eingabeabdruck() !== vorhaben.abdruck) {
      vorschlagLoeschen();
      melden("Prüfe die geänderte Aufteilung erneut.", "offen");
      return;
    }
    arbeite(true);
    melden("Der Sicherheitsdialog wird geöffnet …");
    try {
      const felder = await windowsHello.nachweis(vorhaben);
      if (eingabeabdruck() !== vorhaben.abdruck) { throw new Error("Prüfe die geänderte Aufteilung erneut."); }
      if (vorhaben.kennung && felder.kennung !== vorhaben.kennung) {
        throw new Error("Die Bestätigung stammt von einem anderen Schlüssel.");
      }
      await windowsHello.senden("/echt/ki-budget/antwort", bereich.dataset.token, felder);
      if (vorhaben.registrieren) {
        window.location.reload();
        return;
      }
      melden("Budgetaufteilung gespeichert.", "gut");
    } catch (fehler) {
      melden(fehler.name === "NotAllowedError"
        ? "Die Bestätigung wurde abgebrochen oder der Schlüssel ist gerade nicht verfügbar."
        : fehler.message || "Die Bestätigung konnte nicht geprüft werden.", "offen");
    } finally {
      vorschlagLoeschen();
      arbeite(false);
    }
  });

  arbeite(false);
})();

(function kiBudgetSchluessel() {
  const bereich = document.getElementById("ki-budget");
  if (!bereich?.dataset?.token) { return; }
  const formular = document.getElementById("ki-budget-schluesselformular");
  if (!formular) { return; }
  const verfahren = document.getElementById("ki-budget-schluessel-verfahren");
  const pin = document.getElementById("ki-budget-schluessel-pin");
  const freigabe = document.getElementById("ki-budget-schluessel-freigabe");
  const bisher = document.getElementById("ki-budget-schluessel-bisher");
  const vorbereiten = document.getElementById("ki-budget-schluessel-vorbereiten");
  const bestaetigen = document.getElementById("ki-budget-schluessel-bestaetigen");
  const abbrechen = document.getElementById("ki-budget-schluessel-abbrechen");
  const vorschlag = document.getElementById("ki-budget-schluessel-vorschlag");
  const status = document.getElementById("ki-budget-schluessel-status");
  const pfad = "/echt/ki-budget/schluessel";
  const token = bereich.dataset.token;
  const schritte = {
    registrierung: "Neuen Schlüssel registrieren",
    freigabe: "Mit aktivem Schlüssel freigeben",
    besitz: "Besitz des neuen Schlüssels bestätigen"
  };
  let schritt = null;
  let inArbeit = false;

  function melden(text, klasse = "") {
    status.className = klasse;
    status.textContent = text;
  }

  function auswahl() {
    return { verfahren: verfahren.value, freigabe: freigabe.value, bisher: bisher.value };
  }

  function aktualisieren() {
    const bereit = Boolean(freigabe.value && (!bisher.required || bisher.value));
    for (const feld of [verfahren, freigabe, bisher]) { feld.disabled = inArbeit; }
    pin.hidden = verfahren.value !== "sicherheitsschluessel";
    vorbereiten.disabled = inArbeit || !bereit;
    bestaetigen.hidden = abbrechen.hidden = !schritt;
    bestaetigen.disabled = abbrechen.disabled = inArbeit || !schritt;
    vorschlag.hidden = !schritt;
    vorschlag.textContent = schritt?.meldung ?? "";
    bestaetigen.textContent = schritt ? schritte[schritt.art] : "Bestätigen";
  }

  function verwerfe(text, klasse = "") {
    schritt = null;
    melden(text, klasse);
  }

  function pruefeAuswahl(abdruck) {
    if (JSON.stringify(auswahl()) !== abdruck) {
      throw new Error("Prüfe die geänderte Schlüsselauswahl erneut.");
    }
  }

  if (!windowsHello.verfuegbar()) {
    melden("Öffne die Schlüsselverwaltung mit einem Browser, der WebAuthn unterstützt.", "offen");
    return;
  }

  formular.addEventListener("input", () => {
    if (!inArbeit) {
      verwerfe(schritt ? "Prüfe die geänderte Schlüsselauswahl erneut." : "");
      aktualisieren();
    }
  });
  abbrechen.addEventListener("click", () => {
    if (!inArbeit) {
      verwerfe("Schlüsseländerung abgebrochen.");
      aktualisieren();
    }
  });

  formular.addEventListener("submit", async (ereignis) => {
    ereignis.preventDefault();
    if (inArbeit || vorbereiten.disabled) { return; }
    const felder = auswahl();
    const abdruck = JSON.stringify(felder);
    const freigabeverfahren = freigabe.selectedOptions[0]?.dataset.verfahren;
    schritt = null;
    inArbeit = true;
    aktualisieren();
    melden("Schlüsseländerung wird geprüft …");
    try {
      const antwort = await windowsHello.senden(pfad + "/anfrage", token, felder);
      const daten = await antwort.json();
      pruefeAuswahl(abdruck);
      if (typeof daten.meldung !== "string" || !daten.meldung.trim()) {
        throw new Error("Die Beschreibung der Schlüsseländerung fehlt.");
      }
      schritt = {
        art: "registrierung", abdruck, felder, freigabeverfahren, meldung: daten.meldung,
        nachweis: kiBudgetNachweis(daten, "registrieren", felder.verfahren)
      };
      melden("");
    } catch (fehler) {
      verwerfe(fehler.message || "Die Schlüsseländerung konnte nicht geprüft werden.", "offen");
    } finally {
      inArbeit = false;
      aktualisieren();
    }
  });

  bestaetigen.addEventListener("click", async () => {
    if (inArbeit || bestaetigen.disabled || !schritt) { return; }
    const vorhaben = schritt;
    inArbeit = true;
    aktualisieren();
    melden("Der Sicherheitsdialog wird geöffnet …");
    try {
      pruefeAuswahl(vorhaben.abdruck);
      const felder = await windowsHello.nachweis(vorhaben.nachweis);
      pruefeAuswahl(vorhaben.abdruck);
      if (vorhaben.nachweis.kennung && felder.kennung !== vorhaben.nachweis.kennung) {
        throw new Error("Die Bestätigung stammt von einem anderen Schlüssel.");
      }
      switch (vorhaben.art) {
        case "registrierung": {
          const antwort = await windowsHello.senden(pfad + "/registrierung", token, felder);
          const daten = await antwort.json();
          pruefeAuswahl(vorhaben.abdruck);
          if (typeof daten.meldung !== "string" || !daten.meldung.trim()) {
            throw new Error("Die Beschreibung der Schlüsseländerung fehlt.");
          }
          schritt = {
            ...vorhaben, art: "freigabe", meldung: daten.meldung,
            nachweis: kiBudgetNachweis(daten.freigabe, "bestaetigen", vorhaben.freigabeverfahren, vorhaben.felder.freigabe),
            besitz: kiBudgetNachweis(daten.besitz, "bestaetigen", vorhaben.felder.verfahren, felder.kennung)
          };
          break;
        }
        case "freigabe":
          schritt = { ...vorhaben, art: "besitz", nachweis: vorhaben.besitz, bestaetigteFreigabe: felder };
          break;
        case "besitz": {
          const nachweise = Object.fromEntries([
            ...Object.entries(vorhaben.bestaetigteFreigabe).map(([name, wert]) => ["freigabe-" + name, wert]),
            ...Object.entries(felder).map(([name, wert]) => ["besitz-" + name, wert])
          ]);
          const antwort = await windowsHello.senden(pfad + "/antwort", token, nachweise);
          schritt = null;
          melden((await antwort.text()).trim() || "Schlüsseländerung gespeichert.", "gut");
          window.location.reload();
          return;
        }
      }
      melden("");
    } catch (fehler) {
      verwerfe(fehler.name === "NotAllowedError"
        ? "Die Bestätigung wurde abgebrochen oder der Schlüssel ist gerade nicht verfügbar."
        : fehler.message || "Die Schlüsseländerung konnte nicht abgeschlossen werden.", "offen");
    } finally {
      inArbeit = false;
      aktualisieren();
    }
  });

  aktualisieren();
})();

// Dekoration für unberührte Leseansichten. Der Atlas wird erst im Leerlauf geladen.
(function signalleuchte() {
  const panel = document.getElementById("statuspanel");
  if (!panel || !panel.dataset || typeof MutationObserver === "undefined") { return; }
  const ton = "depot.signal.ton";
  const stand = "depot.signal.halt." + panel.dataset.teil;
  let an = false, zuletzt = "", klang = null, stimme = null;
  try {
    an = localStorage.getItem(ton) === "an";
    zuletzt = localStorage.getItem(stand) || "";
  } catch {}
  halTonSchalten?.(an);
  function aus() {
    if (klang) { void klang.close().catch(()=>{}); klang = null; }
    if (stimme) { window.speechSynthesis.cancel(); stimme = null; }
  }
  function spielen(satz) {
    if (!an || document.hidden) { return; }
    aus();
    try {
      const ctx = new AudioContext();
      klang = ctx;
      const sinus = ctx.createOscillator(), laut = ctx.createGain(), t = ctx.currentTime;
      sinus.frequency.value = 196;
      laut.gain.setValueAtTime(0,t);
      laut.gain.linearRampToValueAtTime(.1,t+.12);
      laut.gain.linearRampToValueAtTime(0,t+.85);
      sinus.connect(laut).connect(ctx.destination);
      sinus.onended = () => { if (klang === ctx) { klang = null; void ctx.close().catch(()=>{}); } };
      sinus.start(t); sinus.stop(t+.9);
      void ctx.resume().catch(()=>{});
      setTimeout(()=>{ if (klang === ctx) { klang = null; void ctx.close().catch(()=>{}); } },1400);
    } catch { aus(); }
    try {
      const sprache = window.speechSynthesis;
      const englisch = sprache.getVoices().find(v=>v.localService && /^en(-|$)/i.test(v.lang));
      if (!englisch || document.hidden) { return; }
      const text = new SpeechSynthesisUtterance(satz);
      text.voice = englisch; text.lang = englisch.lang;
      text.onend = text.onerror = () => { if (stimme === text) { stimme = null; } };
      stimme = text; sprache.speak(text);
    } catch { stimme = null; }
  }
  function anzeigen(knopf) {
    knopf.setAttribute("aria-pressed",String(an));
    knopf.querySelector("b").textContent = an ? "🔊" : "🔇";
  }
  function wechsel() {
    const feld = panel.querySelector("[data-signalart]");
    if (!feld) { return; }
    anzeigen(feld.querySelector("button"));
    const art = feld.dataset.signalart;
    if (zuletzt === art) { return; }
    zuletzt = art;
    try { localStorage.setItem(stand,art); } catch {}
    if (!art) { aus(); return; }
    if (feld.getClientRects().length) { spielen(feld.querySelector("strong").textContent); }
  }
  panel.addEventListener("click", e=>{
    const knopf = e.target.closest("#signalton");
    if (!knopf || !e.isTrusted) { return; }
    schalten(!an);
    try { localStorage.setItem(ton,an ? "an" : "aus"); } catch {}
  });
  function schalten(wert) {
    an = wert;
    halTonSchalten?.(an);
    if (!an) { aus(); }
    const knopf = panel.querySelector("#signalton");
    if (knopf) { anzeigen(knopf); }
  }
  window.addEventListener("storage", e=>{
    if (e.key === ton || e.key === null) { schalten(e.newValue === "an"); }
  });
  document.addEventListener("visibilitychange",()=>{ if (document.hidden) { aus(); } });
  window.addEventListener("pagehide",aus);
  new MutationObserver(wechsel).observe(panel,{childList:true});
  wechsel();
})();

(function ruhegarten() {
  if (typeof window.createImageBitmap !== "function" || typeof window.Element?.prototype.animate !== "function") {
    return;
  }
  const leseansichten = [
    "/", "/papier", "/papier/", "/echt", "/echt/", "/depot", "/papier/depot",
    "/echt/depot", "/gespraeche", "/papier/gespraeche", "/echt/gespraeche",
    "/neuroschlopf", "/papier/neuroschlopf"
  ];
  if (!leseansichten.includes(window.location.pathname) || !document.getElementById("statuspanel")) {
    return;
  }
  let aktiv = false;
  const ruhezeit = 60_000;
  const bewegung = matchMedia("(prefers-reduced-motion: reduce)");
  const warnungen = ".banner:not([hidden]), .bereichswarnung, .meldung.halt, "
    + "#neuverbinden:not([hidden]), #herz[data-zustand='halt'], [role='alert']:not([hidden])";
  const haltlampen = "#statuslampe-halt.statuslampe--halt, #statuslampe-nothalt.statuslampe--halt";
  let letzteEingabe = performance.now();
  let wecker = null;
  let versuch = null;

  function erlaubt() {
    const fokus = document.activeElement;
    return aktiv && !document.hidden && !bewegung.matches
      && (fokus === document.body || fokus?.matches("a[href]"))
      && !["#not-halt", "#bereichshalt"].includes(location.hash)
      && !document.querySelector("dialog[open], [aria-modal='true']:not([hidden]), [aria-busy='true']")
      && !document.querySelector(warnungen + ", " + haltlampen);
  }

  function lampenstand() {
    return Array.from(document.querySelectorAll("#statuspanel .statuslampe"), lampe =>
      [lampe.id, lampe.className, lampe.querySelector(".statuslampe-wert")?.textContent,
        lampe.querySelector("summary")?.title].join("\u0000")
    ).join("\u0001");
  }

  function plane() {
    if (aktiv && wecker === null && !versuch && !document.hidden && !bewegung.matches) {
      wecker = setTimeout(starte, Math.max(0, letzteEingabe + ruhezeit - performance.now()));
    }
  }

  function abbauen() {
    if (!versuch) { return; }
    const { abruf, beobachter, szene } = versuch;
    versuch = null;
    beobachter.disconnect();
    abruf.abort();
    szene.getAnimations({ subtree: true }).forEach(animation => animation.cancel());
    szene.remove();
    szene.querySelectorAll("canvas").forEach(flaeche => { flaeche.width = flaeche.height = 0; });
  }

  function aufwecken() {
    letzteEingabe = performance.now();
    abbauen();
    plane();
  }

  function pausieren() {
    clearTimeout(wecker);
    wecker = null;
    abbauen();
  }

  async function starte() {
    wecker = null;
    if (performance.now() - letzteEingabe < ruhezeit) { plane(); return; }
    if (!erlaubt()) { return; }

    const abruf = new AbortController();
    const status = lampenstand();
    const szene = document.createElement("div");
    szene.className = "ruhegarten";
    szene.setAttribute("data-ruhegarten", "");
    szene.setAttribute("aria-hidden", "true");
    const beobachter = new MutationObserver(aenderungen => {
      if (aenderungen.every(aenderung => szene.contains(aenderung.target))) { return; }
      if (!erlaubt() || lampenstand() !== status) { aufwecken(); }
    });
    versuch = { abruf, beobachter, szene };
    beobachter.observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributeFilter: ["aria-busy", "aria-modal", "class", "data-zustand", "hidden", "open", "title"]
    });

    let atlas;
    try {
      const antwort = await fetch("/ruhegarten.webp", {
        credentials: "omit", mode: "same-origin", redirect: "error", signal: abruf.signal
      });
      if (!antwort.ok) { return; }
      const bild = await antwort.blob();
      if (abruf.signal.aborted || bild.type !== "image/webp" || bild.size !== 542_784) { return; }
      atlas = await createImageBitmap(bild);
      if (abruf.signal.aborted || !erlaubt() || lampenstand() !== status
          || atlas.width !== 2984 || atlas.height !== 861) { return; }
      gestalte(szene, atlas, wurfel(), abruf.signal);
      document.body.append(szene);
      szene.querySelector(".ruhegarten-decke").getAnimations()[0]?.addEventListener("finish", () => {
        verdichteLaub(szene, true);
      }, { once: true, signal: abruf.signal });
    } catch (_) {
      // Der Dienst bleibt bei einem fehlenden oder unlesbaren Atlas bedienbar.
    } finally {
      if (atlas) { atlas.close(); }
      if (!szene.isConnected && versuch?.abruf === abruf) { abbauen(); }
    }
  }

  function wurfel() {
    let stand = crypto.getRandomValues(new Uint32Array(1))[0];
    return () => {
      stand = (stand + 0x6d2b79f5) | 0;
      let zahl = Math.imul(stand ^ (stand >>> 15), stand | 1);
      zahl = (zahl + Math.imul(zahl ^ (zahl >>> 7), zahl | 61)) ^ zahl;
      return ((zahl ^ (zahl >>> 14)) >>> 0) / 4294967296;
    };
  }

  function ausschnitt(atlas, [x, y, breite, hoehe], farbe) {
    const flaeche = document.createElement("canvas");
    flaeche.width = breite;
    flaeche.height = hoehe;
    const pinsel = flaeche.getContext("2d");
    if (farbe) { pinsel.filter = farbe; }
    pinsel.drawImage(atlas, x, y, breite, hoehe, 0, 0, breite, hoehe);
    return flaeche;
  }

  function zeichneLaub(pinsel, knoten) {
    const stil = getComputedStyle(knoten);
    const opacity = Number(stil.opacity);
    if (!opacity) { return; }
    const breite = parseFloat(stil.width);
    const hoehe = parseFloat(stil.height);
    const [ursprungX, ursprungY] = stil.transformOrigin.split(" ").map(parseFloat);
    pinsel.save();
    pinsel.globalAlpha *= opacity;
    pinsel.translate(knoten.offsetLeft, knoten.offsetTop);
    if (stil.transform !== "none") {
      const m = new DOMMatrixReadOnly(stil.transform);
      pinsel.translate(ursprungX, ursprungY);
      pinsel.transform(m.a, m.b, m.c, m.d, m.e, m.f);
      pinsel.translate(-ursprungX, -ursprungY);
    }
    if (knoten instanceof HTMLCanvasElement) {
      if (stil.objectFit === "cover") {
        const faktor = Math.max(breite / knoten.width, hoehe / knoten.height);
        const [x, y] = stil.objectPosition.split(" ").map(wert => parseFloat(wert) / 100);
        const w = knoten.width * faktor;
        const h = knoten.height * faktor;
        pinsel.drawImage(knoten, (breite - w) * x, (hoehe - h) * y, w, h);
      } else {
        pinsel.drawImage(knoten, 0, 0, breite, hoehe);
      }
    } else {
      Array.from(knoten.children).forEach(kind => zeichneLaub(pinsel, kind));
    }
    pinsel.restore();
  }

  function verdichteLaub(szene, mitDecke) {
    if (!szene.isConnected) { return; }
    const pflanzen = [];
    const selektor = ".ruhegarten-trieb, .ruhegarten-ranke, .ruhegarten-flach"
      + (mitDecke ? ", .ruhegarten-decke" : "");
    for (const knoten of szene.children) {
      if (!knoten.matches(selektor)) { continue; }
      if (knoten.getAnimations({ subtree: true }).some(a => a.playState !== "finished")) { break; }
      pflanzen.push(knoten);
    }
    if (pflanzen.length < 2) { return; }

    // Fertige Flächen einmal zusammensetzen. Beim nächsten bewegten Tier
    // muss der Compositor die überlappenden Blätter nicht erneut mischen.
    const flaeche = document.createElement("canvas");
    flaeche.className = "ruhegarten-flach";
    const massstab = Math.min(devicePixelRatio, 1.5, Math.sqrt(2_100_000 / (innerWidth * innerHeight)));
    flaeche.width = Math.max(1, Math.round(innerWidth * massstab));
    flaeche.height = Math.max(1, Math.round(innerHeight * massstab));
    const pinsel = flaeche.getContext("2d");
    if (!pinsel) { return; }
    pinsel.scale(flaeche.width / innerWidth, flaeche.height / innerHeight);
    pflanzen.forEach(knoten => zeichneLaub(pinsel, knoten));
    szene.insertBefore(flaeche, pflanzen[0]);
    pflanzen.forEach(knoten => {
      knoten.getAnimations({ subtree: true }).forEach(animation => animation.cancel());
      const bilder = knoten instanceof HTMLCanvasElement ? [knoten] : knoten.querySelectorAll("canvas");
      bilder.forEach(bild => { bild.width = bild.height = 0; });
      knoten.remove();
    });
  }

  const sprites = {
    laubdecke: [4, 4, 840, 560],
    efeu3: [848, 4, 318, 428],
    efeu1: [1170, 4, 352, 413],
    efeu2: [1526, 4, 352, 410],
    weinlaub: [1882, 4, 280, 272],
    orange: [2166, 4, 170, 191],
    zitrone: [2340, 4, 170, 185],
    gurke: [2514, 4, 170, 179],
    mandarine: [2688, 4, 170, 171],
    himbeere: [4, 568, 170, 150],
    paprika: [178, 568, 170, 149],
    trieb: [352, 568, 134, 146],
    capybara_stand: [490, 568, 248, 135],
    capybara: [4, 722, 2976, 135],
    falter2: [2862, 4, 81, 82],
    falter: [742, 568, 82, 77],
    libelle: [828, 568, 104, 76],
    libelle2: [936, 568, 104, 76],
    hummel: [1044, 568, 64, 51],
    ente: [1112, 568, 50, 48],
    schnecke: [1166, 568, 76, 40],
    kaefer: [1246, 568, 54, 38],
  };

  function rahmenpunkt(zufall) {
    const panel = document.getElementById("statuspanel").getBoundingClientRect();
    const sichtbar = panel.bottom >= 0 && panel.bottom < innerHeight - 24;
    return sichtbar ? {
      x: panel.left + panel.width * (0.23 + zufall() * 0.53),
      y: panel.bottom - 3
    } : {
      x: innerWidth * (0.2 + zufall() * 0.62),
      y: 0
    };
  }

  function reifendeFrucht(atlas, sorte, zeit, zufall) {
    const ast = document.createElement("div");
    ast.className = "ruhegarten-frucht";
    ast.style.left = (27 + zufall() * 29) + "%";
    ast.style.top = (36 + zufall() * 27) + "%";
    ast.style.setProperty("--garten-beginn", zeit + "s");
    ast.style.setProperty("--garten-neigung", "0deg");
    const farbwechsel = {
      gurke: "saturate(.6) brightness(1.13)",
      zitrone: "hue-rotate(27deg)",
      orange: "hue-rotate(66deg) saturate(.8)",
      mandarine: "hue-rotate(61deg) saturate(.8)",
      paprika: "hue-rotate(95deg) saturate(.7)",
      himbeere: "hue-rotate(113deg) saturate(.68)"
    };
    const unreif = ausschnitt(atlas, sprites[sorte], farbwechsel[sorte]);
    const reif = ausschnitt(atlas, sprites[sorte]);
    reif.className = "ruhegarten-reif";
    ast.append(unreif, reif);
    return ast;
  }

  function pflanzen(szene, atlas, zufall) {
    const decke = ausschnitt(atlas, sprites.laubdecke);
    decke.className = "ruhegarten-decke";
    decke.style.objectPosition = (32 + zufall() * 36) + "% 40%";
    decke.style.setProperty("--garten-spiegel", zufall() < 0.5 ? "-1" : "1");
    szene.append(decke);

    const punkt = rahmenpunkt(zufall);
    const trieb = ausschnitt(atlas, sprites.trieb);
    trieb.className = "ruhegarten-trieb";
    trieb.style.left = punkt.x + "px";
    trieb.style.top = punkt.y + "px";
    trieb.style.setProperty("--garten-neigung", (-11 + zufall() * 22) + "deg");
    szene.append(trieb);

    const efeu = ["efeu1", "efeu2", "efeu3", "weinlaub"];
    const fruechte = ["mandarine", "zitrone", "gurke", "orange", "paprika", "himbeere"];
    const spitzen = [];
    // Ankerpunkt und Breite in Prozent, danach Auftritt, Wachstum und Neigung.
    const ranken = [
      [-7, -9, 36, 90, 150, -13], [32, -19, 34, 128, 180, 9], [69, -11, 37, 151, 196, -7],
      [-13, 30, 39, 197, 194, 31], [78, 20, 42, 226, 190, -41], [11, 19, 35, 249, 265, -21],
      [56, 22, 38, 282, 225, 15], [-10, 65, 40, 350, 190, 26], [72, 61, 43, 376, 191, -30],
      [7, 52, 37, 425, 218, -8], [46, 60, 35, 455, 211, 16], [25, 27, 38, 493, 224, 8]
    ];
    ranken.forEach(([links, oben, breite, beginn, dauer, neigung], index) => {
      const ranke = document.createElement("div");
      ranke.className = "ruhegarten-ranke";
      if (index < 5) { ranke.classList.add("ruhegarten-wind"); }
      const x = links + zufall() * 12 - 6;
      const y = oben + zufall() * 11 - 5;
      const w = breite + zufall() * 8 - 3;
      const start = beginn + zufall() * 20;
      const winkel = neigung + zufall() * 12 - 6;
      ranke.style.left = x + "%";
      ranke.style.top = y + "%";
      ranke.style.width = w + "%";
      ranke.style.setProperty("--garten-beginn", start + "s");
      ranke.style.setProperty("--garten-dauer", dauer + "s");
      ranke.style.setProperty("--garten-neigung", winkel + "deg");
      ranke.style.setProperty("--garten-wind", (8 + zufall() * 6) + "s");
      const art = efeu[Math.floor(zufall() * efeu.length)];
      const spiegel = zufall() < 0.5;
      const blatt = ausschnitt(atlas, sprites[art]);
      if (spiegel) { blatt.style.transform = "scaleX(-1)"; }
      ranke.append(blatt);
      if (index >= 2 && index < 8) {
        const sorte = fruechte.splice(Math.floor(zufall() * fruechte.length), 1)[0];
        ranke.append(reifendeFrucht(atlas, sorte, beginn + 113 + zufall() * 30, zufall));
      }
      szene.append(ranke);
      if (index >= 2 && index <= 8) {
        spitzen.push(...blattspitzen(art, x, y, w, winkel, spiegel, start + dauer + 28));
      }
    });
    return spitzen;
  }

  function kleintier(szene, atlas, art, breite, links, oben) {
    const tier = document.createElement("div");
    tier.className = "ruhegarten-kleintier";
    tier.dataset.art = art;
    Object.assign(tier.style, { width: breite + "px", left: links, top: oben });
    tier.append(ausschnitt(atlas, sprites[art]));
    szene.append(tier);
    return tier;
  }

  function kleintiere(szene, atlas, zufall) {
    const lampen = document.querySelectorAll("#statuspanel .statuslampe-licht");
    const linse = lampen[Math.floor(zufall() * lampen.length)]?.getBoundingClientRect();
    if (linse && linse.top >= 0 && linse.bottom < innerHeight) {
      const kaefer = kleintier(szene, atlas, "kaefer", 13, (linse.left - 19) + "px", (linse.top - 9) + "px");
      kaefer.animate([
        { opacity: 0, transform: "translate(-18px,-8px) rotate(15deg)" },
        { opacity: 1, transform: "translate(0,-6px) rotate(19deg)", offset: 0.19 },
        { opacity: 1, transform: "translate(16px,-9px) rotate(2deg)", offset: 0.46 },
        { opacity: 1, transform: "translate(31px,3px) rotate(54deg)", offset: 0.74 },
        { opacity: 0, transform: "translate(24px,24px) rotate(109deg)" }
      ], { delay: 114_000, duration: 18_000, fill: "both", easing: "ease-in-out" });
    }

    const schnecke = kleintier(szene, atlas, "schnecke", 32, (8 + zufall() * 24) + "%", "93%");
    schnecke.animate([
      { opacity: 0, transform: "translateX(-1vw)" },
      { opacity: 1, transform: "translateX(5vw)", offset: 0.26 },
      { opacity: 1, transform: "translateX(15vw)", offset: 0.78 },
      { opacity: 0, transform: "translateX(20vw)" }
    ], { delay: 416_000 + zufall() * 72_000, duration: 57_000, fill: "both" });

    const los = zufall();
    const flieger = los < 0.12 ? "libelle" : los < 0.63 ? "falter" : "hummel";
    const tier = kleintier(szene, atlas, flieger, flieger === "libelle" ? 51 : 31, "-7vw", "67%");
    const flug = tier.animate([
      { transform: "translate(0,0) rotate(-8deg)" },
      { transform: "translate(28vw,-13vh) rotate(-16deg)", offset: 0.29, easing: "ease-out" },
      { transform: "translate(46vw,-30vh) rotate(4deg)", offset: 0.48 },
      { transform: "translate(46vw,-30vh) rotate(4deg)", offset: 0.59, easing: "ease-in" },
      { transform: "translate(73vw,-19vh) rotate(13deg)", offset: 0.78 },
      { transform: "translate(119vw,-36vh) rotate(-9deg)" }
    ], {
      delay: 520_000 + zufall() * 136_000, duration: flieger === "libelle" ? 11_000 : 18_000,
      fill: "both", easing: "ease-in-out"
    });
    const zweitePose = sprites[flieger + "2"];
    if (zweitePose) {
      const wechsel = ausschnitt(atlas, zweitePose);
      wechsel.className = "ruhegarten-fluegelschlag";
      tier.append(wechsel);
      const { delay, duration } = flug.effect.getTiming();
      const takt = flieger === "libelle" ? 76 : 182;
      wechsel.animate([{ opacity: 0 }, { opacity: 1 }], {
        delay, duration: takt, iterations: Math.floor(duration / takt),
        easing: "steps(1,start)", direction: "alternate"
      });
    }
  }

  function capybaraQuerung(tier, gang, stand, ente, weg, takt, halt) {
    var gesamt = takt.duration;
    var laufanteil = (weg.laufzeit + (halt ? halt.dauer : 0)) / gesamt;
    var bewegung = [{ transform: weg.von, offset: 0 }];
    if (halt) {
      bewegung.push(
        { transform: halt.position, offset: halt.von },
        { transform: halt.position, offset: halt.bis }
      );
    }
    bewegung.push({ transform: weg.zum, offset: laufanteil }, { transform: weg.zum, offset: 1 });
    var animationen = [tier.animate(bewegung, takt)];

    var neutral = "translate3d(0,0,0)";
    var streifenende = "translate3d(-100%,0,0)";
    var wanderschritt = weg.laufzeit / weg.schritte;
    var gangbilder = [];
    var entenschritte = [];
    var tief = "translate3d(-50%,-92%,0) rotate(-4deg)";
    var hochEnte = "translate3d(-50%,-100%,0) rotate(3deg)";
    for (var schritt = 0; schritt < weg.schritte; schritt++) {
      if (halt && schritt === halt.schritt) {
        gangbilder.push({ transform: neutral, offset: halt.von }, { transform: neutral, offset: halt.bis });
      }
      var versatz = halt && schritt >= halt.schritt ? halt.dauer : 0;
      var von = (schritt * wanderschritt + versatz) / gesamt;
      var bis = ((schritt + 1) * wanderschritt + versatz) / gesamt;
      gangbilder.push(
        { transform: neutral, offset: von, easing: "steps(" + weg.rahmenzahl + ", end)" },
        { transform: streifenende, offset: bis }
      );
      if (ente) {
        entenschritte.push(
          { transform: tief, offset: von, easing: "ease-in-out" },
          { transform: hochEnte, offset: (von + bis) / 2, easing: "ease-in-out" }
        );
      }
    }
    // Während der Pause hinter der Bildkante wechseln keine Gangbilder.
    gangbilder.push({ transform: streifenende, offset: 1 });
    animationen.push(gang.animate(gangbilder, takt));
    if (stand && halt) {
      var blende = 125 / gesamt;
      var standbilder = [
        { opacity: 0, offset: 0 }, { opacity: 0, offset: halt.von },
        { opacity: 1, offset: halt.von + blende },
        { opacity: 1, offset: halt.bis - blende }, { opacity: 0, offset: halt.bis },
        { opacity: 0, offset: 1 }
      ];
      animationen.push(stand.animate(standbilder, takt));
      var weiterschauen = standbilder.map(function (bild) {
        return { opacity: 1 - bild.opacity, offset: bild.offset };
      });
      animationen.push(gang.animate(weiterschauen, takt));
    }
    if (ente) {
      entenschritte.push(
        { transform: tief, opacity: 1, offset: laufanteil },
        { transform: tief, opacity: 0, offset: 1 }
      );
      animationen.push(ente.animate(entenschritte, { duration: gesamt, fill: "forwards" }));
    }
    return animationen;
  }

  function ersteCapybaraQuerung(tier, gang, stand, ente, weg, wiederholung, halt, startzeit) {
    var animationsdauer = wiederholung.duration + (halt ? halt.dauer : 0);
    var erste = capybaraQuerung(tier, gang, stand, null, weg, {
      duration: animationsdauer, delay: startzeit, fill: "both"
    }, halt);
    erste[0].addEventListener("finish", function () {
      if (!tier.isConnected) { return; }
      erste.forEach(function (animation) { animation.cancel(); });
      if (stand) { stand.remove(); }
      if (ente) { ente.hidden = false; }
      capybaraQuerung(tier, gang, null, ente, weg, wiederholung, null);
    }, { once: true });
  }

  function capybaras(schicht, atlas, sprites, zufall) {
    var ansicht = schicht.clientWidth || innerWidth;
    var rahmenzahl = 12;
    var bildreihe = sprites.capybara;
    var bildbreite = bildreihe[2] / rahmenzahl;
    var anzahl = ansicht >= 960 && zufall() < 0.42 ? 2 : 1;
    var erstesErscheinen = 137000 + 71000 * zufall();
    var erstesEnde;
    var mitEnte = sprites.ente && zufall() < 0.2;

    for (var i = 0; i < anzahl; i++) {
      var tierbreite = Math.min(180, Math.max(86, ansicht * (0.117 + 0.034 * zufall())));
      var tierhoehe = tierbreite * bildreihe[3] / bildbreite;
      var richtung = zufall() < 0.5 ? 1 : -1;
      var links = -tierbreite - 16;
      var rechts = ansicht + 16;
      var start = richtung === 1 ? links : rechts;
      var ziel = richtung === 1 ? rechts : links;
      // Ein Gangzyklus verschiebt den Körper um die Schrittlänge der
      // Bildserie. So bleiben die aufgesetzten Pfoten möglichst ruhig.
      var schritte = Math.max(1, Math.round((rechts - links) / (tierbreite * 0.22)));
      var laufzeit = Math.min(60000, Math.max(25000, schritte * (760 + 210 * zufall())));
      var gesamtdauer = laufzeit + 40000 + zufall() * 80000;
      var startzeit = i === 0 ? erstesErscheinen : erstesEnde + 8000 + zufall() * 17000;
      var weg = {
        von: "translate3d(" + start + "px,0,0)", zum: "translate3d(" + ziel + "px,0,0)",
        schritte: schritte, laufzeit: laufzeit, rahmenzahl: rahmenzahl
      };

      var tier = document.createElement("div");
      tier.className = "ruhegarten-capybara";
      Object.assign(tier.style, {
        position: "absolute", left: "0", bottom: (2 + i * 7) + "px",
        width: tierbreite + "px", height: tierhoehe + "px", pointerEvents: "none",
        transform: weg.von
      });
      var figur = document.createElement("div");
      Object.assign(figur.style, {
        position: "absolute", inset: "0", transform: "scaleX(" + richtung + ")"
      });
      var schatten = document.createElement("div");
      Object.assign(schatten.style, {
        position: "absolute", inset: "auto 8% 0 7%", height: "12%",
        background: "radial-gradient(ellipse, #10170dbc, #18211360 41%, transparent 72%)"
      });
      var clip = document.createElement("div");
      Object.assign(clip.style, { position: "absolute", inset: "0", overflow: "hidden" });
      var gang = ausschnitt(atlas, bildreihe);
      gang.className = "ruhegarten-capybara-fell";
      Object.assign(gang.style, {
        position: "absolute", left: "0", top: "0", height: "100%",
        width: (100 * rahmenzahl) + "%", maxWidth: "none"
      });
      clip.append(gang);
      figur.append(schatten, clip);
      var stand = null;
      var halt = null;
      if (i === 0 && sprites.capybara_stand) {
        stand = ausschnitt(atlas, sprites.capybara_stand);
        stand.className = "ruhegarten-capybara-stand";
        Object.assign(stand.style, { position: "absolute", inset: "0", width: "100%", height: "100%", opacity: "0" });
        figur.append(stand);
        var dauer = 1800 + 700 * zufall();
        var stoppschritt = Math.round(schritte * (0.42 + 0.13 * zufall()));
        var zeitpunkt = laufzeit / schritte * stoppschritt;
        var animationsdauer = gesamtdauer + dauer;
        var standort = start + (ziel - start) * stoppschritt / schritte;
        halt = {
          dauer: dauer, schritt: stoppschritt, position: "translate3d(" + standort + "px,0,0)",
          von: zeitpunkt / animationsdauer, bis: (zeitpunkt + dauer) / animationsdauer
        };
      }
      var ente = null;
      if (i === 0 && mitEnte) {
        ente = ausschnitt(atlas, sprites.ente);
        ente.className = "ruhegarten-capybara-ente";
        ente.hidden = true;
        Object.assign(ente.style, {
          position: "absolute", width: "13%", height: "auto", left: "80.5%", top: "17%",
          transformOrigin: "50% 91%"
        });
        figur.append(ente);
      }
      tier.append(figur);
      schicht.append(tier);
      var takt = { duration: gesamtdauer, delay: 0, iterations: Infinity, fill: "backwards" };
      if (i === 0) { erstesEnde = startzeit + laufzeit + (halt ? halt.dauer : 0); }
      if (stand || ente) {
        ersteCapybaraQuerung(tier, gang, stand, ente, weg, takt, halt, startzeit);
      } else {
        takt.delay = startzeit;
        capybaraQuerung(tier, gang, null, null, weg, takt, null);
      }
    }
  }

  function blattspitzen(art, x, y, breite, winkel, spiegel, fertig) {
    // Am Foto vermessene Blattspitzen und daneben liegende Blattfarben.
    const tipps = {
      efeu1: [[.267, .966, "122 158 38"], [.668, .879, "146 168 27"]],
      efeu2: [[.406, .983, "136 165 88"], [.151, .915, "126 157 21"]],
      efeu3: [[.425, .988, "84 124 4"], [.786, .871, "161 185 56"]],
      weinlaub: [[.836, .846, "98 122 1"], [.539, .827, "85 113 0"]]
    };
    const w = innerWidth * breite / 100;
    const h = w * sprites[art][3] / sprites[art][2];
    const rad = winkel * Math.PI / 180;
    return tipps[art].map(([u, v, farbe]) => {
      const quer = ((spiegel ? 1 - u : u) - .5) * w;
      const tief = v * h;
      return {
        x: innerWidth * x / 100 + w / 2 + quer * Math.cos(rad) - tief * Math.sin(rad),
        y: innerHeight * y / 100 + quer * Math.sin(rad) + tief * Math.cos(rad),
        farbe, fertig
      };
    }).filter(spitze => spitze.x > 8 && spitze.x < innerWidth - 8
      && spitze.y > 50 && spitze.y < innerHeight - 38);
  }

  function regenfenster(szene, zufall, spitze) {
    const fenster = document.createElement("div");
    fenster.className = "ruhegarten-regenfenster";
    const breite = Math.min(110, innerWidth * .40);
    const hoehe = Math.min(146, innerHeight * .30);
    const x = spitze?.x ?? innerWidth * (.32 + zufall() * .28);
    const y = spitze ? spitze.y + 18 : innerHeight * (.32 + zufall() * .24);
    Object.assign(fenster.style, {
      width: breite + "px", height: hoehe + "px",
      left: Math.round(x - breite / 2) + "px",
      top: Math.round(y - hoehe / 2) + "px"
    });
    szene.append(fenster);
    return { fenster, breite, hoehe };
  }

  function regenlage({ fenster, breite, hoehe }, wind, nah, zufall) {
    // Gleicher Seitenwind, verschiedene Endgeschwindigkeiten in m/s.
    const fall = nah ? 6.7 : 4.3;
    const projektion = nah ? 139 : 94;
    const neigung = wind / fall;
    const rand = Math.ceil(hoehe * Math.abs(neigung) + 10);
    const periode = Math.max(78, Math.ceil(hoehe * .74));
    const canvas = document.createElement("canvas");
    canvas.width = Math.ceil((breite + rand * 2) / 2);
    canvas.height = Math.ceil((hoehe + periode) / 2);
    const pinsel = canvas.getContext("2d");
    const halbePeriode = periode / 2;
    const tempo = fall * projektion;
    const striche = nah ? 21 : 18;
    for (let i = 0; i < striche; i++) {
      const x = zufall() * canvas.width;
      const y = zufall() * halbePeriode;
      // Die Streifenlänge entspricht dem Weg während kurzer Belichtung.
      const spur = tempo * (.011 + zufall() * .016) / 2;
      const alpha = (nah ? .42 : .24) + zufall() * (nah ? .55 : .48);
      const farbe = "rgb(235 248 255 / " + alpha + ")";
      pinsel.lineWidth = (nah ? .69 : .39) + zufall() * .3;
      for (let versatz = y - halbePeriode; versatz < canvas.height; versatz += halbePeriode) {
        // Die Vorgängerperiode nur zeichnen, wenn die Spur bis ins Bild reicht.
        // Ein Pixel Reserve für die Kantenglättung, Zufallsfolge bleibt gleich.
        if (versatz + spur < -1) { continue; }
        const schein = pinsel.createLinearGradient(0, versatz, 0, versatz + spur);
        schein.addColorStop(0, "transparent");
        schein.addColorStop(.37, "rgb(228 246 252 / " + alpha * .38 + ")");
        schein.addColorStop(.82, farbe);
        schein.addColorStop(1, "transparent");
        pinsel.strokeStyle = schein;
        pinsel.beginPath();
        pinsel.moveTo(x, versatz);
        pinsel.lineTo(x, versatz + spur);
        pinsel.stroke();
      }
    }

    const lage = document.createElement("div");
    lage.className = "ruhegarten-regenlage";
    lage.style.transform = "skewX(" + Math.atan(neigung) + "rad)";
    Object.assign(canvas.style, {
      width: (canvas.width * 2) + "px", height: (canvas.height * 2) + "px",
      left: -rand + "px", top: -periode + "px"
    });
    lage.append(canvas);
    fenster.append(lage);
    const umlauf = periode / tempo * 1000;
    const bilder = Math.max(2, Math.round(umlauf * 30 / 1000));
    canvas.animate(
      [{ transform: "translateY(0)" }, { transform: "translateY(" + periode + "px)" }],
      { duration: umlauf, easing: "steps(" + bilder + ",end)", iterations: Infinity }
    );
    return lage;
  }

  function regenblende(lage, deckkraft, fertig) {
    const vorher = Number(getComputedStyle(lage).opacity);
    lage.getAnimations().forEach(animation => animation.cancel());
    lage.style.opacity = deckkraft;
    const blende = lage.animate([{ opacity: vorher }, { opacity: deckkraft }], {
      duration: 9_000, easing: "ease-in-out"
    });
    if (fertig) { blende.addEventListener("finish", fertig, { once: true }); }
  }

  function blattwasser(szene, spitze, regenrate, zufall) {
    // Tropfengewicht beim Ablösen nach effektiver Kontaktlinie und
    // Oberflächenspannung. Zufluss = Regenhöhe pro Zeit mal Blattfläche.
    const g = 9.81;
    const wasserdichte = 998;
    const spannung = .0728;
    const haftung = .0008 + zufall() * .0006;
    const volumen = 2 * Math.PI * haftung * spannung / (wasserdichte * g);
    const durchmesser = 2 * Math.cbrt(3 * volumen / (4 * Math.PI));
    const sammeln = 1000 * volumen / (regenrate / 3_600_000 * (.003 + zufall() * .004));
    const projektion = Math.min(1550, 900 + innerWidth * .45);
    const fallweg = Math.min(innerHeight - spitze.y - 8, 43 + zufall() * 49);
    // Die Fallbahn bleibt parabelförmig und wird in leichter Zeitlupe abgespielt.
    const fallDauer = Math.sqrt(2 * fallweg / (g * projektion)) * 2600;
    const warten = 1500 + zufall() * 5600;
    const dauer = sammeln + fallDauer + warten;
    const amBlatt = sammeln / dauer;
    const unten = (sammeln + fallDauer) / dauer;

    const tropfen = document.createElement("span");
    tropfen.className = "ruhegarten-tropfen";
    tropfen.setAttribute("data-ruhegarten-tropfen", "");
    Object.assign(tropfen.style, {
      left: spitze.x + "px", top: spitze.y + "px",
      width: durchmesser * projektion + "px",
      height: durchmesser * projektion * 1.18 + "px"
    });
    tropfen.style.setProperty("--garten-brechung", "rgb(" + spitze.farbe + " / .86)");
    szene.append(tropfen);
    tropfen.animate([
      { opacity: 0, transform: "translateX(-50%) scale(.12)", offset: 0, easing: "ease-out" },
      { opacity: .76, transform: "translateX(-50%) scale(.62)", offset: amBlatt * .3, easing: "ease-out" },
      { opacity: 1, transform: "translateX(-50%) scale(1,1.08)", offset: amBlatt,
        easing: "cubic-bezier(.333,0,.667,.333)" },
      { opacity: 0, transform: "translate(-50%," + fallweg + "px) scale(.92)", offset: unten },
      { opacity: 0, transform: "translate(-50%," + fallweg + "px) scale(.92)", offset: 1 }
    ], { duration: dauer, delay: zufall() * 4300, fill: "backwards", iterations: Infinity });
    return tropfen;
  }

  function tierpause(streifen, pausiert) {
    if (pausiert) {
      const blende = streifen.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 2200, fill: "forwards" });
      blende.addEventListener("finish", () => {
        if (!streifen.isConnected) { return; }
        blende.cancel();
        streifen.getAnimations({ subtree: true }).forEach(animation => animation.pause());
        streifen.hidden = true;
      }, { once: true });
    } else {
      streifen.hidden = false;
      streifen.getAnimations({ subtree: true }).forEach(animation => animation.play());
      streifen.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 2400 });
    }
  }

  function planeRegen(szene, laufstreifen, spitzen, zufall, signal) {
    // Die gerenderte Laubdeckung wurde an fünf Seeds pro Ansicht gemessen.
    // Die schmale und hohe Ansicht wird später dicht als eine breite.
    const breit = Math.min(1, Math.max(0, innerWidth / innerHeight - .5));
    const niesel = Math.round(706 - 170 * breit) * 1000;
    const dichter = Math.round(753 - 55 * breit) * 1000;
    const schauer = 843_000 + Math.round(zufall() * 16_000);
    const feucht = zufall() >= .27;
    const kräftig = zufall() < .72;
    const wind = (.53 + zufall() * .94) * (zufall() < .5 ? -1 : 1);
    const ende = schauer + (kräftig ? 52_000 + zufall() * 32_000 : 110_000 + zufall() * 145_000);
    let tropfen;
    let lichtstelle;
    let fenster;
    let fern;
    let nah;
    const timer = [];
    const spaeter = (zeit, arbeit) => timer.push(setTimeout(() => {
      if (szene.isConnected && !signal.aborted) { arbeit(); }
    }, zeit));
    signal.addEventListener("abort", () => timer.forEach(id => clearTimeout(id)), { once: true });

    function phase(deckung, regen) {
      szene.dataset.ruhegartenDeckung = String(deckung);
      szene.dataset.ruhegartenRegen = String(regen);
    }
    function tropfstelle(zeit, rate) {
      const frei = spitzen.filter(spitze => spitze.fertig * 1000 <= zeit
        && (!lichtstelle || Math.hypot(lichtstelle.x - spitze.x, lichtstelle.y - spitze.y) < 48));
      if (!frei.length) { return; }
      if (tropfen) {
        tropfen.getAnimations().forEach(animation => animation.cancel());
        tropfen.remove();
      }
      const spitze = frei[Math.floor(zufall() * frei.length)];
      tropfen = blattwasser(szene, spitze, rate, zufall);
    }

    phase(0, 0);
    spaeter(niesel, () => {
      phase(50, feucht ? 1 : 0);
      if (!feucht) { return; }
      verdichteLaub(szene, false);
      const spitzenImLicht = spitzen.filter(spitze => spitze.fertig * 1000 <= niesel
        && spitze.x > 65 && spitze.x < innerWidth - 65 && spitze.y < innerHeight - 98);
      lichtstelle = spitzenImLicht[Math.floor(zufall() * spitzenImLicht.length)];
      fenster = regenfenster(szene, zufall, lichtstelle);
      fern = regenlage(fenster, wind, false, zufall);
      regenblende(fern, .42);
      tropfstelle(niesel, 2.4);
    });
    spaeter(dichter, () => {
      phase(70, feucht ? 2 : 0);
      if (!feucht) { return; }
      verdichteLaub(szene, false);
      nah = regenlage(fenster, wind, true, zufall);
      regenblende(nah, .56);
      tropfstelle(dichter, 5.5);
    });
    spaeter(schauer - 4400, () => {
      if (feucht) { tierpause(laufstreifen, true); }
    });
    spaeter(schauer, () => {
      phase(98, feucht ? (kräftig ? 3 : 2) : 0);
      if (!feucht || !kräftig) { return; }
      regenblende(fern, .65);
      regenblende(nah, .87);
      tropfstelle(schauer, 9.2);
    });
    spaeter(ende, () => {
      phase(98, 0);
      if (!feucht) { return; }
      regenblende(fern, 0);
      regenblende(nah, 0, () => {
        fenster.fenster.getAnimations({ subtree: true }).forEach(a => a.cancel());
        fenster.fenster.querySelectorAll("canvas").forEach(canvas => { canvas.width = canvas.height = 0; });
        fenster.fenster.remove();
        if (laufstreifen.isConnected) { tierpause(laufstreifen, false); }
      });
      if (tropfen) {
        spaeter(62_000, () => {
          tropfen.getAnimations().forEach(a => a.cancel());
          tropfen.remove();
        });
      }
    });
  }

  function gestalte(szene, atlas, zufall, signal) {
    const spitzen = pflanzen(szene, atlas, zufall);
    const laufstreifen = document.createElement("div");
    laufstreifen.className = "ruhegarten-laufstreifen";
    capybaras(laufstreifen, atlas, sprites, zufall);
    szene.append(laufstreifen);
    kleintiere(szene, atlas, zufall);
    planeRegen(szene, laufstreifen, spitzen, zufall, signal);
  }

  for (const ereignis of ["pointermove", "pointerdown", "touchstart", "keydown", "click", "wheel",
    "scroll", "resize", "focusin", "focusout", "hashchange", "popstate"]) {
    addEventListener(ereignis, aufwecken, { capture: true, passive: true });
  }
  document.addEventListener("close", aufwecken, true);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) { pausieren(); }
    else { aufwecken(); }
  });
  bewegung.addEventListener("change", () => {
    if (bewegung.matches) { pausieren(); }
    else { aufwecken(); }
  });
  pflanzenSchalten = an => {
    if (an === aktiv) { return; }
    aktiv = an;
    if (aktiv) { aufwecken(); } else { pausieren(); }
  };
  addEventListener("pagehide", () => { aktiv = false; pausieren(); });
  addEventListener("pageshow", aufwecken);
})();
