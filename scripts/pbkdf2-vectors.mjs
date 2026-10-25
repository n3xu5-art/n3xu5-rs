// Records how the REFERENCE's own password code judges a corpus of hashes, so
// crates/auth/tests/password.rs can require Rust to agree case for case.
//
// The helpers are read verbatim from reference/workers/auth/src/index.js (lines 24–56),
// located by their definitions — never retyped here — and evaluated with Node's WebCrypto.
// Fresh salts are random, so the fixture's *bytes* are not reproducible; --check therefore
// re-runs the reference's verifyPassword on every recorded (password, stored) pair and
// compares verdicts.
//
//   node scripts/pbkdf2-vectors.mjs          write crates/auth/tests/fixtures/pbkdf2-vectors.json
//   node scripts/pbkdf2-vectors.mjs --check  exit 1 if any recorded verdict no longer holds
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';

const ROOT = new URL('../', import.meta.url);
const SRC_PATH = 'reference/workers/auth/src/index.js';
const OUT = new URL('crates/auth/tests/fixtures/pbkdf2-vectors.json', ROOT);
const lines = readFileSync(new URL(SRC_PATH, ROOT), 'utf8').split('\n');

const FIRST = 24;
const LAST = 56;

function cite(index) {
  const line = index + 1;
  if (line < FIRST || line > LAST) {
    throw new Error(`${SRC_PATH}:${line} is outside the cited helper block (${FIRST}–${LAST}) — re-cite`);
  }
  return `${SRC_PATH}:${line}`;
}

function takeLine(prefix) {
  const index = lines.findIndex(line => line.startsWith(prefix));
  if (index < 0) throw new Error(`${SRC_PATH}: could not find a line starting with ${JSON.stringify(prefix)}`);
  return { text: lines[index], cite: cite(index) };
}

function takeFunction(prefix) {
  const start = lines.findIndex(line => line.startsWith(prefix));
  if (start < 0) throw new Error(`${SRC_PATH}: could not find a function starting with ${JSON.stringify(prefix)}`);
  const end = lines.findIndex((line, index) => index > start && line === '}');
  if (end < 0) throw new Error(`${SRC_PATH}:${start + 1}: no closing brace for ${JSON.stringify(prefix)}`);
  return {
    text: lines.slice(start, end + 1).join('\n'),
    cite: cite(start),
  };
}

const parts = [
  takeLine('const enc = new TextEncoder();'),
  takeLine('const b64 = buf =>'),
  takeLine('const unb64 = s =>'),
  takeLine('const PBKDF2_ITERS = 100_000;'),
  takeFunction('async function hashPassword('),
  takeFunction('async function verifyPassword('),
];

const source = parts.map(part => part.text).join('\n');
const { hashPassword, verifyPassword } = new Function(
  `${source}\nreturn { hashPassword, verifyPassword };`,
)();

const flipCase = s =>
  [...s].map(c => (c === c.toLowerCase() ? c.toUpperCase() : c.toLowerCase())).join('');

const cases = [];

async function record(id, password, stored) {
  let verdict;
  try {
    verdict = await verifyPassword(password, stored);
  } catch {
    verdict = 'throws';
  }
  if (verdict !== 'throws' && typeof verdict !== 'boolean') {
    throw new Error(`case ${id}: verifyPassword returned ${typeof verdict}`);
  }
  cases.push({ id, password, stored, verdict });
}

async function recordPassword(id, password) {
  const stored = await hashPassword(password);
  await record(`${id}:correct`, password, stored);
  await record(`${id}:wrong`, `${password}-wrong`, stored);
  await record(`${id}:case-flipped`, flipCase(password), stored);
}

const fresh = [
  ['ascii', 'correct horse battery staple'],
  ['empty', ''],
  ['long-200', 'a'.repeat(200)],
  ['dollar-colon', 'pa$$w0rd:with$symbols:'],
  ['unicode', 'pässwörd'],
  ['japanese', '日本語パスワード'],
  ['emoji', 'n3xu5-🔐-🛡️'],
  ['trailing-space', 'trailing space '],
];
for (const [id, password] of fresh) await recordPassword(id, password);

const lowPassword = 'thousand-iterations';
const lowStored = await hashPassword(lowPassword, undefined, 1000);
await record('iterations-1000:correct', lowPassword, lowStored);
await record('iterations-1000:wrong', `${lowPassword}-wrong`, lowStored);

const oddPassword = 'odd variant password';
const base = await hashPassword(oddPassword);
const [prefix, iters, salt, hash] = base.split('$');
const odd = {
  'iters-leading-zero': ['pbkdf2', '0100000', salt, hash].join('$'),
  'iters-trailing-junk': ['pbkdf2', '100000abc', salt, hash].join('$'),
  'iters-plus': ['pbkdf2', '+100000', salt, hash].join('$'),
  'prefix-uppercase': ['PBKDF2', iters, salt, hash].join('$'),
  'prefix-pbkdf3': ['pbkdf3', iters, salt, hash].join('$'),
  'salt-unpadded': ['pbkdf2', iters, salt.replace(/=+$/, ''), hash].join('$'),
  'hash-empty': ['pbkdf2', iters, salt, ''].join('$'),
  'extra-suffix': `${base}$x`,
};
for (const [id, stored] of Object.entries(odd)) await record(`odd:${id}`, oddPassword, stored);

if (process.argv.includes('--check')) {
  let doc;
  try {
    doc = JSON.parse(readFileSync(OUT, 'utf8'));
  } catch (error) {
    console.error(`cannot read ${OUT.pathname}: ${error.message}`);
    process.exit(1);
  }

  let failures = 0;
  for (const c of doc.cases ?? []) {
    let verdict;
    try {
      verdict = await verifyPassword(c.password, c.stored);
    } catch {
      verdict = 'throws';
    }
    if (verdict !== c.verdict) {
      failures++;
      console.error(`${c.id}: recorded ${JSON.stringify(c.verdict)}, reference now says ${JSON.stringify(verdict)}`);
    }
  }
  if (failures > 0) {
    console.error(`${failures} case(s) disagree with the reference — run node scripts/pbkdf2-vectors.mjs`);
    process.exit(1);
  }
  console.log(`pbkdf2-vectors.json up to date (${doc.cases?.length ?? 0} cases)`);
  process.exit(0);
}

const doc = {
  generated_by: 'scripts/pbkdf2-vectors.mjs',
  reference: SRC_PATH,
  sources: {
    enc: parts[0].cite,
    b64: parts[1].cite,
    unb64: parts[2].cite,
    PBKDF2_ITERS: parts[3].cite,
    hashPassword: parts[4].cite,
    verifyPassword: parts[5].cite,
  },
  cases,
};
const text = JSON.stringify(doc, null, 1) + '\n';
mkdirSync(new URL('./', OUT), { recursive: true });
writeFileSync(OUT, text);
console.log(`wrote ${cases.length} cases`);
