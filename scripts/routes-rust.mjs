#!/usr/bin/env node
// The routes this Rust server really serves, generated from the router calls in
// crates/web/src/**/*.rs. docs/ROUTES.md lists the frozen JavaScript reference this port was
// checked against; this file lists the port.
//
//   node scripts/routes-rust.mjs           write docs/ROUTES-RS.md
//   node scripts/routes-rust.mjs --check   exit 1 if the file on disk is out of date
//   node scripts/routes-rust.mjs --self-test  exercise the parser on three inline samples
//
// The parser is deliberately literal: it understands `.route("<path>", <methods>)` (including
// `axum::routing::` prefixes and multi-line chains), string constants in the same file, and a
// `format!` path expanded from the `for x in CONST` array beside it. Anything it cannot parse is
// an error naming the file and line, never a guess.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_DIR = path.join(ROOT, 'crates', 'web', 'src');
const OUT_FILE = path.join(ROOT, 'docs', 'ROUTES-RS.md');
const ROUTES_JSON = path.join(ROOT, 'docs', 'routes.json');

const STAR = '\u0000';
const PARAM = '\u0001';
const METHODS = ['get', 'post', 'put', 'delete', 'patch', 'options', 'any'];

const rel = file => path.relative(ROOT, file).split(path.sep).join('/');

class ParseError extends Error {
  constructor(file, line, message) {
    super(`${file}:${line}: ${message}`);
    this.name = 'ParseError';
  }
}

function lineAt(src, index) {
  let line = 1;
  for (let i = 0; i < index && i < src.length; i++) if (src[i] === '\n') line++;
  return line;
}

// A same-length copy of the source with comments and the insides of string/char literals blanked
// to spaces. Structural scanning uses it; literal values are read from the original source.
function maskSource(src) {
  const mask = src.split('');
  const blank = (from, to) => {
    for (let k = from; k < to; k++) mask[k] = ' ';
  };
  const n = src.length;
  let i = 0;
  while (i < n) {
    const c = src[i];
    const d = src[i + 1];
    if (c === '/' && d === '/') {
      let j = i;
      while (j < n && src[j] !== '\n') j++;
      blank(i, j);
      i = j;
      continue;
    }
    if (c === '/' && d === '*') {
      let depth = 1;
      let j = i + 2;
      while (j < n && depth > 0) {
        if (src[j] === '/' && src[j + 1] === '*') {
          depth++;
          j += 2;
        } else if (src[j] === '*' && src[j + 1] === '/') {
          depth--;
          j += 2;
        } else {
          j++;
        }
      }
      blank(i, j);
      i = j;
      continue;
    }
    // Raw string: r"…" or r#"…"# (any number of hashes).
    if (c === 'r' && (d === '"' || d === '#')) {
      const prev = i > 0 ? src[i - 1] : '';
      if (!/[A-Za-z0-9_]/.test(prev)) {
        let j = i + 1;
        let hashes = 0;
        while (src[j] === '#') {
          hashes++;
          j++;
        }
        if (src[j] === '"') {
          const close = '"' + '#'.repeat(hashes);
          let k = j + 1;
          while (k < n && !src.startsWith(close, k)) k++;
          const end = Math.min(n, k + close.length);
          blank(i, end);
          i = end;
          continue;
        }
      }
    }
    if (c === '"') {
      let j = i + 1;
      while (j < n) {
        if (src[j] === '\\') {
          j += 2;
          continue;
        }
        if (src[j] === '"') {
          j++;
          break;
        }
        j++;
      }
      blank(i, j);
      i = j;
      continue;
    }
    if (c === "'") {
      // A char literal (`'a'`, `'\n'`, `'\''`), never a lifetime (`'static`).
      const m = /^'(?:\\.|[^\\'])'/.exec(src.slice(i, i + 6));
      if (m) {
        blank(i, i + m[0].length);
        i += m[0].length;
        continue;
      }
    }
    i++;
  }
  return mask.join('');
}

function matchClose(mask, open) {
  let depth = 0;
  for (let i = open; i < mask.length; i++) {
    const c = mask[i];
    if (c === '(' || c === '[' || c === '{') depth++;
    else if (c === ')' || c === ']' || c === '}') {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}

// Top-level arguments of a call whose `(` is at `open`. Positions index the original source.
function splitArgs(mask, src, open) {
  const args = [];
  let depth = 0;
  let start = open + 1;
  for (let i = open; i < mask.length; i++) {
    const c = mask[i];
    if (c === '(' || c === '[' || c === '{') {
      depth++;
    } else if (c === ')' || c === ']' || c === '}') {
      depth--;
      if (depth === 0) {
        // A trailing comma before the closing bracket doesn't make an extra argument.
        if (src.slice(start, i).trim()) args.push({ start, end: i, text: src.slice(start, i) });
        return args;
      }
    } else if (c === ',' && depth === 1) {
      args.push({ start, end: i, text: src.slice(start, i) });
      start = i + 1;
    }
  }
  return args;
}

function decodeString(raw) {
  const text = raw.trim();
  const m = /^"((?:\\.|[^"\\])*)"$/.exec(text);
  if (!m) return null;
  const body = m[1];
  try {
    return JSON.parse(`"${body}"`);
  } catch {
    return body
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, '\\')
      .replace(/\\n/g, '\n')
      .replace(/\\t/g, '\t');
  }
}

function stringLiterals(text) {
  const out = [];
  const re = /"(?:\\.|[^"\\])*"/g;
  let m;
  while ((m = re.exec(text))) {
    const value = decodeString(m[0]);
    if (value !== null) out.push(value);
  }
  return out;
}

function collectConstants(src) {
  const strings = new Map();
  const arrays = new Map();
  const strRe = /(?:pub\s+)?const\s+([A-Za-z_][A-Za-z0-9_]*)\s*:\s*&str\s*=\s*"((?:\\.|[^"\\])*)"\s*;/g;
  let m;
  while ((m = strRe.exec(src))) {
    const value = decodeString(`"${m[2]}"`);
    if (value !== null) strings.set(m[1], value);
  }
  const arrRe = /(?:pub\s+)?const\s+([A-Za-z_][A-Za-z0-9_]*)\s*:\s*\[&str;\s*[^\]]*\]\s*=\s*\[([\s\S]*?)\]\s*;/g;
  while ((m = arrRe.exec(src))) arrays.set(m[1], stringLiterals(m[2]));
  return { strings, arrays };
}

function expandFormat(fmt, src, strings, arrays, file, line) {
  const placeholders = [...fmt.matchAll(/\{([A-Za-z_][A-Za-z0-9_]*)\}/g)].map(x => x[1]);
  if (!placeholders.length) {
    if (/\{[^}]*\}/.test(fmt)) {
      throw new ParseError(file, line, `cannot expand positional format path ${JSON.stringify(fmt)}`);
    }
    return [fmt];
  }
  const values = new Map();
  for (const name of placeholders) {
    const loop = new RegExp(`for\\s+${name}\\s+in\\s+([A-Za-z_][A-Za-z0-9_]*)`).exec(src);
    if (!loop) throw new ParseError(file, line, `no loop defines ${name} for ${JSON.stringify(fmt)}`);
    const list = arrays.get(loop[1]);
    if (!list) throw new ParseError(file, line, `no string array ${loop[1]} for ${JSON.stringify(fmt)}`);
    values.set(name, list);
  }
  let out = [fmt];
  for (const name of placeholders) {
    const next = [];
    for (const prefix of out) {
      for (const value of values.get(name)) next.push(prefix.replaceAll(`{${name}}`, value));
    }
    out = next;
  }
  if (strings.has(fmt)) return [strings.get(fmt)];
  return out;
}

function resolvePath(raw, src, strings, arrays, file, line) {
  let s = raw.trim();
  while (s.startsWith('&')) s = s.slice(1).trim();
  const literal = decodeString(s);
  if (literal !== null) return [literal];
  const fmt = /^format!\s*\(\s*"((?:\\.|[^"\\])*)"/.exec(s);
  if (fmt) {
    const value = decodeString(`"${fmt[1]}"`);
    if (value === null) throw new ParseError(file, line, `cannot read format path ${raw.trim()}`);
    return expandFormat(value, src, strings, arrays, file, line);
  }
  if (/^[A-Za-z_][A-Za-z0-9_]*$/.test(s)) {
    if (strings.has(s)) return [strings.get(s)];
    throw new ParseError(file, line, `unknown path constant ${s}`);
  }
  throw new ParseError(file, line, `cannot parse route path ${raw.trim()}`);
}

function parseMethods(expr, file, line) {
  const mask = maskSource(expr);
  const found = [];
  const re = /(?:^|[^A-Za-z0-9_])((?:[A-Za-z_][A-Za-z0-9_]*::)*)(get|post|put|delete|patch|options|any)\s*\(/g;
  let m;
  while ((m = re.exec(mask))) {
    const method = m[2].toUpperCase();
    const open = m.index + m[0].lastIndexOf('(');
    const close = matchClose(mask, open);
    if (close < 0) throw new ParseError(file, line, `unclosed ${m[2]}( in ${expr.trim()}`);
    const handler = expr.slice(open + 1, close).trim();
    if (!handler) throw new ParseError(file, line, `empty handler for ${method}`);
    found.push({ method, handler });
    re.lastIndex = close + 1;
  }
  if (!found.length) throw new ParseError(file, line, `no method found in ${expr.trim()}`);
  return found;
}

function joinPath(prefix, route) {
  if (!prefix) return route;
  const left = prefix.endsWith('/') ? prefix.slice(0, -1) : prefix;
  const right = route.startsWith('/') ? route : `/${route}`;
  return `${left}${right}` || '/';
}

// Parse one Rust source file into route registrations.
function parseSource(file, src) {
  const { strings, arrays } = collectConstants(src);
  const mask = maskSource(src);

  const nests = [];
  const nestRe = /\.nest\s*\(/g;
  let nm;
  while ((nm = nestRe.exec(mask))) {
    const open = nm.index + nm[0].lastIndexOf('(');
    const close = matchClose(mask, open);
    if (close < 0) throw new ParseError(file, lineAt(src, nm.index), 'unclosed .nest(');
    const args = splitArgs(mask, src, open);
    if (!args.length) throw new ParseError(file, lineAt(src, nm.index), '.nest() with no prefix');
    const line = lineAt(src, nm.index);
    const prefixes = resolvePath(args[0].text, src, strings, arrays, file, line);
    if (prefixes.length !== 1) throw new ParseError(file, line, '.nest() prefix must be one path');
    nests.push({ open, close, prefix: prefixes[0] });
  }

  const routes = [];
  const routeRe = /\.route\s*\(/g;
  let rm;
  while ((rm = routeRe.exec(mask))) {
    const open = rm.index + rm[0].lastIndexOf('(');
    const close = matchClose(mask, open);
    const line = lineAt(src, rm.index);
    if (close < 0) throw new ParseError(file, line, 'unclosed .route(');
    const args = splitArgs(mask, src, open);
    if (args.length !== 2) {
      throw new ParseError(file, line, `.route() takes a path and methods, found ${args.length} arguments`);
    }
    const paths = resolvePath(args[0].text, src, strings, arrays, file, line);
    const methods = parseMethods(args[1].text, file, line);
    const enclosing = nests
      .filter(n => n.open < rm.index && rm.index < n.close)
      .sort((a, b) => a.open - b.open);
    const prefix = enclosing.map(n => n.prefix).join('');
    const where = `${rel(file)}:${line}`;
    for (const p of paths) {
      const full = joinPath(prefix, p);
      for (const { method, handler } of methods) {
        routes.push({ method, path: full, handler, where });
      }
    }
  }
  return routes;
}

function hostFor(file) {
  const relative = rel(file);
  const base = path.basename(file);
  if (relative.startsWith('crates/web/src/apps/') || relative.startsWith('crates/web/src/jmap/')) return 'site';
  if (base === 'rp.rs' || base === 'mail_bridge.rs' || base === 'mcp.rs') return 'site';
  if (
    ['idp.rs', 'oidc.rs', 'recover.rs', 'passkey.rs', 'email_code.rs', 'split.rs', 'security.rs', 'join.rs', 'upstream.rs'].includes(
      base,
    )
  ) {
    return 'idp';
  }
  if (base === 'lib.rs') return 'any';
  return null;
}

function rustFiles(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...rustFiles(full));
    else if (entry.isFile() && entry.name.endsWith('.rs')) out.push(full);
  }
  return out.sort();
}

function collectRustRoutes() {
  const routes = [];
  for (const file of rustFiles(SRC_DIR)) {
    const src = fs.readFileSync(file, 'utf8');
    if (!src.includes('.route')) continue;
    const parsed = parseSource(file, src);
    if (!parsed.length) continue;
    const host = hostFor(file);
    if (!host) throw new ParseError(file, 1, 'no host classification for a file with routes');
    for (const route of parsed) routes.push({ ...route, host });
  }
  return routes;
}

function normalizePattern(raw) {
  return raw
    .replace(/\{\*[^}]*\}/g, STAR)
    .replace(/\{[^}]*\}/g, PARAM)
    .replace(/(^|\/):[A-Za-z_][A-Za-z0-9_]*/g, `$1${PARAM}`)
    .replace(/\*/g, STAR);
}

function pathCovered(rustPath, referencePath) {
  const rust = normalizePattern(rustPath);
  const ref = normalizePattern(referencePath);
  if (rust === ref) return true;
  const star = rust.indexOf(STAR);
  if (star < 0) return false;
  let base = rust.slice(0, star);
  if (base.endsWith('/')) base = base.slice(0, -1);
  return ref === base || ref.startsWith(`${base}/`);
}

function methodCovered(rustMethod, referenceMethod) {
  return rustMethod === 'ANY' || referenceMethod === 'ANY' || rustMethod === referenceMethod;
}

function missingRoutes(rustRoutes) {
  const reference = JSON.parse(fs.readFileSync(ROUTES_JSON, 'utf8'));
  const rows = reference.filter(r => r.worker === 'auth' && r.port === 'yes');
  const missing = [];
  for (const row of rows) {
    const found = rustRoutes.some(
      r => methodCovered(r.method, row.method) && pathCovered(r.path, row.path),
    );
    if (!found) missing.push(row);
  }
  missing.sort((a, b) => {
    if (a.path !== b.path) return a.path < b.path ? -1 : 1;
    if (a.method !== b.method) return a.method < b.method ? -1 : 1;
    return 0;
  });
  return missing;
}

const cell = value => String(value ?? '').replace(/\|/g, '\\|').replace(/\r?\n/g, ' ');

function render(rustRoutes, missing) {
  const sorted = [...rustRoutes].sort((a, b) => {
    if (a.path !== b.path) return a.path < b.path ? -1 : 1;
    if (a.method !== b.method) return a.method < b.method ? -1 : 1;
    if (a.where !== b.where) return a.where < b.where ? -1 : 1;
    return a.handler < b.handler ? -1 : a.handler > b.handler ? 1 : 0;
  });
  const pairs = new Set(sorted.map(r => `${r.method} ${r.path}`)).size;

  const out = [];
  out.push('# Routes this server serves');
  out.push('');
  out.push(
    'Generated by `scripts/routes-rust.mjs` from the router registrations in `crates/web/src/**/*.rs`. Do not edit by hand.',
  );
  out.push('');
  out.push('```');
  out.push('node scripts/routes-rust.mjs           # write this file');
  out.push('node scripts/routes-rust.mjs --check   # exit 1 if it is out of date');
  out.push('```');
  out.push('');
  out.push(
    '`Host` is `idp` (the identity-provider tenant), `site` (a co-op site, including the mail bridge) or `any` (host-independent, test mode only).',
  );
  out.push('');
  out.push(`- **Registrations:** ${sorted.length} (${pairs} distinct method/path pairs)`);
  out.push(`- **Listed for porting but not found here:** ${missing.length}`);
  out.push('');
  out.push('| Method | Path | Handler | Where | Host |');
  out.push('|---|---|---|---|---|');
  for (const r of sorted) {
    out.push(`| ${cell(r.method)} | \`${cell(r.path)}\` | \`${cell(r.handler)}\` | \`${cell(r.where)}\` | ${cell(r.host)} |`);
  }
  out.push('');
  out.push('## Listed for porting, not found here');
  out.push('');
  out.push(
    'Rows in `docs/routes.json` with `"worker": "auth"` and `"port": "yes"` whose method and path have no registration above.',
  );
  out.push('');
  if (missing.length) {
    out.push('| Method | Path | Notes |');
    out.push('|---|---|---|');
    for (const r of missing) {
      out.push(`| ${cell(r.method)} | \`${cell(r.path)}\` | ${cell(r.notes)} |`);
    }
  } else {
    out.push('Nothing: every reference route marked for porting has a registration here.');
  }
  out.push('');
  return out.join('\n');
}

function selfTest() {
  const samples = [
    {
      name: 'one-line route',
      src: 'Router::new().route("/one", get(h1));',
      expect: [{ method: 'GET', path: '/one', handler: 'h1' }],
    },
    {
      name: 'multi-line chain with two methods',
      src: `Router::new().route(
            "/two",
            get(h2)
                .post(h3),
        );`,
      expect: [
        { method: 'GET', path: '/two', handler: 'h2' },
        { method: 'POST', path: '/two', handler: 'h3' },
      ],
    },
    {
      name: 'nested router',
      src: 'Router::new().nest("/api", Router::new().route("/three", axum::routing::get(h4)));',
      expect: [{ method: 'GET', path: '/api/three', handler: 'h4' }],
    },
  ];
  let failed = false;
  for (const sample of samples) {
    const got = parseSource('sample.rs', sample.src).map(r => ({
      method: r.method,
      path: r.path,
      handler: r.handler,
    }));
    const want = sample.expect;
    const same =
      got.length === want.length &&
      got.every((g, i) => g.method === want[i].method && g.path === want[i].path && g.handler === want[i].handler);
    if (!same) {
      failed = true;
      console.error(`self-test FAIL: ${sample.name}`);
      console.error(`  expected ${JSON.stringify(want)}`);
      console.error(`  got      ${JSON.stringify(got)}`);
    } else {
      console.log(`self-test ok: ${sample.name}`);
    }
  }
  if (failed) process.exit(1);
  console.log('self-test: all 3 samples parsed as expected');
}

function main() {
  if (process.argv.includes('--self-test')) {
    selfTest();
    return;
  }
  const rustRoutes = collectRustRoutes();
  const missing = missingRoutes(rustRoutes);
  const content = render(rustRoutes, missing);

  if (process.argv.includes('--check')) {
    if (!fs.existsSync(OUT_FILE)) {
      console.error(`${rel(OUT_FILE)} is missing; run node scripts/routes-rust.mjs`);
      process.exit(1);
    }
    const actual = fs.readFileSync(OUT_FILE, 'utf8');
    if (actual !== content) {
      const want = content.split('\n');
      const have = actual.split('\n');
      const max = Math.max(want.length, have.length);
      for (let i = 0; i < max; i++) {
        if (want[i] !== have[i]) {
          console.error(`${rel(OUT_FILE)} is out of date; first difference at line ${i + 1}:`);
          console.error(`  on disk: ${have[i] ?? '<end of file>'}`);
          console.error(`  expected: ${want[i] ?? '<end of file>'}`);
          break;
        }
      }
      console.error('run node scripts/routes-rust.mjs');
      process.exit(1);
    }
    console.log(`ok: ${rel(OUT_FILE)} is up to date`);
    return;
  }

  fs.writeFileSync(OUT_FILE, content, 'utf8');
  console.log(`wrote ${rel(OUT_FILE)} (${rustRoutes.length} registrations, ${missing.length} reference routes not found)`);
}

try {
  main();
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exit(1);
}
