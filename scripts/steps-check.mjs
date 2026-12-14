#!/usr/bin/env node
// Checks human/steps.json, the list behind Nova's steps portal (human/index.html).
//
// 1. The schema, human/steps.schema.json, read by the small validator below (the subset of JSON
//    Schema that file uses; anything else in it is refused, so the two can't drift apart quietly).
// 2. The rules a schema can't say: ids are unique; waits_on names a real step and makes no loop;
//    done has done_on and open hasn't; no secret-looking text; links are https with nothing in the
//    query that looks like a token.
//
// No dependencies. `node scripts/steps-check.mjs [steps.json]`, or `just steps-check`.
// Exit 0 and "steps: N ok" when it passes; otherwise one line per problem and exit 1.

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const file = process.argv[2] ?? join(root, "human/steps.json");
const schema = JSON.parse(readFileSync(join(root, "human/steps.schema.json"), "utf8"));

const problems = [];
const fail = (where, what) => problems.push(`${where}: ${what}`);

let doc;
try {
  doc = JSON.parse(readFileSync(file, "utf8"));
} catch (e) {
  console.error(`steps: can't read ${file}: ${e.message}`);
  process.exit(1);
}

// ---- 1. schema ---------------------------------------------------------------------------
const KNOWN = new Set([
  "$schema", "$id", "title", "description", "$defs", "$ref", "type", "properties", "required",
  "additionalProperties", "items", "enum", "const", "pattern", "minLength", "maxLength",
  "minItems", "maxItems", "uniqueItems",
]);

function resolve(node) {
  if (!node.$ref) return node;
  const m = /^#\/\$defs\/(.+)$/.exec(node.$ref);
  if (!m || !schema.$defs[m[1]]) throw new Error(`schema: unknown $ref ${node.$ref}`);
  return resolve(schema.$defs[m[1]]);
}

function typeOf(v) {
  if (Array.isArray(v)) return "array";
  if (v === null) return "null";
  return typeof v;
}

function check(value, node, path) {
  node = resolve(node);
  for (const k of Object.keys(node)) {
    if (!KNOWN.has(k)) throw new Error(`schema: keyword ${k} isn't supported by steps-check.mjs`);
  }
  if ("const" in node && value !== node.const) return fail(path, `must be ${JSON.stringify(node.const)}`);
  if (node.enum && !node.enum.includes(value)) return fail(path, `must be one of ${node.enum.join(", ")}`);
  if (node.type && typeOf(value) !== node.type) return fail(path, `must be ${node.type}`);
  const t = typeOf(value);
  if (t === "string") {
    const len = [...value].length;
    if (node.minLength != null && len < node.minLength) fail(path, `shorter than ${node.minLength}`);
    if (node.maxLength != null && len > node.maxLength) fail(path, `longer than ${node.maxLength}`);
    if (node.pattern && !new RegExp(node.pattern, "u").test(value)) fail(path, `doesn't match ${node.pattern}`);
  } else if (t === "array") {
    if (node.minItems != null && value.length < node.minItems) fail(path, `needs at least ${node.minItems}`);
    if (node.maxItems != null && value.length > node.maxItems) fail(path, `more than ${node.maxItems}`);
    if (node.uniqueItems && new Set(value.map((v) => JSON.stringify(v))).size !== value.length) fail(path, "has duplicates");
    if (node.items) value.forEach((v, i) => check(v, node.items, `${path}[${i}]`));
  } else if (t === "object") {
    for (const r of node.required ?? []) if (!(r in value)) fail(path, `missing ${r}`);
    const props = node.properties ?? {};
    for (const [k, v] of Object.entries(value)) {
      if (props[k]) check(v, props[k], `${path}.${k}`);
      else if (node.additionalProperties === false) fail(path, `unknown field ${k}`);
    }
  }
}

check(doc, schema, "steps.json");

// ---- 2. the rules a schema can't say ------------------------------------------------------
const steps = Array.isArray(doc?.steps) ? doc.steps : [];
const byId = new Map();
for (const s of steps) {
  if (typeof s?.id !== "string") continue;
  if (byId.has(s.id)) fail(s.id, "id used twice");
  byId.set(s.id, s);
}

const SECRETS = [
  [/-----BEGIN [A-Z ]*(PRIVATE|SECRET)/, "a private key block"],
  [/\bgh[pousr]_[A-Za-z0-9]{20,}/, "a GitHub token"],
  [/\bgithub_pat_[A-Za-z0-9_]{20,}/, "a GitHub token"],
  [/\bsk-[A-Za-z0-9_-]{20,}/, "an API key"],
  [/\bxox[abpr]-[A-Za-z0-9-]{10,}/, "a Slack token"],
  [/\bAKIA[0-9A-Z]{16}\b/, "an AWS key"],
  [/\b(password|passwd|secret|token|api[_-]?key)\s*[=:]\s*\S{6,}/i, "a secret assigned inline"],
];
const QUERY_SECRET = /^(token|access_token|key|api_key|secret|code|sig|signature|auth|session|password)$/i;

function walkStrings(v, path, fn) {
  if (typeof v === "string") fn(v, path);
  else if (Array.isArray(v)) v.forEach((x, i) => walkStrings(x, `${path}[${i}]`, fn));
  else if (v && typeof v === "object") for (const [k, x] of Object.entries(v)) walkStrings(x, `${path}.${k}`, fn);
}

for (const s of steps) {
  if (!s || typeof s !== "object") continue;
  const id = s.id ?? "(no id)";

  walkStrings(s, id, (text, path) => {
    for (const [re, what] of SECRETS) if (re.test(text)) fail(path, `looks like ${what}; steps never hold secrets`);
  });

  for (const [i, h] of (s.how ?? []).entries()) {
    if (typeof h?.link !== "string") continue;
    let u;
    try {
      u = new URL(h.link);
    } catch {
      fail(`${id}.how[${i}].link`, "isn't a URL");
      continue;
    }
    if (u.protocol !== "https:") fail(`${id}.how[${i}].link`, "must be https");
    if (u.username || u.password) fail(`${id}.how[${i}].link`, "carries a user name or password");
    for (const k of u.searchParams.keys()) if (QUERY_SECRET.test(k)) fail(`${id}.how[${i}].link`, `query has ${k}=, which looks like a credential`);
  }

  if (s.status === "done" && !s.done_on) fail(id, "done needs done_on");
  if (s.status !== "done" && s.done_on) fail(id, "done_on is only for done steps");
  if (s.due && s.added_on && s.due < s.added_on) fail(id, "due is before added_on");

  for (const w of s.waits_on ?? []) {
    if (w === s.id) fail(id, "waits on itself");
    else if (!byId.has(w)) fail(id, `waits_on ${w}, which isn't a step`);
  }
  if (s.source && !s.source.repo && s.source.path.startsWith("/")) {
    // A laptop path is fine (~/DevOps/...), an absolute one probably names someone's home.
    fail(`${id}.source.path`, "write laptop paths from ~, not /");
  }
}

// waits_on must make no loop (depth-first, three colours).
const colour = new Map();
function visit(id, trail) {
  if (colour.get(id) === 2) return;
  if (colour.get(id) === 1) return fail(id, `waits in a loop: ${[...trail, id].join(" → ")}`);
  colour.set(id, 1);
  for (const w of byId.get(id)?.waits_on ?? []) if (byId.has(w)) visit(w, [...trail, id]);
  colour.set(id, 2);
}
for (const id of byId.keys()) visit(id, []);

if (problems.length) {
  for (const p of problems) console.error(`steps: ${p}`);
  console.error(`steps: ${problems.length} problem(s) in ${file}`);
  process.exit(1);
}
const open = steps.filter((s) => s.status === "open").length;
console.log(`steps: ${steps.length} ok (${open} open)`);
