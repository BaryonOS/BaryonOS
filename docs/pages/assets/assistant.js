(() => {
  "use strict";
  const get = name => document.getElementById("assistant-" + name);
  const source = get("source"), scenario = get("case");
  const calendar = get("calendar"), correct = get("correct");
  const time = get("time"), tone = get("tone");
  const status = get("status"), confirm = get("confirm"), decline = get("decline");

  const draft = get("draft"), review = get("review");

  function updateDraft() {
    const replies = tone.value === "short" ? tone : source;
    draft.value = review.hidden ? "" : replies.selectedOptions[0].dataset[time.value];
    get("suggestion").textContent = draft.value;
    confirm.disabled = !draft.value.trim();
  }

  function propose() {
    const kind = scenario.value;
    const wrong = kind === "wrong";
    const fallback = source.value === "work" ? "friend" : "work";
    calendar.textContent = calendar.dataset[wrong ? fallback : source.value];
    get("message").textContent = source.selectedOptions[0].dataset.message;
    get("hint").textContent = scenario.selectedOptions[0].dataset.hint;
    correct.hidden = !wrong;
    review.hidden = wrong || kind === "missing";

    const lateOnly = kind === "busy" || kind === "changed";
    time.options[0].disabled = lateOnly;
    time.value = lateOnly || kind === "preference" ? "late" : "early";
    tone.options[0].disabled = kind === "unclear";
    tone.value = kind === "unclear" || kind === "preference" ? "short" : "normal";
    updateDraft();

    status.dataset.state = "pending";
    status.textContent = "";
    time.disabled = tone.disabled = draft.disabled = decline.disabled = review.hidden;
    draft.readOnly = false;
  }

  function finish(state) {
    if (review.hidden || status.dataset.state !== "pending") return;
    if (state === "sent" && !draft.value.trim()) return;
    if (state === "declined") draft.value = "";
    draft.readOnly = true;
    status.dataset.state = state;
    status.textContent = status.dataset[state];
    time.disabled = tone.disabled = confirm.disabled = decline.disabled = true;
    get("reset").focus();
  }

  draft.oninput = () => {
    get("suggestion").textContent = "";
    confirm.disabled = !draft.value.trim();
  };
  source.onchange = scenario.onchange = propose;
  time.onchange = tone.onchange = updateDraft;
  correct.onclick = () => {
    scenario.value = "normal";
    propose();
    time.focus();
  };
  confirm.onclick = () => finish("sent");
  decline.onclick = () => finish("declined");
  get("reset").onclick = () => {
    source.value = "friend";
    scenario.value = "normal";
    propose();
    source.focus();
  };
  propose();
  get("interactive").hidden = false;
})();
