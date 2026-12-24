// Runs docs/pages/assets/language.js against a small stand-in for the page. Prints one line per failure.
"use strict";
const fs = require("fs");
const source = fs.readFileSync(process.argv[2], "utf8");
let failures = 0;

const element = (extra = {}) => ({
  handlers: {}, dataset: {},
  addEventListener(type, handler) { (this.handlers[type] ??= []).push(handler); },
  fire(type, event = {}) { for (const handler of this.handlers[type] ?? []) handler(event); },
  setAttribute() {}, contains: () => false, focus() { this.focused = true; },
  append(...children) { this.children = children; }, remove() { this.removed = true; },
  ...extra,
});

function open({ languages, page = "en", missing = [], store = {}, broken = "", low = false }) {
  const links = ["en", "nl", "de", "fr", "es"].map((code) => element({
    hreflang: code, href: `/${code}`,
    dataset: code !== page && !missing.includes(code) ? { offer: `offer ${code}`, close: "close", label: "label" } : {},
  }));
  const button = element();
  const menu = element({ querySelectorAll: () => links });
  const state = { links, button, store, offer: null, visited: false, turned: element({ matches: low }) };
  const document = element({
    documentElement: { lang: page }, createElement: () => element({ click() { state.visited = true; } }),
    querySelector: (selector) => ({ "#langs": menu, ".top": { after(offer) { state.offer = offer; } } })[selector] ?? button,
  });
  const localStorage = {
    getItem(key) { if (broken === "get") throw new Error(broken); return store[key] ?? null; },
    setItem(key, value) { if (broken === "set") throw new Error(broken); store[key] = value; },
    removeItem(key) { delete store[key]; },
  };
  const location = new Proxy({}, { get() { state.visited = true; }, set() { state.visited = true; return true; } });
  const window = element({ open() { state.visited = true; }, location });
  Object.assign(state, { document, window });
  new Function("document", "localStorage", "navigator", "window", "location", "open", "matchMedia", "setTimeout", source)(
    document, localStorage, { languages }, window, location, window.open, () => state.turned, (run) => run());
  return state;
}

function expect(name, actual, wanted) {
  if (JSON.stringify(actual) === JSON.stringify(wanted)) return;
  failures += 1;
  console.log(`${name}: ${JSON.stringify(actual)} instead of ${JSON.stringify(wanted)}`);
}

const offered = (options) => open(options).offer?.lang ?? null;
expect("regional code", offered({ languages: ["nl-BE", "en"] }), "nl");
expect("page already in the preferred language", offered({ languages: ["en-GB", "nl"] }), null);
expect("unsupported language first", offered({ languages: ["pt", "de-CH"] }), "de");
expect("page missing in the first choice", offered({ languages: ["fr", "nl"], missing: ["fr"] }), "nl");
expect("page missing", offered({ languages: ["fr"], missing: ["fr"] }), null);
expect("already answered", offered({ languages: ["nl"], store: { "language-suggestion": "answered" } }), null);
expect("storage not readable", offered({ languages: ["nl"], broken: "get" }), null);
expect("phone on its side", offered({ languages: ["nl"], low: true }), null);
expect("storage not writable", offered({ languages: ["nl"], broken: "set" }), null);

const focus = (page, inside) => { page.offer.contains = () => inside; };
const actions = {
  "scroll": [(page) => page.window.fire("scroll"), {}, true],
  "turn the phone": [(page) => page.turned.fire("change"), {}, true],
  "scroll with the focus inside": [(page) => { focus(page, true); page.window.fire("scroll"); }, {}, undefined],
  "move within the suggestion after scrolling": [(page) => { focus(page, true); page.window.fire("scroll"); page.offer.fire("focusout"); }, {}, undefined],
  "move on after scrolling": [(page) => { focus(page, true); page.window.fire("scroll"); focus(page, false); page.offer.fire("focusout"); }, {}, true],
  "move on without scrolling": [(page) => page.offer.fire("focusout"), {}, undefined],
  "nothing": [() => {}, {}, undefined],
  "close": [(page) => page.offer.children[1].fire("click"), { "language-suggestion": "answered" }, true],
  "follow the suggestion": [(page) => page.offer.children[0].fire("click"), { "language-suggestion": "answered" }, true],
  "middle click": [(page) => page.offer.children[0].fire("auxclick", { button: 1 }), { "language-suggestion": "answered" }, true],
  "right click": [(page) => page.offer.children[0].fire("auxclick", { button: 2 }), {}, undefined],
  "choose in the menu": [(page) => page.links[2].fire("click"), { "language-suggestion": "answered" }, true],
};
for (const [name, [act, stored, removed]] of Object.entries(actions)) {
  const page = open({ languages: ["nl"] });
  act(page);
  expect(`${name}: stored`, page.store, stored);
  expect(`${name}: removed`, page.offer.removed, removed);
  expect(`${name}: no redirect`, page.visited, false);
}
process.exitCode = failures ? 1 : 0;
