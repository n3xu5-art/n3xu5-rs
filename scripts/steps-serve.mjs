#!/usr/bin/env node
// Serves human/ (Nova's steps portal) on 127.0.0.1 only, so the page reads the local
// human/steps.json, unpushed steps included. Nothing outside human/ is served.
// `just steps-serve`, then open the address it prints. PORT=... to change the port.

import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { dirname, join, normalize, sep } from "node:path";
import { fileURLToPath } from "node:url";

const dir = join(dirname(fileURLToPath(import.meta.url)), "..", "human");
const port = Number(process.env.PORT || 8787);
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".json": "application/json; charset=utf-8" };
const CSP = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self' https://raw.githubusercontent.com; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

createServer(async (req, res) => {
  const path = decodeURIComponent(new URL(req.url, "http://localhost").pathname);
  const rel = normalize(path === "/" ? "/index.html" : path).replace(/^([/\\])+/, "");
  const file = join(dir, rel);
  const ext = rel.slice(rel.lastIndexOf("."));
  if (req.method !== "GET" || !file.startsWith(dir + sep) || !TYPES[ext]) {
    res.writeHead(404).end();
    return;
  }
  try {
    const body = await readFile(file);
    res.writeHead(200, { "content-type": TYPES[ext], "cache-control": "no-store", "content-security-policy": CSP, "x-content-type-options": "nosniff" });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(port, "127.0.0.1", () => console.log(`Your steps: http://127.0.0.1:${port}/`));
