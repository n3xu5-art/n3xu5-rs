// The page's behaviour: the story, the sync, the tiers lens, the working handheld, the attack panels, the test results and the
// live simulation. Data comes from results.json and handheld-results.json (written by run-sim.mjs and test-handheld.mjs).
{
const $ = id => document.getElementById(id);
const NS = 'http://www.w3.org/2000/svg';
const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
const ease = t => t < .5 ? 2 * t * t : 1 - ((-2 * t + 2) ** 2) / 2;
const lerp = (a, b, t) => a + (b - a) * t;
const svgEl = (tag, attrs, parent) => { const e = document.createElementNS(NS, tag); for (const k in attrs) e.setAttribute(k, attrs[k]); if (parent) parent.appendChild(e); return e; };
const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const visible = new Map();
const io = new IntersectionObserver(es => es.forEach(e => visible.set(e.target, e.isIntersecting)), { threshold: .15 });
const onScreen = el => visible.get(el) !== false;

/* ================= 1. The story ================= */
const story = (() => {
  const svg = $('story');
  io.observe(svg);
  const hand = x => [x + 14, 294];
  const SLOT = { A: [230, 236], T1: [520, 244], T2: [790, 244], B: [920, 236], POST: [1050, 258] };
  const ARC = { p0: [520, 244], c: [655, -150], p2: [790, 244] };
  const people = ['alice', 'kai', 'mo', 'bob'];
  const P = Object.fromEntries(people.map(p => [p, $('p-' + p)]));
  const toks = {};
  const tg = $('tok');
  for (const id of ['a', 'k', '1', '2', 'm', 'b', 'o']) {
    const g = svgEl('g', { opacity: 0 }, tg);
    svgEl('rect', { x: -12, y: -9, width: 24, height: 18, rx: 2, fill: id === 'o' ? '#41b9c3' : '#a39c90', stroke: '#0e0b09', 'stroke-width': 1.5 }, g);
    svgEl('path', { d: 'M-12 -9 L0 2 L12 -9', fill: 'none', stroke: '#0e0b09', 'stroke-width': 1.5 }, g);
    toks[id] = g;
  }
  const ring = $('tagring');
  // Each moment: the caption and what changes. People by x; tokens by [x, y] and opacity; "from" makes a copy appear there first;
  // "arc" sends it by radio. Later moments inherit what earlier ones set.
  const B = [
    { cap: 'Alice writes to Bob. Her handheld seals it: only Bob\'s key opens it, and nothing outside it says who it is for.', p: { alice: 110, kai: -60, mo: 830, bob: 1110 }, t: { a: { at: hand(110), o: 1 } }, s1: 'idle', s2: 'idle' },
    { cap: 'On her way she leaves it at drop A, a stick in a wall.', p: { alice: 205 }, t: { a: { at: SLOT.A, o: 1 } } },
    { cap: 'Kai passes. His handheld lists the drop, sees a bundle it has met nowhere else, and copies it. The drop keeps its own.', p: { alice: 110, kai: 255 }, t: { k: { from: SLOT.A, at: hand(255), o: 1 } } },
    { cap: 'At tower 1 he plugs his handheld in. The tower takes what it lacks.', p: { kai: 462 }, t: { k: { at: hand(462), o: 1 }, 1: { from: hand(462), at: SLOT.T1, o: 1 } }, s1: 'took 1' },
    { cap: 'At night the towers talk by LoRa radio, small bundles and tags first.', t: { 2: { from: SLOT.T1, at: SLOT.T2, o: 1, arc: 1 } }, s2: 'radio +1' },
    { cap: 'Mo, plugged in at tower 2, copies it.', t: { m: { from: SLOT.T2, at: hand(830), o: 1 } } },
    { cap: 'On his way past drop B, near Bob\'s house, his handheld leaves it there.', p: { mo: 905 }, t: { m: { at: hand(905), o: 1 }, b: { from: hand(905), at: SLOT.B, o: 1 } } },
    { cap: 'Bob syncs at drop B. It opens for him and nobody else: the first time anything says it was his, and only on his screen.', p: { mo: 1270, bob: 940 }, t: { m: { at: hand(1270), o: 1 }, o: { from: SLOT.B, at: hand(940), o: 1 } } },
    { cap: 'His device holds the delivery tag back. Released here, the camera at drop B would see it appear while he stood there.', p: { bob: 990 }, t: { o: { at: hand(990), o: 1 } } },
    { cap: 'Later, at another stop, it lets the tag go. The camera at drop B has nothing to tie to Bob.', p: { bob: 1030 }, t: { o: { at: hand(1030), o: 1 } }, ring: { at: SLOT.POST, o: 1 }, flash: 1 },
    { cap: 'The tag travels like a bundle. Every holder that sees it deletes its copy: drop B first,', ring: { at: SLOT.B, o: 1 }, t: { b: { o: 0 } }, flash: 0 },
    { cap: 'then tower 2,', ring: { at: SLOT.T2, o: 1 }, t: { 2: { o: 0 } }, s2: 'tag: -1' },
    { cap: 'then by radio tower 1, and Kai\'s handheld as he syncs there,', ring: { at: SLOT.T1, o: 1, arc: -1 }, t: { 1: { o: 0 }, k: { o: 0 } }, s1: 'tag: -1' },
    { cap: 'then drop A. Mo\'s copy goes the next time he meets the tag.', ring: { at: SLOT.A, o: 1 }, t: { a: { o: 0 } } },
    { cap: 'Six copies while it travelled, one left to meet its tag. Nobody who carried it could read it, or say whose it was.', ring: { at: SLOT.A, o: 0 } },
  ];
  // Snapshots: the whole scene at each moment.
  const snaps = [];
  let cur = { p: {}, t: {}, ring: { at: SLOT.POST, o: 0 }, s1: 'idle', s2: 'idle', flash: 0 };
  for (const id in toks) cur.t[id] = { at: SLOT.A, o: 0 };
  for (const b of B) {
    const n = { p: { ...cur.p, ...(b.p || {}) }, t: { ...cur.t }, ring: { ...cur.ring, ...(b.ring || {}) }, s1: b.s1 || cur.s1, s2: b.s2 || cur.s2, flash: b.flash ?? cur.flash, spec: b };
    for (const id in b.t || {}) n.t[id] = { ...cur.t[id], ...b.t[id] };
    snaps.push(n);
    cur = n;
  }
  const beatsEl = $('beats');
  beatsEl.innerHTML = B.map((_, i) => `<button aria-label="Moment ${i + 1}">${i + 1}</button>`).join('');
  const bez = (a, c, b, t) => [lerp(lerp(a[0], c[0], t), lerp(c[0], b[0], t), t), lerp(lerp(a[1], c[1], t), lerp(c[1], b[1], t), t)];
  const place = (g, xy) => g.setAttribute('transform', `translate(${xy[0].toFixed(1)} ${xy[1].toFixed(1)})`);
  function paint(s) {
    for (const p of people) place(P[p], [s.p[p], 340]);
    for (const id in toks) { place(toks[id], s.t[id].at); toks[id].setAttribute('opacity', s.t[id].o); }
    ring.setAttribute('cx', s.ring.at[0]); ring.setAttribute('cy', s.ring.at[1]); ring.setAttribute('opacity', s.ring.o);
    $('tw1s').textContent = s.s1; $('tw2s').textContent = s.s2;
    $('flash').setAttribute('opacity', s.flash);
    const n = Object.keys(toks).filter(id => id !== 'o' && s.t[id].o > .5).length;
    $('count').textContent = `copies in the world: ${n}`;
  }
  let i = 0, gen = 0, playing = !reduce, timer = null;
  function caption() {
    $('beatn').textContent = i + 1;
    $('beatcap').textContent = B[i].cap;
    [...beatsEl.children].forEach((b, k) => b.classList.toggle('on', k === i));
  }
  function go(j, animate) {
    const from = snaps[i], to = snaps[j];
    const my = ++gen;
    i = j; caption();
    if (!animate || reduce || Math.abs(j - (snaps.indexOf(from))) !== 1 || j < snaps.indexOf(from)) { paint(to); return Promise.resolve(); }
    const spec = to.spec;
    const walking = people.filter(p => from.p[p] !== to.p[p]);
    walking.forEach(p => P[p].classList.add('walk'));
    for (const id in spec.t || {}) if (spec.t[id].from && from.t[id].o < .5) { place(toks[id], spec.t[id].from); toks[id].setAttribute('opacity', 1); }
    if (spec.t && Object.values(spec.t).some(t => t.arc) || (spec.ring && spec.ring.arc)) $('arc').setAttribute('opacity', .7);
    const dur = 1700 + Math.max(0, ...walking.map(p => Math.abs(to.p[p] - from.p[p]))) * 2.2;
    const t0 = performance.now();
    return new Promise(res => {
      const frame = now => {
        if (my !== gen) return res();
        const raw = Math.min(1, (now - t0) / dur), e = ease(raw);
        for (const p of people) place(P[p], [lerp(from.p[p], to.p[p], e), 340]);
        for (const id in toks) {
          const a = to.t[id], st = spec.t && spec.t[id];
          const start = st && st.from && from.t[id].o < .5 ? st.from : from.t[id].at;
          let xy = [lerp(start[0], a.at[0], e), lerp(start[1], a.at[1], e)];
          if (st && st.arc) xy = bez(ARC.p0, ARC.c, ARC.p2, e);
          place(toks[id], xy);
          const o0 = st && st.from ? 1 : from.t[id].o;
          toks[id].setAttribute('opacity', a.o < o0 ? lerp(o0, a.o, Math.max(0, (raw - .55) / .45)) : a.o);
        }
        const r0 = from.ring, r1 = to.ring;
        let rxy = [lerp(r0.at[0], r1.at[0], e), lerp(r0.at[1], r1.at[1], e)];
        if (spec.ring && spec.ring.arc) rxy = bez(ARC.p2, ARC.c, ARC.p0, e);
        ring.setAttribute('cx', rxy[0]); ring.setAttribute('cy', rxy[1]); ring.setAttribute('opacity', r1.o ? Math.max(r0.o, r1.o) : lerp(r0.o, 0, e));
        if (raw < 1) requestAnimationFrame(frame);
        else { walking.forEach(p => P[p].classList.remove('walk')); $('arc').setAttribute('opacity', 0); paint(to); res(); }
      };
      requestAnimationFrame(frame);
    });
  }
  async function loop() {
    clearTimeout(timer);
    if (!playing) return;
    if (!onScreen(svg)) { timer = setTimeout(loop, 800); return; }
    const next = (i + 1) % B.length;
    if (next === 0) { await new Promise(r => setTimeout(r, 2500)); if (!playing) return; go(0, false); timer = setTimeout(loop, 2200); return; }
    await go(next, true);
    if (playing) timer = setTimeout(loop, 1900);
  }
  const setPlay = on => { playing = on; $('hPlay').textContent = on ? 'Pause' : 'Play'; $('hPlay').classList.toggle('on', on); if (on) loop(); else clearTimeout(timer); };
  $('hPlay').onclick = () => setPlay(!playing);
  $('hNext').onclick = () => { setPlay(false); go((i + 1) % B.length, true); };
  $('hPrev').onclick = () => { setPlay(false); go((i - 1 + B.length) % B.length, false); };
  beatsEl.addEventListener('click', e => { const b = e.target.closest('button'); if (!b) return; setPlay(false); go([...beatsEl.children].indexOf(b), false); });
  paint(snaps[0]); caption();
  if (playing) timer = setTimeout(loop, 1500);
  else $('hPlay').textContent = 'Play', $('hPlay').classList.remove('on');
  return { get i() { return i; }, go: j => go(j, false) };
})();

/* ================= 2. The sync ================= */
const sync = (() => {
  const S = 34, G = 8;
  const zones = {
    inbox: i => [26 + i * (S + G), 88],
    carry: i => [26 + (i % 7) * (S + G), 178 + Math.floor(i / 7) * (S + G)],
    htag: i => [30 + i * 30, 316],
    drop: i => [436 + (i % 7) * (S + G), 64 + Math.floor(i / 7) * (S + G)],
    dtag: i => [480 + i * 30, 316],
  };
  const H = null;
  // [kind, seen count or '', states by step 0..5 as [zone, slot, shown]; a missing state keeps the last]
  const items = [
    ['s', 4, [['drop', 0, 1]]], ['s', 1, [['drop', 1, 1]]], ['y', '', [['drop', 2, 1], H, H, ['inbox', 0, 1]]],
    ['s', 2, [['drop', 3, 1]]], ['x', '', [['drop', 4, 1], H, ['drop', 4, 0]]], ['p', '', [['drop', 5, 1]]],
    ['s', 5, [['drop', 6, 1]]], ['d', '', [['drop', 7, 1], H, ['drop', 7, 0]]], ['s', 1, [['drop', 8, 1]]],
    ['y', '', [['drop', 9, 1], H, H, ['inbox', 1, 1]]], ['x', '', [['drop', 10, 1], H, ['drop', 10, 0]]], ['s', 3, [['drop', 11, 1]]],
    ['p', '', [['drop', 12, 1]]], ['s', 1, [['drop', 13, 1]]],
    ['p', '', [['drop', 5, 0], H, H, ['inbox', 2, 1]]],
    ['o', '', [['carry', 0, 1]]], ['o', '', [['carry', 1, 1]]], ['c', '', [['carry', 2, 1]]], ['c', '', [['carry', 3, 1]]],
    ['c', '', [['carry', 4, 1], H, ['carry', 4, 0]]],
    ['o', '', [['carry', 0, 0], H, H, H, ['drop', 4, 1]]], ['o', '', [['carry', 1, 0], H, H, H, ['drop', 7, 1]]],
    ['c', '', [['carry', 2, 0], H, H, H, ['drop', 10, 1]]], ['c', '', [['carry', 3, 0], H, H, H, ['drop', 14, 1]]],
    ['s', 1, [['drop', 1, 0], H, H, H, H, ['carry', 4, 1]]], ['s', 1, [['drop', 8, 0], H, H, H, H, ['carry', 5, 1]]],
    ['s', 1, [['drop', 13, 0], H, H, H, H, ['carry', 6, 1]]], ['s', 2, [['drop', 3, 0], H, H, H, H, ['carry', 7, 1]]],
    ['t', '', [['htag', 0, 1], H, ['dtag', 1, 1]]], ['t', '', [['htag', 0, 1]]],
    ['t', '', [['dtag', 0, 1]]], ['t', '', [['dtag', 0, 1], H, ['htag', 1, 1]]],
  ];
  const g = $('items'), trails = $('trails');
  const els = items.map(([k, seen, st]) => {
    const e = svgEl('g', { class: 'it' }, g);
    if (k === 't') e.innerHTML = '<circle cx="12" cy="-6" r="10" fill="none" stroke="var(--te)" stroke-width="3.5"/>';
    else {
      const fill = { y: 'var(--te)', p: 'var(--bg)', s: 'var(--seal)', d: 'var(--seal)', x: 'url(#hatch)', o: 'var(--or)', c: 'var(--seal)' }[k];
      let inner = `<rect width="${S}" height="${S}" rx="4" fill="${fill}" stroke="${k === 'p' ? 'var(--or)' : 'none'}" stroke-width="3"/>`;
      if (k === 's' && seen) inner += `<text x="${S / 2}" y="${S / 2 + 6}" text-anchor="middle" style="font:700 16px Archivo;fill:var(--bg)">${seen}</text>`;
      if (k === 'd') inner += `<circle cx="${S - 8}" cy="8" r="5" fill="none" stroke="var(--te)" stroke-width="2"/>`;
      e.innerHTML = inner;
    }
    const full = []; let cur = st[0];
    for (let i = 0; i < 6; i++) { if (st[i]) cur = st[i]; full.push(cur); }
    return { e, full, k };
  });
  const caps = ['Before: a handheld meets a drop. The drop has 15 of 21 slots used; the handheld carries 5 of 14.', 'Step 1: the handheld lists the hashes. Nothing is opened yet.', 'Step 2: it hands over the tag it knows and learns the drop\'s; three dead bundles go, one on each side, plus two expired.', 'Step 3: two bundles open for you; you copy one public one. They go to your inbox, not your carrying room.', 'Step 4: your two outgoing and two carried bundles fill the gaps the drop now has.', 'Step 5: the four rarest (seen in one or two places) come with you; the common ones stay.'];
  let step = 0, timer = null;
  const pos = (it, s) => { const [z, i, v] = it.full[s]; return { xy: zones[z](i), v, z }; };
  function show(n) {
    const prev = step;
    step = (n + 6) % 6;
    trails.innerHTML = '';
    let dropUsed = 0, carryUsed = 0;
    els.forEach(it => {
      const now = pos(it, step), was = pos(it, prev);
      it.e.style.transform = `translate(${now.xy[0]}px, ${now.xy[1]}px)`;
      it.e.style.opacity = now.v ? 1 : 0;
      if (now.v && it.k !== 't') { if (now.z === 'drop') dropUsed++; if (now.z === 'carry') carryUsed++; }
      if (step === prev + 1 && now.v && (now.xy[0] !== was.xy[0] || now.xy[1] !== was.xy[1])) {
        const o = it.k === 't' ? 0 : S / 2, src = was.xy;
        svgEl('line', { x1: src[0] + o, y1: src[1] + o, x2: now.xy[0] + o, y2: now.xy[1] + o, stroke: 'var(--or)', 'stroke-width': 2.5, 'stroke-dasharray': '6 5', 'marker-end': 'url(#ah)', opacity: .9 }, trails);
      }
    });
    $('dbar').setAttribute('width', 300 * dropUsed / 21); $('dbart').textContent = `drop: ${dropUsed} of 21 slots`;
    $('hbar').setAttribute('width', 300 * carryUsed / 14); $('hbart').textContent = `carrying: ${carryUsed} of 14 slots`;
    [...$('steplist').children].forEach((li, i) => li.classList.toggle('now', i === step - 1));
    $('synccap').textContent = caps[step];
    const sc = $('scan');
    sc.setAttribute('opacity', step === 1 ? 1 : 0);
    if (step === 1 && !reduce) sc.animate([{ transform: 'translateY(0)' }, { transform: 'translateY(100px)' }], { duration: 1100, iterations: 2 });
    if (step === 0) trails.innerHTML = '';
  }
  const stop = () => { clearInterval(timer); timer = null; $('sPlay').textContent = 'Play'; $('sPlay').classList.remove('on'); };
  $('sNext').onclick = () => { stop(); show(step + 1); };
  $('sPrev').onclick = () => { stop(); show(step - 1); };
  $('sPlay').onclick = () => {
    if (timer) return stop();
    $('sPlay').textContent = 'Pause'; $('sPlay').classList.add('on');
    show(step + 1);
    timer = setInterval(() => { if (onScreen($('syncsvg'))) show(step + 1); }, 2600);
  };
  io.observe($('syncsvg'));
  show(0);
  if (!reduce) $('sPlay').onclick();
  return { get step() { return step; } };
})();

/* ================= 3. The tiers lens ================= */
(() => {
  const base = $('tierbase'), lens = $('tierlens');
  const cols = [
    { x: 20, name: 'Public', open: true, who: 'everyone reads', reads: [1, 1, 1, 1, 1], view: ['signed: Ward 4 water', 'not met', '"Well at the mill', 'is clean again."', '4 KiB · day 351'] },
    { x: 350, name: 'Circle', who: 'the circle reads', reads: [0, 1, 1, 1, 0], view: ['sealed', '4 KiB · day 351', 'to: no name', 'from: no name', 'lifetime 30 days'] },
    { x: 680, name: 'Private', who: 'one person reads', reads: [0, 0, 1, 0, 0], view: ['sealed', '4 KiB · day 351', 'to: no name', 'from: no name', 'lifetime 30 days'] },
  ];
  let b = '', l = '';
  for (const c of cols) {
    const cx = c.x + 140;
    b += `<text x="${cx}" y="22" text-anchor="middle" class="lab" style="font-size:19px">${c.name}</text>`;
    if (c.open) b += `<rect x="${cx - 75}" y="70" width="150" height="100" rx="4" fill="var(--bg)" stroke="var(--or)" stroke-width="3"/><path d="M${cx - 75} 70 L${cx} 38 L${cx + 75} 70" fill="none" stroke="var(--or)" stroke-width="3"/><g stroke="currentColor" stroke-width="3" opacity=".6"><line x1="${cx - 52}" y1="98" x2="${cx + 52}" y2="98"/><line x1="${cx - 52}" y1="116" x2="${cx + 40}" y2="116"/><line x1="${cx - 52}" y1="134" x2="${cx + 30}" y2="134"/></g>`;
    else b += `<rect x="${cx - 75}" y="70" width="150" height="100" rx="4" fill="var(--seal)"/><path d="M${cx - 75} 70 L${cx} 122 L${cx + 75} 70" fill="none" stroke="var(--bg)" stroke-width="3"/><circle cx="${cx}" cy="146" r="13" fill="var(--te)"/><rect x="${cx - 6}" y="142" width="12" height="9" fill="var(--bg)"/><path d="M${cx - 4} 142 v-4 a4 4 0 0 1 8 0 v4" fill="none" stroke="var(--bg)" stroke-width="2"/>`;
    b += c.reads.map((r, i) => `<circle cx="${cx - 60 + i * 30}" cy="256" r="10" fill="${r ? 'var(--te)' : 'currentColor'}" opacity="${r ? 1 : .2}"/>`).join('');
    b += `<text x="${cx}" y="292" text-anchor="middle" class="labs" style="font-size:15px">${c.who}</text>`;
    l += `<rect x="${cx - 100}" y="40" width="200" height="180" rx="8" fill="var(--card)" stroke="var(--or)" stroke-width="2"/><text x="${cx}" y="62" text-anchor="middle" style="font:700 12px Archivo;fill:var(--or)">COURIER'S VIEW</text>` +
      c.view.map((t, i) => `<text x="${cx}" y="${92 + i * 24}" text-anchor="middle" style="font:${i === 0 ? 700 : 500} 15px Archivo;fill:currentColor">${t}</text>`).join('');
  }
  b += '<text x="665" y="328" text-anchor="middle" class="labs" style="font-size:14px">the courier\'s view of these two is identical</text><path d="M500 310 h330" stroke="currentColor" stroke-dasharray="4 4" opacity=".5"/>';
  base.innerHTML = b; lens.innerHTML = l;
  const svg = $('tiersvg'); io.observe(svg);
  const set = x => { $('lensc').setAttribute('cx', x); $('lensring').setAttribute('cx', x); $('lenshandle').setAttribute('x1', x + 55); $('lenshandle').setAttribute('x2', x + 95); };
  if (reduce) { set(500); return; }
  const t0 = performance.now();
  const frame = now => {
    if (onScreen(svg)) {
      const t = ((now - t0) / 9000) % 1;
      // Pause over each bundle: a stepped sweep.
      const stops = [160, 490, 820], seg = t * 3, k = Math.floor(seg), f = seg - k;
      const from = k === 0 ? -100 : stops[k - 1], to = stops[k];
      set(f < .45 ? lerp(from, to, ease(f / .45)) : to);
    }
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
})();

/* ================= 4. The handheld ================= */
const device = (() => {
  const C = window.Courier;
  let s = C.start(), task = null, presses = 0, best = null, done = false;
  function draw() {
    const v = C.view(s);
    let h = '<rect width="128" height="64" fill="var(--lcd)"/><rect width="128" height="11" fill="var(--px)"/>';
    h += `<text x="3" y="8" class="pxi">${esc(v.title)}</text>`;
    v.lines.forEach((l, i) => {
      const y = 22 + i * 10;
      if (l.inv) h += `<rect x="0" y="${y - 8}" width="128" height="10" fill="var(--px)"/>`;
      h += `<text x="3" y="${y}" class="${l.inv ? 'pxi' : 'px'}">${esc(l.text)}</text>`;
    });
    $('lcd').innerHTML = h;
    $('devmode').textContent = `${s.keys ? 'reader' : 'courier'} mode · 128 × 64`;
    $('presses').textContent = presses;
    $('best').textContent = best == null ? '–' : best;
  }
  function press(k) {
    s = C.step(s, k);
    if (task && !done) {
      presses++;
      if (task.done(s)) {
        done = true;
        $('taskmsg').textContent = presses <= best ? `Done in ${presses} presses: the fewest possible.` : `Done in ${presses} presses. The fewest is ${best}.`;
      }
    }
    draw();
  }
  function pick(t) {
    task = t; done = false; presses = 0;
    s = t.from();
    const path = C.shortest(t);
    best = path ? path.length : null;
    $('taskmsg').textContent = t.hold ? 'Hold Back (or Backspace) for three seconds.' : (s.drop ? 'A drop is attached. ' : '') + 'Go.';
    [...$('tasks').children].forEach(b => b.classList.toggle('on', b.dataset.t === t.id));
    draw();
  }
  $('tasks').innerHTML = C.TASKS.map(t => `<button data-t="${t.id}">${esc(t.name)}</button>`).join('');
  $('tasks').addEventListener('click', e => { const b = e.target.closest('button'); if (b) pick(C.TASKS.find(t => t.id === b.dataset.t)); });
  // Back: a press, or held for three seconds, forget keys.
  const ringEl = $('holdring');
  let holdT = null, holdStart = 0, held = false;
  const holdFrame = () => {
    if (holdT === null) return;
    const f = Math.min(1, (performance.now() - holdStart) / 3000);
    ringEl.setAttribute('stroke-dasharray', `${132 * f} 132`);
    if (f >= 1) { held = true; holdT = null; ringEl.setAttribute('stroke-dasharray', '0 132'); press('hold'); return; }
    requestAnimationFrame(holdFrame);
  };
  const holdDown = () => { if (holdT !== null) return; held = false; holdStart = performance.now(); holdT = 1; requestAnimationFrame(holdFrame); };
  const holdUp = () => { if (holdT === null) return; holdT = null; ringEl.setAttribute('stroke-dasharray', '0 132'); if (!held) press('back'); };
  const back = $('bBack');
  back.addEventListener('pointerdown', e => { e.preventDefault(); holdDown(); });
  back.addEventListener('pointerup', holdUp);
  back.addEventListener('pointerleave', () => { if (holdT !== null) { holdT = null; ringEl.setAttribute('stroke-dasharray', '0 132'); } });
  document.querySelectorAll('#devsvg .btn:not(#bBack)').forEach(b => b.addEventListener('click', () => press(b.dataset.k)));
  const fig = $('devsvg');
  fig.setAttribute('tabindex', '0');
  fig.addEventListener('keydown', e => {
    const map = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Enter: 'ok', ' ': 'ok' };
    if (e.key === 'Backspace' || e.key === 'Escape') { e.preventDefault(); if (!e.repeat) holdDown(); return; }
    const t = e.target.closest && e.target.closest('.btn');
    if ((e.key === 'Enter' || e.key === ' ') && t && t.dataset.k !== 'ok') { e.preventDefault(); if (t.id === 'bBack') { press('back'); return; } press(t.dataset.k); return; }
    if (map[e.key]) { e.preventDefault(); press(map[e.key]); }
  });
  fig.addEventListener('keyup', e => { if (e.key === 'Backspace' || e.key === 'Escape') holdUp(); });
  $('plugT').onclick = () => { s = C.attach(s, 'TOWER'); draw(); };
  $('tapN').onclick = () => { s = C.attach(s, 'NFC'); draw(); };
  $('devReset').onclick = () => { s = C.start(); task = null; presses = 0; best = null; $('taskmsg').textContent = 'Pick a task to start.'; [...$('tasks').children].forEach(b => b.classList.remove('on')); draw(); };
  draw();
  return { get state() { return s; }, set state(v) { s = v; draw(); } };
})();

/* ================= 5. Attack panels ================= */
const loopEvery = (svg, ms, fn) => { io.observe(svg); fn(); if (reduce) return; setInterval(() => { if (onScreen(svg)) fn(); }, ms); };

// The flood: twelve slots, junk in bursts, real stamped bundles between.
(() => {
  const svg = $('vflood');
  let on = true, slots = [], tick = 0, kept = 0, lost = 0, refused = 0;
  const pattern = 'JJRJJJRJRJJJ';
  const reset = () => { slots = []; tick = 0; kept = 0; lost = 0; refused = 0; };
  function add(kind) {
    const it = { kind, born: tick, fresh: true };
    if (slots.length < 12) { slots.push(it); return; }
    let victim = -1;
    if (on) {
      const junk = slots.map((x, i) => [x, i]).filter(([x]) => x.kind === 'J');
      if (junk.length) victim = junk.sort((a, b) => a[0].born - b[0].born)[0][1];
      else if (kind === 'R') victim = slots.map((x, i) => [x, i]).sort((a, b) => a[0].born - b[0].born)[0][1];
      if (victim < 0) { refused++; return; }
    } else victim = slots.map((x, i) => [x, i]).sort((a, b) => a[0].born - b[0].born)[0][1];
    if (slots[victim].kind === 'R') lost++;
    slots[victim] = it;
  }
  function step() {
    tick++;
    slots.forEach(x => x.fresh = false);
    const e = pattern[tick % pattern.length];
    if (e === 'J') { add('J'); add('J'); } else { add('R'); kept++; }
    let h = '<text x="10" y="20" class="labs" style="font-size:13px">a drop of 12 slots</text>';
    slots.forEach((x, i) => {
      const X = 12 + (i % 6) * 50, Y = 32 + Math.floor(i / 6) * 54;
      if (x.kind === 'R') h += `<rect x="${X}" y="${Y}" width="42" height="42" rx="4" fill="var(--seal)"/><rect x="${X + 28}" y="${Y + 4}" width="10" height="10" fill="var(--or)"/>`;
      else h += `<rect x="${X}" y="${Y}" width="42" height="42" rx="4" fill="url(#vjh)" stroke="var(--line)"/><path d="M${X + 12} ${Y + 12} l18 18 M${X + 30} ${Y + 12} l-18 18" stroke="var(--bad)" stroke-width="3"/>`;
      if (x.fresh) h += `<rect x="${X - 3}" y="${Y - 3}" width="48" height="48" rx="6" fill="none" stroke="var(--te)" stroke-width="2.5"/>`;
    });
    const real = slots.filter(x => x.kind === 'R').length;
    h += `<g transform="translate(12 158)"><rect width="10" height="10" fill="var(--or)"/><text x="16" y="10" class="labs" style="font-size:13px">stamped (postage paid)</text><path d="M170 0 l10 10 M180 0 l-10 10" stroke="var(--bad)" stroke-width="2.5"/><text x="188" y="10" class="labs" style="font-size:13px">junk, no postage</text></g>`;
    h += `<text x="12" y="192" style="font:700 14px Archivo;fill:currentColor">${real} of 12 slots hold real mail</text>`;
    svg.innerHTML = '<defs><pattern id="vjh" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="6" height="6" fill="var(--card)"/><line x1="0" y1="0" x2="0" y2="6" stroke="var(--line)" stroke-width="3"/></pattern></defs>' + h;
    $('fstat').textContent = `Real bundles pushed out so far: ${lost}.` + (on ? ` Junk refused at the door: ${refused}.` : '');
  }
  $('fTog').onclick = () => { on = !on; $('fTog').textContent = on ? 'Postage on' : 'Postage off'; $('fTog').classList.toggle('on', on); reset(); step(); };
  reset();
  if (reduce) for (let k = 0; k < 18; k++) step();
  loopEvery(svg, 900, step);
})();

// The wiper: X is only on the drop; the courier has room for two.
(() => {
  const svg = $('vwipe');
  let rare = true, phase = 0;
  const place = { drop: [20, 60], cour: [128, 60], tower: [224, 60] };
  function draw() {
    const p = phase % 5;
    const courierHas = p >= 1 ? (rare ? ['X', 'A'] : ['A', 'B']) : [];
    const dropHas = p >= 2 ? [] : ['A', 'B', 'X'];
    const towerHas = p >= 3 && courierHas.includes('X') ? ['A', 'B', 'X'] : ['A', 'B'];
    const box = (name, [x, y], has, w) => {
      let h = `<rect x="${x}" y="${y}" width="${w}" height="92" rx="8" fill="none" stroke="currentColor" stroke-width="2" ${name === 'drop' ? 'stroke-dasharray="5 4"' : ''}/>`;
      h += `<text x="${x + w / 2}" y="${y - 8}" text-anchor="middle" class="lab">${{ drop: 'Drop', cour: 'Courier', tower: 'Tower' }[name]}</text>`;
      has.forEach((t, i) => {
        const tx = x + 10 + (i % 2) * 34, ty = y + 12 + Math.floor(i / 2) * 36;
        h += `<rect x="${tx}" y="${ty}" width="28" height="28" rx="4" fill="${t === 'X' ? 'var(--or)' : 'var(--seal)'}"/><text x="${tx + 14}" y="${ty + 19}" text-anchor="middle" style="font:700 14px Archivo;fill:var(--bg)">${t}</text>`;
      });
      return h;
    };
    let h = box('drop', place.drop, dropHas, 84) + box('cour', place.cour, courierHas, 80) + box('tower', place.tower, towerHas, 84);
    if (p === 2) h += `<g transform="translate(62 104)"><circle r="22" fill="var(--bad)" opacity=".85"/><text y="6" text-anchor="middle" style="font:700 15px Archivo;fill:#fff">wiped</text></g>`;
    if (p === 1) h += `<path d="M104 106 h22" stroke="var(--or)" stroke-width="3" marker-end="url(#vwa)"/>`;
    if (p === 3) h += `<path d="M208 106 h14" stroke="var(--or)" stroke-width="3" marker-end="url(#vwa)"/>`;
    const msgs = ['X is only on this drop. The courier has room for two.', rare ? 'Rarest first: X (seen here only) and A come along.' : 'Random: A and B come along. X stays behind.', 'A wiper erases the drop.', rare ? 'The courier leaves X at the tower.' : 'At the tower, A and B were there already.', rare ? 'X survives.' : 'X is gone everywhere.'];
    h += `<text x="12" y="186" style="font:700 14px Archivo;fill:${p === 4 && !rare ? 'var(--bad)' : 'currentColor'}">${msgs[p]}</text>`;
    svg.innerHTML = '<defs><marker id="vwa" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto"><path d="M0 0 L10 5 L0 10 z" fill="var(--or)"/></marker></defs>' + h;
    $('wstat').textContent = `Step ${p + 1} of 5.`;
    phase++;
  }
  $('wTog').onclick = () => { rare = !rare; $('wTog').textContent = rare ? 'Rarest first' : 'Random carry'; $('wTog').classList.toggle('on', rare); phase = 0; draw(); };
  if (reduce) phase = 4;
  loopEvery(svg, 1700, draw);
})();

// The watcher: a camera on drop B; the tag released at once or three stops later.
(() => {
  const svg = $('vwatch');
  let late = true, phase = 0;
  function draw() {
    const p = phase % 6;
    const bobX = late ? [40, 70, 70, 150, 230, 270][p] : [40, 70, 70, 70, 150, 230][p];
    const tagAt = late ? (p >= 4 ? 270 : null) : (p >= 2 ? 70 : null);
    let h = '';
    h += `<rect x="30" y="96" width="90" height="60" fill="var(--seal)" opacity=".5"/><text x="75" y="172" text-anchor="middle" class="lab">Drop B</text>`;
    h += `<g transform="translate(108 64)"><rect width="26" height="15" rx="2" fill="currentColor"/><circle cx="7" cy="7.5" r="3.5" fill="var(--bad)"/><path d="M26 7 L80 ${-20} M26 7 L60 60" stroke="var(--bad)" stroke-width="1.5" opacity=".5"/></g>`;
    h += `<line x1="270" y1="70" x2="270" y2="156" stroke="currentColor" stroke-width="4"/><rect x="262" y="104" width="16" height="16" rx="2" fill="var(--card)" stroke="currentColor"/><text x="270" y="172" text-anchor="middle" class="lab">NFC tag</text>`;
    h += [150, 210].map((x, i) => `<circle cx="${x}" cy="150" r="5" fill="currentColor" opacity=".35"/><text x="${x}" y="170" text-anchor="middle" class="labs">stop ${i + 2}</text>`).join('');
    h += `<g transform="translate(${bobX} 150)"><line x1="-3" y1="-26" x2="-3" y2="0" stroke="currentColor" stroke-width="5"/><line x1="3" y1="-26" x2="3" y2="0" stroke="currentColor" stroke-width="5"/><path d="M-9 -50 h18 l2 26 h-22z" fill="currentColor"/><circle cy="-58" r="8" fill="currentColor"/>${p >= 2 ? '<rect x="8" y="-44" width="14" height="10" rx="1.5" fill="var(--te)"/>' : ''}<text y="-72" text-anchor="middle" class="lab">Bob</text></g>`;
    if (tagAt !== null) h += `<circle cx="${tagAt}" cy="${tagAt === 70 ? 90 : 90}" r="9" fill="none" stroke="var(--te)" stroke-width="4"/>`;
    let log, bad = false;
    if (!late && p >= 2) { log = 'camera: tag for 3f9a… appeared here at 14:02, Bob in frame. Pickup pinpointed.'; bad = true; }
    else if (late && p >= 4) log = 'camera: Bob at drop B at 14:02. A tag appeared somewhere else later. Nothing ties.';
    else if (p >= 2) log = 'camera: Bob at drop B at 14:02.';
    else log = 'camera: watching drop B.';
    const words = log.split(' '); let line = '', lines = [];
    for (const w of words) { if ((line + ' ' + w).length > 44) { lines.push(line); line = w; } else line = line ? line + ' ' + w : w; }
    lines.push(line);
    h += lines.map((l, i) => `<text x="10" y="${18 + i * 17}" style="font:600 13px Archivo;fill:${bad ? 'var(--bad)' : 'currentColor'}">${esc(l)}</text>`).join('');
    svg.innerHTML = h;
    $('vstat').textContent = `Moment ${p + 1} of 6.`;
    phase++;
  }
  $('vTog').onclick = () => { late = !late; $('vTog').textContent = late ? 'Tag released 3 stops later' : 'Tag released at once'; $('vTog').classList.toggle('on', late); phase = 0; draw(); };
  if (reduce) phase = 5;
  loopEvery(svg, 1500, draw);
})();

/* ================= 6. Test results ================= */
const HOSTILE = ['only the good bundle', 'a link to a file outside the stick', 'a link to /dev/zero', 'a link to the good bundle itself', 'a FIFO that would never end', 'a file one byte over the cap', 'an 8 GiB sparse file', 'a folder named like a bundle', 'random bytes under a wrong name', 'random bytes under their own hash', 'one header byte changed, renamed to fit', 'one payload byte changed, renamed to fit', 'the bundle cut in half, renamed to fit', 'a name with terminal escape codes', 'a name with a newline', 'a name with a right-to-left override', 'a 255-byte name', '10,000 empty files', 'a folder 60 deep', 'an unreadable bundle (mode 000)', 'a copy under a wrong name', 'bundles/ is a link outside the stick', 'the stick itself given as a link', 'send onto a planted bundles/ link', 'send onto a planted README.txt link'];
$('cases').innerHTML = HOSTILE.map(n => `<li class="${n.startsWith('10,000') ? 'fixed' : ''}"><b>PASS</b><span>${esc(n)}${n.startsWith('10,000') ? ' (failed first; fixed)' : ''}</span></li>`).join('');
addEventListener('claude:export', e => e.detail.setRows('#cases', HOSTILE.map(n => ({ 'Hostile stick case': n, Result: 'PASS' }))));

const bar = (name, val, max, opts) => {
  const o = opts || {};
  const rg = o.lo != null ? `<span class="rg" style="left:${100 * o.lo / max}%;width:${100 * (o.hi - o.lo) / max}%"></span>` : '';
  return `<div class="b${o.cls ? ' ' + o.cls : ''}"><span>${esc(name)}${o.sub ? `<span class="sub">${esc(o.sub)}</span>` : ''}</span><span class="t"><span class="f" style="width:${Math.min(100, 100 * val / max)}%"></span>${rg}</span><b>${o.label || val.toFixed(1) + '%'}</b></div>`;
};
fetch('handheld-results.json').then(r => r.json()).then(d => {
  $('ubars').innerHTML = d.tasks.map(t => bar(t.name, t.presses, 8, { lo: t.budget, hi: t.budget, label: `${t.presses} / ${t.budget}`, sub: t.path })).join('') + '<p class="k">Bar: fewest presses; tick: the budget.</p>';
  $('uchecks').innerHTML = d.checks.filter(c => !c.name.startsWith('Task:')).map(c => `<li><b>${c.pass ? 'PASS' : 'FAIL'}</b><span>${esc(c.name)}</span></li>`).join('');
}).catch(() => { $('ubars').innerHTML = '<p class="k">The results file did not load.</p>'; });

fetch('results.json').then(r => r.json()).then(d => {
  const pol = d.policies, att = d.attacks;
  const best = Math.max(...pol.map(r => r.delivered)), worst = Math.min(...pol.map(r => r.delivered));
  $('bars').innerHTML = pol.map(r => bar(r.name, r.delivered, 100, { lo: r.min, hi: r.max, cls: r.delivered === best ? 'hi' : r.delivered === worst ? 'lo' : '', sub: r.freePct != null ? `free riders get ${r.freePct.toFixed(0)}%, carriers ${r.carryPct.toFixed(0)}%` : r.junk > 1 ? `${r.junk.toFixed(0)}% of storage is junk` : `median ${r.median.toFixed(0)} ticks` })).join('');
  $('abars').innerHTML = att.map(r => {
    const bits = [];
    if (r.junk > 1) bits.push(`${r.junk.toFixed(0)}% junk`);
    if (r.wipes > 0) bits.push(`${r.wipes.toFixed(0)} drops erased`);
    if (r.opts.watched) bits.push(`pickups pinpointed ${r.pinned.toFixed(1)}%, places linked ${r.linked.toFixed(1)}%`);
    return bar(r.name, r.delivered, 100, { lo: r.min, hi: r.max, cls: r.name.startsWith('Baseline') ? 'hi' : '', sub: bits.join(' · ') });
  }).join('');
  addEventListener('claude:export', e => {
    e.detail.setRows('#bars', pol.map(r => ({ Scenario: r.name, Delivered: r.delivered.toFixed(1) + '%', Worst: r.min.toFixed(0) + '%', Best: r.max.toFixed(0) + '%' })));
    e.detail.setRows('#abars', att.map(r => ({ Attack: r.name, Delivered: r.delivered.toFixed(1) + '%', Junk: r.junk.toFixed(1) + '%', Pinpointed: r.pinned.toFixed(1) + '%', Linked: r.linked.toFixed(1) + '%' })));
  });
}).catch(() => { $('bars').innerHTML = $('abars').innerHTML = '<p class="k">The results file did not load.</p>'; });

/* ================= 7. Live simulation ================= */
const Sim = window.SneakSim;
const knobs = ['policy', 'freeRiders', 'flooders', 'wipers', 'watched', 'tagDelay', 'deviceCap', 'backhaul', 'couriers', 'stamps', 'tombstones'];
const presets = [
  ['Baseline', {}], ['Random carry', { policy: 'random' }], ['Half free-ride', { freeRiders: 0.5 }],
  ['Flood, no postage', { flooders: 0.1, stamps: false }], ['Flood, postage', { flooders: 0.1 }], ['Wipers', { wipers: 0.1 }],
  ['Watched, tags at once', { watched: 0.25 }], ['Watched, tags later', { watched: 0.25, tagDelay: 3 }],
  ['Bad day', { freeRiders: 0.2, flooders: 0.05, wipers: 0.05, watched: 0.25, tagDelay: 3 }], ['Towers linked', { backhaul: 5 }],
];
$('presets').innerHTML = presets.map(([n], i) => `<button data-p="${i}">${n}</button>`).join('');
const pct = v => Math.round(v * 100) + '%';
function readOpts() {
  const o = {};
  for (const k of knobs) {
    const el = $(k);
    o[k] = el.type === 'checkbox' ? el.checked : el.tagName === 'SELECT' ? el.value : +el.value;
    const lab = $('v' + k);
    if (lab) lab.textContent = ['freeRiders', 'flooders', 'wipers', 'watched'].includes(k) ? pct(o[k]) : o[k];
  }
  return o;
}
function setOpts(p) {
  for (const k of knobs) {
    const v = k in p ? p[k] : Sim.DEFAULTS[k], el = $(k);
    if (el.type === 'checkbox') el.checked = v; else el.value = v;
  }
}
let st, running = !reduce, colors = {};
function resolveColors() {
  const probe = document.createElement('span');
  document.body.appendChild(probe);
  const get = v => { probe.style.color = `var(${v})`; return getComputedStyle(probe).color; };
  colors = { ink: get('--ink'), or: get('--or'), te: get('--te'), seal: get('--seal'), bg: get('--bg'), bad: get('--bad') };
  probe.remove();
}
function reset() {
  st = Sim.create(Object.assign(readOpts(), { seed: 7 }));
  [...$('presets').children].forEach(b => b.classList.remove('on'));
  draw(); chart();
}
document.querySelectorAll('.ctl input, .ctl select').forEach(el => el.addEventListener(el.type === 'range' ? 'input' : 'change', reset));
$('presets').addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return;
  setOpts(presets[+b.dataset.p][1]); reset(); b.classList.add('on');
});
$('run').onclick = () => { running = !running; $('run').textContent = running ? 'Pause' : 'Run'; $('run').classList.toggle('on', running); };
$('reset').onclick = reset;
const cv = $('map'), cx = cv.getContext('2d');
io.observe(cv);
function draw() {
  const W = cv.width, k = W / st.o.size;
  cx.fillStyle = colors.bg; cx.fillRect(0, 0, W, W);
  if (st.o.backhaul) {
    const tw = st.sites.filter(s => s.tower);
    cx.strokeStyle = colors.te; cx.setLineDash([6, 6]); cx.lineWidth = 2;
    for (let i = 0; i < tw.length; i++) for (let j = i + 1; j < tw.length; j++) { cx.beginPath(); cx.moveTo(tw[i].x * k, tw[i].y * k); cx.lineTo(tw[j].x * k, tw[j].y * k); cx.stroke(); }
    cx.setLineDash([]);
  }
  for (const s of st.sites) {
    const x = s.x * k, y = s.y * k, f = s.has.size / s.cap;
    cx.lineWidth = 2; cx.strokeStyle = colors.ink;
    if (s.tower) {
      const r = 16;
      cx.beginPath(); cx.moveTo(x, y - r); cx.lineTo(x + r, y + r * .8); cx.lineTo(x - r, y + r * .8); cx.closePath();
      cx.save(); cx.clip(); cx.fillStyle = colors.or; cx.fillRect(x - r, y + r * .8 - f * r * 1.8, 2 * r, f * r * 1.8); cx.restore(); cx.stroke();
    } else {
      const r = 9;
      cx.fillStyle = colors.or; cx.fillRect(x - r, y + r - f * 2 * r, 2 * r, f * 2 * r);
      cx.strokeRect(x - r, y - r, 2 * r, 2 * r);
      if (s.watched) { cx.strokeStyle = colors.bad; cx.beginPath(); cx.arc(x, y, 16, 0, 7); cx.stroke(); }
    }
  }
  for (const c of st.couriers) {
    const x = c.x * k, y = c.y * k;
    if (c.role === 'wipe') { cx.strokeStyle = colors.ink; cx.lineWidth = 3; cx.beginPath(); cx.moveTo(x - 5, y - 5); cx.lineTo(x + 5, y + 5); cx.moveTo(x + 5, y - 5); cx.lineTo(x - 5, y + 5); cx.stroke(); continue; }
    cx.beginPath(); cx.arc(x, y, 5, 0, 7);
    cx.fillStyle = c.role === 'carry' ? colors.te : c.role === 'free' ? colors.seal : colors.or;
    cx.fill();
  }
}
function chart() {
  const svg = $('chart'), s = st.series, W = 400, Hh = 180, P = 40;
  const x = t => P + (W - P - 8) * t / st.o.ticks, y = v => Hh - 20 - (Hh - 34) * v / 100;
  const line = (key, col) => s.length ? `<polyline fill="none" stroke="${col}" stroke-width="2.5" points="${s.map(p => x(p.t).toFixed(1) + ',' + y(p[key]).toFixed(1)).join(' ')}"/>` : '';
  const last = s[s.length - 1];
  svg.innerHTML = `<g stroke="var(--line)">${[0, 50, 100].map(v => `<line x1="${P}" x2="${W - 8}" y1="${y(v)}" y2="${y(v)}"/>`).join('')}</g>
  ${[0, 50, 100].map(v => `<text x="${P - 4}" y="${y(v) + 4}" text-anchor="end" class="labs">${v}%</text>`).join('')}
  <text x="${W - 8}" y="${Hh - 4}" text-anchor="end" class="labs">ticks →</text>
  ${line('deliveredPct', 'var(--te)')}${line('junkPct', 'var(--or)')}
  ${last ? `<text x="${Math.min(x(last.t) + 4, W - 70)}" y="${y(last.deliveredPct) - 6}" class="lab" style="fill:var(--te)">delivered</text>${last.junkPct > 2 ? `<text x="${Math.min(x(last.t) + 4, W - 40)}" y="${y(last.junkPct) - 6}" class="lab" style="fill:var(--or)">junk</text>` : ''}` : ''}`;
  const p = last || { deliveredPct: 0, medianLat: 0, junkPct: 0 };
  $('kDel').textContent = Math.round(p.deliveredPct) + '%';
  $('kLat').textContent = p.medianLat;
  $('kJunk').textContent = Math.round(p.junkPct) + '%';
  $('kT').textContent = st.t;
  const bits = [];
  if (st.o.freeRiders > 0 && st.t > st.o.life) { const r = Sim.byRole(st); if (r.free && r.carry) bits.push(`Mail received: free riders ${Math.round(r.free.pct)}%, carriers ${Math.round(r.carry.pct)}%.`); }
  if (st.o.watched > 0 && st.delivered > 20) { const w = Sim.watch(st); bits.push(`Watchers pinpointed ${w.pinnedPct.toFixed(1)}% of pickups and linked places for ${w.linkedPct.toFixed(1)}%.`); }
  if (st.o.wipers > 0) bits.push(`Drops erased: ${st.wipes}.`);
  $('roles').textContent = bits.join(' ');
}
let lastChart = 0;
function loop() {
  if (running && st.t < st.o.ticks && onScreen(cv)) {
    const n = +$('spd').value;
    for (let i = 0; i < n && st.t < st.o.ticks; i++) Sim.step(st);
    draw();
    if (st.t - lastChart >= 20 || st.t >= st.o.ticks) { chart(); lastChart = st.t; }
  }
  requestAnimationFrame(loop);
}
resolveColors();
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => { resolveColors(); draw(); });
new MutationObserver(() => { resolveColors(); draw(); }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
if (reduce) { $('run').textContent = 'Run'; $('run').classList.remove('on'); }
reset();
$('presets').children[0].classList.add('on');
loop();

/* ================= 8. Kept across a new version ================= */
window.claude?.hot?.snapshot?.(() => ({ opts: readOpts(), dev: device.state }));
const boot = d => { if (d && d.opts) { setOpts(d.opts); reset(); } if (d && d.dev) device.state = d.dev; };
window.claude?.hot?.ready ? window.claude.hot.ready(boot) : boot(window.claude?.hot?.data);
}
