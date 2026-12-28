(() => {
  "use strict";
  const get = name => document.getElementById("resume-" + name);
  const activity = get("activity"), when = get("when"), device = get("device");
  const note = get("note"), next = get("next"), result = get("result");
  const pause = get("pause"), notice = get("notice");
  const sessions = new Map();
  const selected = group => group.querySelector("input:checked");
  const current = () => sessions.get(selected(activity).value);
  const allowed = () => current() && selected(device).value !== "expired";

  function clearResult() {
    result.replaceChildren();
    result.dataset.state = "pending";
    get("open").disabled = !note.checked && !next.checked;
  }

  function review() {
    const session = current();
    const access = get("access");
    const choice = selected(activity);
    const showExample = !activity.disabled && (!session || allowed());
    get("thesis-scene").hidden = !showExample || choice.value !== "thesis";
    get("example").hidden = !showExample || choice.value === "thesis";
    get("example-title").textContent = get("example").hidden ? "" : choice.parentElement.textContent;
    get("example-note").textContent = get("example").hidden ? "" : choice.dataset.note;
    get("consent").hidden = !!session || activity.disabled;
    get("session").hidden = !session;
    get("review").hidden = !allowed();
    access.textContent = !session ? "" : allowed() ? access.dataset.allowed : access.dataset.denied;
    get("history").textContent = allowed() ? session.note : "";
    get("step").textContent = allowed() ? session.next : "";
    note.checked = !!allowed() && session.includeNote;
    next.checked = !!allowed() && !!session.next && session.includeNext;
    get("proposal").hidden = get("limit").hidden = !allowed() || !session.next;
    get("limited").hidden = !allowed() || !!session.next;
    pause.hidden = !allowed();
    get("paused").hidden = !allowed() || !session.paused;
    pause.textContent = session?.paused ? pause.dataset.continue : pause.dataset.pause;
    clearResult();
  }

  function finish(state) {
    if (!allowed()) return;
    result.dataset.state = state;
    result.textContent = result.dataset[state];
    if (state === "declined") return;
    for (const text of [selected(when).parentElement.textContent, selected(device).parentElement.textContent,
      note.checked && current().note, next.checked && current().next]) {
      if (!text) continue;
      const line = document.createElement("p");
      line.textContent = text;
      result.append(line);
    }
  }

  activity.onchange = () => {
    notice.textContent = "";
    review();
  };
  get("allow").onclick = () => {
    if (activity.disabled || current()) return;
    const choice = selected(activity);
    const { note, next } = choice.dataset;
    sessions.set(choice.value, { note, next, paused: false, includeNote: true, includeNext: true });
    notice.textContent = "";
    review();
    selected(when).focus();
  };
  device.onchange = review;
  when.onchange = clearResult;
  note.onchange = next.onchange = () => {
    if (!allowed()) return;
    current().includeNote = note.checked;
    current().includeNext = next.checked;
    clearResult();
  };
  get("open").onclick = () => finish("resumed");
  get("decline").onclick = () => finish("declined");
  get("limit").onclick = () => {
    if (!allowed()) return;
    current().next = "";
    review();
    note.focus();
  };
  pause.onclick = () => {
    if (!allowed()) return;
    const session = current();
    session.paused = !session.paused;
    pause.textContent = session.paused ? pause.dataset.continue : pause.dataset.pause;
    get("paused").hidden = !session.paused;
  };
  get("forget").onclick = () => {
    sessions.delete(selected(activity).value);
    review();
    notice.textContent = notice.dataset.forgotten;
    get("allow").focus();
  };
  function disable(off) {
    sessions.clear();
    activity.disabled = get("disable").hidden = off;
    get("enable").hidden = !off;
    notice.textContent = off ? notice.dataset.disabled : "";
    review();
    (off ? get("enable") : selected(activity)).focus();
  }
  get("disable").onclick = () => disable(true);
  get("enable").onclick = () => disable(false);
  review();
  activity.hidden = get("actions").hidden = false;
})();
