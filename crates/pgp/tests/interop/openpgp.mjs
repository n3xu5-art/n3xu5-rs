// openpgp.js side of the RS-10 interop test. Each subcommand mirrors the spike harness
// (tasks/spike-pgp/harness/js.mjs) and the calls in workers/*/src.
import { readFileSync as read, writeFileSync as write } from 'node:fs';

const openpgp = await import(
  new URL(
    '../../../../reference/workers/auth/node_modules/openpgp/dist/node/openpgp.mjs',
    import.meta.url
  ).href
);

const [cmd, ...args] = process.argv.slice(2);

const loadPrivate = async (path, passphrase) => {
  const key = await openpgp.readPrivateKey({ armoredKey: read(path, 'utf8') });
  return key.isDecrypted() ? key : openpgp.decryptKey({ privateKey: key, passphrase });
};

const readMessage = (path) => {
  const bytes = read(path);
  return bytes.subarray(0, 10).toString() === '-----BEGIN'
    ? openpgp.readMessage({ armoredMessage: bytes.toString() })
    : openpgp.readMessage({ binaryMessage: bytes });
};

const fail = (message) => {
  process.stderr.write(`${message}\n`);
  process.exit(1);
};

if (cmd === 'gen') {
  const [passphrase, prefix] = args;
  const keyPair = await openpgp.generateKey({
    type: 'ecc',
    curve: 'ed25519',
    userIDs: [{ name: 'js', email: 'js@n3xu5.test' }],
    passphrase,
    format: 'armored',
  });
  write(`${prefix}.pub.asc`, keyPair.publicKey);
  write(`${prefix}.sec.asc`, keyPair.privateKey);
} else if (cmd === 'fpr') {
  const key = await openpgp.readKey({ armoredKey: read(args[0], 'utf8') });
  process.stdout.write(key.getFingerprint().toUpperCase());
} else if (cmd === 'enc' || cmd === 'encbin') {
  const [input, output, mode, ...publicKeys] = args;
  const keys = await Promise.all(
    publicKeys.map((path) => openpgp.readKey({ armoredKey: read(path, 'utf8') }))
  );
  const message =
    cmd === 'enc'
      ? await openpgp.createMessage({ text: read(input, 'utf8') })
      : await openpgp.createMessage({ binary: read(input) });
  write(
    output,
    await openpgp.encrypt({
      message,
      encryptionKeys: keys,
      format: mode === 'armor' ? 'armored' : 'binary',
    })
  );
} else if (cmd === 'dec') {
  const [secret, passphrase, input] = args;
  const { data } = await openpgp.decrypt({
    message: await readMessage(input),
    decryptionKeys: await loadPrivate(secret, passphrase),
    format: 'binary',
  });
  process.stdout.write(data);
} else if (cmd === 'dectext') {
  const [secret, passphrase, input] = args;
  const { data } = await openpgp.decrypt({
    message: await readMessage(input),
    decryptionKeys: await loadPrivate(secret, passphrase),
  });
  process.stdout.write(data);
} else if (cmd === 'recips') {
  const message = await readMessage(args[0]);
  for (const id of message.getEncryptionKeyIDs()) {
    process.stdout.write(`${id.toHex().toUpperCase()}\n`);
  }
} else if (cmd === 'keyids') {
  const key = await openpgp.readKey({ armoredKey: read(args[0], 'utf8') });
  for (const id of [key.getKeyID(), ...key.getSubkeys().map((sub) => sub.getKeyID())]) {
    process.stdout.write(`${id.toHex().toUpperCase()}\n`);
  }
} else if (cmd === 'getenc') {
  const [path, now] = args;
  const key = await openpgp.readKey({ armoredKey: read(path, 'utf8') });
  try {
    const encryptionKey = await key.getEncryptionKey(undefined, new Date(Number(now) * 1000));
    process.stdout.write(encryptionKey.getKeyID().toHex().toUpperCase());
  } catch (error) {
    fail(error.message);
  }
} else {
  fail(`unknown command ${cmd}`);
}
