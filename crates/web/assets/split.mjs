// The password split (docs/design/PASSWORD-SPLIT.md): turn a password into a value to sign in
// with and a key that stays on this device, and send only the first. The visible form is left
// as it is, so password managers keep working; a hidden copy carries the derived values. With the
// split off, or with JavaScript off, forms post as they always have.
const enc = new TextEncoder();
const b64 = u8 => btoa(String.fromCharCode(...u8));
const hex = u8 => [...u8].map(b => b.toString(16).padStart(2, '0')).join('');

async function authValue(password, saltB64) {
  const { argon2idAsync } = await import('/idp/argon2id.min.mjs');
  const salt = Uint8Array.from(atob(saltB64), c => c.charCodeAt(0));
  const master = await argon2idAsync(password.normalize('NFKC'), salt, { t: 3, m: 65536, p: 1, dkLen: 32 });
  const base = await crypto.subtle.importKey('raw', master, 'HKDF', false, ['deriveBits']);
  const bits = await crypto.subtle.deriveBits(
    { name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(0), info: enc.encode('n3xu5 auth v1') }, base, 256);
  return 'n3xu5-auth-v1:' + hex(new Uint8Array(bits));
}

async function saltFor(handle) {
  const r = await fetch('/login/salt', {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ handle }),
  });
  if (r.status === 404) return null;
  if (!r.ok) throw new Error('salt');
  return await r.json();
}

// Which fields hold a current password, and which a new one, by what the form contains.
function fieldsOf(form) {
  const path = location.pathname;
  const has = name => !!form.elements[name];
  if (path === '/login' && has('password')) return { old: 'password' };
  if (path === '/join' && has('password')) return { fresh: ['password'] };
  if (path === '/password' && has('current')) return { old: 'current', fresh: ['next', 'confirm'] };
  // A first password, for an account made through a provider: nothing old to send.
  if (path === '/password' && has('next')) return { fresh: ['next', 'confirm'] };
  if ((path === '/join/finish' || path.startsWith('/recover')) && has('next')) return { fresh: ['next', 'confirm'] };
  return null;
}

function send(form, values) {
  const copy = document.createElement('form');
  copy.method = 'post';
  copy.action = form.getAttribute('action') || location.pathname + location.search;
  copy.hidden = true;
  for (const [name, value] of values) {
    if (typeof value !== 'string') continue;
    const i = document.createElement('input');
    i.type = 'hidden'; i.name = name; i.value = value;
    copy.appendChild(i);
  }
  document.body.appendChild(copy);
  copy.submit();
}

function say(form, text) {
  let p = form.querySelector('.err');
  if (!p) { p = document.createElement('p'); p.className = 'err'; p.setAttribute('role', 'alert'); form.prepend(p); }
  p.textContent = text;
}

function watch(form, fields) {
  const button = form.querySelector('button[type=submit], button:not([type])');
  form.addEventListener('submit', async e => {
    e.preventDefault();
    const label = button && button.textContent;
    const stop = text => { if (button) { button.disabled = false; button.textContent = label; } say(form, text); };
    if (fields.fresh) {
      const [next, again] = fields.fresh.map(n => form.elements[n]?.value);
      if (next.length < 12) return stop('password: 12+ chars');
      if (again !== undefined && next !== again) return stop('new passwords do not match');
    }
    if (button) { button.disabled = true; button.textContent = 'one moment...'; }
    const values = new FormData(form);
    try {
      const handle = form.elements.handle?.value ?? document.querySelector('.sub b')?.textContent ?? '';
      const info = await saltFor(handle);
      if (!info) { send(form, values); return; }
      if (fields.old && info.v === 1) values.set(fields.old, await authValue(values.get(fields.old), info.salt));
      if (fields.fresh) {
        const salt = b64(crypto.getRandomValues(new Uint8Array(16)));
        const value = await authValue(values.get(fields.fresh[0]), salt);
        for (const n of fields.fresh) if (form.elements[n]) values.set(n, value);
        values.set('auth_salt', salt);
      }
      send(form, values);
    } catch {
      stop('Something went wrong before anything was sent. Please try again.');
    }
  });
}

for (const form of document.querySelectorAll('form')) {
  const fields = fieldsOf(form);
  if (fields) watch(form, fields);
}
