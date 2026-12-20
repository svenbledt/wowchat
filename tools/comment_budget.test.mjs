import { test } from 'node:test';
import assert from 'node:assert/strict';
import { longestRun, EXCLUDE } from './comment_budget.mjs';

test('three comment lines after line 1 exceed the budget', () => {
  assert.deepEqual(longestRun('fn a() {}\n// x\n/// y\n//! z\nfn b() {}\n'), { max: 3, at: 2 });
});

test('file header at line 1 is exempt', () => {
  assert.equal(longestRun('//! a\n//! b\n//! c\nfn a() {}\n').max, 0);
});

test('a block comment counts every line it spans', () => {
  assert.equal(longestRun('fn a() {}\n/* a\n b\n c */\n').max, 3);
});

test('two comment lines stay within the budget', () => {
  assert.equal(longestRun('fn a() {}\n// x\n// y\nfn b() {}\n').max, 2);
});

test('build output is excluded', () => {
  assert.ok(EXCLUDE.test('target/debug/build/x.rs'));
  assert.ok(!EXCLUDE.test('src/game/codec.rs'));
});
