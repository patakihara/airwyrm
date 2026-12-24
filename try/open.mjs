import { execFileSync as x } from 'child_process';
import fs from 'fs';
const ID = 'io.github.patakihara.player';
const adb = (...a) => x('adb', a, { encoding: 'utf8', maxBuffer: 1 << 28 });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = (n) => fs.writeFileSync(`try/${n}.png`, x('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 28 }));
const log = (...a) => { console.log(...a); fs.appendFileSync('try/out.txt', a.join(' ') + '\n'); };
const open = async () => { adb('shell', 'monkey', '-p', ID, '-c', 'android.intent.category.LAUNCHER', '1'); await wait(20000); };
const version = () => adb('shell', `dumpsys package ${ID} | grep -m1 versionName`).trim();
try {
  log('before', adb('install', '-g', 'try/old.apk').trim()); await open(); log(version()); shot('1-before');
  adb('shell', 'am', 'force-stop', ID); adb('logcat', '-c');
  log('updated over it', adb('install', '-r', '-g', 'try/new.apk').trim()); await open(); log(version(), 'pid', adb('shell', 'pidof', ID).trim()); shot('2-home');
  for (const [i, name] of ['library', 'discover', 'plugins'].entries()) { adb('shell', 'input', 'tap', String(120 + 80 * i), '605'); await wait(4000); shot(`${i + 3}-${name}`); }
  adb('shell', 'input', 'tap', '40', '605'); await wait(5000); shot('5b-home-again');
  for (const n of [1, 2, 3]) { adb('shell', 'am', 'force-stop', ID); await open(); shot('5c-cold-start-' + n); }
  adb('shell', 'input', 'keyevent', 'KEYCODE_HOME'); await wait(1500); adb('shell', 'input', 'swipe', '160', '500', '160', '100'); await wait(3000); shot('6-apps');
  log('still runs', adb('shell', 'pidof', ID).trim());
} catch (e) { log('FAILED', e.stack); process.exitCode = 1; }
fs.writeFileSync('try/logcat.txt', adb('logcat', '-d'));
log('crashes', (fs.readFileSync('try/logcat.txt', 'utf8').match(/FATAL EXCEPTION|panicked|Fatal signal|UnsatisfiedLink/g) ?? []).length);
