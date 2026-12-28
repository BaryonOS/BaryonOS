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

function open({ store = {}, tab = {}, page = "home", title = page, found = {}, lists = {}, less = false, hash = "" }) {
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
    document, localStorage: storage(store), sessionStorage: storage(tab), location: { hash, pathname: `/${page}/` },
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

for (const [id, expected] of [["migration", "migration"], ["budget", "budget"], ["graph", "graph"], ["unrecognised", ""]]) {
  const link = element();
  open({ hash: "#" + id, found: { ["#" + id]: { id } }, lists: { "#langs a[data-offer]": [link] } });
  expect("only public sections follow the reader", link.hash, expected);
}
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

// A personal reply belongs to one proposed time. Declining must clear it.
let focused;
{
  const controls = {};
  for (const id of ["status", "draft", "suggestion", "preview", "review", "confirm", "save", "decline", "reset"]) {
    controls[id] = element({ focus() { focused = id; } });
  }
  const times = ["12:30", "13:00"].map(value => element({
    value, dataset: { reply: "Lunch at " + value }, focus() { focused = value; },
  }));
  const article = element({
    querySelectorAll: () => times,
    querySelector: key => key === "[data-time]:checked" ? times.find(t => t.checked) : controls[key.slice(6, -1)],
  });
  const script = require("path").join(require("path").dirname(process.argv[3]), "assistant.js");
  new Function("document", require("fs").readFileSync(script, "utf8"))({
    querySelectorAll: () => [article],
  });
  controls.draft.value = "Personal edit";
  controls.draft.oninput();
  times[0].checked = false;
  times[1].checked = true;
  times[1].onchange();
  expect("a new time has a separate reply", controls.draft.value, "Lunch at 13:00");
  controls.decline.onclick();
  expect("declining clears the reply", [controls.draft.value, controls.status.dataset.state, focused],
    ["", "declined", "reset"]);
  controls.reset.onclick();
  expect("reset restores focus and the original suggestion", [focused, controls.draft.value],
    ["12:30", "Lunch at 12:30"]);
}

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
for (const id of ["lights", "status", "network", "edit", "keep", "reset", "controls",
  "versions", "local-version", "other-version"]) {
  office[id] = element({ focus() { focused = id; } });
}
office.lights.firstElementChild = element();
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
expect("separate drafts while offline", [office["local-version"].textContent, office["other-version"].textContent],
  ["V2a", "V2b"]);
office.network.onclick();
expect("conflict needs a choice", [office.status.dataset.state, office.network.hidden, office.keep.hidden, focused],
  ["conflict", true, false, "keep"]);
office.keep.onclick();
expect("both copies kept", [office.status.dataset.state, office.network.hidden, focused], ["resolved", false, "network"]);

expect("both versions at each site", [office["local-version"].textContent, office["other-version"].textContent],
  ["V2a + V2b", "V2a + V2b"]);
office.network.onclick();
office.network.onclick();
expect("reconnection retains both drafts", [office.status.dataset.state, office["local-version"].textContent,
  office["other-version"].textContent], ["synced", "V2a + V2b", "V2a + V2b"]);
office.reset.onclick();
expect("restart from the first revision", [office["local-version"].textContent, focused], ["V1", "network"]);

// Revising a suggestion does not change the report. Returning from a
// discussion must not silently restart the previous permission.
{
  const controls = {};
  for (const id of ["choice", "right", "question", "find", "picker", "empty", "ask", "wait", "times",
    "budget", "report", "open", "close", "other", "confirm", "deny", "later", "revoke",
    "return", "reset", "show", "fare", "forget", "wording", "mode", "result", "count", "edit", "apply", "skip", "undo",
    "kept", "write", "once", "repeat", "stop", "discuss", "again"]) {
    controls[id] = element({ focus() {}, parentElement: element() });
  }
  controls.choice.textContent = "Times";
  controls.budget.textContent = "Budget";
  controls.right.textContent = "None";
  controls.right.dataset = { read: "Read", held: "Reminder" };
  controls.wording.textContent = "21";
  controls.wording.dataset.alternate = "21 + 21";
  controls.result.dataset = { mismatch: "different", match: "same" };
  const reports = Array.from({ length: 2 }, () => element({ textContent: "42" }));
  const root = element({
    querySelector: key => controls[key.slice(3)],
    querySelectorAll: key => key === "[data-report]" ? reports : [],
  });
  const script = require("path").join(require("path").dirname(process.argv[3]), "horizons.js");
  let now = 0;
  new Function("document", "performance", require("fs").readFileSync(script, "utf8"))({ getElementById: () => root }, { now: () => now });
  const click = (...names) => names.forEach(name => { now += 1000; controls[name].onclick(); });
  controls.confirm.onclick();
  expect("immediate click ignored", controls.right.textContent, "None");
  click("other", "budget");
  controls.find.oninput();
  expect("search clears selection", controls.confirm.hidden, true);
  expect("selection does not authorise", controls.right.textContent, "None");
  click("later");
  expect("deferral has no grant", controls.right.textContent, "None. Reminder");
  click("return");
  expect("fresh proposal", [controls.choice.textContent, controls.right.textContent], ["Times", "None"]);
  click("other", "budget", "confirm");
  expect("only selected table", controls.right.textContent, "Read Budget");
  click("revoke");
  expect("end access", controls.right.textContent, "None");
  click("deny");
  expect("no reminder on refusal", [controls.right.textContent, controls.return.hidden], ["None", true]);
  click("reset");
  controls.show.checked = false;
  click("open");
  expect("report alone", controls.fare.hidden, true);
  const sentences = () => reports.map(report => report.textContent);
  click("edit");
  expect("preview only", sentences(), ["42", "42"]);
  click("skip", "once", "undo", "edit", "apply");
  expect("explicit change across views", sentences(), ["21 + 21", "21 + 21"]);
  expect("one check only", controls.count.textContent, "1");
  click("repeat", "write");
  expect("check while revising", [controls.count.textContent, controls.result.textContent], ["3", "different"]);
  click("stop", "write");
  expect("withdraw permission", controls.count.textContent, "3");
  click("repeat", "discuss", "again", "write");
  expect("new activity expires permission", [controls.count.textContent, controls.repeat["aria-pressed"]], ["4", "false"]);
  click("repeat");
  const before = sentences();
  click("forget");
  expect("forget keeps the report", sentences(), before);
  click("write");
  expect("no more checks", [controls.count.textContent, controls.result.textContent], ["0", ""]);
}

// Turning suggestions off must not undo an explicit grouping or move the items.
{
  const controls = {};
  for (const id of ["interactive", "board", "feedback", "instructions", "position", "item",
    "suggestion", "actions", "join", "reject", "worksheet", "unlink", "reset", "toggle", "manual"]) {
    controls[id] = element({ focus() { focused = id; } });
  }
  const lines = [element(), element()];
  controls.worksheet.hidden = true;
  controls.worksheet.querySelectorAll = () => lines;
  controls.toggle.dataset = { on: "Enable", off: "Disable" };
  controls.suggestion.dataset.disabled = "Off";
  const tiles = ["budget", "space", "quote"].map(name => element({
    dataset: { pair: "cost", detail: name },
    hasAttribute: attr => attr === (name === "space" ? "data-space" : "data-item"),
    focus() { focused = name; },
  }));
  const slots = controls.board.children = tiles.map((tile, index) => {
    const slot = element({
      dataset: { slot: index + 1 },
      append(child) { this.firstElementChild = child; child.parentElement = this; },
    });
    slot.append(tile);
    return slot;
  });
  const script = require("path").join(require("path").dirname(process.argv[3]), "gravity.js");
  new Function("document", require("fs").readFileSync(script, "utf8"))({
    getElementById: id => controls[id.slice("gravity-".length)],
  });
  tiles[1].onclick();
  controls.join.onclick();
  expect("grouping focuses separate", focused, "unlink");
  for (const next of ["Enable", "Disable", "Enable"]) {
    controls.toggle.focus();
    controls.toggle.onclick();
    expect("only suggestions change", [controls.toggle.textContent, controls.worksheet.hidden,
      controls.board.hidden, controls.actions.hidden, focused], [next, false, true, true, "toggle"]);
    expect("group contents", lines.map(line => line.textContent), ["budget", "quote"]);
  }
  controls.unlink.onclick();
  expect("separating preserves placement", slots.map(slot => slot.firstElementChild.dataset.detail),
    ["space", "budget", "quote"]);
  expect("separating respects disabled suggestions", [controls.board.hidden, controls.worksheet.hidden,
    controls.actions.hidden, controls.suggestion.textContent, focused], [false, true, true, "Off", "budget"]);
  controls.toggle.onclick();
  expect("suggestions available again", controls.actions.hidden, false);
}

// A different device must not expand the selected context for an activity.
{
  const controls = {};
  const get = id => controls[id] ??= element({ focus() {}, replaceChildren() {} });
  const choice = value => element({ value, parentElement: element(), dataset: { note: "Note", next: "Step" } });
  let activity = choice("thesis"), device = choice("here");
  get("activity").querySelector = () => activity;
  get("device").querySelector = () => device;
  get("when").querySelector = () => get("later");
  new Function("document", require("fs").readFileSync(process.argv[4], "utf8"))({
    getElementById: id => get(id.slice("resume-".length)),
  });
  get("allow").onclick();
  get("next").checked = false;
  get("next").onchange();
  device = choice("expired");
  get("device").onchange();
  expect("expired access conceals context", [get("review").hidden, get("history").textContent], [true, ""]);
  device = choice("paired");
  get("device").onchange();
  expect("keep only the note", [get("note").checked, get("next").checked, get("proposal").hidden],
    [true, false, false]);
  get("note").checked = false;
  get("note").onchange();
  activity = choice("work");
  get("activity").onchange();
  get("allow").onclick();
  expect("independent selection", get("open").disabled, false);
  activity = choice("thesis");
  get("activity").onchange();
  expect("empty selection stays empty", get("open").disabled, true);
}

{
  const selected = element({value: "dark"});
  const picker = element({querySelector: () => selected});
  const light = element({media: "(max-aspect-ratio:1/1) and (prefers-color-scheme:light)"});
  const dark = element({media: "(prefers-color-scheme: dark)"});
  const originals = [light.media, dark.media];
  open({found: {"#site-theme": picker}, lists: {"picture source[media]": [light, dark]}});
  picker.fire("change");
  expect("manual dark keeps portrait constraint", [light.media, dark.media],
    ["(max-aspect-ratio:1/1) and (max-width: 0px)", "(min-width: 0px)"]);
  selected.value = "system";
  picker.fire("change");
  expect("restore system media", [light.media, dark.media], originals);
}
{
  const slider = element({valueAsNumber: 1}), meet = element(), reset = element();
  const circle = element(), square = element(), output = element();
  const plot = element({
    querySelector: key => ({input: slider, circle, rect: square, output})[key],
    querySelectorAll: () => [meet, reset],
  });
  open({found: {".plot": plot}});
  for (const sign of [-1, 1]) {
    meet.fire("click");
    expect("intersection side", Math.sign(circle.cx), sign);
    expect("line and curve coincide", Math.abs(circle.cy - square.y - .13) < 1e-10, true);
  }
  reset.fire("click");
  expect("back to x=1", [circle.cx, circle.cy], [1, 1]);
}

{
  const part = element({textContent: "B"}), copy = element({hidden: true});
  const result = element({textContent: "same", dataset: {lost: "missing", whole: "intact copy"}});
  const buttons = [element(), element(), element()];
  const controls = element({hidden: true, querySelectorAll: () => buttons});
  const parts = element({
    querySelector: key => ({"[data-part]": part, "tr[hidden]": copy, ".row": controls, '[role="status"]': result})[key],
  });
  open({found: {"[data-parts]": parts}});
  buttons[0].fire("click");
  expect("damage changes only part B", [part.textContent, copy.hidden, result.textContent], ["?", true, "missing"]);
  buttons[1].fire("click");
  expect("comparing does not repair the file", [part.textContent, copy.hidden, result.textContent], ["?", false, "intact copy"]);
  buttons[2].fire("click");
  expect("reset the example", [part.textContent, copy.hidden, result.textContent], ["B", true, "same"]);
}

process.exitCode = failures ? 1 : 0;
