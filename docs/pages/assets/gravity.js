(() => {
  "use strict";
  const get = name => document.getElementById("gravity-" + name);
  const board = get("board"), sheet = get("worksheet"), toggle = get("toggle");
  const manual = get("manual");
  const slots = [...board.children];
  const layout = slots.map(slot => slot.firstElementChild);
  const items = layout.filter(node => node.hasAttribute("data-item"));
  const rejected = new Set();
  let selected = items[0], partner, active = true, picking = false, drag;

  function select(item, moved = false) {
    if (drag) finish(null, false);
    selected = item;
    const pair = item.dataset.pair;
    partner = !picking && active && !rejected.has(pair) && items.find(other => other !== item && other.dataset.pair === pair);
    for (const slot of slots) {
      const tile = slot.firstElementChild;
      tile.setAttribute("aria-label", (tile.hasAttribute("data-space") ? board.dataset.spaceLabel : tile.textContent) +
        " · " + slot.dataset.slot);
    }
    for (const other of items) {
      other.setAttribute("aria-pressed", String(item === other));
      other.dataset.related = String(other === partner);
    }
    manual.textContent = picking ? manual.dataset.cancel : manual.dataset.start;
    const position = get("position");
    position.textContent = moved ? position.dataset.moved : "";
    get("item").textContent = item.dataset.detail;
    const suggestion = get("suggestion");
    suggestion.textContent = picking ? manual.dataset.pick : !active ? suggestion.dataset.disabled : !partner ? suggestion.dataset.rejected :
      partner.textContent + " · " + board.dataset[pair];
    get("actions").hidden = !sheet.hidden || !partner;
  }

  function place(space) {
    const from = selected.parentElement, to = space.parentElement;
    from.append(space);
    to.append(selected);
    select(selected, true);
    selected.focus({preventScroll: true});
  }

  function finish(event, drop) {
    if (!drag || (event && event.pointerId !== drag.id)) return;
    const { item, moving } = drag;
    drag = null;
    item.classList.remove("moving");
    item.style.removeProperty("translate");
    if (partner) partner.classList.remove("near");
    if (!drop || !moving) return;
    const target = document.elementFromPoint(event.clientX, event.clientY)?.closest("button");
    if (!target || !board.contains(target)) return;
    if (target === partner) join();
    else if (target.hasAttribute("data-space")) place(target);
  }

  for (const item of items) {
    item.onclick = () => {
      if (!picking) return select(item);
      picking = false;
      if (item === selected) return select(item);
      partner = item;
      join();
    };
    item.onpointerdown = event => {
      if (picking || drag || !event.isPrimary || event.button !== 0) return;
      select(item);
      item.setPointerCapture(event.pointerId);
      drag = {item, id: event.pointerId, x: event.clientX, y: event.clientY};
    };
    item.onpointermove = event => {
      if (!drag || event.pointerId !== drag.id) return;
      let dx = event.clientX - drag.x, dy = event.clientY - drag.y;
      if (!drag.moving && Math.hypot(dx, dy) < 5) return;
      drag.moving = true;
      item.classList.add("moving");
      if (partner) {
        const rect = partner.getBoundingClientRect();
        const x = rect.left + rect.width / 2 - event.clientX;
        const y = rect.top + rect.height / 2 - event.clientY;
        const distance = Math.hypot(x, y);
        const range = Math.min(rect.width, rect.height) * 1.25;
        partner.classList.toggle("near", distance < range);
        if (document.documentElement?.dataset.motion === "normal" && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
          const pull = Math.max(0, 1 - distance / range) * 0.24;
          dx += pull * x;
          dy += pull * y;
        }
      }
      item.style.translate = dx + "px " + dy + "px";
    };
    item.onpointerup = event => finish(event, true);
    item.onpointercancel = item.onlostpointercapture = event => finish(event, false);
  }
  for (const space of layout.filter(node => node.hasAttribute("data-space"))) {
    space.onclick = () => place(space);
  }
  board.onkeydown = event => {
    if (event.key !== "Escape") return;
    finish(null, false);
    if (picking) {
      picking = false;
      select(selected);
      selected.focus();
    }
  };

  function group(join) {
    if (drag) finish(null, false);
    sheet.hidden = !join;
    manual.hidden = join;
    board.hidden = get("feedback").hidden = get("instructions").hidden = join;
    get("actions").hidden = join || !partner;
    if (join) {
      const [a, b] = sheet.querySelectorAll("p");
      a.textContent = selected.dataset.detail;
      b.textContent = partner.dataset.detail;
    }
  }

  manual.onclick = () => {
    picking = !picking;
    select(selected);
    selected.focus();
  };
  function join() {
    group(true);
    get("unlink").focus();
  }
  get("join").onclick = join;
  get("unlink").onclick = () => {
    group(false);
    select(selected);
    selected.focus();
  };
  get("reject").onclick = () => {
    rejected.add(selected.dataset.pair);
    select(selected);
    selected.focus();
  };
  toggle.onclick = () => {
    picking = false;
    active = !active;
    toggle.textContent = active ? toggle.dataset.off : toggle.dataset.on;
    select(selected);
  };
  get("reset").onclick = () => {
    layout.forEach((node, i) => slots[i].append(node));
    rejected.clear();
    picking = false;
    active = true;
    toggle.textContent = toggle.dataset.off;
    group(false);
    select(items[0]);
    selected.focus();
  };
  select(selected);
  get("interactive").hidden = false;
})();
