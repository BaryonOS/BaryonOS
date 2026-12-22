(() => {
  "use strict";

  const menu = document.querySelector(".language-menu details");
  if (!menu) return;
  const summary = menu.querySelector("summary");

  document.addEventListener("click", (event) => {
    if (!menu.contains(event.target)) menu.open = false;
  });
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !menu.open) return;
    const inside = menu.contains(document.activeElement);
    menu.open = false;
    if (inside) summary.focus();
  });
  menu.addEventListener("focusout", (event) => {
    if (event.relatedTarget && !menu.contains(event.relatedTarget)) menu.open = false;
  });
  window.addEventListener("pageshow", () => { menu.open = false; });

  // Without storage an answer cannot be remembered, so nothing is suggested.
  const key = "language-suggestion";
  let answered;
  try {
    answered = localStorage.getItem(key);
    if (!answered) {
      localStorage.setItem(key, "");
      localStorage.removeItem(key);
    }
  } catch {
    return;
  }
  let offer;
  const remember = () => {
    localStorage.setItem(key, "answered");
    offer?.remove();
  };
  const rememberChoice = (link) => {
    link.addEventListener("click", remember);
    link.addEventListener("auxclick", (event) => { if (event.button === 1) remember(); });
  };
  for (const link of document.querySelectorAll(".language-menu a, #languages a")) rememberChoice(link);
  if (answered) return;

  const page = document.documentElement.lang;
  const links = [...menu.querySelectorAll("a")];
  const find = (language) => links.find((link) => link.hreflang === language && (link.dataset.offer || language === page));
  const target = navigator.languages.map((language) => find(language.toLowerCase().split("-")[0])).find(Boolean);
  if (!target || target.hreflang === page) return;

  offer = document.createElement("aside");
  offer.className = "language-offer";
  offer.lang = target.hreflang;
  offer.setAttribute("aria-label", target.dataset.label);
  const link = document.createElement("a");
  link.href = target.href;
  link.textContent = target.dataset.offer;
  rememberChoice(link);
  const close = document.createElement("button");
  close.type = "button";
  close.textContent = target.dataset.close;
  close.addEventListener("click", () => {
    remember();
    summary.focus();
  });
  offer.append(link, close);
  document.querySelector(".site-header").after(offer);
})();
