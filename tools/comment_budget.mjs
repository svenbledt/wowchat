// Longest run of consecutive comment lines per file. Ported from trojan_discordlogs
// (tools/comment_budget.mjs) for a Rust tree: `//`, `///`, `//!` lines and `/* */` blocks.
import { readFileSync } from 'node:fs';
import { execSync } from 'node:child_process';

export const LIMIT = 2;

export const GLOBS = ['src/**/*.rs', 'tests/**/*.rs', 'tools/**/*.rs', 'tools/**/*.mjs'];

export const EXCLUDE = /(^|\/)(target|node_modules)\//;

// A run starting at line 1 is a file header and exempt; everything else is prose
// that must justify its length. A `/* */` block counts for every line it spans.
export function longestRun(text) {
  const lines = text.split(/\r?\n/);
  let run = 0, start = 0, max = 0, at = 0, open = false;
  const isComment = (l) => {
    if (open) { open = !/\*\//.test(l); return true; }
    if (/^\s*\/\*/.test(l)) { open = !/\*\//.test(l.slice(l.indexOf('/*') + 2)); return true; }
    return /^\s*\/\//.test(l);
  };
  for (let i = 0; i <= lines.length; i++) {
    if (i < lines.length && isComment(lines[i])) {
      if (run === 0) start = i + 1;
      run++;
    } else {
      if (run > max && start > 1) { max = run; at = start; }
      run = 0;
    }
  }
  return { max, at };
}

export function trackedFiles(cwd = process.cwd()) {
  const args = GLOBS.map((g) => `"${g}"`).join(' ');
  return execSync(`git ls-files --cached --others --exclude-standard ${args}`, { cwd, encoding: 'utf8' })
    .split(/\r?\n/).filter(Boolean)
    .filter((f) => !EXCLUDE.test(f));
}

export function scan(files, cwd = process.cwd()) {
  const out = {};
  for (const f of files) {
    let text;
    try { text = readFileSync(`${cwd}/${f}`, 'utf8'); } catch { continue; }
    const { max, at } = longestRun(text);
    if (max > LIMIT) out[f] = { max, at };
  }
  return out;
}

// Run directly to sweep the whole tree.
if (process.argv[1]?.endsWith('comment_budget.mjs')) {
  const found = scan(trackedFiles());
  const files = Object.entries(found);
  for (const [f, r] of files) console.error(`${f}:${r.at} has a ${r.max}-line comment run`);
  if (files.length) {
    console.error(`\n${files.length} file(s) over budget (limit ${LIMIT}).`);
    process.exit(1);
  }
  console.log('comment budget: clean');
}
