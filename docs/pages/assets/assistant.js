(() => {
  "use strict";
  for (const article of document.querySelectorAll("#assistant article")) {
    const get = name => article.querySelector("[data-" + name + "]");
    const times = article.querySelectorAll("[data-time]");
    const draft = get("draft"), status = get("status"), confirm = get("confirm");
    const save = get("save"), decline = get("decline"), reset = get("reset");
    // A personal edit for one time must not silently follow a different time.
    const edits = new Map();

    function suggest() {
      const time = article.querySelector("[data-time]:checked");
      draft.value = edits.get(time) ?? time.dataset.reply;
      get("suggestion").textContent = draft.value;
      confirm.disabled = !draft.value.trim();
    }

    function start() {
      edits.clear();
      status.dataset.state = "pending";
      status.textContent = "";
      times[0].checked = true;
      for (const time of times) time.disabled = false;
      draft.readOnly = save.disabled = decline.disabled = false;
      reset.hidden = true;
      suggest();
    }

    function finish(state) {
      if (status.dataset.state !== "pending") return;
      if (state === "sent" && !draft.value.trim()) return;
      edits.clear();
      if (state !== "sent") draft.value = "";
      get("suggestion").textContent = "";
      for (const time of times) time.disabled = true;
      draft.readOnly = confirm.disabled = save.disabled = decline.disabled = true;
      status.dataset.state = state;
      const time = article.querySelector("[data-time]:checked");
      status.textContent = (state === "declined" ? "" : time.value + " · ") + status.dataset[state];
      reset.hidden = false;
      reset.focus();
    }

    for (const time of times) time.onchange = suggest;
    draft.oninput = () => {
      edits.set(article.querySelector("[data-time]:checked"), draft.value);
      get("suggestion").textContent = "";
      confirm.disabled = !draft.value.trim();
    };
    confirm.onclick = () => finish("sent");
    save.onclick = () => finish("saved");
    decline.onclick = () => finish("declined");
    reset.onclick = () => {
      start();
      times[0].focus();
    };
    start();
    get("preview").hidden = true;
    get("review").hidden = false;
  }
})();
