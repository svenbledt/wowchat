#!/usr/bin/env node
// PostToolUse(Edit|Write) gate: blocks a file whose longest comment run exceeds
// the budget. Ported from trojan_discordlogs (tools/comment_budget_hook.mjs).
import { readFileSync } from 'node:fs';
import { relative, resolve, sep } from 'node:path';
import { LIMIT, longestRun, EXCLUDE } from './comment_budget.mjs';

const repoRoot = resolve(import.meta.dirname, '..');

function readStdin() {
  try { return readFileSync(0, 'utf8'); } catch { return ''; }
}

let payload;
try { payload = JSON.parse(readStdin()); } catch { process.exit(0); }

const abs = payload?.tool_response?.filePath || payload?.tool_input?.file_path;
if (!abs) process.exit(0);

const rel = relative(repoRoot, resolve(abs)).split(sep).join('/');
// Outside the repo, or a type the convention does not cover.
if (rel.startsWith('..') || !/\.(rs|mjs)$/.test(rel)) process.exit(0);
if (EXCLUDE.test(rel)) process.exit(0);

let text;
try { text = readFileSync(abs, 'utf8'); } catch { process.exit(0); }

const { max, at } = longestRun(text);
if (max <= LIMIT) process.exit(0);

process.stdout.write(
  JSON.stringify({
    decision: 'block',
    reason:
      `${rel}:${at} has a ${max}-line comment run (limit ${LIMIT}). State only the ` +
      `non-obvious "why" in at most ${LIMIT} lines. Longer reasoning belongs in a dated ` +
      `docs/ page with a one-line pointer to it.`,
  }),
);
