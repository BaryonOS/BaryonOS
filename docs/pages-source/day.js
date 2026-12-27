(() => {
  "use strict";
  // With enlarged text, Tab can leave the end of a link below the viewport.
  document.getElementById("day").addEventListener("focusin", event => {
    if (event.target.matches("a:focus-visible")) {
      event.target.scrollIntoView({ block: "nearest", behavior: "instant" });
    }
  });
  // Use the example's own change handler. A link never grants permission.
  for (const link of document.querySelectorAll("#day [data-activity], #day [data-source]")) {
    link.addEventListener("click", event => {
      if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      const key = link.dataset.activity ? "activity" : "source";
      const choice = document.getElementById(link.hash.slice(1) + "-" + key);
      if (!choice || choice.disabled || choice.value === link.dataset[key]) return;
      choice.value = link.dataset[key];
      choice.dispatchEvent(new Event("change", { bubbles: true }));
    });
  }
})();
