// Keeps a game with friends current (docs/design/GAMES-WITH-FRIENDS.md §6). It holds no rules: it asks
// the server whether anything changed, and puts the server's own page in place of this one.
const FIRST = 3000;
const SLOWEST = 30000;

const game = () => document.getElementById("game");
let wait = FIRST;
let timer;
let busy = false;

// Put the page the server answered with in place, and say aloud what the status line says now.
async function show(res) {
  const next = new DOMParser().parseFromString(await res.text(), "text/html");
  const board = next.getElementById("game");
  if (!board) return void location.assign(res.url);
  const had = game().contains(document.activeElement);
  game().replaceWith(document.adoptNode(board));
  document.getElementById("said").textContent = next.getElementById("said").textContent;
  document.querySelector("h1").textContent = next.querySelector("h1").textContent;
  // The control that had the focus is gone: the moves are the nearest thing to it.
  if (had) document.getElementById("move")?.focus({ preventScroll: true });
}

// One request at a time. If it can't be sent, `otherwise` does it the plain way.
async function ask(url, options, otherwise) {
  if (busy) return;
  busy = true;
  try {
    await show(await fetch(url, options));
    wait = FIRST;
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
    const res = await fetch(`${location.pathname}/rev`, { cache: "no-store" });
    if (res.status === 404) return; // the game is gone, or no longer ours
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
  if (!game().contains(e.target)) return;
  e.preventDefault();
  const { target, submitter } = e;
  send(new FormData(target, submitter), () => target.submit());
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
  if (p) send({ rev: game().dataset.rev, p }, plain);
  else ask(url, { cache: "no-store" }, plain);
});

document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  wait = FIRST;
  look();
});

later();
