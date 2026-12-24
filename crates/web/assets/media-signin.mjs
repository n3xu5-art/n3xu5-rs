// The sign-in page on a member's Jellyfin link (crates/web/src/media/signin.rs says how it works
// and why). It runs on the link's own origin, beside Jellyfin's web app, and leaves the session
// where that app looks for it. Tested against Jellyfin 12.4's web app.

const $ = id => document.getElementById(id);
const { watch, handle } = document.body.dataset;
const KEEP = 'n3xu5-media-signin';
const ua = navigator.userAgent;

// Inside Jellyfin's own app rather than a browser: Android's app adds NativeInterface, and an
// iPhone's web view doesn't call itself Safari. Sign-in then happens in the real browser, which
// has the member's session, password manager and passkeys.
const inApp = 'NativeInterface' in window || /; wv\)/.test(ua)
  || (/iPhone|iPad|iPod/.test(ua) && !/Safari\//.test(ua));

const wait = ms => new Promise(r => setTimeout(r, ms));

function stop(message) {
  $('say').textContent = message;
  $('say').className = 'err';
  $('code').hidden = true;
  $('again').hidden = false;
}

async function ask(method, path, { auth, body } = {}) {
  const res = await fetch(path, {
    method,
    headers: {
      ...(auth ? { Authorization: auth } : {}),
      ...(body ? { 'Content-Type': 'application/json' } : {}),
    },
    body: body ? JSON.stringify(body) : undefined,
    cache: 'no-store',
  });
  if (!res.ok) {
    let message = `The Jellyfin answered ${res.status}.`;
    const said = await res.text();
    try { message = JSON.parse(said).error || message; } catch { if (said && said.length < 200) message = said; }
    throw Object.assign(new Error(message), { status: res.status });
  }
  return res.status === 204 ? null : res.json();
}

function servers() {
  try { return JSON.parse(localStorage.getItem('jellyfin_credentials')).Servers || []; } catch { return []; }
}

// What Jellyfin's web app calls this browser, made the way it makes it when it hasn't run yet.
function whoAmI(version) {
  let device = localStorage.getItem('_deviceId2');
  if (!device) {
    device = btoa([ua, Date.now()].join('|')).replaceAll('=', '1');
    localStorage.setItem('_deviceId2', device);
  }
  const name = /Edg\//.test(ua) ? 'Edge Chromium' : /Firefox\//.test(ua) ? 'Firefox'
    : /Chrome\//.test(ua) ? 'Chrome' : /Safari\//.test(ua) ? 'Safari' : 'Web Browser';
  return `MediaBrowser Client="Jellyfin Web", Device="${name}", DeviceId="${device}", Version="${version}"`;
}

async function start() {
  const info = await ask('GET', '/System/Info/Public');
  const auth = whoAmI(info.Version);
  const quick = await ask('POST', '/QuickConnect/Initiate', { auth });
  const kept = { secret: quick.Secret, code: quick.Code, auth, server: { id: info.Id, name: info.ServerName } };
  sessionStorage.setItem(KEEP, JSON.stringify(kept));
  if (!inApp) {
    location.replace(`${watch}/in/${handle}/${quick.Code}`);
    return;
  }
  $('say').textContent = 'One step happens in your browser.';
  $('digits').textContent = `${quick.Code.slice(0, 3)} ${quick.Code.slice(3)}`;
  $('open').href = `${watch}/code/${handle}/${quick.Code}`;
  $('code').hidden = false;
  for (const until = Date.now() + 600_000; Date.now() < until;) {
    await wait(3000);
    let state;
    try {
      state = await ask('GET', `/QuickConnect/Connect?secret=${quick.Secret}`);
    } catch (e) {
      if (e.status === 404) break; // the code ran out
      continue; // offline for a moment, or in the background
    }
    if (state.Authenticated) return claim(kept);
  }
  stop('That code ran out.');
}

async function finish() {
  const grant = location.hash.slice(1);
  history.replaceState(null, '', location.pathname);
  let kept;
  try { kept = JSON.parse(sessionStorage.getItem(KEEP)); } catch { kept = null; }
  // No sign-in was started in this tab, so there is nothing to finish: start one.
  if (!grant || !kept) return start();
  await ask('POST', '/n3xu5/finish', { body: { grant, secret: kept.secret } });
  return claim(kept);
}

// Trade the approved secret for a session and leave it where Jellyfin's web app keeps its own.
async function claim({ secret, auth, server }) {
  sessionStorage.removeItem(KEEP);
  const got = await ask('POST', '/Users/AuthenticateWithQuickConnect', { auth, body: { Secret: secret } });
  localStorage.setItem('jellyfin_credentials', JSON.stringify({
    Servers: [{
      DateLastAccessed: Date.now(),
      LastConnectionMode: 2,
      ManualAddress: location.origin,
      manualAddressOnly: true,
      Name: server.name,
      Id: got.ServerId || server.id,
      UserId: got.User.Id,
      AccessToken: got.AccessToken,
    }],
  }));
  localStorage.setItem('enableAutoLogin', 'true');
  location.replace('/web/');
}

const go = location.pathname.replace(/\/$/, '').toLowerCase();
try {
  if (go === '' && (inApp || servers().some(s => s.AccessToken))) location.replace('/web/');
  else if (go === '/n3xu5/finish') await finish();
  else await start();
} catch (e) {
  stop(e instanceof TypeError ? 'Lost the connection. Check it and try again.' : e.message);
}
