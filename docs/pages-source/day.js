(() => {
  "use strict";
  // On Back, resume keyboard navigation at the shortcut, including after a
  // cross-document trip. Keep only the shortcut number in this history entry.
  const shortcuts = document.querySelectorAll("#day a");
  const restore = () => {
    const index = history.state?.dayShortcut;
    if (!Number.isInteger(index) || !shortcuts[index] || Object.keys(history.state).length !== 1) return;
    history.replaceState(null, "");
    // Let the browser finish restoring the fragment before moving focus.
    setTimeout(() => shortcuts[index].focus(), 0);
  };
  addEventListener("popstate", restore);
  addEventListener("pageshow", event => {
    if (event.persisted || performance.getEntriesByType("navigation")[0]?.type === "back_forward") restore();
  });
  // With enlarged text, Tab can leave the end of a link below the viewport.
  document.getElementById("day").addEventListener("focusin", event => {
    if (event.target.matches("a:focus-visible")) {
      event.target.scrollIntoView({ block: "nearest", behavior: "instant" });
    }
  });
  // Use the example's own change handler. A link never grants permission.
  for (const [index, link] of shortcuts.entries()) {
    link.addEventListener("click", event => {
      if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      // Firefox reports keyboard activation with detail 1 and an empty pointer type.
      if ((event.detail === 0 || event.pointerType === "") && history.state === null) {
        history.replaceState({ dayShortcut: index }, "");
      }
      if (!link.dataset.activity && !link.dataset.source) return;
      const key = link.dataset.activity ? "activity" : "source";
      const choice = document.getElementById(link.hash.slice(1) + "-" + key);
      if (!choice || choice.disabled || choice.value === link.dataset[key]) return;
      choice.value = link.dataset[key];
      choice.dispatchEvent(new Event("change", { bubbles: true }));
    });
  }
})();
