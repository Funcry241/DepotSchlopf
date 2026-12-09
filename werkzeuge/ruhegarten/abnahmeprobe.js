// Unabhängige Abnahmeprobe Ruhegarten (Dachs). Prüft den Garten von außen.
// Aufruf: node abnahmeprobe.js http://localhost:47410 [ausgabeordner]
// Voraussetzung: laufender Dienst mit Testdaten (Papier), Playwright vorinstalliert.
// Annahmen, die nach Maus' PR anzupassen sind (Selektoren):
const GARTEN = '[data-ruhegarten]';          // Overlay-Wurzel des Gartens
const LAMPE = '.statuslampe-licht';           // echte LED-Linsen
const RUHE_MS = 60_000;                       // erste Blätter nach Leerlauf
const ENDE_MS = 15 * 60_000;                  // dichte Deckung

const { chromium } = require('playwright');
const fs = require('fs');
const basis = process.argv[2] || 'http://localhost:47410';
const aus = process.argv[3] || '/tmp/garten-probe';
fs.mkdirSync(aus, { recursive: true });

const ergebnisse = [];
function pruefe(name, ok, info = '') {
  ergebnisse.push({ name, ok, info });
  console.log(`${ok ? 'OK  ' : 'FEHL'} ${name}${info ? ' · ' + info : ''}`);
}

async function seite(browser, pfad, opts = {}) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, ...opts });
  const p = await ctx.newPage();
  await p.clock.install();
  await p.goto(basis + pfad);
  return { ctx, p };
}
const sichtbar = p => p.evaluate(s => {
  const g = document.querySelector(s);
  if (!g) return false;
  const st = getComputedStyle(g);
  return st.display !== 'none' && st.visibility !== 'hidden' && Number(st.opacity) > 0.01 && g.childElementCount > 0;
}, GARTEN);

(async () => {
  const browser = await chromium.launch();

  // 1 kein Start vor Ruhezeit, Start danach
  {
    const { ctx, p } = await seite(browser, '/papier/');
    await p.clock.runFor(RUHE_MS - 5_000);
    pruefe('kein Garten vor Ruhezeit', !(await sichtbar(p)));
    await p.clock.runFor(10_000 + 30_000);
    pruefe('Garten nach Ruhezeit', await sichtbar(p));
    await ctx.close();
  }

  // 2 Abbau bei jeder Eingabeart, Eingabe bleibt wirksam
  for (const art of ['maus', 'taste', 'rad', 'touch']) {
    const { ctx, p } = await seite(browser, '/papier/', art === 'touch' ? { hasTouch: true } : {});
    await p.clock.runFor(RUHE_MS + 60_000);
    const vorher = await sichtbar(p);
    if (art === 'maus') await p.mouse.move(400, 300);
    if (art === 'taste') await p.keyboard.press('Shift');
    if (art === 'rad') await p.mouse.wheel(0, 40);
    if (art === 'touch') await p.touchscreen.tap(5, 5);
    await p.evaluate(() => new Promise(r => requestAnimationFrame(() => r())));
    pruefe(`Abbau vor nächstem Paint (${art})`, vorher && !(await sichtbar(p)));
    await ctx.close();
  }

  // 3 Ausschluss: Freigabeseiten, Dialog, Fokus, reduced motion
  for (const pfad of ['/echt/ki-budget', '/echt/jahresrahmen', '/papier/jahresrahmen']) {
    const { ctx, p } = await seite(browser, pfad);
    await p.clock.runFor(ENDE_MS);
    pruefe(`kein Garten auf ${pfad}`, !(await sichtbar(p)));
    await ctx.close();
  }
  {
    const { ctx, p } = await seite(browser, '/papier/');
    await p.evaluate(() => { const d = document.createElement('dialog'); document.body.append(d); d.show(); });
    await p.clock.runFor(RUHE_MS + 60_000);
    pruefe('kein Garten bei offenem Dialog', !(await sichtbar(p)));
    await ctx.close();
  }
  {
    const { ctx, p } = await seite(browser, '/papier/');
    await p.evaluate(() => { const i = document.createElement('input'); document.body.append(i); i.focus(); });
    await p.clock.runFor(RUHE_MS + 60_000);
    pruefe('kein Garten bei Fokus im Feld', !(await sichtbar(p)));
    await ctx.close();
  }
  {
    const { ctx, p } = await seite(browser, '/papier/', { reducedMotion: 'reduce' });
    await p.clock.runFor(ENDE_MS);
    pruefe('kein Garten bei reduced motion', !(await sichtbar(p)));
    await ctx.close();
  }

  // 3b bei Not-Halt oder Bereichshalt wächst nichts (Statuspanel-Teil abgefangen, laut Maus #706)
  for (const id of ['statuslampe-nothalt', 'statuslampe-halt']) {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    await ctx.route('**/teil/statuspanel*', async route => {
      const r = await route.fetch();
      let html = await r.text();
      html = html.replace(new RegExp(`(id="${id}" class="statuslampe) statuslampe--[a-z]+`), '$1 statuslampe--halt');
      await route.fulfill({ response: r, body: html });
    });
    const p = await ctx.newPage();
    await p.clock.install();
    // Not-Halt-Lampe gibt es nur auf der gemeinsamen Startseite (Biber #743)
    await p.goto(basis + (id === 'statuslampe-nothalt' ? '/' : '/papier/'));
    await p.evaluate(i => { const l = document.getElementById(i); if (l) { l.className = 'statuslampe statuslampe--halt'; } }, id);
    const gesetzt = await p.evaluate(i => document.getElementById(i)?.classList.contains('statuslampe--halt') === true, id);
    pruefe(`Vorbedingung: ${id} steht auf Halt`, gesetzt);
    await p.clock.runFor(ENDE_MS);
    pruefe(`kein Garten bei ${id} aktiv`, !(await sichtbar(p)));
    await ctx.close();
  }

  // 4 Lampen bleiben sichtbar und vorn (Elemente an der Linsenmitte sind die Linse selbst)
  {
    const { ctx, p } = await seite(browser, '/papier/');
    await p.clock.runFor(ENDE_MS);
    const frei = await p.evaluate(s => [...document.querySelectorAll(s)].every(l => {
      const r = l.getBoundingClientRect();
      const e = document.elementsFromPoint(r.x + r.width / 2, r.y + r.height / 2);
      const garten = document.querySelector('[data-ruhegarten]');
      const erster = e.find(x => getComputedStyle(x).visibility !== 'hidden');
      return erster === l || l.contains(erster) || !(garten && garten.contains(erster));
    }), LAMPE);
    pruefe('LED-Linsen schauen durch', frei);
    await p.screenshot({ path: `${aus}/endzustand-hell.png` });
    await ctx.close();
  }

  // 5 Speicher über zehn Zyklen, CPU im Endzustand (echte Zeit, kein Fake-Clock)
  {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const p = await ctx.newPage();
    const cdp = await ctx.newCDPSession(p);
    await cdp.send('Performance.enable');
    await p.clock.install();
    await p.goto(basis + '/papier/');
    const heap = async () => (await cdp.send('Performance.getMetrics')).metrics.find(m => m.name === 'JSHeapUsedSize').value;
    await cdp.send('HeapProfiler.collectGarbage');
    const start = await heap();
    for (let i = 0; i < 10; i++) {
      await p.clock.runFor(RUHE_MS + 120_000);
      await p.mouse.move(10 + i, 10);
    }
    await cdp.send('HeapProfiler.collectGarbage');
    const ende = await heap();
    pruefe('zehn Zyklen ohne Speicheranstieg (>2 MiB)', ende - start < 2 * 1024 * 1024, `${((ende - start) / 1048576).toFixed(2)} MiB`);
    await p.clock.runFor(ENDE_MS);
    await p.clock.resume();
    const m1 = (await cdp.send('Performance.getMetrics')).metrics;
    await new Promise(r => setTimeout(r, 30_000));
    const m2 = (await cdp.send('Performance.getMetrics')).metrics;
    const zeit = n => m2.find(m => m.name === n).value - m1.find(m => m.name === n).value;
    const cpu = zeit('TaskDuration') / 30; // TaskDuration enthält Skript, Layout und Stil bereits (Biber #743)
    pruefe('CPU im Endzustand ≤ 3 % (Hauptthread)', cpu <= 0.03, `${(cpu * 100).toFixed(2)} %`);
    pruefe('kein Layout je Frame', zeit('LayoutCount') <= 2, `${zeit('LayoutCount')} Layouts/30 s`);
    await ctx.close();
  }

  // 5b Regen und Tropfen (laut #709–#714)
  {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const p = await ctx.newPage();
    const cdp = await ctx.newCDPSession(p);
    await cdp.send('Performance.enable');
    await p.clock.install();
    await p.goto(basis + '/papier/');
    let regenZuFrueh = false;
    for (let t = 0; t < ENDE_MS + 10 * 60_000; t += 15_000) {
      await p.clock.runFor(15_000);
      const z = await p.evaluate(s => {
        const g = document.querySelector(s);
        return g ? { d: Number(g.dataset.ruhegartenDeckung || 0), r: Number(g.dataset.ruhegartenRegen || 0) } : null;
      }, GARTEN);
      if (z && z.r > 0 && z.d < 50) regenZuFrueh = true;
    }
    pruefe('kein Regen unter 50 % Deckung', !regenZuFrueh);
    const grenzen = await p.evaluate(s => {
      const g = document.querySelector(s);
      return { tropfen: g ? g.querySelectorAll('[data-ruhegarten-tropfen]').length : 0, regen: g ? Number(g.dataset.ruhegartenRegen || 0) : 0 };
    }, GARTEN);
    pruefe('höchstens 10 Tropfen', grenzen.tropfen <= 10, `${grenzen.tropfen} Tropfen, Regenstufe ${grenzen.regen}`);
    await p.clock.resume();
    const g = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map(m => [m.name, m.value]));
    const a = await g();
    await new Promise(r => setTimeout(r, 10_000));
    const e = await g();
    pruefe('Regen: kein Recalc/Layout je Frame', (e.RecalcStyleCount - a.RecalcStyleCount) < 30 && (e.LayoutCount - a.LayoutCount) < 5,
      `${e.RecalcStyleCount - a.RecalcStyleCount} Recalcs, ${e.LayoutCount - a.LayoutCount} Layouts / 10 s`);
    // Gesamtlast aller Chromium-Prozesse (Renderer + GPU), laut #717/#718
    const bcdp = await browser.newBrowserCDPSession();
    const proz = async () => Object.fromEntries((await bcdp.send('SystemInfo.getProcessInfo')).processInfo.map(x => [`${x.type}:${x.id}`, x.cpuTime]));
    const v = await proz();
    await new Promise(r => setTimeout(r, 30_000));
    const n = await proz();
    const last = {};
    for (const k of Object.keys(n)) { const typ = k.split(':')[0]; last[typ] = (last[typ] || 0) + (n[k] - (v[k] || 0)) / 30; }
    // Grenzwert nur Renderer + GPU (Biber #743); Messung nur bei sichtbarem Schauer
    const regenStufe = await p.evaluate(s => Number(document.querySelector(s)?.dataset.ruhegartenRegen || 0), GARTEN);
    pruefe('Messung im sichtbaren Regen', regenStufe > 0, `Stufe ${regenStufe}`);
    const summe = (last.renderer || 0) + (last.GPU || last.gpu || 0);
    pruefe('Gesamtlast Endzustand + Regen ≤ 15 % eines Kerns', summe <= 0.15,
      Object.entries(last).map(([t, x]) => `${t} ${(x * 100).toFixed(1)} %`).join(', '));
    await p.mouse.move(300, 300);
    await p.evaluate(() => new Promise(r => requestAnimationFrame(() => r())));
    pruefe('Abbau mitten im Regen vor nächstem Paint', !(await sichtbar(p)));
    await ctx.close();
  }

  // 6 jedes Mal anders
  {
    const shots = [];
    for (let i = 0; i < 2; i++) {
      const { ctx, p } = await seite(browser, '/papier/');
      await p.clock.runFor(ENDE_MS);
      shots.push(await p.screenshot());
      await ctx.close();
    }
    pruefe('zwei Ruhephasen ergeben verschiedene Gärten', !shots[0].equals(shots[1]));
  }

  await browser.close();
  fs.writeFileSync(`${aus}/ergebnis.json`, JSON.stringify(ergebnisse, null, 2));
  process.exit(ergebnisse.every(e => e.ok) ? 0 : 1);
})();
