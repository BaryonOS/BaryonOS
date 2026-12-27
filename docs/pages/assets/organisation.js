(() => {
  "use strict";
  const get = name => document.getElementById("org-" + name);
  const lights = get("lights");
  const link = lights.firstElementChild;
  const floors = [...document.querySelectorAll(".house .floor")];
  const showLights = () => {
    const night = floors.length && floors.every(floor => floor.getAttribute("aria-pressed") === "false");
    link.textContent = night ? lights.dataset.night : lights.dataset.day;
  };
  for (const floor of floors) floor.addEventListener("click", showLights);
  showLights();

  const size = get("size"), sites = get("sites"), kit = get("kit");
  const plan = () => {
    const large = size.value === "large";
    const show = {
      compact: !large && kit.value === "none",
      reuse: !large && kit.value === "mini",
      spare: large && kit.value === "mini",
      central: large,
      existing: kit.value === "server",
      branch: sites.value !== "1",
    };
    for (const item of get("plan").children) item.hidden = !show[item.dataset.plan];
  };
  for (const choice of [size, sites, kit]) choice.addEventListener("change", plan);

  const status = get("status"), network = get("network"), edit = get("edit"), keep = get("keep");
  const show = state => {
    const offline = state === "offline" || state === "edited";
    status.dataset.state = state;
    status.textContent = status.dataset[state];
    network.textContent = offline ? network.dataset.connect : network.dataset.disconnect;
    network.hidden = state === "conflict";
    edit.hidden = state !== "offline";
    keep.hidden = state !== "conflict";
  };
  network.onclick = () => {
    const state = status.dataset.state;
    show(state === "edited" ? "conflict" : state === "offline" ? "synced" : "offline");
    if (!keep.hidden) keep.focus();
  };
  edit.onclick = () => {
    show("edited");
    network.focus();
  };
  keep.onclick = () => {
    show("resolved");
    network.focus();
  };
  get("reset").onclick = () => {
    for (const choice of [size, sites, kit]) choice.selectedIndex = 0;
    plan();
    show("online");
    size.focus();
  };
  plan();
  get("controls").hidden = false;

  const bridge = document.querySelector("#road .bridge");
  const steps = [...bridge.querySelectorAll("ol button")];
  const notes = document.querySelectorAll("#road details > div > p > b:first-child");
  if (steps.length && steps.length === notes.length) {
    const guide = document.createElement("span");
    guide.className = "org-guide";
    steps.forEach((step, index) => {
      const note = document.createElement("span");
      note.id = "org-step-" + index;
      note.textContent = notes[index].parentElement.textContent;
      step.setAttribute("aria-describedby", note.id);
      guide.append(note);
    });
    bridge.append(guide);
    const explain = () => steps.forEach((step, index) => {
      guide.children[index].style.visibility = step.hasAttribute("aria-current") ? "visible" : "hidden";
    });
    new MutationObserver(explain).observe(bridge, { subtree: true, attributeFilter: ["aria-current"] });
    explain();
  }
})();
