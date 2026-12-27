// Runs docs/pages/assets/site-4.js against a small stand-in for the page: that it keeps nothing unasked and how filtering and the proposal controls work.
// Prints one line per failure.
"use strict";
const source = require("fs").readFileSync(process.argv[2], "utf8");
let failures = 0;

const element = (extra = {}) => ({
  handlers: {}, dataset: {}, classList: { add() {}, remove() {}, toggle() {} }, hidden: false, textContent: "", value: "",
  addEventListener(type, handler) { (this.handlers[type] ??= []).push(handler); },
  fire(type, event = {}) { for (const handler of this.handlers[type] ?? []) handler(event); },
  querySelector: () => null, querySelectorAll: () => [],
  setAttribute(name, value) { this[name] = value; }, append(...children) { this.children = children; },
  ...extra,
});

function open({ store = {}, tab = {}, page = "home", title = page, found = {}, lists = {}, less = false }) {
  const words = { textContent: JSON.stringify({ kept: "Kept here.", count: "Pages shown: #", still: "Movement stopped" }) };
  const document = element({
    documentElement: element(), body: { dataset: { page, title } }, createElement: () => element(),
    querySelector: (selector) => ({ "#words": words, ...found })[selector] ?? null,
    querySelectorAll: (selector) => lists[selector] ?? [],
  });
  const storage = (kept) => ({
    getItem: (key) => kept[key] ?? null,
    setItem(key, value) { kept[key] = String(value); },
    removeItem(key) { delete kept[key]; },
  });
  const window = element({ dispatchEvent(event) { this.fire(event.type); } });
  const names = {
    document, localStorage: storage(store), sessionStorage: storage(tab), location: { pathname: `/${page}/` },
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

const mark = { store: {}, tab: {} };
open(mark);
expect("nothing is kept before a visitor does something", mark, { store: {}, tab: {} });

// Activation must survive immediate navigation, without waiting for a visual effect.
const tabLights = {};
const spark = element({
  dataset: { spark: "0" }, getBoundingClientRect: () => ({}),
  setAttribute(name, value) { this[name] = value; },
});
open({ tab: tabLights, less: true, lists: { "[data-spark]": [spark], ".mark i": [spark] } });
expect("a new light is uncollected", spark["aria-pressed"], "false");
spark.onclick();
spark.onclick();
expect("the same light is collected once", JSON.parse(tabLights["baryon-visit"]).lights, [0]);
expect("the light announces its state", spark["aria-pressed"], "true");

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

// The time choices precede their trigger in reading order. Tab would skip them.
let focused;
const first = element({ focus() { focused = "time"; } });
const row = element({ hidden: true, querySelector: () => first });
const other = element({ setAttribute() {}, focus() { focused = "trigger"; } });
open({ found: { "#desk": element(), ".d-time": row, "#d-other": other, "#d-send": element(), "#d-no": element() } });
other.onclick();
expect("opening moves focus into the choices", [row.hidden, focused], [false, "time"]);
row.fire("keydown", { key: "Escape" });
expect("Escape closes without sending", [row.hidden, focused], [true, "trigger"]);

// A corrected choice can change a second field without firing another change event.
const choices = ["Morning", "Work"].map(textContent => element({
  selectedOptions: [{ textContent }], before(box) { this.box = box; },
}));
const panel = element({ querySelectorAll: () => choices });
open({ lists: { "#org-demo, #assistant, #resume, #xray, #project, #adaptive, #history": [panel] } });
const visible = choices[1].box.children[1];
expect("initial visible choice", visible.textContent, "Work");
expect("the native select alone announces its value", visible["aria-hidden"], "true");
choices[1].selectedOptions = [{ textContent: "Personal" }];
panel.fire("click");
expect("corrected calendar", visible.textContent, "Personal");

// Only divergent edits should stop the simulated sync and require a choice.
const office = {};
for (const id of ["lights", "kit", "sites", "size", "plan", "status", "network", "edit", "keep", "reset", "controls"]) {
  office[id] = element({ focus() { focused = id; } });
}
office.lights.firstElementChild = element();
office.plan.children = [];
let currentStep = 0, updateGuide, guide;
const steps = [0, 1, 2, 3].map(index => element({
  hasAttribute(name) { return name === "aria-current" && index === currentStep; },
}));
const bridge = element({ querySelectorAll: () => steps, append(node) { guide = node; } });
const notes = steps.map((_, index) => ({ parentElement: { textContent: "Explanation " + index } }));
new Function("document", "MutationObserver", require("fs").readFileSync(process.argv[3], "utf8"))({
  getElementById: id => office[id.slice(4)],
  querySelector: selector => selector === "#road .bridge" ? bridge : null,
  querySelectorAll: selector => selector.startsWith("#road details") ? notes : [],
  createElement: () => element({ style: {}, children: [], append(node) { this.children.push(node); } }),
}, class {
  constructor(callback) { updateGuide = callback; }
  observe() {}
});
const visibleNotes = () => guide.children.filter(p => p.style.visibility === "visible").map(p => p.textContent);
expect("initial explanation", visibleNotes(), ["Explanation 0"]);
currentStep = 3;
updateGuide();
expect("return deadline after step change", visibleNotes(), ["Explanation 3"]);
expect("description for the final button", steps[3]["aria-describedby"], guide.children[3].id);
office.network.onclick();
office.network.onclick();
expect("no pending change", [office.status.dataset.state, office.keep.hidden], ["synced", true]);
office.network.onclick();
office.edit.onclick();
office.network.onclick();
expect("conflict needs a choice", [office.status.dataset.state, office.network.hidden, office.keep.hidden, focused],
  ["conflict", true, false, "keep"]);
office.keep.onclick();
expect("both copies kept", [office.status.dataset.state, office.network.hidden, focused], ["resolved", false, "network"]);

process.exitCode = failures ? 1 : 0;
