// Keyboard and small behaviours, in the style of a terminal app: ← → pages, j k scroll, / filter, g top.
(() => {
  const main = document.getElementById("main");
  const filter = document.getElementById("filter");
  const typing = (e) => /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) || e.target.isContentEditable;
  const go = (rel) => { const l = document.querySelector(`link[rel="${rel}"]`); if (l) location.href = l.href; };
  const step = () => parseFloat(getComputedStyle(main).lineHeight) * 3;  // three rows, like the watcher's j and k

  document.addEventListener("keydown", (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (typing(e)) {
      if (e.key === "Escape") { e.target.value = ""; e.target.dispatchEvent(new Event("input")); e.target.blur(); main.focus(); }
      return;
    }
    const k = e.key;
    if (k === "ArrowLeft") go("prev");
    else if (k === "ArrowRight") go("next");
    else if (k === "j") main.scrollBy({ top: step() });
    else if (k === "k") main.scrollBy({ top: -step() });
    else if (k === "g") main.scrollTo({ top: 0 });
    else if (k === "G") main.scrollTo({ top: main.scrollHeight });
    else if (k === "/") { e.preventDefault(); document.body.classList.add("menu-open"); filter.focus(); }
    else return;
  });

  // "/" filters the page list as you type, like the model picker
  filter?.addEventListener("input", () => {
    const q = filter.value.trim().toLowerCase();
    document.querySelectorAll(".nav li").forEach((li) => li.classList.toggle("hidden", !!q && !li.textContent.toLowerCase().includes(q)));
    document.querySelectorAll(".nav .group").forEach((g) => { g.style.display = g.querySelector("li:not(.hidden)") ? "" : "none"; });
  });
  filter?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") { const a = document.querySelector(".nav li:not(.hidden) a"); if (a) location.href = a.href; }
  });

  document.querySelector(".hdr .menu")?.addEventListener("click", () => document.body.classList.toggle("menu-open"));

  // copy buttons and folds on code panels
  document.querySelectorAll(".panel.code .copy").forEach((b) => b.addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(b.dataset.copy); b.textContent = "copied ✔"; b.classList.add("done"); }
    catch { b.textContent = "press ⌘C"; }
    setTimeout(() => { b.textContent = "copy"; b.classList.remove("done"); }, 1500);
  }));
  document.querySelectorAll(".fold-toggle").forEach((b) => b.addEventListener("click", () => {
    const p = b.closest(".panel.code"); const open = p.classList.toggle("unfolded");
    b.textContent = b.textContent.replace(open ? "▶" : "▼", open ? "▼" : "▶");
  }));

  // keep the current page visible in the list, and mark the section being read in "on this page"
  // keep the current page in view, scrolled by whole rows as a terminal list scrolls
  const here = document.querySelector(".nav a.here"), navScroll = document.querySelector(".nav .scroll");
  if (here && navScroll) {
    const row = parseFloat(getComputedStyle(here).lineHeight);
    const want = here.offsetTop - navScroll.offsetTop - navScroll.clientHeight / 2;
    navScroll.scrollTop = Math.max(0, Math.round(want / row) * row);
  }
  const toc = [...document.querySelectorAll(".toc a")];
  const heads = toc.map((a) => document.getElementById(decodeURIComponent(a.hash.slice(1)))).filter(Boolean);
  const mark = () => {
    const top = main.getBoundingClientRect().top + 40;
    let cur = heads[0];
    for (const h of heads) if (h.getBoundingClientRect().top <= top) cur = h;
    toc.forEach((a) => a.classList.toggle("on", cur && a.hash === "#" + cur.id));
  };
  main.addEventListener("scroll", mark, { passive: true });
  mark();
  if (!location.hash) main.focus({ preventScroll: true });
})();
