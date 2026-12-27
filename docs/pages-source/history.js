(() => {
  "use strict";
  const get = name => document.getElementById("history-" + name);
  const mode = get("mode"), status = get("status");
  const methods = document.querySelectorAll("#history [data-method]");

  function show(state) {
    status.dataset.state = state;
    status.textContent = status.dataset[state];
    get("wall").querySelector("img").hidden = state !== "placed";
    get("undo").disabled = state === "ready";
    for (const method of methods) {
      method.hidden = method.dataset.method !== mode.value;
      method.querySelector("h3").hidden = true;
      method.querySelector("div").hidden = false;
      for (const button of method.querySelectorAll("button")) {
        const second = button === get("place") || button === get("pin");
        button.disabled = state !== (second ? "selected" : "ready");
      }
    }
    for (const name of ["select", "front"]) {
      get(name).setAttribute("aria-pressed", String(state === "selected"));
    }
  }

  mode.onchange = () => show("ready");
  get("select").onclick = get("front").onclick = () => {
    show("selected");
    get(mode.value === "desktop" ? "place" : "pin").focus();
  };
  function finish(state) {
    show(state);
    get("undo").focus();
  }
  for (const name of ["run", "place", "tap", "pin", "accept"]) {
    get(name).onclick = () => finish("placed");
  }
  get("reject").onclick = () => finish("rejected");
  get("undo").onclick = () => {
    show("ready");
    mode.focus();
  };
  show("ready");
  get("picker").hidden = get("output").hidden = false;
})();
