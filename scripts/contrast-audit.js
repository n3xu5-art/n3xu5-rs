// Paste into the browser pane's JavaScript tool on the local test server (WORKFLOW.md §6), signed
// in with a seeded session. It loads each page into a hidden frame and lists every piece of text
// whose colour is under 4.5:1 against its nearest opaque background. An empty `low` is a pass.
// Text over a gradient is skipped (it can't be measured this way): look at those by eye.
const PAGES = ['/hub', '/mail', '/mail/compose', '/drive', '/cal', '/account', '/settings', '/apps', '/games/checkers', '/board'];
const lum = (c) => {
  const m = c.match(/[\d.]+/g).map(Number);
  const f = (v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
  return [0.2126 * f(m[0]) + 0.7152 * f(m[1]) + 0.0722 * f(m[2]), m.length > 3 ? m[3] : 1];
};
const bgOf = (el, w) => {
  while (el) {
    const cs = w.getComputedStyle(el);
    if (cs.backgroundImage && cs.backgroundImage !== 'none') return null;
    if (lum(cs.backgroundColor)[1] >= 0.9) return cs.backgroundColor;
    el = el.parentElement;
  }
  return 'rgb(255,255,255)';
};
const audit = (doc) => {
  const w = doc.defaultView, low = {};
  let texts = 0;
  for (const el of doc.querySelectorAll('body *')) {
    if (![...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
    const cs = w.getComputedStyle(el);
    if (cs.visibility === 'hidden' || cs.display === 'none') continue;
    const bg = bgOf(el, w);
    if (!bg) continue;
    texts++;
    const a = lum(cs.color)[0], b = lum(bg)[0];
    const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    if (ratio < 4.5) {
      const key = `${el.tagName.toLowerCase()}${el.className ? '.' + String(el.className).split(' ')[0] : ''} ${cs.color} on ${bg} ${ratio.toFixed(1)}`;
      low[key] = (low[key] || 0) + 1;
    }
  }
  return { texts, low };
};
const out = {};
for (const p of PAGES) {
  const html = await (await fetch(p, { cache: 'no-store' })).text();
  const f = document.createElement('iframe');
  f.style.cssText = 'position:fixed;left:-9999px;width:900px;height:800px';
  document.body.append(f);
  f.contentDocument.open(); f.contentDocument.write(html); f.contentDocument.close();
  await new Promise((r) => setTimeout(r, 700));
  out[p] = { bg: f.contentDocument.defaultView.getComputedStyle(f.contentDocument.body).backgroundColor, ...audit(f.contentDocument) };
  f.remove();
}
JSON.stringify(out, null, 1);
