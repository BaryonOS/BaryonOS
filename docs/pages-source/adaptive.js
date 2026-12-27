(() => {
  "use strict";
  const get = name => document.getElementById("adaptive-" + name);
  const driver = get("driver"), workload = get("workload"), status = get("status");
  const allow = get("allow"), start = get("try"), keep = get("keep"), undo = get("undo");
  const current = get("current"), candidate = get("candidate");

  function show(state) {
    const active = state === "trial" || state === "kept";
    const pending = state === "proposal";
    const eligible = driver.value === "ready" || driver.value === "failed";
    const task = workload.selectedOptions[0].dataset;
    current.textContent = active ? task.setting : current.dataset.baseline;
    candidate.textContent = eligible ? task.setting : candidate.dataset.none;
    get("reason").textContent = eligible ? task.reason : "";
    get("reason").hidden = !eligible;
    status.dataset.state = state;
    status.textContent = status.dataset[state];

    allow.checked = false;
    allow.disabled = !pending;
    start.disabled = true;
    get("consent").hidden = start.hidden = get("decline").hidden = !pending;
    keep.hidden = state !== "trial";
    undo.hidden = !active;
  }

  function propose() {
    if (driver.value === "updated") show("stale");
    else if (driver.value === "unknown") show("unknown");
    else show("proposal");
  }

  function finish(state) {
    show(state);
    get("reset").focus();
  }

  driver.onchange = workload.onchange = propose;
  allow.onchange = () => {
    start.disabled = !allow.checked || status.dataset.state !== "proposal";
  };
  start.onclick = () => {
    if (status.dataset.state !== "proposal" || !allow.checked) return;
    if (driver.value === "failed") return finish("fallback");
    if (driver.value !== "ready") return propose();
    show("trial");
    keep.focus();
  };
  get("decline").onclick = () => finish("declined");
  keep.onclick = () => {
    show("kept");
    undo.focus();
  };
  undo.onclick = () => finish("undone");
  get("reset").onclick = () => {
    driver.value = "ready";
    workload.value = "call";
    propose();
    workload.focus();
  };

  function accessibility() {
    const panel = get("panel");
    panel.classList.toggle("large", get("large").checked);
    panel.classList.toggle("still", get("motion").checked);
  }
  get("large").onchange = get("motion").onchange = accessibility;
  accessibility();
  propose();
  get("controls").hidden = false;
})();
