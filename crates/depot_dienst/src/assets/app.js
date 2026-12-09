"use strict";
(function () {
  // Änderungen bleiben im Formular; insbesondere kein Schlüssel in Browser-Speichern.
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
    if (status) { textSetzen(status, neu ? "Noch nicht gespeichert. Bitte unten speichern, damit deine Änderungen gelten." : "Keine ungespeicherten Änderungen in diesem Formular."); }
    var knopf = f.querySelector("[data-speichern-hervorheben]");
    if (knopf) {
      if (!normalerSpeichertext.has(knopf)) { normalerSpeichertext.set(knopf, knopf.textContent); }
      knopf.classList.toggle("primaer", neu);
      textSetzen(knopf, neu ? "Änderungen speichern" : normalerSpeichertext.get(knopf));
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
  // Doppelklicks: Ein abgesendetes Formular sperrt seinen Knopf. Der Dienst lehnt doppelte
  // Aufträge ohnehin ab; so sieht man sofort, dass der Klick angekommen ist.
  document.addEventListener("submit", function (e) {
    if (e.target.dataset.kiBudget !== undefined || e.target.dataset.jahresrahmenForm !== undefined) { return; }
    if (andererStart) { e.preventDefault(); return; }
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
      if (b.dataset.gesendet) { e.preventDefault(); return; }
      gehtWeg = true;
      b.dataset.gesendet = b.textContent;
      setTimeout(function () { b.disabled = true; b.textContent = "wird gesendet …"; }, 0);
    }
  }, true);
  // Eine Verbindungsprüfung gilt für jede Seite, auch Bestätigung und Protokoll.
  var banner = document.getElementById("getrennt");
  var herz = document.getElementById("herz");
  var dienstBereit = false;
  var herzVerbindung = null;
  function zeigeHerz() {
    if (!herz) { return; }
    var zustand = herzVerbindung || (dienstBereit ? "gut" : "offen");
    var text = zustand === "gut" ? "Dienst erreichbar" : "Dienststatus wird geprüft";
    if (zustand === "halt") {
      text = updateWartetSeit === null ? "Verbindung unterbrochen" : "Neustart noch nicht bestätigt";
    }
    herz.setAttribute("data-zustand", zustand);
    herz.setAttribute("aria-label", text);
    herz.setAttribute("title", text);
  }
  function kopfaussagen() {
    var ziel = document.getElementById("kopffiguren");
    var daten = document.querySelector('#betriebsleiste [data-figuren]');
    if (!ziel || !daten) { return; }
    var blind = document.querySelector("[data-blindentscheidung]");
    var denkt = daten.getAttribute("data-denkt");
    var pose = blind ? "dran" : daten.getAttribute("data-otter");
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
      if (blase.textContent !== satz) { blase.textContent = satz; }
      var titel = daten.getAttribute("data-" + wer + "-titel");
      if (titel) { blase.setAttribute("title", titel); }
    });
  }
  kopfaussagen();
  var marke = document.querySelector("[data-start]");
  var start = marke ? marke.getAttribute("data-start") : null;
  var neuladen = false;
  var updateErwartetSeit = new URL(window.location.href).searchParams.get("m") === "update" ? Date.now() : null;
  var updateWartetSeit = null;
  var updateFrist = 180000;
  var pausiert = false;
  var generation = 0;
  var geldVerbindung = 0;
  var timer = new Set();
  var anfragen = new Set();
  function planeAbruf(f, ms) {
    if (pausiert || neuladen) { return; }
    var id = setTimeout(function () { timer.delete(id); f(); }, ms);
    timer.add(id);
  }
  async function lade(url) {
    var steuerung = new AbortController();
    anfragen.add(steuerung);
    var frist = setTimeout(function () { steuerung.abort(); }, 5000);
    try {
      var r = await fetch(url, { cache: "no-store", credentials: "same-origin", signal: steuerung.signal });
      if (!r.ok) { throw new Error(String(r.status)); }
      return await r.text();
    } finally {
      clearTimeout(frist);
      anfragen.delete(steuerung);
    }
  }
  function kennung(t) {
    var m = /data-start="([^"]*)"/.exec(t);
    return m ? m[1] : null;
  }
  function wiederverbindungsziel() {
    // Die Position und fachliche Parameter bleiben erhalten, die alte Rückmeldung entfällt.
    var ziel = new URL(window.location.href);
    ziel.searchParams.delete("m");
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
      banner.textContent = "Der erfolgreiche Neustart ist noch nicht bestätigt. Prüfe das DepotSchlopf-Fenster auf eine Fehlermeldung. Wenn es geschlossen ist, starte DepotSchlopf.cmd erneut.";
    }
    banner.hidden = false;
  }
  async function verbindung() {
    var g = generation;
    var fehler = false;
    try {
      var t = await lade("/teil/status");
      if (g !== generation || pausiert) { return; }
      var neu = kennung(t);
      if (!neu) { throw new Error("Startkennung fehlt"); }
      // Ältere Rückfallstände kennen nur data-start; sie bleiben erreichbar.
      if (t.indexOf('data-update-laeuft="ja"') !== -1 && updateErwartetSeit === null) {
        updateErwartetSeit = Date.now();
      }
      var bereit = t.indexOf('data-bereit="nein"') === -1;
      if (!bereit) {
        if (updateWartetSeit === null) { updateWartetSeit = Date.now(); }
        zeigeUpdateWartezeit();
        return;
      }
      if (t.indexOf('data-update-laeuft="nein"') !== -1) {
        updateErwartetSeit = null;
      }
      if (herzVerbindung) { geldVerbindung += 1; }
      herzVerbindung = null;
      dienstBereit = true;
      zeigeHerz();
      var updateBestaetigt = updateWartetSeit !== null;
      updateWartetSeit = null;
      banner.removeAttribute("data-update-wartet");
      if (andererStart || updateBestaetigt || (start && neu !== start)) {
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
          // Derselbe Anker kann bei replace() eine Navigation im selben Dokument sein.
          if (ziel === window.location.pathname + window.location.search + window.location.hash) {
            window.location.reload();
          } else {
            window.location.replace(ziel);
          }
          neuladen = true;
        }
      } else {
        start = neu;
        banner.hidden = true;
      }
    } catch (_) {
      if (g !== generation || pausiert) { return; }
      fehler = true;
      if (updateWartetSeit === null && updateErwartetSeit !== null) {
        updateWartetSeit = updateErwartetSeit;
      }
      if (updateWartetSeit !== null) { zeigeUpdateWartezeit(); return; }
      banner.removeAttribute("data-update-wartet");
      herzVerbindung = "halt";
      zeigeHerz();
      banner.textContent = "Verbindung zu DepotSchlopf unterbrochen. Die Seite versucht es automatisch erneut. Lass das DepotSchlopf-Fenster offen.";
      banner.hidden = false;
    } finally {
      if (g === generation) { planeAbruf(verbindung, fehler ? 5000 : 2000); }
    }
  }
  function konsolePosition(d, vorher) {
    var pre = d.querySelector("pre.konsole");
    if (!pre || !d.open) { return; }
    pre.scrollTop = vorher == null || vorher.unten ? pre.scrollHeight : vorher.scrollTop;
  }
  document.querySelectorAll("details[open]").forEach(function (d) { konsolePosition(d, null); });
  document.addEventListener("toggle", function (e) {
    var d = e.target;
    if (!(d instanceof HTMLDetailsElement) || !d.open || d.dataset.konsoleGeoeffnet) { return; }
    d.dataset.konsoleGeoeffnet = "ja";
    konsolePosition(d, null);
  }, true);
  function geldwerte(ziel) {
    return ziel.querySelectorAll("[data-wert][data-schluessel]");
  }
  function geldwechsel(element, von, bis, bewegung) {
    var endtext = element.textContent;
    element.classList.add(bis > von ? "steigt" : "faellt");
    if (bewegung.matches) { return; }
    var format = new Intl.NumberFormat("de-DE", {style:"currency", currency:"EUR"});
    var beginn = performance.now();
    element.textContent = format.format(von / 100);
    function schritt(jetzt) {
      if (!element.isConnected) { return; }
      var anteil = (jetzt - beginn) / 600;
      if (anteil >= 1 || bewegung.matches) { element.textContent = endtext; return; }
      element.textContent = format.format(Math.round(von + (bis - von) * anteil) / 100);
      requestAnimationFrame(schritt);
    }
    requestAnimationFrame(schritt);
  }
  var teile = Array.from(document.querySelectorAll("[data-teil]")).map(function (ziel) {
    var url = ziel.getAttribute("data-teil");
    var depot = url.startsWith("/teil/depot?");
    var papierpruefungen = url === "/teil/papierpruefungen";
    var statuspanel = url.split("?")[0] === "/teil/statuspanel";
    var zuletzt = null;
    var geldstand = null;
    return async function hole() {
      var g = generation;
      var fehler = false;
      try {
        var abfrage = url;
        if (depot) {
          var stand = ziel.querySelector("[data-depot-stand]");
          if (stand) { abfrage += "&stand=" + encodeURIComponent(stand.dataset.depotStand); }
        }
        var t = await lade(abfrage);
        if (g !== generation || pausiert || neuladen) { return; }
        var neu = kennung(t);
        // Der zentrale Verbindungstest wartet auf die Bestätigung und lädt genau einmal neu.
        if (start && neu && neu !== start) { return; }
        var geldKennung = generation + "/" + geldVerbindung;
        var geldAnimation = geldstand === geldKennung && !herzVerbindung;
        geldstand = herzVerbindung ? null : geldKennung;
        if ((!depot || t) && t !== zuletzt) {
          var fokus = document.activeElement;
          var geldbewegung = papierpruefungen && ziel.querySelector("form#geldbewegung");
          if (geldbewegung && (geldbewegung.contains(fokus) || istGeaendert(geldbewegung))) { return; }
          var fokusImTeil = (papierpruefungen || statuspanel) && fokus && ziel.contains(fokus);
          var fokusId = fokusImTeil ? fokus.id : "";
          var klappengruppe = statuspanel && fokusImTeil && fokus.closest(".statusklappe")
            ? fokus.closest(".statuspanel-gruppe") : null;
          var haltlampe = klappengruppe && klappengruppe.querySelector(".statuslampe[id]");
          var werte = new Map();
          if (geldAnimation) {
            geldwerte(ziel).forEach(function (e) {
              werte.set(e.dataset.schluessel, Number(e.dataset.wert));
            });
          }
          var protokolle = new Map();
          ziel.querySelectorAll("details[id]").forEach(function (d) {
            var pre = d.querySelector("pre.konsole");
            protokolle.set(d.id, {
              offen: d.open,
              geoeffnet: d.dataset.konsoleGeoeffnet,
              position: pre && d.open ? {
                unten: pre.scrollHeight - pre.scrollTop - pre.clientHeight < 20,
                scrollTop: pre.scrollTop
              } : null
            });
          });
          ziel.innerHTML = t;
          if (werte.size) {
            var bewegung = window.matchMedia("(prefers-reduced-motion: reduce)");
            geldwerte(ziel).forEach(function (e) {
              var von = werte.get(e.dataset.schluessel);
              var bis = Number(e.dataset.wert);
              if (Number.isSafeInteger(von) && Number.isSafeInteger(bis) && von !== bis) {
                geldwechsel(e, von, bis, bewegung);
              }
            });
          }
          if (url.split("?")[0] === "/teil/kopf") { kopfaussagen(); }
          zuletzt = t;
          ziel.querySelectorAll("details[id]").forEach(function (d) {
            var vorher = protokolle.get(d.id);
            if (vorher) { d.open = vorher.offen; }
            if (d.open || (vorher && vorher.geoeffnet)) { d.dataset.konsoleGeoeffnet = "ja"; }
            konsolePosition(d, vorher && vorher.position);
          });
          if ((fokusId || haltlampe) && document.activeElement === document.body) {
            var ersatz = fokusId ? document.getElementById(fokusId) : null;
            if (haltlampe && (!ersatz || !ersatz.getClientRects().length)) {
              var neueLampe = document.getElementById(haltlampe.id);
              ersatz = neueLampe && neueLampe.querySelector("summary");
            }
            if (ersatz && ziel.contains(ersatz) && !ersatz.matches(":disabled, [aria-disabled='true']") && ersatz.getClientRects().length) {
              ersatz.focus({preventScroll:true});
            }
          }
        }
      } catch (_) { fehler = true; geldstand = null; }
      finally { if (g === generation) { planeAbruf(hole, fehler ? 5000 : 2000); } }
    };
  });
  function starte() {
    planeAbruf(verbindung, 0);
    teile.forEach(function (f) { planeAbruf(f, 2000); });
  }
  window.addEventListener("pagehide", function () {
    pausiert = true;
    generation += 1;
    timer.forEach(function (id) { clearTimeout(id); });
    timer.clear();
    anfragen.forEach(function (a) { a.abort(); });
  });
  window.addEventListener("pageshow", function (e) {
    gehtWeg = false;
    document.querySelectorAll("button[data-gesendet]").forEach(function (b) {
      b.textContent = b.dataset.gesendet;
      delete b.dataset.gesendet;
      b.disabled = false;
    });
    formulare().forEach(zeige);
    if (e.persisted) { pausiert = false; generation += 1; starte(); }
  });
  starte();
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
