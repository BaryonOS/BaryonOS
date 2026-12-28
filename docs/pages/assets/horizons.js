(() => {
  "use strict";
  const root = document.getElementById("horizons");
  const get = name => root.querySelector("#h-" + name);
  // Only fictional labels change. No document, permission or reminder leaves this page.
  const choice = get("choice"), first = choice.textContent;
  const right = get("right"), none = right.textContent;
  const question = get("question"), find = get("find");
  const tables = [get("times"), get("budget")];
  let lastPress = performance.now(), permitted = false;
  function press(event) {
    const now = performance.now();
    permitted = !event.repeat && now - lastPress >= 1000;
    lastPress = now;
    if (event.key === "Escape") {
      event.preventDefault();
      answer("deny");
    }
  }
  question.addEventListener("keydown", press);
  question.addEventListener("pointerdown", press);
  function deliberate(action) {
    return () => {
      if (permitted || performance.now() - lastPress >= 1000) action();
      else get("wait").focus();
      permitted = false;
      lastPress = performance.now();
    };
  }
  function select(text) {
    choice.textContent = text;
    choice.hidden = !text;
    get("confirm").hidden = !text;
  }
  find.oninput = () => {
    select("");
    const term = find.value.trim().toLowerCase();
    for (const table of tables) table.hidden = !table.textContent.toLowerCase().includes(term);
    get("empty").hidden = tables.some(table => !table.hidden);
  };
  function answer(action) {
    const read = action === "confirm", later = action === "later";
    const closed = read || later || action === "deny";
    question.hidden = closed;
    get("ask").hidden = closed;
    get("revoke").hidden = !read;
    get("return").hidden = !later;
    get("reset").hidden = action !== "deny";
    right.textContent = read ? right.dataset.read + " " + choice.textContent :
      later ? none + ". " + right.dataset.held : none;
    get("picker").hidden = true;
    get("other").hidden = false;
    select(closed ? "" : first);
    permitted = false;
    lastPress = performance.now();
    get(read ? "revoke" : later ? "return" : closed ? "reset" : "ask").focus();
  }
  for (const action of ["deny", "later", "revoke", "return", "reset"]) {
    get(action).onclick = () => answer(action);
  }
  get("confirm").onclick = deliberate(() => {
    if (!choice.hidden) answer("confirm");
  });
  get("other").onclick = deliberate(() => {
    get("picker").hidden = false;
    get("other").hidden = true;
    find.value = "";
    find.oninput();
    find.focus();
  });
  for (const table of tables) table.onclick = deliberate(() => {
    select(table.textContent);
    get("confirm").focus();
  });

  for (const controls of root.querySelectorAll("[data-controls]")) controls.hidden = false;
  if (!get("report")) return;
  const copies = root.querySelectorAll("[data-report]");
  const original = copies[0].textContent;
  const wording = get("wording"), fixed = wording.textContent;
  const mode = get("mode"), manual = mode.textContent;
  const result = get("result");
  let repeating = false, checks = 0;

  function resume(open) {
    get("report").hidden = !open;
    get("fare").hidden = !get("show").checked;
    get("show").disabled = open;
    get("open").hidden = open;
    get("close").hidden = !open;
  }
  resume(false);
  get("open").onclick = () => { resume(true); get("close").focus(); };
  get("close").onclick = () => { resume(false); get("open").focus(); };

  function check() {
    get("forget").hidden = false;
    result.textContent = copies[0].textContent === original ? result.dataset.mismatch : result.dataset.match;
    get("count").textContent = String(++checks);
  }

  function write(text) {
    for (const copy of copies) copy.textContent = text;
    result.textContent = "";
    if (repeating) check();
  }

  function review(choice) {
    const decided = choice !== "undo";
    for (const action of ["edit", "apply", "skip"]) get(action).hidden = decided;
    get("undo").hidden = !decided;
    get("kept").hidden = choice !== "skip";
    if (!decided) wording.textContent = fixed;
    write(choice === "apply" ? wording.textContent : original);
    get(decided ? "undo" : "edit").focus();
  }

  for (const action of ["apply", "skip", "undo"]) get(action).onclick = () => review(action);
  get("edit").onclick = () => {
    wording.textContent = wording.textContent === fixed ? wording.dataset.alternate : fixed;
  };
  get("write").onclick = () => {
    write(copies[0].textContent === original ? fixed : original);
    get("kept").hidden = true;
  };

  function permission(repeat, discussing) {
    repeating = repeat;
    result.textContent = "";
    mode.textContent = discussing ? get("discuss").dataset.stopped : repeat ? get("repeat").textContent : manual;
    get("repeat").setAttribute("aria-pressed", String(repeat));
    get("once").disabled = repeat;
    get("stop").hidden = !repeat;
    get("write").parentElement.hidden = discussing;
    get("discuss").hidden = discussing;
    get("again").hidden = !discussing;
    if (repeat) check();
  }
  get("once").onclick = () => {
    mode.textContent = manual;
    check();
  };
  get("forget").onclick = () => {
    const discussing = get("discuss").hidden;
    permission(false, discussing);
    checks = 0;
    get("count").textContent = "0";
    get("forget").hidden = true;
    mode.textContent = get("forget").dataset.forgot;
    get(discussing ? "again" : "once").focus();
  };
  get("repeat").onclick = () => permission(!repeating, false);
  get("stop").onclick = () => {
    permission(false, false);
    get("repeat").focus();
  };
  get("discuss").onclick = () => {
    permission(false, true);
    get("again").focus();
  };
  get("again").onclick = () => {
    permission(false, false);
    get("write").focus();
  };
})();
