// Keeps a game with friends current (docs/design/GAMES-WITH-FRIENDS.md §6). It holds no rules: it asks
// the server whether anything changed, and puts the server's own page in place of this one.
const FIRST = 3000;
const SLOWEST = 30000;
const PATIENCE = 15000;

const game = () => document.getElementById("game");
const text = (el) => el?.textContent ?? "";
let wait = FIRST;
let timer;
let busy = false;

const newest = (g) => text(g.querySelector("h2+ol li"));

// Put the server's page in place, and say aloud what just happened and what its status line says now.
function show(html) {
  const next = new DOMParser().parseFromString(html, "text/html");
  const board = next.getElementById("game");
  // Signed out since, or the game is gone: that page says so better than this one can.
  if (!board) return void location.reload();
  const old = game();
  if (board.dataset.rev !== old.dataset.rev) wait = FIRST;
  const had = old.contains(document.activeElement);
  const open = new Set([...old.querySelectorAll("details[open]>summary")].map(text));
  old.replaceWith(document.adoptNode(board));
  for (const s of board.querySelectorAll("details>summary")) s.parentNode.open = open.has(text(s));
  const said = [board.querySelector(".err"), next.getElementById("said")].map(text);
  if (newest(board) !== newest(old)) said.unshift(newest(board));
  document.getElementById("said").textContent = said.join(" ").trim();
  document.querySelector("h1").textContent = text(next.querySelector("h1"));
  // The control that had the focus is gone: the moves are the nearest thing to it.
  if (had) (document.getElementById("move") ?? board).focus({ preventScroll: true });
}

// One request at a time. If it can't be sent, `otherwise` does it the plain way.
async function ask(url, options, otherwise) {
  if (busy) return;
  busy = true;
  try {
    const res = await fetch(url, { ...options, signal: AbortSignal.timeout(PATIENCE) });
    // "Slow down", or trouble at the server: keep this page, and look again later.
    if (res.ok || res.status === 404) show(await res.text());
  } catch {
    otherwise?.();
  } finally {
    busy = false;
    later();
  }
}

function later() {
  clearTimeout(timer);
  timer = setTimeout(look, wait);
}

async function look() {
  if (document.hidden) return;
  wait = Math.min(wait * 1.2, SLOWEST);
  try {
    const signal = AbortSignal.timeout(PATIENCE);
    const res = await fetch(`${location.pathname}/rev`, { cache: "no-store", signal });
    if (res.status === 404) return void location.reload();
    if (res.ok && (await res.text()) !== game().dataset.rev) {
      return void ask(location.pathname, { cache: "no-store" });
    }
  } catch {
    // Offline for a moment: ask again later.
  }
  later();
}

const send = (body, otherwise) =>
  ask(location.pathname, { method: "POST", body: new URLSearchParams(body) }, otherwise);

document.addEventListener("submit", (e) => {
  const { target, submitter } = e;
  if (!game().contains(target)) return;
  e.preventDefault();
  send(new FormData(target, submitter), () => {
    // `submit()` leaves out the button, which is what says the move.
    const { name, value } = submitter;
    target.append(Object.assign(document.createElement("input"), { type: "hidden", name, value }));
    target.submit();
  });
});

// A territory on the map: with the page's own question skipped, a tap plays or picks at once.
document.addEventListener("click", (e) => {
  const a = e.target.closest?.("a[href]");
  if (!a || !game().contains(a) || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const url = new URL(a.getAttribute("href"), location.href);
  if (url.pathname !== location.pathname) return;
  e.preventDefault();
  const p = url.searchParams.get("p");
  const plain = () => location.assign(url);
  if (p) send({ n: document.querySelector("#mv [name=n]").value, p }, plain);
  else ask(url, { cache: "no-store" }, plain);
});

document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  wait = FIRST;
  look();
});

later();
