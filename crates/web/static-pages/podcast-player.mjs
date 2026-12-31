// The player of the podcast pages (PODCASTS.md §5): the browser's own <audio> or <video>, with speed,
// skips, a sleep timer, the buttons of phones and headphones, and the place in each episode.
export const SETTINGS = { speed: 1, back: 15, forward: 30, go_on: true };
const SPEEDS = [0.5, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
const SKIPS = [5, 10, 15, 30, 45, 60, 90];
const MINUTES = [5, 10, 15, 30, 45, 60, 90];
// How often a place is saved while the sound runs. Also when it stops, or the page goes out of view.
const EACH = 30e3;
// Seconds. Who heard less than this has not started, and who has less than this left is at the end.
const STARTED = 5;

// 1:02:03, or 2:03.
export const clock = s => [Math.floor(s / 3600), Math.floor(s / 60) % 60, Math.floor(s) % 60]
  .map((n, i) => (i ? String(n).padStart(2, '0') : n)).join(':').replace(/^0:0?/, '');

// `media`: the element. `box`: where the buttons go. `does`:
//   settings()          what the member chose
//   set(name, value)    a new choice
//   keep([place, length], first)   saves the place. `first`: for the first time since the start
//   latest()            the saved place, read again
//   ended(goOn)         the episode is finished. `goOn`: play the next one
//   stop()              the sleep timer: nothing starts by itself now
//   next                the "next" button of a phone, if there is a queue
//   say(text, cls, ...more)
export function player(media, box, does) {
  let episode = null; // { title, show, place }
  let started = false, kept = 0, at = 0, sleep = null, last = false, rate = null;
  // The settings can come from another app, so each has its limits.
  const settings = () => {
    const now = { ...SETTINGS, ...does.settings() };
    const within = (name, low, high) => { now[name] = now[name] >= low && now[name] <= high ? +now[name] : SETTINGS[name]; };
    within('speed', 0.5, 3);
    within('back', 1, 600);
    within('forward', 1, 600);
    return now;
  };

  const label = (text, field) => {
    const l = document.createElement('label');
    l.append(text + ' ', field);
    return l;
  };
  const select = (all, act) => {
    const s = document.createElement('select');
    for (const [value, text] of all) { const o = document.createElement('option'); o.value = String(value); o.textContent = text; s.append(o); }
    s.addEventListener('change', () => act(s.value));
    return s;
  };
  const button = act => { const b = document.createElement('button'); b.type = 'button'; b.addEventListener('click', act); return b; };

  const skip = by => {
    if (media.readyState < 1) {
      // Nothing plays yet: only the place where it starts moves.
      if (!episode) return;
      episode.place = Math.max(0, (episode.place || 0) + by);
      does.say(`It starts at ${clock(episode.place)}.`);
      return;
    }
    const to = Math.max(0, media.currentTime + by);
    media.currentTime = media.duration > 0 ? Math.min(to, media.duration) : to;
  };
  const back = button(() => skip(-settings().back)), forward = button(() => skip(settings().forward));
  const speed = select(SPEEDS.map(n => [n, n + '×']), v => does.set('speed', +v));
  const timer = select([['', 'no'], ...MINUTES.map(n => [n, n + ' minutes']), ['end', 'the end of this episode']], v => {
    clearTimeout(sleep);
    last = v === 'end';
    if (+v) sleep = setTimeout(() => { media.pause(); does.stop?.(); timer.value = ''; does.say('The sleep timer stopped the sound.'); }, v * 60e3);
  });
  const seconds = SKIPS.map(n => [n, n + ' seconds']);
  const backBy = select(seconds, v => does.set('back', +v)), forwardBy = select(seconds, v => does.set('forward', +v));
  const goOn = document.createElement('input');
  goOn.type = 'checkbox';
  goOn.addEventListener('change', () => does.set('go_on', goOn.checked));
  const more = document.createElement('details'), what = document.createElement('summary');
  what.textContent = 'player settings';
  more.append(what, label('skip back', backBy), label('skip forward', forwardBy), ...(does.next ? [label('go on with the queue', goOn)] : []));
  const main = document.createElement('div');
  main.className = 'pod-keys';
  main.append(back, forward, label('speed', speed), label('stop after', timer));
  box.replaceChildren(main, more);

  // Another app can have a number that is not in our list.
  function show(field, n, unit) {
    if (![...field.children].some(o => o.value === String(n))) {
      const o = document.createElement('option');
      [o.value, o.textContent] = [String(n), n + unit];
      field.append(o);
    }
    field.value = String(n);
  }
  // The buttons, as the settings say.
  function draw() {
    const now = settings();
    back.textContent = `back ${now.back} s`;
    forward.textContent = `forward ${now.forward} s`;
    // Only a new choice: the browser's own menu can have another speed for this episode.
    if (rate !== now.speed) media.defaultPlaybackRate = media.playbackRate = rate = now.speed;
    show(speed, now.speed, '×');
    show(backBy, now.back, ' seconds');
    show(forwardBy, now.forward, ' seconds');
    goOn.checked = now.go_on;
  }

  function keep() {
    const s = Math.floor(media.currentTime);
    if (!episode || media.readyState < 1 || media.ended || s < STARTED || s === kept || s < episode.least) return;
    at = Date.now();
    kept = s;
    does.keep([s, Number.isFinite(media.duration) ? Math.floor(media.duration) : 0], !started);
    started = true;
  }
  // To the place of last time, once the browser knows how long the episode is.
  function resume() {
    const place = episode?.place;
    if (!place || media.readyState < 1) return;
    episode.place = null;
    if (place > media.duration - STARTED) return;
    if (Math.abs(media.currentTime - kept) < 2 * STARTED) { goTo(place); return; }
    // The member listens already, or chose another place: only they can say.
    const there = button(() => goTo(place));
    there.textContent = `go on at ${clock(place)}`;
    does.say('You were at a different place before. ', 'hint', there);
  }
  function goTo(place) {
    const its = episode;
    media.addEventListener('seeked', () => {
      if (episode !== its) return;
      if (Math.abs(media.currentTime - place) < STARTED) { its.least = 0; does.say(`It goes on at ${clock(place)}.`); return; }
      does.say('This show\'s server gives the sound only from the start.', 'err');
    }, { once: true });
    // A place is not lost if that server can't go there.
    its.least = place;
    media.currentTime = kept = place;
  }
  // The page can be open for days, and the member listens on the phone in between.
  async function renew() {
    const its = episode, known = its?.from;
    const place = await does.latest?.().catch(() => null);
    if (!place || episode !== its || started || place === known) return;
    its.place = place;
    resume();
  }
  media.addEventListener('loadedmetadata', resume);
  media.addEventListener('play', () => { at = Date.now(); session(); if (!started) renew(); });
  media.addEventListener('pause', keep);
  media.addEventListener('timeupdate', () => { if (!media.paused && Date.now() - at >= (started ? EACH : STARTED * 1e3)) keep(); });
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') keep(); });
  media.addEventListener('ended', () => {
    const stop = last;
    if (last) { last = false; timer.value = ''; }
    started = false;
    does.ended(settings().go_on && !stop);
  });
  media.addEventListener('error', () => { if (media.error) does.say('The show\'s server doesn\'t give this sound now.', 'err'); });

  // The buttons of the phone, the keyboard and the headphones.
  function session() {
    const its = navigator.mediaSession;
    if (!its || !episode) return;
    its.metadata = new MediaMetadata({ title: episode.title, artist: episode.show });
    const acts = {
      seekbackward: () => skip(-settings().back),
      seekforward: () => skip(settings().forward),
      seekto: e => { media.currentTime = e.seekTime; },
      nexttrack: does.next || null,
    };
    for (const [name, act] of Object.entries(acts)) { try { its.setActionHandler(name, act); } catch { /* not in this browser */ } }
  }

  draw();
  return {
    draw,
    keep,
    // `its`: { title, show, place }, `place` in seconds. `src`: another sound than the page has.
    open(its, src) {
      keep();
      episode = { ...its, from: its.place, least: 0 };
      [started, kept] = [false, 0];
      if (src) media.src = src;
      resume();
    },
    // It is finished, although the sound still runs: its place is not saved again.
    forget() { episode = null; },
  };
}
