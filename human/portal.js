// Nova's steps portal. Reads human/steps.json and shows it. It never sends anything anywhere:
// the only thing it writes is which steps were ticked, in this browser's localStorage.
// Everything from the file goes into the page as text (textContent), never as HTML.
"use strict";

(() => {
  const REPO_RAW = "https://raw.githubusercontent.com/n3xu5-art/n3xu5-rs/main/human/steps.json";
  const BLOB = {
    "n3xu5-rs": "https://github.com/n3xu5-art/n3xu5-rs/blob/main/",
    webcraft: "https://github.com/n3xu5-art/webcraft/blob/main/",
  };
  const PROJECT = { n3xu5: "n3xu5", webcraft: "WebCraft", artcraft: "ArtCraft", other: "Other" };
  const KIND = { decide: "A decision", review: "Read and approve", do: "Do it", post: "Public post in your name", sign: "Yours to sign or agree" };
  const WHERE = { anywhere: "anywhere", browser: "in a browser", laptop: "on your laptop", phone: "on your phone" };
  // Which steps fit what you have on hand.
  const FITS = {
    all: () => true,
    phone: (w) => w === "phone" || w === "anywhere",
    browser: (w) => w !== "laptop",
  };
  const TICKS_KEY = "n3xu5-steps-ticked";

  const $ = (id) => document.getElementById(id);
  const status = $("status");
  let steps = [];

  function ticks() {
    try {
      return new Set(JSON.parse(localStorage.getItem(TICKS_KEY) || "[]"));
    } catch {
      return new Set();
    }
  }
  function saveTicks(set) {
    try {
      localStorage.setItem(TICKS_KEY, JSON.stringify([...set]));
    } catch {
      /* private mode: ticks just don't persist */
    }
  }

  function safeHttps(u) {
    try {
      const url = new URL(u);
      return url.protocol === "https:" && !url.username && !url.password ? url.href : null;
    } catch {
      return null;
    }
  }

  function el(tag, text, cls) {
    const e = document.createElement(tag);
    if (text != null) e.textContent = text;
    if (cls) e.className = cls;
    return e;
  }

  function link(href, text) {
    const a = el("a", text);
    a.href = href;
    a.rel = "noopener noreferrer";
    a.target = "_blank";
    return a;
  }

  function copyButton(getText, label) {
    const b = el("button", "Copy");
    b.type = "button";
    b.setAttribute("aria-label", label);
    b.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(getText());
        b.textContent = "Copied";
      } catch {
        b.textContent = "Select and copy by hand";
      }
      setTimeout(() => (b.textContent = "Copy"), 2000);
    });
    return b;
  }

  function fmtDate(d) {
    const [y, m, day] = d.split("-").map(Number);
    return new Date(y, m - 1, day).toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" });
  }

  function today() {
    const t = new Date();
    return `${t.getFullYear()}-${String(t.getMonth() + 1).padStart(2, "0")}-${String(t.getDate()).padStart(2, "0")}`;
  }

  function render() {
    const project = document.querySelector('input[name="project"]:checked').value;
    const where = document.querySelector('input[name="where"]:checked').value;
    const ticked = ticks();
    const byId = new Map(steps.map((s) => [s.id, s]));
    const isDone = (s) => s.status === "done";

    const lists = { ready: [], waiting: [], done: [] };
    for (const s of steps) {
      if (s.status === "dropped") continue;
      if (project !== "all" && s.project !== project) continue;
      if (!FITS[where](s.where)) continue;
      if (isDone(s)) lists.done.push(s);
      else if ((s.waits_on || []).some((w) => byId.has(w) && !isDone(byId.get(w)))) lists.waiting.push(s);
      else lists.ready.push(s);
    }
    // Soonest due first; undated after, oldest added first.
    const order = (a, b) => (a.due || "9999").localeCompare(b.due || "9999") || a.added_on.localeCompare(b.added_on);
    lists.ready.sort(order);
    lists.waiting.sort(order);
    lists.done.sort((a, b) => b.done_on.localeCompare(a.done_on));

    for (const [name, items] of Object.entries(lists)) {
      const ol = $(name);
      ol.replaceChildren(...items.map((s) => card(s, byId, ticked)));
      $(`n-${name}`).textContent = `(${items.length})`;
    }
    status.textContent = steps.length ? "" : "No steps in the list.";
  }

  function card(s, byId, ticked) {
    const node = $("step-tpl").content.firstElementChild.cloneNode(true);
    node.querySelector(".title").textContent = s.title;

    const meta = node.querySelector(".meta");
    meta.append(`${PROJECT[s.project] || s.project} · ${KIND[s.kind] || s.kind} · ${WHERE[s.where] || s.where}`);
    if (s.due && s.status !== "done") {
      meta.append(" · ");
      const late = s.due < today();
      meta.append(el("span", `${late ? "was due" : "due"} ${fmtDate(s.due)}`, "due"));
    }
    if (s.status === "done") meta.append(` · done ${fmtDate(s.done_on)}`);

    node.querySelector(".why").textContent = s.why;

    const open = (s.waits_on || []).map((w) => byId.get(w)).filter((w) => w && w.status !== "done");
    if (open.length) node.querySelector(".waits").textContent = `First: ${open.map((w) => w.title).join("; ")}.`;

    const how = node.querySelector(".how");
    for (const h of s.how) {
      const li = el("li");
      const href = h.link && safeHttps(h.link);
      if (href) li.append(link(href, h.text));
      else li.append(h.text);
      if (h.command) {
        const row = el("div", null, "cmd");
        row.append(el("pre", h.command), copyButton(() => h.command, `Copy the command for: ${h.text}`));
        li.append(row);
      }
      how.append(li);
    }

    if (s.note) node.querySelector(".note").textContent = s.note;

    if (s.source) {
      const src = node.querySelector(".source");
      src.append("The full story: ");
      const base = s.source.repo && BLOB[s.source.repo];
      if (base) src.append(link(base + s.source.path.split("/").map(encodeURIComponent).join("/"), `${s.source.repo}/${s.source.path}`));
      else src.append(el("code", s.source.path), " on your laptop");
    }

    const tick = node.querySelector(".tick");
    if (s.status === "done") {
      tick.remove();
    } else {
      const box = node.querySelector(".did");
      const tell = node.querySelector(".tell");
      const line = `Done: ${s.title} (${s.id})`;
      node.querySelector(".tell-line").textContent = line;
      node.querySelector(".copyrow").replaceChild(copyButton(() => line, `Copy the done line for ${s.title}`), node.querySelector(".copy"));
      const set = (on) => {
        box.checked = on;
        tell.hidden = !on;
        node.classList.toggle("ticked", on);
      };
      set(ticked.has(s.id));
      box.addEventListener("change", () => {
        const t = ticks();
        if (box.checked) t.add(s.id);
        else t.delete(s.id);
        saveTicks(t);
        set(box.checked);
      });
    }
    return node;
  }

  async function load() {
    // Served (just steps-serve, or any static host): the file beside this page, which may hold
    // steps not pushed yet. Opened straight from disk (file://), browsers refuse that fetch, so
    // fall back to the copy on GitHub's main branch.
    const tries = location.protocol === "file:" ? [REPO_RAW] : ["steps.json", REPO_RAW];
    for (const url of tries) {
      try {
        const r = await fetch(url, { cache: "no-store", credentials: "omit" });
        if (!r.ok) continue;
        const doc = await r.json();
        if (doc.version !== 1 || !Array.isArray(doc.steps)) throw new Error("not a steps file");
        steps = doc.steps;
        $("source").textContent = url === REPO_RAW ? "Showing the copy on GitHub's main branch." : "Showing the copy beside this page.";
        return render();
      } catch {
        /* try the next */
      }
    }
    status.textContent = "Couldn't load the steps. Run `just steps-serve` in n3xu5-rs, or check your connection.";
  }

  document.querySelectorAll('nav input[type="radio"]').forEach((r) => r.addEventListener("change", render));
  load();
})();
