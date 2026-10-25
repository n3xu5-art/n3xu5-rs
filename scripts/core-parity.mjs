// Records how the REFERENCE's own validation rules judge an adversarial corpus, so
// crates/core/tests/parity.rs can require the Rust types to agree case for case.
//
// The regexes are read verbatim from the cited lines of reference/workers/auth/src/index.js
// (never retyped here), and the other rules use the reference's own expressions
// (JS `.length`, `includes('@')`, `toLowerCase()`).
//
//   node scripts/core-parity.mjs          write crates/core/tests/fixtures/js-verdicts.json
//   node scripts/core-parity.mjs --check  exit 1 if that file is out of date
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';

const ROOT = new URL('../', import.meta.url);
const SRC = readFileSync(new URL('reference/workers/auth/src/index.js', ROOT), 'utf8').split('\n');
const OUT = new URL('crates/core/tests/fixtures/js-verdicts.json', ROOT);

// The regex literal on a given line, which must also contain `marker`.
function regexAt(line, marker) {
  const text = SRC[line - 1];
  if (!text || !text.includes(marker)) throw new Error(`index.js:${line} no longer contains ${marker} — re-cite`);
  const m = text.match(/\/(\^.*?\$)\/([a-z]*)\.test\(/);
  if (!m) throw new Error(`index.js:${line}: no regex literal`);
  return { re: new RegExp(m[1], m[2]), cite: `index.js:${line}`, source: `/${m[1]}/${m[2]}` };
}

const R = {
  handle: regexAt(298, 'handle'),
  groupAdmin: regexAt(492, 'name'),
  groupProject: regexAt(3015, 'name'),
  projectId: regexAt(3140, 'id'),
  slug: regexAt(2262, 'slug'),
  domain: regexAt(2007, 'host'),
  verifier: regexAt(1548, 'code_verifier'),
  challenge: regexAt(1474, 'code_challenge'),
};

const a = n => 'a'.repeat(n);
const base = [
  '', 'a', 'ab', 'abc', a(31), a(32), a(33), a(40), a(41), a(43), a(128), a(129), a(253), a(254),
  'Nova', 'nova', 'NOVA', 'n0v4', 'a_b', 'a-b', 'a.b', 'a b', ' ab', 'ab ', 'ab\n', '\nab', 'a\tb',
  'ab\u0000', '../x', 'a/b', 'a\\b', 'a@b', 'a@', '@b', 'a@b.c', 'A@B.C', 'nö', 'ñandu', 'café',
  'аb' /* Cyrillic а */, 'ab​' /* zero-width space */, 'Ⓐb', 'ab🙂', '🙂🙂🙂🙂🙂🙂', 'ÅB', 'ǅb',
  'İstanbul', '\u212Aab' /* Kelvin sign: lowercases to k */, 'ab\u017F' /* long s: uppercases to S */, '\u212A\u212A', 'ß', 'ffi', 'a'.repeat(5) + '-'.repeat(5), '__', '--', '-a', 'a-', 'a_', '_a',
  'n3xu5.art', 'N3XU5.ART', 'sub.n3xu5.art', 'a..b', '.a', 'a.', 'xn--bcher-kva.example',
  'proj-1', 'proj_1', 'Proj-1', 'x-y-z', 'abc123', 'ABC123',
  'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ', 'abcdefghijklmnopqrstuvwxyz0123456789-._~ABCDEFG',
  'abcdefghijklmnopqrstuvwxyz0123456789-_ABCDEFGHIJK', 'abcdefghijklmnopqrstuvwxyz0123456789+/ABCDEFGHIJK',
];
const passwords = [
  '', 'short', a(11), a(12), a(13), '🙂'.repeat(5), '🙂'.repeat(6), '🙂'.repeat(11), 'ééééééééééé',
  'éééééééééééé', '́'.repeat(12), 'a'.repeat(10) + '🙂', 'a'.repeat(11) + '🙂',
];

const cases = [];
const add = (rule, input, js, extra = {}) => cases.push({ rule, input, js, ...extra });
for (const s of base) {
  add('handle', s, R.handle.re.test(s));
  // both group-name paths must agree with each other, and with Rust
  const adminOk = R.groupAdmin.re.test(s), adminOut = adminOk ? s.toLowerCase() : null;
  const lower = s.toLowerCase(), projOk = !!lower && R.groupProject.re.test(lower);
  add('group_admin', s, adminOk, { out: adminOut });
  add('group_project', s, projOk, { out: projOk ? lower : null });
  add('project_id', s, R.projectId.re.test(s));
  add('slug', s, s === '' || R.slug.re.test(s), { home: s === '' });
  add('domain', s, R.domain.re.test(s), { out: R.domain.re.test(s) ? s.toLowerCase() : null });
  add('pkce_verifier', s, R.verifier.re.test(s));
  add('pkce_challenge', s, R.challenge.re.test(s));
  add('email', s, s.includes('@'));
}
for (const p of passwords) add('password', p, p.length >= 12, { js_len: p.length });

const doc = {
  generated_by: 'scripts/core-parity.mjs',
  regexes: Object.fromEntries(Object.entries(R).map(([k, v]) => [k, `${v.source}  (${v.cite})`])),
  cases,
};
const text = JSON.stringify(doc, null, 1) + '\n';
if (process.argv.includes('--check')) {
  let cur = ''; try { cur = readFileSync(OUT, 'utf8'); } catch {}
  if (cur !== text) { console.error('js-verdicts.json is out of date — run node scripts/core-parity.mjs'); process.exit(1); }
  console.log(`js-verdicts.json up to date (${cases.length} cases)`);
} else {
  mkdirSync(new URL('./', OUT), { recursive: true });
  writeFileSync(OUT, text);
  console.log(`wrote ${cases.length} cases`);
  for (const [k, v] of Object.entries(doc.regexes)) console.log(`  ${k.padEnd(14)} ${v}`);
}
