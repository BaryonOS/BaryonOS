(() => {
  "use strict";
  const actions = document.getElementById("xray-actions");
  for (const file of document.querySelectorAll("#xray [data-file]")) {
    file.querySelector("dl").after(actions.content.cloneNode(true));
    const access = file.querySelector("[data-access]");
    const updates = file.querySelector("[data-updates]");
    const button = name => file.querySelector(`[data-action="${name}"]`);

    function render(grant, sync) {
      file.dataset.grant = grant;
      file.dataset.sync = sync;
      for (const [note, state] of [[access, grant], [updates, sync]]) {
        note.dataset.state = state;
        note.textContent = note.dataset[state];
      }
      button("limit").setAttribute("aria-disabled", String(grant !== "open"));
      button("revoke").setAttribute("aria-disabled", String(grant === "closed"));
      button("sync").setAttribute("aria-disabled", String(sync === "closed"));
    }

    button("limit").onclick = () => {
      if (file.dataset.grant === "open") render("limited", file.dataset.sync);
    };
    button("revoke").onclick = () => {
      if (file.dataset.grant !== "closed") render("closed", file.dataset.sync);
    };
    button("sync").onclick = () => {
      if (file.dataset.sync !== "closed") render(file.dataset.grant, "closed");
    };
    button("reset").onclick = () => render("open", "open");
    render("open", "open");
  }
})();
