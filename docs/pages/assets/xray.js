(() => {
  "use strict";
  const get = name => document.getElementById("xray-" + name);
  const choice = get("file");
  const files = document.querySelectorAll("#xray [data-file]");
  const revoke = get("revoke"), stop = get("sync");
  const states = new Map();

  function render() {
    const { revoked, stopped } = states.get(choice.value) || {};
    for (const file of files) file.hidden = file.dataset.file !== choice.value;
    for (const [action, note, closed] of [
      [revoke, get("access"), revoked],
      [stop, get("updates"), stopped],
    ]) {
      action.setAttribute("aria-disabled", String(!!closed));
      note.dataset.state = closed ? "closed" : "open";
      note.textContent = note.dataset[note.dataset.state];
    }
  }

  function end(key) {
    const state = states.get(choice.value) || {};
    if (state[key]) return;
    state[key] = true;
    states.set(choice.value, state);
    render();
  }

  revoke.onclick = () => end("revoked");
  stop.onclick = () => end("stopped");
  get("reset").onclick = () => {
    states.delete(choice.value);
    render();
  };
  choice.addEventListener("change", render);
  render();
  get("choice").hidden = false;
  get("actions").hidden = false;
})();
