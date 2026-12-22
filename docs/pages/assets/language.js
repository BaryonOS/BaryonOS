(() => {
  "use strict";

  const menu = document.querySelector(".language-menu details");
  if (!menu) return;
  const summary = menu.querySelector("summary");

  document.addEventListener("click", (event) => {
    if (!menu.contains(event.target)) menu.open = false;
  });
  menu.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !menu.open) return;
    menu.open = false;
    summary.focus();
  });
  menu.addEventListener("focusout", (event) => {
    if (event.relatedTarget && !menu.contains(event.relatedTarget)) menu.open = false;
  });

  // Without storage a dismissal cannot be remembered, so nothing is suggested.
  const key = "language-suggestion";
  let answered;
  try {
    answered = localStorage.getItem(key);
  } catch {
    return;
  }
  const remember = () => {
    try {
      localStorage.setItem(key, "answered");
    } catch {
      // The suggestion returns on the next page; the visitor's choice still works.
    }
  };
  for (const link of document.querySelectorAll(".language-menu a, #languages a")) link.addEventListener("click", remember);
  if (answered) return;

  const links = [...menu.querySelectorAll("a")];
  const wanted = navigator.languages
    .map((language) => language.toLowerCase().split("-")[0])
    .find((language) => links.some((link) => link.hreflang === language));
  const target = links.find((link) => link.hreflang === wanted);
  if (!target?.dataset.offer || wanted === document.documentElement.lang) return;

  const offer = document.createElement("aside");
  offer.className = "language-offer";
  offer.lang = wanted;
  offer.setAttribute("aria-label", target.dataset.label);
  const link = document.createElement("a");
  link.href = target.href;
  link.textContent = target.dataset.offer;
  link.addEventListener("click", remember);
  const close = document.createElement("button");
  close.type = "button";
  close.textContent = target.dataset.close;
  close.addEventListener("click", () => {
    remember();
    offer.remove();
    summary.focus();
  });
  offer.append(link, close);
  document.querySelector(".site-header").after(offer);
})();
