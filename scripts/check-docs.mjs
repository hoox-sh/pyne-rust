#!/usr/bin/env node
// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
/**
 * check-docs.mjs — repo-local, dependency-free checks for the pyne-rust docs.
 *
 * Contract:
 *   - every .mdx page starts with the dual-license header block
 *   - frontmatter after the header has title + description
 *   - the body has an H1 and a `## Abstract` section
 *   - code fences are balanced
 *   - no raw HTML outside the landing whitelist
 *   - every `/pyne-rust/docs/...` link resolves to an .mdx file
 *   - every docs.json nav page exists, and every page is in the nav
 *
 * Usage:
 *   node scripts/check-docs.mjs [--base /pyne-rust/docs] [docs]
 *
 * Exits 1 on any error. Warnings do not fail the run.
 */
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";

const args = process.argv.slice(2);
let base = "/pyne-rust/docs";
let root = "docs";
for (let i = 0; i < args.length; i++) {
  if (args[i] === "--base") {
    base = args[++i] ?? base;
    continue;
  }
  root = args[i];
}
base = base.replace(/\/+$/, "");
const ROOT = resolve(root);
const errors = [];
const warnings = [];
const fail = (file, msg) => errors.push(`${file}: ${msg}`);
const warn = (file, msg) => warnings.push(`${file}: ${msg}`);

if (!existsSync(ROOT)) {
  console.error(`docs root not found: ${ROOT}`);
  process.exit(2);
}

const HEADER_COPY =
  "# Copyright (c) 2026 HOOX · pyne-rust · hoox-sh (jango_blockchained)";
const HEADER_SPDX =
  "# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial";

const SAFE_TAGS = new Set([
  "a", "br", "hr", "img", "p", "div", "span", "code", "pre", "ul", "ol", "li",
  "table", "thead", "tbody", "tr", "th", "td", "blockquote", "strong", "em",
  "h1", "h2", "h3", "h4", "h5", "h6", "details", "summary", "kbd", "sup", "sub",
]);
const SAFE_JSX = new Set(["CardGroup", "Card", "Note", "sub", "sup"]);

function walk(dir) {
  const out = [];
  for (const name of readdirSync(dir)) {
    if (name === "node_modules" || name.startsWith(".")) continue;
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...walk(p));
    else if (name.endsWith(".mdx")) out.push(p);
  }
  return out;
}

/** Mirror of the landing sanitizer's leading-license strip. */
function stripLicense(raw) {
  let s = raw.replace(/^\uFEFF/, "");
  for (let i = 0; i < 8; i++) {
    const html = s.match(/^<!--[\s\S]*?-->[ \t]*\r?\n?/);
    if (html) {
      s = s.slice(html[0].length).replace(/^\s*\r?\n/, "");
      continue;
    }
    const hash = s.match(/^(?:(?:#[^\n]*\r?\n)|\r?\n)+(?=---\r?\n)/);
    if (hash) {
      s = s.slice(hash[0].length);
      continue;
    }
    break;
  }
  return s;
}

/** Remove fenced blocks, preserving line count for diagnostics. */
function stripFences(body) {
  const lines = body.split(/\r?\n/);
  const out = [];
  let open = null;
  for (const line of lines) {
    const m = line.match(/^\s*(`{3,}|~{3,})/);
    if (m) {
      const marker = m[1][0];
      const len = m[1].length;
      if (!open) {
        open = { marker, len };
        out.push("");
        continue;
      }
      if (marker === open.marker && len >= open.len) {
        open = null;
        out.push("");
        continue;
      }
    }
    if (!open) out.push(line);
  }
  return out.join("\n");
}

function fenceProblem(body) {
  const lines = body.split(/\r?\n/);
  let open = null;
  for (let i = 0; i < lines.length; i++) {
    const m = lines[i].match(/^\s*(`{3,}|~{3,})/);
    if (!m) continue;
    const marker = m[1][0];
    const len = m[1].length;
    if (!open) open = { marker, len, line: i + 1 };
    else if (marker === open.marker && len >= open.len) open = null;
  }
  return open ? `unclosed code fence opened at line ${open.line}` : null;
}

const files = walk(ROOT).sort();
if (files.length === 0) errors.push(`${root}: no .mdx files found`);

const rel = (f) => relative(ROOT, f).split(sep).join("/");
const fileToPage = files.map((f) => rel(f).replace(/\.mdx$/, ""));

for (const file of files) {
  const name = rel(file);
  const raw = readFileSync(file, "utf8");
  if (raw.trim().length === 0) {
    fail(name, "empty file");
    continue;
  }

  // --- license header (before frontmatter) ---
  const firstFm = raw.search(/\r?\n---\r?\n/);
  const header = firstFm === -1 ? raw : raw.slice(0, firstFm);
  if (!header.includes(HEADER_COPY)) {
    fail(name, `missing copyright line: ${HEADER_COPY}`);
  }
  if (!header.includes(HEADER_SPDX)) {
    fail(name, `missing SPDX line: ${HEADER_SPDX}`);
  }

  // --- frontmatter (after the license strip) ---
  const stripped = stripLicense(raw);
  const fm = stripped.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?/);
  let body = stripped;
  if (!fm) {
    fail(name, "no frontmatter block (--- ... ---) after the license header");
  } else {
    body = stripped.slice(fm[0].length);
    const front = fm[1];
    const title = front.match(/^title:\s*(.+)$/m);
    const description = front.match(/^description:\s*(.+)$/m);
    if (!title || !title[1].trim()) fail(name, "frontmatter missing title:");
    if (!description || !description[1].trim()) {
      fail(name, "frontmatter missing description:");
    }
  }

  // --- body shape ---
  if (!/^# .+/m.test(body)) fail(name, "body missing an H1");
  if (!/^## Abstract\s*$/m.test(body)) fail(name, "body missing `## Abstract`");

  // --- fences ---
  const fence = fenceProblem(body);
  if (fence) fail(name, fence);

  // --- raw HTML outside fences and inline code ---
  const prose = stripFences(body).replace(/`[^`\n]*`/g, "");
  for (const m of prose.matchAll(/<([A-Za-z][\w-]*)/g)) {
    const tag = m[1];
    if (!SAFE_TAGS.has(tag) && !SAFE_JSX.has(tag)) {
      fail(
        name,
        `raw tag <${tag}> outside code (escape it or use a whitelisted element)`,
      );
    }
  }
  if (/<\/?(script|style|iframe)\b/i.test(prose)) {
    fail(name, "raw <script>/<style>/<iframe> outside code");
  }
  if (/<https?:\/\//.test(prose)) {
    fail(name, "<https://…> autolink — use [text](url)");
  }

  // --- internal links ---
  const linkText = stripFences(body);
  for (const m of linkText.matchAll(
    /(?:href=["']|\]\()\s*(\/pyne-rust\/docs(?:\/[A-Za-z0-9._/-]*)?)/g,
  )) {
    const url = m[1].split("#")[0].split("?")[0].replace(/\/+$/, "");
    if (url !== base && !url.startsWith(base + "/")) continue;
    let relPath = url.slice(base.length).replace(/^\/+/, "");
    if (relPath === "") relPath = "index";
    const candidates = [
      join(ROOT, relPath + ".mdx"),
      join(ROOT, relPath, "index.mdx"),
    ];
    if (!candidates.some((p) => existsSync(p))) {
      fail(name, `broken internal link ${m[1]}`);
    }
  }
}

// --- docs.json: shape, nav integrity, and page coverage ---
const jsonPath = join(ROOT, "docs.json");
const navPages = [];
if (!existsSync(jsonPath)) {
  fail("docs.json", "missing — the sidebar and landing sync need it");
} else {
  let cfg;
  try {
    cfg = JSON.parse(readFileSync(jsonPath, "utf8"));
  } catch (e) {
    fail("docs.json", `invalid JSON — ${e.message}`);
  }
  if (cfg) {
    if (cfg.name !== "pyne-rust") fail("docs.json", "name must be pyne-rust");
    if (cfg.colors?.primary !== "#A3E635") {
      fail("docs.json", "colors.primary must be #A3E635");
    }
    if (cfg.seo?.metatags?.canonical !== "https://hoox.sh/pyne-rust/docs") {
      fail("docs.json", "canonical must be https://hoox.sh/pyne-rust/docs");
    }
    if (cfg.navbar?.primary?.href !== "https://github.com/hoox-sh/pyne-rust") {
      fail("docs.json", "navbar GitHub href is wrong");
    }

    const collect = (node) => {
      if (Array.isArray(node)) {
        node.forEach(collect);
        return;
      }
      if (!node || typeof node !== "object") return;
      if (Array.isArray(node.pages)) {
        for (const p of node.pages) {
          if (typeof p === "string") navPages.push(p);
          else collect(p);
        }
      }
      for (const key of ["tabs", "groups"]) {
        if (Array.isArray(node[key])) collect(node[key]);
      }
    };
    collect(cfg.navigation?.tabs ?? []);

    for (const p of navPages) {
      const candidates = [
        join(ROOT, p + ".mdx"),
        join(ROOT, p, "index.mdx"),
      ];
      if (!candidates.some((x) => existsSync(x))) {
        fail("docs.json", `nav page "${p}" has no file`);
      }
    }

    const dupes = navPages.filter((p, i) => navPages.indexOf(p) !== i);
    if (dupes.length) {
      fail("docs.json", `duplicate nav entries: ${[...new Set(dupes)].join(", ")}`);
    }

    const navSet = new Set(navPages);
    for (const p of fileToPage) {
      if (p === "index") {
        if (!navSet.has("index")) fail("docs.json", "hub index is not in nav");
        continue;
      }
      if (!navSet.has(p) && !navSet.has(p.replace(/\/index$/, ""))) {
        fail("docs.json", `${p}.mdx is not in the nav`);
      }
    }
  }
}

for (const f of ["llm.txt", "llms.txt"]) {
  if (!existsSync(join(ROOT, f))) warn(f, "missing LLM entry point");
}

for (const w of warnings) console.log("warn ", w);
for (const e of errors) console.log("error", e);
console.log(
  `\n${files.length} pages checked — ${errors.length} error(s), ${warnings.length} warning(s)`,
);
process.exit(errors.length ? 1 : 0);
