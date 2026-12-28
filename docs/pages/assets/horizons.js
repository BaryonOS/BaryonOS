(() => {
  "use strict";
  const root = document.getElementById("horizons");
  const get = name => root.querySelector("#h-" + name);
  const copies = root.querySelectorAll("[data-report]");
  const original = copies[0].textContent;
  const wording = get("wording"), fixed = wording.textContent;
  const mode = get("mode"), manual = mode.textContent;
  const result = get("result");
  let repeating = false, checks = 0;

  function check() {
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
  get("once").onclick = check;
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
  for (const controls of root.querySelectorAll("[data-controls]")) controls.hidden = false;
})();
