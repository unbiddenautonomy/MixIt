// The Mix screen on a laptop, checked in a real browser on the demo backend. At the five
// laptop sizes the screen was planned for, in Easy and Pro, it fails if:
//
// - the screen is taller or wider than the window (anything cut off or scrolling),
// - fewer tracks are in view than the plan promises,
// - any text is under 12 px or under 4.5:1 contrast against what is behind it,
// - any control is under 24 px either way (the accessibility minimum),
// - anything on a deck, the mixer or the top bar sticks out of it, on any pad tab.
//
//   npm run e2e                                    # runs this after the smoke test
//   node scripts/fit-check.mjs                     # starts the vite dev server itself
//   node scripts/fit-check.mjs --url http://localhost:5173/
//   node scripts/fit-check.mjs --only 1280x640     # one size
//
// Needs Playwright with Chromium, as the smoke test does.
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { setTimeout as sleep } from "node:timers/promises";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");

const args = process.argv.slice(2);
const urlArg = args.includes("--url") ? args[args.indexOf("--url") + 1] : null;
const only = args.includes("--only") ? args[args.indexOf("--only") + 1] : null;
const PORT = 4181;

/**
 * Room for the app at each laptop size (the window without the system's bars), and the
 * tracks the library shows there in Easy and Pro. 1280x560 is the smallest window.
 */
const SIZES = [
  { w: 1280, h: 640, easy: 6, pro: 5, library: 11, note: "1080p Windows laptop at 150 %" },
  { w: 1366, h: 688, easy: 7, pro: 6, library: 13, note: "1366x768 Windows laptop" },
  { w: 1536, h: 784, easy: 9, pro: 8, library: 16, note: "1080p Windows laptop at 125 %" },
  { w: 1440, h: 777, easy: 9, pro: 8, library: 16, note: "13-inch MacBook Air" },
  { w: 1512, h: 850, easy: 11, pro: 10, library: 18, note: "14-inch MacBook Pro" },
  { w: 1280, h: 560, easy: 3, pro: 2, library: 9, note: "the smallest window" },
];

/**
 * Other states of the Mix screen, each checked at every size: the tools open beside the
 * library, and the deck and mixer while they are busier. Each runs in the page.
 */
const SCENES = [
  ...["pads", "steps", "effects", "inputs", "recording"].map((tab) => ({ name: `tools: ${tab}`, run: `window.mixit.useApp.getState().set({ toolTab: "${tab}", toolSize: "docked" })` })),
  { name: "tools: full", run: `window.mixit.useApp.getState().set({ toolTab: "pads", toolSize: "full" })`, rows: () => 0 },
  // Two screens: the library on the other one, the tools across the laptop under the decks.
  { name: "library on another screen", run: `window.mixit.useApp.getState().set({ toolTab: "pads", toolSize: "closed" }); window.mixit.useScreens.setState({ placement: { library: "Monitor" } })`, rows: () => 0, back: `window.mixit.useScreens.setState({ placement: {} })`, expect: `document.querySelector("[data-testid=tool-panel]")?.dataset.size === "wide" || "the tools are not open across the laptop"` },
  // The Library screen keeps the waveforms and a strip per deck above the list.
  { name: "Library screen", run: `window.mixit.useApp.getState().set({ toolSize: "closed", workspace: "library" })`, rows: (size) => size.library, back: `window.mixit.useApp.getState().set({ workspace: "mix" })` },
  // Four decks: C and D as strips under A and B, each swapping in when pressed; the library loses a row or two.
  { name: "four decks", run: `(async () => { const app = window.mixit.useApp; const b = window.mixit.backend(); app.getState().set({ toolSize: "closed", settings: { ...app.getState().settings, decks: 4 } }); const rows = (await b.search("")).filter((r) => r.bpm); app.getState().setDeck(await b.loadTrack(2, rows[2].id)); app.getState().setDeck(await b.loadTrack(3, rows[3].id)); })()`, rows: (size, mode) => Math.max(1, size[mode] - 2), back: `window.mixit.useApp.getState().set({ settings: { ...window.mixit.useApp.getState().settings, decks: 2 } })`, expect: `document.querySelectorAll("[aria-label^='Show deck ']").length === 2 || "the decks C and D are not strips"` },
  // A DJ controller: its hardware does the mixing, so the on-screen mixer folds to a bar.
  { name: "a DJ controller", run: `window.mixit.useApp.getState().set({ toolSize: "closed", mixerOpen: false, settings: { ...window.mixit.useApp.getState().settings, controllerConnected: true } })`, back: `window.mixit.useApp.getState().set({ settings: { ...window.mixit.useApp.getState().settings, controllerConnected: false } })`, expect: `!!document.querySelector("[data-testid=mixer-folded]") || "the mixer did not fold"` },
  { name: "looping and playing", run: `(async () => { const b = window.mixit.backend(); window.mixit.useApp.getState().set({ toolSize: "closed" }); await b.action("deck.A.loop.auto", { type: "press" }); await b.action("deck.A.loop.auto", { type: "release" }); await b.action("deck.B.play", { type: "press" }); await b.action("deck.B.play", { type: "release" }); })()` },
  { name: "empty decks", run: `(async () => { const b = window.mixit.backend(); for (const d of ["A", "B"]) { await b.action("deck." + d + ".eject", { type: "press" }); await b.action("deck." + d + ".eject", { type: "release" }); } window.mixit.useApp.setState((s) => ({ decks: s.decks.map(() => null) })); })()` },
];

const PAD_TABS = { easy: ["Hot cues", "Loop", "FX", "Stems"], pro: ["Hot cues", "Loop", "Jump", "Slicer", "Roll", "Keys", "FX", "Stems", "Grid"] };

let server = null;
async function startServer() {
  if (urlArg) return urlArg;
  server = spawn(process.execPath, ["node_modules/vite/bin/vite.js", "--port", String(PORT), "--strictPort"], { stdio: "pipe" });
  server.stderr.on("data", (d) => process.stderr.write(d));
  const url = `http://localhost:${PORT}/`;
  for (let i = 0; i < 60; i++) {
    try {
      const r = await fetch(url);
      if (r.ok) return url;
    } catch {
      /* not up yet */
    }
    await sleep(250);
  }
  throw new Error("the vite dev server did not start");
}

/** Everything wrong with what is on screen now: text, controls and contrast. Runs in the page. */
function readability() {
  const vh = innerHeight;
  const vw = innerWidth;
  const cv = document.createElement("canvas");
  cv.width = cv.height = 1;
  const g = cv.getContext("2d", { willReadFrequently: true });
  // Any CSS colour as rgba, through a canvas.
  const rgba = (c) => {
    g.clearRect(0, 0, 1, 1);
    g.fillStyle = "#000";
    g.fillStyle = c;
    g.fillRect(0, 0, 1, 1);
    const d = g.getImageData(0, 0, 1, 1).data;
    return [d[0], d[1], d[2], d[3] / 255];
  };
  const over = (top, under) => {
    const a = top[3];
    return [top[0] * a + under[0] * (1 - a), top[1] * a + under[1] * (1 - a), top[2] * a + under[2] * (1 - a), 1];
  };
  const lum = (c) => {
    const f = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
  };
  const ratio = (a, b) => {
    const la = lum(a);
    const lb = lum(b);
    return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
  };
  // What is behind an element: its ancestors' backgrounds laid over the page's.
  const page = rgba(getComputedStyle(document.body).backgroundColor);
  const behind = (el) => {
    const chain = [];
    for (let e = el; e; e = e.parentElement) chain.push(e);
    let bg = page[3] > 0 ? page : [9, 9, 11, 1];
    for (const e of chain.reverse()) {
      const c = rgba(getComputedStyle(e).backgroundColor);
      if (c[3] > 0) bg = over(c, bg);
    }
    return bg;
  };
  const shown = (el) => {
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1 || r.bottom <= 0 || r.top >= vh || r.right <= 0 || r.left >= vw) return false;
    for (let e = el; e; e = e.parentElement) {
      const cs = getComputedStyle(e);
      if (cs.visibility === "hidden" || cs.display === "none" || Number(cs.opacity) === 0) return false;
    }
    // Visually hidden text for screen readers.
    const cs = getComputedStyle(el);
    return !(cs.position === "absolute" && r.width <= 1 && r.height <= 1);
  };
  const name = (el) => `${el.tagName.toLowerCase()} "${(el.getAttribute("aria-label") || el.textContent || "").trim().replace(/\s+/g, " ").slice(0, 28)}"`;
  const where = (el) => {
    const host = el.closest("[data-deck], [data-testid=mixer], header, [data-waves], [data-testid=library-row], [data-testid=tool-panel]");
    return host ? host.dataset.deck ? `deck ${host.dataset.deck}` : host.dataset.testid || (host.dataset.waves != null ? "waveforms" : host.tagName.toLowerCase()) : "screen";
  };
  // Inactive: a disabled control, or the label of a disabled checkbox.
  const off = (el) => !!el.closest("[disabled], [aria-disabled='true']") || !!el.closest("label")?.querySelector("input:disabled");
  const problems = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  const seen = new Set();
  while (walker.nextNode()) {
    const el = walker.currentNode.parentElement;
    if (!walker.currentNode.textContent.trim() || !el || seen.has(el) || !shown(el)) continue;
    seen.add(el);
    const cs = getComputedStyle(el);
    const px = parseFloat(cs.fontSize);
    if (px < 11.95) problems.push(`${where(el)}: text ${px} px: ${name(el)}`);
    // Inactive controls are exempt from contrast (WCAG 1.4.3).
    if (off(el)) continue;
    let op = 1;
    for (let e = el; e; e = e.parentElement) op *= Number(getComputedStyle(e).opacity);
    const fg = rgba(cs.color);
    fg[3] *= op;
    const bg = behind(el);
    const cr = ratio(over(fg, bg), bg);
    if (cr < 4.5) problems.push(`${where(el)}: contrast ${cr.toFixed(2)}:1 at ${px} px: ${name(el)}`);
  }
  for (const el of document.querySelectorAll("button, select, input, textarea, a[href], [role=slider], [role=tab], [role=button], [role=checkbox], [role=switch]")) {
    if (!shown(el) || el.closest("[role=tab]") !== el && el.closest("[role=tab]")) continue;
    if (el.matches("input[type=hidden]") || el.closest("[data-ignore-size]")) continue;
    // A checkbox or radio is hit through its whole label.
    const r = (el.matches("input[type=checkbox], input[type=radio]") && el.closest("label") || el).getBoundingClientRect();
    if (r.width < 23.5 || r.height < 23.5) problems.push(`${where(el)}: control ${Math.round(r.width)}x${Math.round(r.height)}: ${name(el)}`);
  }
  return problems;
}

/** Anything sticking out of a deck, the mixer or the top bar. Runs in the page. */
function sticksOut() {
  const problems = [];
  for (const box of document.querySelectorAll("[data-deck], [data-testid=mixer], header")) {
    const b = box.getBoundingClientRect();
    if (box.scrollWidth > box.clientWidth + 1) problems.push(`${box.dataset.deck ? `deck ${box.dataset.deck}` : box.dataset.testid || "top bar"}: ${box.scrollWidth - box.clientWidth} px too wide`);
    for (const e of box.querySelectorAll("*")) {
      const r = e.getBoundingClientRect();
      if (r.width === 0 || r.height === 0 || getComputedStyle(e).visibility === "hidden") continue;
      if (r.left < b.left - 0.5 || r.right > b.right + 0.5 || r.top < b.top - 0.5 || r.bottom > b.bottom + 0.5) {
        problems.push(`${box.dataset.deck ? `deck ${box.dataset.deck}` : box.dataset.testid || "top bar"}: sticks out: ${e.tagName.toLowerCase()} "${(e.getAttribute("aria-label") || e.textContent || "").trim().slice(0, 24)}"`);
        break;
      }
    }
  }
  return problems;
}

/** The window's overflow and the tracks fully in view in the library's table. Runs in the page. */
function fit() {
  const t = document.querySelector("[data-testid=track-table]");
  let rows = 0;
  if (t) {
    const tr = t.getBoundingClientRect();
    rows = [...t.querySelectorAll("[data-track]")].filter((e) => {
      const b = e.getBoundingClientRect();
      return b.top >= tr.top - 1 && b.bottom <= Math.min(innerHeight, tr.bottom) + 1;
    }).length;
  }
  const root = document.documentElement;
  return { tall: root.scrollHeight - innerHeight, wide: root.scrollWidth - innerWidth, rows };
}

const base = await startServer();
const browser = await chromium.launch();
let failures = 0;
const report = (label, problems) => {
  const unique = [...new Set(problems)];
  if (unique.length === 0) return;
  failures += unique.length;
  console.log(`  FAIL ${label}`);
  // Rows of like controls (sixteen steps, eight pads) as one line each.
  const groups = new Map();
  for (const p of unique) {
    const k = p.replace(/\d+/g, "#");
    groups.set(k, [...(groups.get(k) ?? []), p]);
  }
  for (const [, ps] of groups) console.log(`       ${ps[0]}${ps.length > 1 ? ` (and ${ps.length - 1} like it)` : ""}`);
};

try {
  console.log(`MixIt fit check on ${base}`);
  for (const size of SIZES) {
    if (only && only !== `${size.w}x${size.h}`) continue;
    for (const mode of ["easy", "pro"]) {
      const label = `${size.w}x${size.h} ${mode} (${size.note})`;
      const ctx = await browser.newContext({ viewport: { width: size.w, height: size.h } });
      const page = await ctx.newPage();
      const errors = [];
      page.on("pageerror", (e) => errors.push(`page error: ${e.message}`));
      await page.addInitScript(() => localStorage.setItem("mixit.tour.v1", "skip"));
      await page.goto(`${base}?demo`);
      await page.waitForFunction(() => window.mixit && window.mixit.useApp.getState().registry.length > 0, null, { timeout: 30000 });
      await page.evaluate(async (mode) => {
        const app = window.mixit.useApp;
        const s = app.getState();
        s.set({ settings: { ...s.settings, viewMode: mode, coach: false }, workspace: "mix" });
        const b = window.mixit.backend();
        const rows = (await b.search("")).filter((r) => r.bpm);
        app.getState().setDeck(await b.loadTrack(0, rows[0].id));
        app.getState().setDeck(await b.loadTrack(1, rows[1].id));
        await b.setHotCue(0, 0, 0, null, 0xef4444);
      }, mode);
      await page.waitForTimeout(900);
      const problems = [...errors];
      const f = await page.evaluate(fit);
      if (f.tall > 0) problems.push(`the screen is ${f.tall} px taller than the window`);
      if (f.wide > 0) problems.push(`the screen is ${f.wide} px wider than the window`);
      if (f.rows < size[mode]) problems.push(`${f.rows} tracks in view, the plan promises ${size[mode]}`);
      problems.push(...(await page.evaluate(readability)));
      for (const tab of PAD_TABS[mode]) {
        for (const d of ["A", "B"]) await page.locator(`[data-deck=${d}] [role=tab]`, { hasText: new RegExp(`^${tab}$`) }).first().click();
        await page.waitForTimeout(120);
        for (const p of await page.evaluate(sticksOut)) problems.push(`${tab}: ${p}`);
        for (const p of await page.evaluate(readability)) if (/^deck/.test(p)) problems.push(`${tab}: ${p}`);
      }
      for (const scene of SCENES) {
        await page.evaluate((js) => eval(js), scene.run).catch((e) => problems.push(`${scene.name}: could not set up: ${e.message}`));
        await page.waitForTimeout(400);
        const g = await page.evaluate(fit);
        if (g.tall > 0) problems.push(`${scene.name}: the screen is ${g.tall} px taller than the window`);
        if (g.wide > 0) problems.push(`${scene.name}: the screen is ${g.wide} px wider than the window`);
        const promised = scene.rows ? scene.rows(size, mode) : size[mode];
        if (g.rows < promised) problems.push(`${scene.name}: ${g.rows} tracks in view, the plan promises ${promised}`);
        for (const p of await page.evaluate(sticksOut)) problems.push(`${scene.name}: ${p}`);
        for (const p of await page.evaluate(readability)) problems.push(`${scene.name}: ${p}`);
        if (scene.expect) {
          const ok = await page.evaluate((js) => eval(js), scene.expect);
          if (ok !== true) problems.push(`${scene.name}: ${ok}`);
        }
        if (scene.back) await page.evaluate((js) => eval(js), scene.back);
      }
      if (problems.length === 0) console.log(`  ok   ${label}: ${f.rows} tracks in view`);
      report(label, problems);
      await ctx.close();
    }
  }
} finally {
  await browser.close();
  server?.kill();
}
if (failures) {
  console.log(`\n${failures} problems`);
  process.exit(1);
}
console.log("\nThe Mix screen fits every laptop size.");
