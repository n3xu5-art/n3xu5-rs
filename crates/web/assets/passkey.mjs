// The browser half of a passkey ceremony at the IdP (RS-22d). The page carries the options the
// server made (webauthn-rs JSON, binary fields as base64url); this runs navigator.credentials
// and submits the result in the page's own form, so the server answers with an ordinary page.
const form = document.getElementById('passkey-form');
const errorBox = document.getElementById('passkey-error');

const toBuf = (s) => {
  const b64 = s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4);
  return Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)).buffer;
};
const toB64u = (buf) => {
  let bin = '';
  for (const b of new Uint8Array(buf)) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
};
const fail = (msg) => {
  errorBox.textContent = msg;
  errorBox.hidden = false;
};

async function register(pk) {
  pk.challenge = toBuf(pk.challenge);
  pk.user.id = toBuf(pk.user.id);
  for (const c of pk.excludeCredentials || []) c.id = toBuf(c.id);
  const cred = await navigator.credentials.create({ publicKey: pk });
  return {
    id: cred.id,
    rawId: toB64u(cred.rawId),
    type: cred.type,
    extensions: cred.getClientExtensionResults(),
    response: {
      attestationObject: toB64u(cred.response.attestationObject),
      clientDataJSON: toB64u(cred.response.clientDataJSON),
      transports: cred.response.getTransports ? cred.response.getTransports() : undefined,
    },
  };
}

async function authenticate(pk) {
  pk.challenge = toBuf(pk.challenge);
  for (const c of pk.allowCredentials || []) c.id = toBuf(c.id);
  const cred = await navigator.credentials.get({ publicKey: pk });
  const r = cred.response;
  return {
    id: cred.id,
    rawId: toB64u(cred.rawId),
    type: cred.type,
    extensions: cred.getClientExtensionResults(),
    response: {
      authenticatorData: toB64u(r.authenticatorData),
      clientDataJSON: toB64u(r.clientDataJSON),
      signature: toB64u(r.signature),
      userHandle: r.userHandle ? toB64u(r.userHandle) : null,
    },
  };
}

if (form) {
  if (!window.PublicKeyCredential) {
    fail("This browser can't use passkeys. Use another way to confirm it's you.");
  }
  form.addEventListener('submit', async (ev) => {
    if (form.elements.credential.value) return; // the ceremony is done: submit for real
    ev.preventDefault();
    try {
      const options = JSON.parse(document.getElementById('passkey-options').value);
      const run = form.dataset.mode === 'register' ? register : authenticate;
      form.elements.credential.value = JSON.stringify(await run(options.publicKey));
      form.submit();
    } catch (e) {
      fail(e && e.name === 'NotAllowedError'
        ? 'Cancelled, or the passkey timed out. Try again.'
        : "That didn't work. Try again, or use another way.");
    }
  });
}
