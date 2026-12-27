// Everything here is extra: without it each page is complete and shows the end of every scene.
// Remembered: the photo, the document and the points of light. In sessionStorage, for this visit only. Nothing is sent.
const root = document.documentElement,
  $ = (s, e = document) => e.querySelector(s),
  all = (s, e = document) => [...e.querySelectorAll(s)],
  calm = matchMedia("(prefers-reduced-motion: reduce)"),
  T = JSON.parse($("#words").textContent),
  W = JSON.parse($("#say")?.textContent || "{}"),
  say = (id, text) => ($("#" + id).textContent = text),
  pressed = (e) => e.getAttribute("aria-pressed") === "true",
  flip = (e) => e.setAttribute("aria-pressed", String(!pressed(e))),
  VISIT = "baryon-visit";
root.classList.add("js");
// Only this engine bends what is behind the glass.
if (navigator.userAgentData?.brands.some((b) => b.brand === "Chromium")) root.classList.add("lens");

let visit = {};
try {
  visit = JSON.parse(sessionStorage.getItem(VISIT)) || {};
} catch {}
const keep = () => {
  try {
    Object.keys(visit).length ? sessionStorage.setItem(VISIT, JSON.stringify(visit)) : sessionStorage.removeItem(VISIT);
  } catch {}
  paint();
};

// What you did comes back on every page.
const picture = (n) => `/assets/foto-${n}.webp`;
function paint() {
  const n = visit.photo || 5,
    lights = visit.lights || [];
  for (const e of all("img.mine")) if (e.getAttribute("src") !== picture(n)) e.src = picture(n);
  // In the exhibition your photo hangs first; photo 8 may not be shown there.
  const first = $(".wall .art");
  if (first && !first.closest("[data-touched]") && n !== 8 && +first.dataset.photo !== n) {
    const other = $(`.wall .art[data-photo="${n}"]`),
      was = +first.dataset.photo;
    for (const [frame, k] of [
      [first, n],
      [other, was],
    ]) {
      frame.dataset.photo = k;
      $("img", frame).src = picture(k);
      $("img", frame).alt = W.photos[k - 1];
    }
  }
  const why = $(".why");
  if (why) why.hidden = !visit.photo || visit.photo === 8;
  const known = $("#known");
  if (known) {
    const what = [visit.photo && W.photo, visit.doc && W.document, lights.length && W.lights].filter(Boolean);
    known.textContent = what.length ? W.tab.replace("{x}", what.join(W.join)) : W.nothing;
    $("#empty").hidden = !what.length;
  }
  all(".mark i").forEach((e, k) => e.classList.toggle("on", lights.includes(k)));
  for (const e of all("[data-spark]")) {
    const on = lights.includes(+e.dataset.spark);
    e.classList.toggle("on", on);
    e.setAttribute("aria-pressed", String(on));
  }
  const kept = [visit.photo && T.photo, visit.doc && T.document, lights.length && (lights.length > 1 ? T.lights.replace("#", lights.length) : T.light)].filter(Boolean),
    text = kept.join(", ") + ".";
  for (const box of all(".mem")) {
    box.hidden = !kept.length;
    $("span", box).textContent = text;
  }
}
for (const e of all(".forget"))
  e.onclick = () => {
    visit = {};
    if ($(".o-home")) given(false);
    keep();
    $("#main").focus({ preventScroll: true });
  };

// Scrolling: one number per scene, only for the scenes in view. The light behind the page leans to the scene you are reading.
const seen = new Set(),
  watch = new IntersectionObserver(
    (list) => {
      for (const e of list) e.isIntersecting ? seen.add(e.target) : seen.delete(e.target);
      ask();
    },
    { rootMargin: "10% 0px" },
  );
let due = 0;
const ask = () => (due ||= requestAnimationFrame(tick));
function tick() {
  due = 0;
  if (calm.matches) return;
  const height = innerHeight,
    whole = root.scrollHeight - height,
    steps = [];
  for (const e of seen) {
    const r = e.getBoundingClientRect(),
      long = r.height > height * 1.35 && e.matches(".open, .tall");
    let p = long ? -r.top / (r.height - height) : e.matches(".open") ? -r.top / r.height : (height * 0.95 - r.top) / (height * 0.62);
    if (e.matches(".tall")) p = p * 1.25 - 0.05;
    steps.push([e, Math.min(1, Math.max(0, p))]);
  }
  root.style.setProperty("--y", (whole > 0 ? scrollY / whole : 0).toFixed(3));
  let best = null,
    far = 9;
  for (const e of all("main > section")) {
    const b = e.getBoundingClientRect(),
      off = b.top > height / 2 ? b.top / height - 0.5 : b.bottom < height / 2 ? 0.5 - b.bottom / height : 0,
      middle = Math.min(Math.abs(b.top + b.height / 2 - height / 2) / Math.max(height, b.height), 1);
    if (off + middle < far) {
      far = off + middle;
      best = e;
    }
  }
  if (best) {
    const pair = $(".duo", best);
    root.style.setProperty("--lx", pair ? (pair.matches(".flip") ? -22 : 22) : 0);
    root.style.setProperty("--lit", Math.max(0.25, 1 - far * 1.3).toFixed(2));
  }
  for (const [e, p] of steps) {
    e.style.setProperty("--p", p.toFixed(4));
    e.toggleAttribute("data-done", p > 0.97);
  }
}
const motion = () => {
  root.classList.toggle("live", !calm.matches);
  if (calm.matches)
    for (const e of all("[data-p]")) {
      e.style.removeProperty("--p");
      e.removeAttribute("data-done");
    }
  ask();
};
calm.addEventListener("change", motion);
for (const e of all("[data-p]")) watch.observe(e);
addEventListener("scroll", ask, { passive: true });
addEventListener("resize", ask);

// Light follows the pointer and comes to rest.
let toX = 0,
  toY = 0,
  x = 0,
  y = 0,
  run = 0;
const stage = $(".stage"),
  glide = () => {
    x += (toX - x) * 0.12;
    y += (toY - y) * 0.12;
    stage.style.setProperty("--mx", x.toFixed(3));
    stage.style.setProperty("--my", y.toFixed(3));
    run = Math.abs(toX - x) + Math.abs(toY - y) > 0.004 ? requestAnimationFrame(glide) : 0;
  };
addEventListener(
  "pointermove",
  (e) => {
    for (const g of all(".glass")) {
      const r = g.getBoundingClientRect();
      if (!r.width || Math.abs(e.clientY - (r.top + r.height / 2)) > 260) continue;
      g.style.setProperty("--lx", ((e.clientX - r.left) / r.width).toFixed(3));
      g.style.setProperty("--ly", ((e.clientY - r.top) / r.height).toFixed(2));
    }
    if (!stage || calm.matches || e.pointerType === "touch" || scrollY > innerHeight) return;
    toX = (e.clientX / innerWidth) * 2 - 1;
    toY = (e.clientY / innerHeight) * 2 - 1;
    run ||= requestAnimationFrame(glide);
  },
  { passive: true },
);

// Home: give one thing, take it back. While it is given, nothing else can be picked, not by keyboard either.
const given = (yes) => {
  $(".o-home .stage").toggleAttribute("data-given", yes);
  for (const e of all("[name=photo]")) e.disabled = yes;
};
if ($(".o-home")) {
  const pick = () => +$("[name=photo]:checked").value,
    work = () => $("[name=place]:checked").value === "work",
    told = () => say("got", work() ? W.gavework.replace("{doc}", W.docs[pick() - 1]) : W.gave);
  // Home remembers a photo and work a document. Each has its own answer.
  const what = () => (work() ? "doc" : "photo"),
    asked = $(".ring .q p"),
    question = [...asked.childNodes],
    show = () => {
      const n = visit[what()];
      asked.replaceChildren(...question);
      if (!n) return given(false);
      $(`[name=photo][value="${n}"]`).checked = true;
      given(true);
      told();
    };
  if (visit.photo || visit.doc) {
    $(`[name=place][value=${visit.photo ? "home" : "work"}]`).checked = true;
    show();
  }
  for (const e of all("[name=place]"))
    e.onchange = () => {
      show();
    };
  $("#give").onclick = () => {
    visit[what()] = pick();
    given(true);
    told();
    say("said", `${$("#got").textContent} ${W.kept}`);
    keep();
    $("#back").focus({ preventScroll: true });
  };
  $("#back").onclick = () => {
    const text = work() ? W.tookwork : W.took;
    given(false);
    delete visit[what()];
    keep();
    say("said", text);
    asked.textContent = text;
    $("#give").focus({ preventScroll: true });
  };
  $("#no").onclick = () => {
    say("said", W.refused);
    asked.textContent = W.refused;
  };
  // The proposal is not the only way: pick another on the same wall, or search. The app learns nothing of it.
  const field = $("#find-photo"),
    search = () => {
      const words = field.value.trim().toLowerCase().split(/\s+/).filter(Boolean),
        found = all(".pane", stage).filter((e) => {
          const fits = words.every((w) => e.dataset.w.includes(w));
          e.classList.toggle("away", !fits);
          return fits;
        }).length;
      say("which", !words.length ? W.search : found ? W.found.replace("{n}", found) : W.none);
    },
    chosen = () => {
      delete stage.dataset.choosing;
      field.value = "";
      search();
      $("#give").focus({ preventScroll: true });
    };
  $("#another").onclick = () => {
    stage.dataset.choosing = "";
    field.placeholder = work() ? W.work : W.home;
    say("said", W.look);
    field.focus({ preventScroll: true });
  };
  field.oninput = search;
  $("#anyway").onclick = chosen;
  // A real pointer has detail; the arrow keys only move the choice.
  stage.addEventListener("click", (e) => {
    if (e.detail && e.target.closest(".pane") && "choosing" in stage.dataset) setTimeout(chosen);
  });
  stage.addEventListener("keydown", (e) => {
    if (!("choosing" in stage.dataset)) return;
    if (e.key === "Escape") chosen();
    if (e.key !== "Enter") return;
    const pane = e.target === field ? $(".pane:not(.away) input", stage) : e.target.name === "photo" && e.target;
    if (!pane) return;
    e.preventDefault();
    pane.checked = true;
    chosen();
  });
  $("#restore").onclick = () => {
    const sheets = $("#sheets"),
      now = $("[data-now]"),
      old = $("[data-old]"),
      right = sheets.toggleAttribute("data-right"),
      [tag, note, button] = right ? W.right : W.wrong;
    [now.textContent, old.textContent] = [old.textContent, now.textContent];
    $(".s2 .tag").textContent = tag;
    $("#oops").textContent = note;
    $("#restore span").textContent = button;
    sheets.classList.remove("swap");
    sheets.offsetWidth; // starts the movement again
    sheets.classList.add("swap");
    say("restored", W.swapped.replace("{text}", now.textContent));
  };
}

// The desktop: an answer lies ready. Send it, choose another time, or say no. What was sent stays sent: a change is a new message.
const desk = $("#desk");
if (desk) {
  const X = W.desk,
    row = $(".d-time"),
    other = $("#d-other"),
    decline = $("#d-no"),
    usual = "14:00";
  let time = usual,
    no = false,
    sent = false,
    earlier = false,
    last = "";
  row.id = "d-times";
  other.setAttribute("aria-controls", row.id);
  const times = (open) => {
      row.hidden = !open;
      other.setAttribute("aria-expanded", String(open));
      // The choices precede the trigger, so Tab would otherwise skip them.
      if (open) $("button", row).focus();
    },
    draw = (spoken) => {
      const kind = no ? "no" : time === usual ? "yes" : "other";
      say("d-text", (earlier ? X.again : X.first)[kind].replace("{t}", time));
      say("d-agenda", X.agenda[kind].replace("{t}", time));
      $("#d-head span").textContent = sent ? X.sent : X.will;
      $("#d-send").textContent = sent ? X.change : X.send;
      other.hidden = decline.hidden = sent;
      if (sent) last = kind + time;
      $("#d-send").toggleAttribute("data-same", !sent && kind + time === last);
      decline.textContent = no ? X.accept : X.decline;
      desk.dataset.st = sent ? "sent" : no ? "no" : "";
      for (const b of all("[data-t]", row)) b.setAttribute("aria-pressed", String(!no && b.dataset.t === time));
      say("d-said", spoken || `${sent ? X.sent : X.will}: ${$("#d-text").textContent}`);
    };
  $("#d-send").onclick = () => {
    times(sent);
    if (sent) {
      sent = false;
      earlier = true;
      return draw(X.follow);
    }
    // The same message does not go out twice.
    if ("same" in $("#d-send").dataset) {
      times(true);
      say("d-agenda", X.same);
      return say("d-said", X.same);
    }
    sent = true;
    draw();
  };
  other.onclick = () => {
    times(row.hidden);
    if (!no) return;
    no = false;
    draw();
  };
  row.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    times(false);
    other.focus();
  });
  row.onclick = (e) => {
    const b = e.target.closest("[data-t]");
    if (!b) return;
    time = b.dataset.t;
    no = false;
    draw();
  };
  decline.onclick = () => {
    no = !no;
    times(false);
    draw();
  };
}

// Future: a wall of photos, and help that stops by itself.
const hall = $("#hall");
if (hall) {
  const count = () => all('.art[aria-pressed="true"]', hall).length,
    cast = $(".cast img"),
    next = $("#next"),
    level = (v) => all("[name=help]").forEach((e) => (e.checked = +e.value === v)),
    rest = () => {
      clearInterval(timer);
      timer = 0;
      next.textContent = W.next;
    },
    order = () => [...new Set([visit.photo || 5, 2, 6, 7])],
    // German writes its nouns with a capital letter.
    name = (n) => (root.lang === "de" ? W.photos[n - 1] : W.photos[n - 1].toLowerCase()),
    coming = () => say("then", W.then.replace("{x}", name(order()[(at + 1) % order().length]))),
    show = () => {
      cast.src = picture(order()[++at % order().length]);
      coming();
    },
    album = $("#album"),
    clear = $("#clear"),
    ready = () => {
      const n = count();
      album.textContent = W.hang;
      album.disabled = clear.hidden = !n;
      say("album-said", !n ? W.empty : n === 1 ? W.one : W.many.replace("{n}", n));
    };
  let at = 0,
    timer = 0;
  for (const e of all(".art", hall))
    e.onclick = () => {
      hall.dataset.touched = "";
      delete hall.dataset.saved;
      flip(e);
      ready();
    };
  album.onclick = () => {
    if ("saved" in hall.dataset) {
      delete hall.dataset.saved;
      ready();
      return say("album-said", W.down);
    }
    hall.dataset.saved = hall.dataset.touched = "";
    album.textContent = W.takedown;
    clear.hidden = true;
    say("album-said", W.album);
  };
  clear.onclick = () => {
    hall.dataset.touched = "";
    for (const e of all(".art", hall)) e.setAttribute("aria-pressed", "false");
    ready();
    $(".art", hall).focus({ preventScroll: true });
  };
  coming();
  $("#forget-photo").onclick = () => {
    delete visit.photo;
    keep();
    coming();
    say("album-said", "touched" in hall.dataset ? W.forgotkept : W.forgot);
    all(".art", hall)[0].focus({ preventScroll: true });
  };
  next.onclick = () => {
    if (timer) {
      rest();
      level(0);
      return say("help-said", W.yours);
    }
    show();
    say("help-said", W.picked);
  };
  for (const e of all("[name=help]"))
    e.onchange = () => {
      rest();
      say("help-said", W.levels[+e.value]);
      if (e.value !== "2") return;
      next.textContent = W.take;
      let turns = 0;
      timer = setInterval(() => {
        show();
        if (++turns < 3) return;
        rest();
        level(1);
        say("help-said", W.done);
      }, 2600);
    };
}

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
  // Three states, also with less motion: only the movement between them goes.
  const place = $("#place2"),
    out = $("#out");
  out.onclick = () => {
    if ("out" in place.dataset) return;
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
        if (wait) return setTimeout(go, wait, n + 1);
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
const unshare = $("#unshare");
if (unshare)
  unshare.onclick = () => {
    const stopped = $("#shared").toggleAttribute("data-out");
    unshare.textContent = stopped ? W.again : W.stop;
    for (const e of all(".ahead")) e.hidden = stopped;
    $(".noor em").textContent = stopped ? W.nothing : W.sees;
    $(".press em").textContent = stopped ? W.keeps : W.copy;
    say("shared-said", stopped ? W.gone : W.both);
  };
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
const empty = $("#empty");
if (empty)
  empty.onclick = () => {
    visit = {};
    keep();
    say("known-said", W.forgot);
    $("#main").focus({ preventScroll: true });
  };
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

// Three points of light, for whoever finds them.
for (const e of all("[data-spark]"))
  e.onclick = () => {
    const k = +e.dataset.spark,
      lights = visit.lights || [];
    if (lights.includes(k)) return;
    const to = all(".mark i")[k].getBoundingClientRect(),
      from = e.getBoundingClientRect();
    const light = document.createElement("span");
    light.className = e.className;
    visit.lights = [...lights, k];
    keep();
    if (visit.lights.length === 3) {
      document.body.classList.add("together");
      $(".name").textContent = $(".name").dataset.name;
      setTimeout(() => document.body.classList.remove("together"), 2500);
    }
    if (calm.matches || to.bottom <= 0) return;
    // The scene clips its children. Only the decorative light leaves it, never the focused button.
    light.style.left = from.x + from.width / 2 + "px";
    light.style.top = from.y + from.height / 2 + "px";
    document.body.append(light);
    const move = (dx, dy, s) => ({ transform: `translate(${dx}px, ${dy}px) scale(${s})` });
    const flight = light.animate(
      [{ transform: "none" }, move((to.x - from.x) * 0.4, (to.y - from.y) * 0.2 - 60, 1.5), move(to.x + to.width / 2 - from.x - from.width / 2, to.y + to.height / 2 - from.y - from.height / 2, 0.6)],
      { duration: 900, easing: "cubic-bezier(.4,0,.2,1)" },
    );
    flight.onfinish = flight.oncancel = () => light.remove();
  };
addEventListener("keydown", (e) => {
  if (e.key === "Escape") $(".name").textContent = "";
});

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
// Keep the button above the scene artwork and text, even after rotating the device.
const narrow = matchMedia("(max-width: 47.5em) and (max-aspect-ratio: 1/1)");
for (const light of all(".stage .spark")) {
  const scene = light.parentElement;
  const place = () => (narrow.matches ? $(".top .brand") : scene).after(light);
  narrow.addEventListener("change", place);
  place();
}

motion();
paint();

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
