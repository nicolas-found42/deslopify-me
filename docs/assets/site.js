(() => {
  const moves = document.querySelector("#moved-sections")?.content.querySelectorAll("a");
  if (moves) {
    const updateLocation = () => {
      let fragment;
      try {
        fragment = decodeURIComponent(location.hash.slice(1));
      } catch {
        return;
      }
      const destination = [...moves].find((link) => link.dataset.fragment === fragment);
      if (destination) location.replace(destination.getAttribute("href"));
    };
    window.addEventListener("hashchange", updateLocation);
    updateLocation();
  }

  const menu = document.querySelector(".menu");
  if (!menu) return;
  const nav = document.querySelector("#pages");
  const filter = nav.querySelector("#filter");
  const groups = [...nav.querySelectorAll(".group")].map((group) => ({
    group,
    items: [...group.querySelectorAll("li")],
  }));
  const results = nav.querySelector(".filter-results");

  const compact = matchMedia("(width < 52rem)");
  const showNav = (open) => {
    menu.hidden = !compact.matches;
    nav.hidden = compact.matches && !open;
    menu.setAttribute("aria-expanded", String(compact.matches && open));
  };
  showNav(false);
  compact.addEventListener("change", () => {
    const wasInNav = nav.contains(document.activeElement);
    const wasOnMenu = document.activeElement === menu;
    showNav(false);
    if (compact.matches && wasInNav) menu.focus();
    if (!compact.matches && wasOnMenu) filter.focus();
  });
  menu.addEventListener("click", () => showNav(nav.hidden));
  nav.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && compact.matches) {
      event.preventDefault();
      showNav(false);
      menu.focus();
    }
  });

  nav.querySelector(".filter").hidden = false;
  filter.addEventListener("input", () => {
    const query = filter.value.trim().toLowerCase();
    let matches = 0;
    for (const { group, items } of groups) {
      let groupMatches = 0;
      for (const item of items) {
        const match = item.textContent.toLowerCase().includes(query);
        item.hidden = !match;
        if (match) groupMatches++;
      }
      group.hidden = groupMatches === 0;
      matches += groupMatches;
    }
    if (!query) results.textContent = "";
    else if (matches === 0) results.textContent = "No matching pages.";
    else results.textContent = matches === 1 ? "1 matching page." : `${matches} matching pages.`;
  });
  filter.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.isComposing) {
      nav.querySelector(".group:not([hidden]) li:not([hidden]) a")?.click();
    }
  });

  const codeSamples = document.querySelectorAll(".code");
  for (const sample of codeSamples) {
    const button = sample.querySelector(".copy");
    const feedback = sample.querySelector(".code-status");
    const fold = sample.querySelector(".fold-toggle");
    if (navigator.clipboard) {
      button.hidden = false;
      button.addEventListener("click", async () => {
        feedback.textContent = "";
        try {
          await navigator.clipboard.writeText(button.dataset.copy);
          feedback.textContent = "Copied to clipboard.";
        } catch {
          feedback.textContent = "Clipboard unavailable. Select the code to copy it.";
        }
      });
    }
    if (fold) {
      sample.classList.add("collapsed");
      fold.hidden = false;
      const count = fold.textContent;
      fold.textContent = `Show ${count}`;
      fold.addEventListener("click", () => {
        const open = !sample.classList.toggle("collapsed");
        fold.setAttribute("aria-expanded", String(open));
        fold.textContent = `${open ? "Hide" : "Show"} ${count}`;
      });
    }
  }

  const scrollables = document.querySelectorAll(".table, .code pre");
  const observer = new ResizeObserver((entries) => {
    for (const { target } of entries) {
      if (target.scrollWidth > target.clientWidth) target.tabIndex = 0;
      else target.removeAttribute("tabindex");
    }
  });
  for (const region of scrollables) {
    observer.observe(region);
    region.addEventListener("keydown", (event) => {
      if (event.target !== region || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      if (region.scrollWidth <= region.clientWidth) return;
      event.preventDefault();
      region.scrollLeft += event.key === "ArrowLeft" ? -40 : 40;
    });
  }

  const toc = [...document.querySelectorAll(".toc a")].map((link) => ({
    link,
    heading: document.getElementById(decodeURIComponent(link.hash.slice(1))),
  }));
  if (toc.length) {
    const wide = matchMedia("(min-width: 78rem)");
    let current;
    const mark = () => {
      if (!wide.matches) return;
      const section = toc.findLast(({ heading }) => heading.getBoundingClientRect().top <= 72);
      if (current === section) return;
      current?.link.removeAttribute("aria-current");
      section?.link.setAttribute("aria-current", "location");
      current = section;
    };
    window.addEventListener("scroll", mark, { passive: true });
    window.addEventListener("resize", mark);
    mark();
  }
})();
