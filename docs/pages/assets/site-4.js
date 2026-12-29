const root = document.documentElement,
  $ = (s, e = document) => e.querySelector(s),
  all = (s, e = document) => [...e.querySelectorAll(s)],
  T = JSON.parse($("#words").textContent);
root.classList.add("js");

// Only carry named public destinations between equivalent translations.
function languageSection() {
  const section = location.hash?.slice(1);
  const shared = [
    "press", "website", "migration", "y2031", "y2036", "y2051", "horizons", "graph", "budget",
    "daily", "permission", "story", "far", "calculator", "resume", "travel", "method", "rejected",
    "example-2", "topics", "check-parts", "priorities", "adaptive", "project", "org-demo", "xray",
  ];
  for (const link of all("#langs a[data-offer], .language-offer a")) link.hash = shared.includes(section) && $("#" + section) ? section : "";
}
languageSection();
addEventListener("hashchange", languageSection);

// Only this engine bends what is behind the glass.
if (navigator.userAgentData?.brands.some((b) => b.brand === "Chromium")) root.classList.add("lens");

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

// A normal link still opens the image without scripting. Keep native pinch zoom and scroll.
const studyView = $("#study-view");
if (studyView?.showModal) {
  for (const link of all(".study-zoom")) {
    link.addEventListener("click", event => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button) return;
      event.preventDefault();
      const figure = link.closest("figure");
      // Keep native media selection active while the enlarged image is open.
      const full = ($("picture", figure) || $("img", figure)).cloneNode(true);
      const image = $("img", full) || full;
      image.removeAttribute("width");
      image.removeAttribute("height");
      image.loading = "eager";
      $("#study-title").textContent = $("strong", figure).textContent + " · " + $(".description", figure).textContent;
      const panel = $('[role="region"]', studyView);
      panel.replaceChildren(full);
      studyView.showModal();
      panel.scrollTo(0, 0);
      // Menu and Search are at the bottom left. Start there only on first load.
      if (link.closest(".home-origin")) {
        const showOrbit = () => {
          if (panel.contains(image)) panel.scrollTo(0, panel.scrollHeight);
        };
        if (image.complete) showOrbit();
        else image.addEventListener("load", showOrbit, { once: true });
      }
    });
  }
}
