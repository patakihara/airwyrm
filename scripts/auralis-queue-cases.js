#!/usr/bin/env node
/**
 * Keeps this repo's copy of what Auralis's server does with its play queue: the cases a player must get right,
 * which the tests of src-tauri/src/auralis/rules.rs run.
 *
 *   node scripts/auralis-queue-cases.js [folder]           copies them from an Auralis checkout, by default ../auralis-src
 *   node scripts/auralis-queue-cases.js --check [folder]   fails when the copy is older than that checkout
 *
 * Without a checkout there is nothing to compare with, and `--check` says so and passes.
 *
 * The copy leaves out what a player cannot get right alone, and writes what comes up more than once in `shared`: a
 * string "#12" stands for its thirteenth entry, which may name earlier ones.
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const COPY = join(root, 'src-tauri/src/auralis/fixtures/queue-cases.json');
const CASES = 'schema/cases/queue.json';

const args = process.argv.slice(2);
const checks = args.includes('--check');
const folder = resolve(args.find((arg) => !arg.startsWith('--')) ?? join(root, '../auralis-src'));
const source = join(folder, CASES);

if (!existsSync(source)) {
  console.log(`There is no ${CASES} in ${folder}, so nothing says whether the copy is stale.`);
  process.exit(checks ? 0 : 1);
}
const text = readFileSync(source, 'utf8');
const sha256 = createHash('sha256').update(text).digest('hex');

if (checks) {
  const copied = JSON.parse(readFileSync(COPY, 'utf8')).source;
  if (copied.sha256 === sha256) {
    console.log(`The copy is of ${copied.commit}, and nothing has changed since.`);
    process.exit(0);
  }
  console.error(`The copy is of ${copied.commit}, and ${CASES} has changed. Run this without --check, then the tests.`);
  process.exit(1);
}

const git = (...what) => execFileSync('git', ['-C', folder, ...what], { encoding: 'utf8' }).trim();
if (git('status', '--porcelain', '--', CASES) !== '') {
  console.error(`${CASES} has changes that are not committed, so no commit would say what this is a copy of.`);
  process.exit(1);
}

const all = JSON.parse(text);
const cases = all.cases.filter((one) => one.player).map(({ player: _player, ...one }) => one);
const begin = new Set(cases.map((one) => one.start));
const starts = Object.fromEntries(Object.entries(all.starts).filter(([name]) => begin.has(name)));

/** Calls `see` with the text of each object and list within `value`, the innermost first. */
function each(value, see) {
  if (value === null || typeof value !== 'object') return value;
  const entries = Object.entries(value).map(([name, one]) => [name, each(one, see)]);
  const whole = Array.isArray(value) ? entries.map(([, one]) => one) : Object.fromEntries(entries);
  return see(JSON.stringify(whole), whole);
}

const times = new Map();
each({ starts, cases }, (written, whole) => {
  times.set(written, (times.get(written) ?? 0) + 1);
  return whole;
});
const shared = [];
const names = new Map();
const plain = new Map();
/** `value` with what comes up again in it by its name. */
const named = (value) =>
  each(value, (written, whole) => {
    // What it was called by before anything in it had a name.
    const before = JSON.stringify(plainOf(whole));
    if (written.length < 12 || (times.get(before) ?? 0) < 2) return whole;
    if (!names.has(before)) {
      names.set(before, `#${shared.length}`);
      plain.set(`#${shared.length}`, JSON.parse(before));
      shared.push(whole);
    }
    return names.get(before);
  });
const plainOf = (value) => {
  if (typeof value === 'string') return plain.get(value) ?? value;
  if (value === null || typeof value !== 'object') return value;
  if (Array.isArray(value)) return value.map(plainOf);
  return Object.fromEntries(Object.entries(value).map(([name, one]) => [name, plainOf(one)]));
};

const lines = (list) => list.map((one) => `    ${JSON.stringify(one)}`).join(',\n');
const allStarts = Object.entries(starts).map(([name, start]) => {
  // Every start keeps its own name, so that a case can be read.
  const whole = Object.fromEntries(Object.entries(start).map(([field, value]) => [field, named(value)]));
  return `    ${JSON.stringify(name)}: ${JSON.stringify(whole)}`;
});
const allCases = lines(
  cases.map((one) => Object.fromEntries(Object.entries(one).map(([field, value]) => [field, named(value)]))),
);
const commit = git('log', '-1', '--format=%H', '--', CASES);
const written = `{
  "source": ${JSON.stringify({ repo: 'github.com/patakihara/curly-spoon', file: CASES, commit, sha256 })},
  "shared": [
${lines(shared)}
  ],
  "things": [
${lines(all.things)}
  ],
  "starts": {
${allStarts.join(',\n')}
  },
  "cases": [
${allCases}
  ]
}
`;

/** `value` with every name in it as what it stands for, for the check that nothing got lost. */
const back = JSON.parse(written);
const meant = (value) => {
  if (typeof value === 'string' && /^#\d+$/.test(value)) return meant(back.shared[Number(value.slice(1))]);
  if (value === null || typeof value !== 'object') return value;
  if (Array.isArray(value)) return value.map(meant);
  return Object.fromEntries(Object.entries(value).map(([name, one]) => [name, meant(one)]));
};
if (JSON.stringify(meant({ starts: back.starts, cases: back.cases })) !== JSON.stringify({ starts, cases })) {
  throw new Error('the copy does not say what the cases do');
}
writeFileSync(COPY, written);
console.log(`Copied ${cases.length} cases from ${commit}: ${Math.round(written.length / 1024)} KB of ${Math.round(text.length / 1024)}.`);
