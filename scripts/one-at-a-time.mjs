/**
 * One test run or type check at a time on this computer, across every checkout and session. Each
 * takes the same lock file, so a second one waits for the first instead of slowing both down.
 *
 * The lock is the kernel's (flock), held by a small child that lives as long as its input pipe
 * from this process. However this process ends, the pipe closes, the child exits and the lock is
 * free, so a crash leaves nothing to clean up. GitHub's machines (CI set) take no lock, and a
 * computer without flock runs unlocked.
 *
 * - vitest: vite.config.js names this file as `globalSetup`, so every way of starting vitest waits.
 * - Anything else: node scripts/one-at-a-time.mjs <command> [args…]
 */
import { spawn } from 'node:child_process';
import { mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { constants, homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { clearInterval, clearTimeout, setInterval, setTimeout } from 'node:timers';
import { fileURLToPath } from 'node:url';

/** Shared with Auralis's copy of this file; both must name the same path. */
const lockFile = () =>
  process.env.ONE_AT_A_TIME_LOCK ?? join(homedir(), '.cache', 'one-at-a-time.lock');

/** Set for everything a holder starts, so a check inside a check does not wait for itself. */
const HELD = 'ONE_AT_A_TIME_HELD';

const holder = (file) => {
  try {
    return readFileSync(file, 'utf8').trim();
  } catch {
    return '';
  }
};

/** Waits for the lock; resolves to a function that gives it back. */
export async function takeTurn(what, say = (line) => console.error(line)) {
  if (process.env.CI || process.env[HELD]) return () => {};
  const file = lockFile();
  mkdirSync(dirname(file), { recursive: true });
  const keeper = spawn('flock', [file, 'sh', '-c', 'echo held; exec cat >/dev/null'], {
    stdio: ['pipe', 'pipe', 'inherit'],
  });
  const waiting = () =>
    say(
      `one-at-a-time: waiting for ${holder(file) || 'another check'}. One test run or type check ` +
        'goes at a time on this computer; this one starts by itself.',
    );
  const first = setTimeout(waiting, 1000);
  const again = setInterval(waiting, 60_000);
  const held = await new Promise((resolve) => {
    keeper.stdout.once('data', () => resolve(true));
    keeper.once('error', () => resolve(false));
    keeper.once('exit', () => resolve(false));
  });
  clearTimeout(first);
  clearInterval(again);
  if (!held) {
    say('one-at-a-time: flock is not available, so this runs without waiting.');
    return () => {};
  }
  writeFileSync(file, `${what} in ${process.cwd()} (process ${process.pid})\n`);
  process.env[HELD] = '1';
  return () =>
    new Promise((resolve) => {
      delete process.env[HELD];
      keeper.once('exit', resolve);
      keeper.stdin.end();
    });
}

/** vitest's global setup: takes the turn before any test starts, gives it back after the last. */
export default () => takeTurn('a test run');

async function main([command, ...args]) {
  if (!command) {
    console.error('usage: node scripts/one-at-a-time.mjs <command> [args…]');
    return 64;
  }
  const done = await takeTurn(command === 'pnpm' ? `pnpm ${args.at(-1)}` : command);
  const child = spawn(command, args, { stdio: 'inherit' });
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP'])
    process.on(signal, () => child.kill(signal));
  const code = await new Promise((resolve) => {
    child.once('error', (e) => {
      console.error(`one-at-a-time: ${e.message}`);
      resolve(127);
    });
    child.once('exit', (status, signal) => resolve(status ?? 128 + constants.signals[signal]));
  });
  await done();
  return code;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url))
  process.exitCode = await main(process.argv.slice(2));
