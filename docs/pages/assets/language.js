(() => {
  "use strict";

  const menu = document.querySelector("#langs");
  if (!menu) return;
  const button = document.querySelector('[popovertarget="langs"]');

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
  for (const link of menu.querySelectorAll("a")) rememberChoice(link);
  if (answered) return;

  const page = document.documentElement.lang;
  const links = [...menu.querySelectorAll("a")];
  const find = (language) => links.find((link) => link.hreflang === language && (link.dataset.offer || language === page));
  const target = navigator.languages.map((language) => find(language.toLowerCase().split("-")[0])).find(Boolean);
  if (!target || target.hreflang === page) return;
  // A phone on its side has no free room. The language button in the header is always there.
  const low = matchMedia("(orientation: landscape) and (max-height: 500px)");
  if (low.matches) return;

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
    button.focus();
  });
  offer.append(link, close);
  document.querySelector(".top").after(offer);

  // Reading on takes the suggestion away for this page view. That is not an answer, so nothing is stored.
  // While the keyboard is in it, it stays, and it leaves once the focus has moved on.
  let passed = false;
  const leave = () => {
    if (passed && !offer.contains(document.activeElement)) offer.remove();
  };
  const pass = () => {
    passed = true;
    leave();
  };
  window.addEventListener("scroll", pass, { once: true, passive: true });
  low.addEventListener("change", pass, { once: true });
  offer.addEventListener("focusout", () => setTimeout(leave));
})();
