// Everything here is extra: without it each page is complete and shows the end of every scene.
const root = document.documentElement,
  $ = (s, e = document) => e.querySelector(s),
  all = (s, e = document) => [...e.querySelectorAll(s)],
  calm = matchMedia("(prefers-reduced-motion: reduce)"),
  T = JSON.parse($("#words").textContent),
  W = JSON.parse($("#say")?.textContent || "{}"),
  say = (id, text) => ($("#" + id).textContent = text),
  pressed = (e) => e.getAttribute("aria-pressed") === "true",
  flip = (e) => e.setAttribute("aria-pressed", String(!pressed(e)));
root.classList.add("js");

// The page follows the system until a reader chooses otherwise. Keep the
// original width conditions and leave each scene's current srcset alone.
const themePicker = $("#site-theme");
if (themePicker) {
  const scheme = /\(prefers-color-scheme:\s*(dark|light)\)/i;
  const themeSources = all("picture source[media]")
    .filter(source => scheme.test(source.media))
    .map(source => [source, source.media]);
  themePicker.hidden = false;
  themePicker.addEventListener("change", () => {
    const theme = $('input:checked', themePicker).value;
    root.dataset.theme = theme;
    for (const [source, media] of themeSources) {
      source.media = theme === "system" ? media :
        media.replace(scheme, (_, mode) => mode.toLowerCase() === theme ? "(min-width: 0px)" : "(max-width: 0px)");
    }
  });
}

// Only carry named public destinations between equivalent translations.
function languageSection() {
  const section = location.hash?.slice(1);
  const shared = ["press", "website", "migration", "y2031", "y2036", "y2051", "horizons", "graph", "budget", "daily", "permission", "story", "far", "calculator", "resume", "travel"];
  for (const link of all("#langs a[data-offer]")) link.hash = shared.includes(section) && $("#" + section) ? section : "";
}
languageSection();
addEventListener("hashchange", languageSection);

// Only this engine bends what is behind the glass.
if (navigator.userAgentData?.brands.some((b) => b.brand === "Chromium")) root.classList.add("lens");

// Scroll progress drives the functional scenes only in Normal.
const stage = $(".stage");
const profiles = all('#site-motion input[name="site-motion"]');
const normalMotion = () => root.dataset.motion === "normal" && !calm.matches;
const seen = new Set(),
  watch = new IntersectionObserver(
    (list) => {
      for (const e of list) e.isIntersecting ? seen.add(e.target) : seen.delete(e.target);
      ask();
    },
    { rootMargin: "10% 0px" },
  );
let due = 0;
const ask = () => normalMotion() && (due ||= requestAnimationFrame(tick));
function tick() {
  due = 0;
  if (!normalMotion()) return;
  const height = innerHeight,
    steps = [];
  for (const e of seen) {
    const r = e.getBoundingClientRect(),
      long = r.height > height * 1.35 && e.matches(".open, .tall");
    let p = long ? -r.top / (r.height - height) : e.matches(".open") ? -r.top / r.height : (height * 0.95 - r.top) / (height * 0.62);
    if (e.matches(".tall")) p = p * 1.25 - 0.05;
    steps.push([e, Math.min(1, Math.max(0, p))]);
  }
  for (const [e, p] of steps) {
    e.style.setProperty("--p", p.toFixed(4));
    e.toggleAttribute("data-done", p > 0.97);
  }
}
let finishRecovery;
const motion = () => {
  const selected = profiles.find(input => input.checked)?.value;
  const mode = selected === "none" ? "none" : selected === "normal" && !calm.matches ? "normal" : "reduced";
  root.dataset.motion = mode;
  for (const input of profiles) {
    input.checked = input.value === mode;
    input.disabled = input.value === "normal" && calm.matches;
  }
  root.classList.toggle("live", normalMotion());
  if (!normalMotion()) {
    finishRecovery?.();
    for (const e of all("[data-p]")) {
      e.style.removeProperty("--p");
      e.removeAttribute("data-done");
    }
  }
  ask();
};
if (profiles.length) $("#site-motion").hidden = false;
for (const input of profiles) input.addEventListener("change", motion);
calm.addEventListener("change", motion);
for (const e of all("[data-p]")) watch.observe(e);
addEventListener("scroll", ask, { passive: true });
addEventListener("resize", ask);

// Organisations: the lights, the second place and the three locks.
const house = $(".house");
if (house) {
  const floors = all(".floor", house),
    initial = $("#lit").textContent;
  say("lit", W.lightsPrompt);
  for (const e of floors) {
    const state = $("[data-off]", e),
      on = state.textContent;
    e.onclick = () => {
      flip(e);
      state.textContent = pressed(e) ? on : state.dataset.off;
      const dark = floors.filter((floor) => !pressed(floor)).length;
      stage.style.setProperty("--out", dark);
      say("lit", dark === floors.length ? W.dark : dark ? initial : W.lit);
    };
  }
  // Without movement, present the recovery sequence together.
  const place = $("#place2"),
    out = $("#out");
  out.onclick = () => {
    if ("out" in place.dataset) return;
    if (!normalMotion()) {
      say("out-said", W.out.join(" "));
      return;
    }
    const key = $(".spare .i", place).getBoundingClientRect(),
      copy = $(".cube", place).getBoundingClientRect(),
      steps = [
        [() => (place.dataset.out = ""), 1300],
        [() => (place.dataset.key = ""), 1300],
        [() => (place.dataset.back = ""), 2000],
        [() => ["back", "key", "out"].forEach((d) => delete place.dataset[d])],
      ],
      go = (n) => {
        const [act, wait] = steps[n];
        act();
        say("out-said", W.out[n]);
        if (wait) {
          const timer = setTimeout(go, wait, n + 1);
          finishRecovery = () => {
            clearTimeout(timer);
            go(steps.length - 1);
            say("out-said", W.out.join(" "));
          };
          return;
        }
        finishRecovery = null;
        out.textContent = W.fail;
        out.removeAttribute("aria-disabled");
      };
    place.style.setProperty("--kx", copy.x - key.x - key.width - 6 + "px");
    place.style.setProperty("--ky", copy.y + copy.height / 2 - key.y - key.height / 2 + "px");
    out.textContent = W.failed;
    out.setAttribute("aria-disabled", "true");
    go(0);
  };
  const locks = all(".lock"),
    vault = $("#vault");
  for (const e of locks)
    e.onclick = () => {
      flip(e);
      const [reason, noor, sam] = locks.map(pressed),
        open = reason && noor && sam;
      vault.classList.toggle("open3", open);
      if (open) vault.classList.add("told");
      say(
        "vault-said",
        open ? W.locks.open : vault.matches(".told") ? W.closed : W.locks[noor && sam ? "reason" : reason && noor ? "sam" : reason && sam ? "noor" : reason || noor || sam ? "one" : "none"],
      );
    };
}

// Keep the translated list intact without scripts. The existing scene drives
// the lights until a visitor chooses a step, then resumes on further scrolling.
const road = $("#road");
if (road) {
  const bridge = $(".bridge", road);
  const buttons = all("li", bridge).map((item, index) => {
    const button = document.createElement("button");
    button.type = "button";
    button.append(...item.childNodes);
    item.append(button);
    button.onclick = () => {
      bridge.style.setProperty("--p", index / (buttons.length - 1));
      select(index);
    };
    return button;
  });
  const position = document.createElement("span");
  position.className = "step-count";
  position.setAttribute("aria-hidden", "true");
  $("ol", bridge).after(position);
  let current = -1;
  function select(index) {
    if (index === current) return;
    if (current >= 0) buttons[current].removeAttribute("aria-current");
    current = index;
    buttons[index].setAttribute("aria-current", "step");
    position.textContent = `${index + 1} / ${buttons.length}`;
  }
  function followScroll() {
    const progress = road.style.getPropertyValue("--p");
    if (progress) bridge.style.removeProperty("--p");
    else bridge.style.setProperty("--p", 0);
    select(Math.min(buttons.length - 1, Math.floor(Number(progress) * buttons.length)));
  }
  new MutationObserver(followScroll).observe(road, { attributes: true, attributeFilter: ["style"] });
  followScroll();
}

// Storage: a copy elsewhere, and two versions side by side.
const send = $("#send");
if (send) {
  send.onclick = () => {
    const away = "away" in stage.dataset;
    away ? delete stage.dataset.away : (stage.dataset.away = "");
    send.textContent = away ? W.send : W.undo;
    say("send-said", away ? W.gone : W.sent);
  };
  const versions = all(".ver");
  for (const e of versions)
    e.onclick = () => {
      for (const v of versions) v.setAttribute("aria-pressed", String(v === e));
      say("clash-said", W.front.replace("{text}", $("b", e).textContent));
    };
}

// The other main pages: one thing to do on each.
const paste = $("#paste");
if (paste)
  for (const b of all("button", paste))
    b.onclick = () => {
      b.setAttribute("aria-pressed", "true");
      $("em", b).textContent = W.got;
      say("paste-said", W.pasted[all('[aria-pressed="true"]', paste).length - 1].replace("{app}", b.dataset.app));
    };
const phone = $("#phone");
if (phone) {
  const answer = $("#answer"),
    second = $("#not-now"),
    heard = $("#call-words"),
    go = (state) => {
      phone.dataset.st = state;
      const talking = state === "talking",
        ringing = state === "ringing";
      say("call-said", W.says[state]);
      answer.textContent = talking ? W.end : ringing ? W.answer : W.again;
      second.hidden = !ringing && !talking;
      second.textContent = talking ? W.read : W.later;
      heard.hidden = true;
      if (!ringing) phone.scrollIntoView({ block: "nearest" });
    };
  answer.onclick = () => go({ ringing: "talking", talking: "ready", ready: "ringing", later: "ringing" }[phone.dataset.st]);
  second.onclick = () => {
    if (phone.dataset.st === "ringing") {
      go("later");
      return answer.focus();
    }
    heard.hidden = !heard.hidden;
    second.textContent = heard.hidden ? W.read : W.hide;
  };
}
const slider = $("#lamp");
if (slider) {
  const names = W.names,
    move = () => {
      const n = +slider.value,
        reached = all("#parts7 li").filter((e) => e.toggleAttribute("data-lit", +e.dataset.far >= n)).length;
      slider.style.setProperty("--v", (n - 1) * 25 + "%");
      slider.setAttribute("aria-valuetext", names[n - 1]);
      say("lamp-said", (reached === 10 ? W.all : reached ? W.some : W.none).replace("{n}", reached === 8 ? W.eight : reached).replace("{x}", W.steps[n - 1]));
    };
  slider.oninput = move;
  move();
}

// Finding a page: the list filters itself and nothing is sent. Without a match the whole list stays.
const fold = (s) => s.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");
for (const field of all("[data-filter]")) {
  const list = $(field.dataset.filter),
    items = all("li", list),
    status = $("[data-none]", field.parentElement);
  field.parentElement.hidden = false;
  field.addEventListener("input", () => {
    const words = fold(field.value)
        .split(/[^\p{L}\d]+/u)
        .filter(Boolean),
      fits = items.filter((i) => words.every((w) => fold(i.textContent + " " + (i.dataset.k || "")).includes(w))),
      some = words.length > 0 && fits.length > 0;
    for (const i of items) i.hidden = some && !fits.includes(i);
    for (const u of all("ul", list)) {
      const part = u.closest("section") || u.parentElement;
      part.hidden = some ? !$("li:not([hidden])", u) : !words.length && "more" in part.dataset;
    }
    status.textContent = !words.length ? "" : fits.length ? T.count.replace("#", fits.length) : status.dataset.none;
  });
}

// On a phone the lower bar leaves while you read on, and is back as soon as you scroll up.
let before = scrollY;
addEventListener(
  "scroll",
  () => {
    const by = scrollY - before;
    if (Math.abs(by) < 8) return;
    before = scrollY;
    root.classList.toggle("down", by > 0 && before > 80 && before < root.scrollHeight - innerHeight - 120);
  },
  { passive: true },
);
motion();

// Native selects truncate long names at large text sizes. Keep their labels,
// keyboard handling and pickers, and let the visible value wrap underneath.
for (const section of all("#org-demo, #assistant, #resume, #xray, #project, #adaptive, #history")) {
  const values = all("select", section).map((select) => {
    const box = document.createElement("span");
    const value = document.createElement("span");
    box.className = "choice-value";
    value.setAttribute("aria-hidden", "true");
    select.before(box);
    box.append(select, value);
    return () => {
      const text = select.selectedOptions[0]?.textContent || "";
      if (value.textContent !== text) value.textContent = text;
    };
  });
  const refresh = () => values.forEach((update) => update());
  refresh();
  // Reset, restore and calendar corrections can change more than one field.
  for (const event of ["input", "change", "click"]) section.addEventListener(event, refresh);
}

// A normal link still opens the image without scripting. Keep native pinch zoom and scroll.
const studyView = $("#study-view");
if (studyView?.showModal) {
  for (const link of all(".study-zoom")) {
    link.addEventListener("click", event => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button) return;
      event.preventDefault();
      const figure = link.closest("figure");
      const image = $("img", figure);
      const full = document.createElement("img");
      full.alt = "";
      full.src = image.currentSrc || image.src;
      $("#study-title").textContent = $("strong", figure).textContent + " " + $(".description", figure).textContent;
      const panel = $('[role="region"]', studyView);
      panel.replaceChildren(full);
      studyView.showModal();
      panel.scrollTo(0, 0);
    });
  }
}

const frames = $(".proof-frames");
if (frames) {
  const bar = frames.previousElementSibling;
  const buttons = all("button", bar);
  bar.hidden = false;
  function showFrame(index) {
    frames.scrollTo({left: index * frames.clientWidth, behavior: normalMotion() ? "smooth" : "instant"});
  }
  buttons.forEach((button, index) => {
    button.addEventListener("click", () => showFrame(index));
  });
  frames.addEventListener("scroll", () => {
    const current = Math.round(frames.scrollLeft / frames.clientWidth);
    buttons.forEach((button, index) => button.setAttribute("aria-pressed", String(current === index)));
  });
  frames.addEventListener("keydown", event => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    showFrame(Math.round(frames.scrollLeft / frames.clientWidth) + (event.key === "ArrowRight" ? 1 : -1));
  });
}

const scenes = $(".scene-list");
if (scenes) {
  const figure = scenes.closest("figure");
  const img = $("img", figure);
  const buttons = all("button", scenes);
  scenes.hidden = false;
  function selectScene(button) {
    const file = button.dataset.sceneFile;
    const url = new URL("h16-" + file, img.src);
    $("source", figure).srcset = url.href.replace("-licht.", "-donker.");
    img.src = url.href;
    $(".study-zoom", figure).href = url.href;
    $(".description", figure).textContent = button.dataset.caption;
    for (const b of buttons) b.setAttribute("aria-pressed", String(b === button));
  }
  for (const b of buttons) b.addEventListener("click", () => selectScene(b));
  let start;
  img.addEventListener("touchstart", e => {
    start = e.touches.length === 1 ? e.touches[0] : null;
  }, { passive: true });
  img.addEventListener("touchend", e => {
    if (!start) return;
    const end = e.changedTouches[0], dx = end.clientX - start.clientX;
    if (Math.abs(dx) > Math.max(50, Math.abs(end.clientY - start.clientY) * 2)) {
      const current = buttons.findIndex(b => b.getAttribute("aria-pressed") === "true");
      const next = buttons[current - Math.sign(dx)];
      if (next) selectScene(next);
    }
    start = null;
  });
}

// Fictional documents only. No file handles, persistence or network requests.
const choice = $("[data-choice]");
if (choice) {
  const card = choice.parentElement, table = $("[data-table]", card);
  const [actions, files] = all(".row", choice);
  const give = $("[data-give]", choice), again = $("[data-again]", choice);
  const answer = $('[role="status"]', card);
  const initial = table.textContent;
  let delay;
  function pause() {
    clearTimeout(delay);
    give.disabled = true;
    delay = setTimeout(() => { give.disabled = false; }, 1000);
  }
  function finish(state) {
    actions.hidden = true;
    again.hidden = false;
    answer.textContent = (state === "only" ? table.textContent + " · " : "") + answer.dataset[state];
    again.focus();
  }
  choice.hidden = false;
  pause();
  give.addEventListener("click", () => finish("only"));
  for (const b of all("[data-outcome]", choice)) b.addEventListener("click", () => finish(b.dataset.outcome));
  $("[data-other]", choice).addEventListener("click", () => {
    actions.hidden = true;
    files.hidden = false;
    $("button", files).focus();
  });
  for (const b of all("button", files)) b.addEventListener("click", () => {
    table.textContent = b.textContent;
    files.hidden = true;
    actions.hidden = false;
    pause();
    $("[data-other]", choice).focus();
  });
  again.addEventListener("click", () => {
    table.textContent = initial;
    answer.textContent = "";
    again.hidden = true;
    actions.hidden = false;
    pause();
    $("[data-other]", choice).focus();
  });
}

const reserve = $("#budget input");
if (reserve) {
  reserve.parentElement.hidden = false;
  const euro = new Intl.NumberFormat(root.lang, {style: "currency", currency: "EUR"});
  const total = () => { $("#budget output").textContent = euro.format(reserve.checked ? 1901.90 : 1729); };
  reserve.addEventListener("change", total);
  total();
}

const plot = $(".plot");
if (plot) {
  const slider = $("input", plot), dot = $("circle", plot), square = $("rect", plot);
  const [meet, reset] = all("button", plot);
  const number = new Intl.NumberFormat(root.lang, { maximumFractionDigits: 4 });
  const point = x => {
    const a = x * x - 2, b = x + 1;
    dot.setAttribute("cx", x);
    dot.setAttribute("cy", -a);
    square.setAttribute("x", x - .13);
    square.setAttribute("y", -b - .13);
    $("output", plot).textContent = "x ≈ " + number.format(x) + " · ● x² − 2 ≈ " + number.format(a)
      + " · ■ x + 1 ≈ " + number.format(b);
  };
  let side = -1;
  meet.addEventListener("click", () => {
    const x = (1 + side * Math.sqrt(13)) / 2;
    slider.value = x;
    point(x);
    side *= -1;
  });
  reset.addEventListener("click", () => { side = -1; slider.value = 1; point(1); });
  slider.addEventListener("input", () => point(slider.valueAsNumber));
  plot.hidden = false;
  point(slider.valueAsNumber);
}

const priorities = $("[data-priorities]");
if (priorities) {
  window.addEventListener("pagehide", () => {
    for (const task of all("input", priorities)) task.checked = false;
  });
}

const travel = $("[data-travel]");
if (travel) {
  const sources = all("input", travel), [show, skip] = all("button", travel);
  const result = $('[role="status"]', travel), empty = result.textContent;
  function clearSelection() {
    show.disabled = !sources.some(input => input.checked);
    result.textContent = empty;
  }
  for (const input of sources) input.addEventListener("change", clearSelection);
  show.addEventListener("click", () => {
    result.textContent = sources.filter(input => input.checked)
      .map(input => input.parentElement.textContent.trim()).join(" · ");
  });
  skip.addEventListener("click", () => {
    for (const input of sources) input.checked = false;
    clearSelection();
  });
  clearSelection();
  travel.hidden = false;
}

// A comparison illustrates the difference. It never writes to the damaged row.
const parts = $("[data-parts]");
if (parts) {
  const part = $("[data-part]", parts), copy = $("tr[hidden]", parts);
  const controls = $(".row", parts), [damage, compare, reset] = all("button", controls);
  const result = $('[role="status"]', parts), initial = result.textContent;
  controls.hidden = false;
  damage.addEventListener("click", () => {
    part.textContent = "?";
    copy.hidden = true;
    result.textContent = result.dataset.lost;
  });
  compare.addEventListener("click", () => {
    copy.hidden = false;
    result.textContent = result.dataset.whole;
  });
  reset.addEventListener("click", () => {
    part.textContent = "B";
    copy.hidden = true;
    result.textContent = initial;
  });
}
