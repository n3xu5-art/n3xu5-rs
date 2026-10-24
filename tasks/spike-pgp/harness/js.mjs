// openpgp.js side of the interop spike — each subcommand mirrors a real call in workers/*/src.
import * as openpgp from '/home/n0v4/DevOps/WebDev/n3xu5/workers/auth/node_modules/openpgp/dist/node/openpgp.mjs';
import { readFileSync as r, writeFileSync as w } from 'node:fs';
const [cmd, ...a] = process.argv.slice(2);
const loadPriv = async (p, pass) => { const k = await openpgp.readPrivateKey({ armoredKey: r(p, 'utf8') });
  return k.isDecrypted() ? k : openpgp.decryptKey({ privateKey: k, passphrase: pass }); };
const readMsg = (p) => { const b = r(p); return b.subarray(0, 10).toString() === '-----BEGIN'
  ? openpgp.readMessage({ armoredMessage: b.toString() }) : openpgp.readMessage({ binaryMessage: b }); };
if (cmd === 'gen') {            // auth/src/index.js:2617
  const kp = await openpgp.generateKey({ type: 'ecc', curve: 'ed25519', userIDs: [{ name: 'js', email: 'js@n3xu5.test' }], passphrase: a[0], format: 'armored' });
  w(a[1] + '.pub.asc', kp.publicKey); w(a[1] + '.sec.asc', kp.privateKey);
} else if (cmd === 'fpr') {
  console.log((await openpgp.readKey({ armoredKey: r(a[0], 'utf8') })).getFingerprint().toUpperCase());
} else if (cmd === 'enc') {     // email-gate deliver(): text, binary or armored, 1..n keys
  const [inp, out, mode, ...pubs] = a;
  const keys = await Promise.all(pubs.map(p => openpgp.readKey({ armoredKey: r(p, 'utf8') })));
  const c = await openpgp.encrypt({ message: await openpgp.createMessage({ text: r(inp, 'utf8') }), encryptionKeys: keys, format: mode === 'armor' ? 'armored' : 'binary' });
  w(out, c);
} else if (cmd === 'wrap') {    // UDK wrapUdk(): binary payload, armored
  const k = await openpgp.readKey({ armoredKey: r(a[2], 'utf8') });
  w(a[1], await openpgp.encrypt({ message: await openpgp.createMessage({ binary: r(a[0]) }), encryptionKeys: k, format: 'armored' }));
} else if (cmd === 'dec') {     // UDK unwrapUdk() / client decrypt, binary out
  const { data } = await openpgp.decrypt({ message: await readMsg(a[2]), decryptionKeys: await loadPriv(a[0], a[1]), format: 'binary' });
  process.stdout.write(data);
} else if (cmd === 'recips') {  // email-gate encryptedToRecipient()
  for (const id of (await readMsg(a[0])).getEncryptionKeyIDs()) console.log(id.toHex().toUpperCase());
} else if (cmd === 'keyids') {
  const k = await openpgp.readKey({ armoredKey: r(a[0], 'utf8') });
  for (const id of [k.getKeyID(), ...k.getSubkeys().map(s => s.getKeyID())]) console.log(id.toHex().toUpperCase());
}
