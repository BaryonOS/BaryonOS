(() => {
  "use strict";
  const get = name => document.getElementById("resume-" + name);
  const activity = get("activity"), when = get("when"), device = get("device");
  const note = get("note"), next = get("next"), result = get("result");
  const pause = get("pause"), notice = get("notice");
  const sessions = new Map();
  const current = () => sessions.get(activity.value);
  const allowed = () => current() && device.value !== "expired";

  function clearResult() {
    result.replaceChildren();
    result.dataset.state = "pending";
    get("open").disabled = !note.checked && !next.checked;
  }

  function review() {
    const session = current();
    const access = get("access");
    get("consent").hidden = !!session || activity.disabled;
    get("session").hidden = !session;
    get("review").hidden = !allowed();
    access.textContent = !session ? "" : allowed() ? access.dataset.allowed : access.dataset.denied;
    get("history").textContent = allowed() ? session.note : "";
    get("step").textContent = allowed() ? session.next : "";
    note.checked = !!allowed();
    next.checked = !!allowed() && !!session.next;
    get("proposal").hidden = get("limit").hidden = !next.checked;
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
    for (const text of [when.selectedOptions[0].text, device.selectedOptions[0].text,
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
    const { note, next } = activity.selectedOptions[0].dataset;
    sessions.set(activity.value, { note, next, paused: false });
    notice.textContent = "";
    review();
    when.focus();
  };
  device.onchange = review;
  when.onchange = note.onchange = next.onchange = clearResult;
  get("open").onclick = () => finish("resumed");
  get("decline").onclick = () => finish("declined");
  get("limit").onclick = () => {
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
    sessions.delete(activity.value);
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
    (off ? get("enable") : activity).focus();
  }
  get("disable").onclick = () => disable(true);
  get("enable").onclick = () => disable(false);
  review();
  get("interactive").hidden = false;
})();
