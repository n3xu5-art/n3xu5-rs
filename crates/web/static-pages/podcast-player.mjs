// The player of the podcast pages (PODCASTS.md §5): the browser's own <audio> or <video>, with speed,
// skips, a sleep timer, the buttons of phones and headphones, and the place in each episode.
export const SETTINGS = { speed: 1, back: 15, forward: 30, go_on: true };
const SPEEDS = [0.5, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
const SKIPS = [5, 10, 15, 30, 45, 60, 90];
const MINUTES = [5, 10, 15, 30, 45, 60, 90];
// A place is saved each two minutes, and when the sound stops or the page goes out of view.
const EACH = 120e3;
// Seconds. Who heard less than this has not started.
const STARTED = 5;

// 1:02:03, or 2:03.
export const clock = s => [Math.floor(s / 3600), Math.floor(s / 60) % 60, Math.floor(s) % 60]
  .map((n, i) => (i ? String(n).padStart(2, '0') : n)).join(':').replace(/^0:0?/, '');

// `media`: the element. `box`: where the buttons go. `does`:
//   settings()          what the member chose
//   set(name, value)    a new choice
//   keep([place, length], first)   saves the place. `first`: for the first time since the start
//   ended(goOn)         the episode is finished. `goOn`: play the next one
//   next                the "next" button of a phone, if there is a queue
//   say(text, cls)
export function player(media, box, does) {
  let episode = null; // { title, show, place }
  let started = false, kept = 0, at = 0, sleep = null, last = false;
  const settings = () => ({ ...SETTINGS, ...does.settings() });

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
    const to = Math.max(0, media.currentTime + by);
    media.currentTime = media.duration > 0 ? Math.min(to, media.duration) : to;
  };
  const back = button(() => skip(-settings().back)), forward = button(() => skip(settings().forward));
  const speed = select(SPEEDS.map(n => [n, n + '×']), v => does.set('speed', +v));
  const timer = select([['', 'no'], ...MINUTES.map(n => [n, n + ' minutes']), ['end', 'the end of this episode']], v => {
    clearTimeout(sleep);
    last = v === 'end';
    if (+v) sleep = setTimeout(() => { media.pause(); timer.value = ''; does.say('The sleep timer stopped the sound.'); }, v * 60e3);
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

  // The buttons, as the settings say.
  function draw() {
    const now = settings();
    back.textContent = `back ${now.back} s`;
    forward.textContent = `forward ${now.forward} s`;
    // `load` puts the ordinary speed back, and the default speed stays.
    media.defaultPlaybackRate = media.playbackRate = now.speed;
    speed.value = String(now.speed);
    backBy.value = String(now.back);
    forwardBy.value = String(now.forward);
    goOn.checked = now.go_on;
  }

  function keep() {
    const s = Math.floor(media.currentTime);
    if (!episode || media.ended || s < STARTED || s === kept) return;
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
    // It moved already, or only the last words are left.
    if (media.currentTime >= STARTED || place > media.duration - STARTED) return;
    media.currentTime = kept = place;
    does.say(`It goes on at ${clock(place)}.`);
  }
  media.addEventListener('loadedmetadata', resume);
  media.addEventListener('play', () => { at = Date.now(); session(); });
  media.addEventListener('pause', keep);
  media.addEventListener('timeupdate', () => { if (!media.paused && Date.now() - at >= EACH) keep(); });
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
    // `episode`: { title, show, place }, `place` in seconds. `src`: another sound than the page has.
    open(its, src) {
      keep();
      episode = its;
      [started, kept] = [false, 0];
      if (src) { media.src = src; draw(); }
      resume();
    },
  };
}
