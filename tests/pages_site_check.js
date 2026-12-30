// Check the public controls and exercise local page behaviour with a minimal DOM.
// Prints one line per failure.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const source = fs.readFileSync(process.argv[2], "utf8");
const pages = path.dirname(path.dirname(process.argv[2]));
let failures = 0;

const element = (extra = {}) => ({
  handlers: {}, dataset: {}, classList: { add() {}, remove() {}, toggle() {} }, hidden: false, textContent: "", value: "",
  addEventListener(type, handler) { (this.handlers[type] ??= []).push(handler); },
  fire(type, event = {}) { for (const handler of this.handlers[type] ?? []) handler(event); },
  querySelector: () => null, querySelectorAll: () => [],
  removeAttribute(name) { delete this[name]; },
  ...extra,
});

function open({ store = {}, tab = {}, page = "home", title = page, found = {}, lists = {}, less = false, hash = "" }) {
  const words = { textContent: JSON.stringify({ count: "Pages shown: #" }) };
  const document = element({
    documentElement: element(), body: { dataset: { page, title } }, createElement: () => element(),
    querySelector: (selector) => ({ "#words": words, ...found })[selector] ?? null,
    querySelectorAll: (selector) => selector.split(", ").flatMap((key) => lists[key] ?? []),
  });
  const storage = (kept) => ({
    getItem: (key) => kept[key] ?? null,
    setItem(key, value) { kept[key] = String(value); },
    removeItem(key) { delete kept[key]; },
  });
  const window = element({ dispatchEvent(event) { this.fire(event.type); } });
  const names = {
    document, navigator: {}, localStorage: storage(store), sessionStorage: storage(tab), location: { hash, pathname: `/${page}/` },
    addEventListener: window.addEventListener.bind(window), dispatchEvent: window.dispatchEvent.bind(window),
    scrollY: 0, innerHeight: 800, requestAnimationFrame() {}, matchMedia: () => element({ matches: less }), IntersectionObserver: class {
      constructor(seen) { this.seen = seen; }
      observe(target) { target.show = (isIntersecting) => this.seen([{ target, isIntersecting }]); }
    },
  };
  new Function(...Object.keys(names), source)(...Object.values(names));
  return document;
}

function expect(name, actual, wanted) {
  if (JSON.stringify(actual) === JSON.stringify(wanted)) return;
  failures++;
  console.log(`${name}: got ${JSON.stringify(actual)}, expected ${JSON.stringify(wanted)}`);
}

const destinations = [
  "migration", "budget", "graph", "y2051", "method", "rejected", "example-2", "topics",
  "check-parts", "priorities", "adaptive", "project", "org-demo", "xray", "unrecognised",
];
for (const id of destinations) {
  const link = element(), suggestion = element();
  open({ hash: "#" + id, found: { ["#" + id]: { id } }, lists: { "#langs a[data-offer]": [link], ".language-offer a": [suggestion] } });
  expect("suggestion follows language menu: " + id, suggestion.hash, link.hash);
  expect("only public sections follow the reader: " + id, link.hash, id === "unrecognised" ? "" : id);
}
const missing = element();
open({ hash: "#method", lists: { "#langs a[data-offer]": [missing] } });
expect("omit an unavailable destination", missing.hash, "");
const mark = { store: {}, tab: {} };
open(mark);
expect("nothing is kept before a visitor does something", mark, { store: {}, tab: {} });

const prior = { unrelated: "preserved" };
open({ tab: prior });
expect("navigation keeps no collection or tracking state", prior, { unrelated: "preserved" });

function filter(typed) {
  const item = (textContent, k) => element({ textContent, dataset: { k } });
  const items = [item("Research", "what was examined"), item("Local AI", "help on your own device")];
  const groups = [element({ dataset: {} }), element({ dataset: { more: "" }, hidden: true })];
  const uls = items.map((entry, index) => element({
    closest: () => groups[index], querySelector: () => (entry.hidden ? null : entry),
  }));
  const status = element({ dataset: { none: "No page matches." } });
  const list = element({ querySelectorAll: (selector) => (selector === "li" ? items : uls) });
  const field = element({ dataset: { filter: "#list" }, parentElement: element({ querySelector: () => status }) });
  open({ found: { "#list": list }, lists: { "[data-filter]": [field] } });
  field.value = typed;
  field.fire("input");
  return [...items.map((entry) => !entry.hidden), ...groups.map((group) => !group.hidden), status.textContent];
}
expect("an empty field shows the short list", filter(""), [true, true, true, false, ""]);
expect("a match shows only that page, also from the longer list, and says how many",
  filter("device"), [false, true, false, true, "Pages shown: 1"]);
expect("without a match the whole list is there", filter("zzz"), [true, true, true, true, "No page matches."]);

// Website appearance follows the system. Stale settings must not override media queries.
for (const less of [true, false]) {
  const prior = { theme: "light", motion: "normal" };
  const page = open({ store: prior, less });
  expect("no theme or motion override", page.documentElement.dataset, {});
  expect("existing storage remains untouched", prior, { theme: "light", motion: "normal" });
}

// Keep zoom responsive to system changes by retaining the picture and its media sources.
{
  const title = element();
  const panel = element({
    replaceChildren(child) { this.child = child; },
    scrollTo(x, y) { this.position = [x, y]; },
  });
  const dialog = element({
    querySelector: selector => selector === '[role="region"]' ? panel : null,
    showModal() { this.open = true; },
  });
  const image = element({ width: 640, height: 360, loading: "lazy" });
  const enlarged = element({ querySelector: selector => selector === "img" ? image : null });
  const picture = element({ cloneNode: deep => deep ? enlarged : null });
  const figure = element({
    querySelector: selector => ({
      picture, strong: { textContent: "Design" }, ".description": { textContent: "A document" },
    })[selector],
  });
  const zoom = element({ closest: selector => selector === "figure" ? figure : null });
  open({ found: { "#study-view": dialog, "#study-title": title }, lists: { ".study-zoom": [zoom] } });
  let intercepted = false;
  const preventDefault = () => { intercepted = true; };
  zoom.fire("click", { ctrlKey: true, preventDefault });
  expect("modified click keeps normal link behaviour", [intercepted, !!dialog.open], [false, false]);
  zoom.fire("click", { preventDefault });
  expect("zoom opens the labelled dialog at the start", [intercepted, dialog.open, title.textContent, panel.position],
    [true, true, "Design · A document", [0, 0]]);
  Object.assign(panel, { scrollHeight: 768, contains: img => img === image });
  zoom.closest = selector => selector === "figure" ? figure : selector === ".home-origin";
  zoom.fire("click", { preventDefault });
  image.fire("load");
  expect("desktop enlargement starts at Orbit", panel.position, [0, 768]);
  panel.contains = () => false;
  zoom.fire("click", { preventDefault });
  image.fire("load");
  expect("a late desktop load cannot move another study", panel.position, [0, 0]);
  expect("enlarged picture retains media selection at intrinsic size",
    [panel.child === enlarged, "width" in image, "height" in image, image.loading], [true, false, false, "eager"]);
}

// Check every emitted translation, including controls that start out hidden.
const retired = [
  /\b(?:site-theme|site-motion|scene-list|appointment-details|data-choice|data-parts|data-travel|data-priorities)\b/i,
  /<script\b[^>]*\bsrc=["'][^"']*\/(?:assistant|day|gravity|horizons|organisation|project|resume|xray)\.js\b/i,
];
let checked = 0;
for (const file of fs.readdirSync(pages, { recursive: true })) {
  if (!file.endsWith(".html")) continue;
  const html = fs.readFileSync(path.join(pages, file), "utf8");
  if (!html.includes("/assets/site-4.js")) continue;
  checked++;
  for (const pattern of retired) expect(file + " has no retired controls or simulations", html.match(pattern)?.[0], undefined);
}
expect("inspected public pages", checked > 0, true);
process.exitCode = failures ? 1 : 0;
