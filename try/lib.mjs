/** Drives the app on the emulator: its page over the webview's debug port, its buttons over adb, and the test server beside it. */
import { execFileSync as x, spawn } from 'child_process';
import { DatabaseSync } from 'node:sqlite';
import fs from 'fs';

export const ID = 'io.github.patakihara.player';
export const PART = process.argv[2] ?? 'music';
export const HOST = 'http://127.0.0.1:8787';
export const adb = (...a) => x('adb', a, { encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'pipe'] });
export const wait = (ms) => new Promise((r) => setTimeout(r, ms));
export const log = (...a) => { const line = a.map((v) => (typeof v === 'string' ? v : JSON.stringify(v))).join(' '); console.log(line); fs.appendFileSync('try/out.txt', line + '\n'); };
let k = 0;
export const shot = (n) => { const name = `${PART}-${String(++k).padStart(2, '0')}-${n.replace(/[^a-z0-9.]+/gi, '-').slice(0, 60)}`; try { fs.writeFileSync(`try/${name}.png`, x('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 28 })); } catch (e) { log('no screenshot', e.message.slice(0, 80)); } };

// ── The page ──
let ws, n = 0;
const pending = new Map();
export let isPaused = false;
export const pageLog = [];
export async function attach() {
  for (let i = 0; i < 60; i++) {
    try {
      const pid = adb('shell', 'pidof', ID).trim();
      adb('forward', 'tcp:9222', `localabstract:webview_devtools_remote_${pid}`);
      const page = (await (await fetch('http://127.0.0.1:9222/json')).json()).find((p) => p.type === 'page');
      ws?.close();
      ws = new WebSocket(page.webSocketDebuggerUrl);
      await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
      isPaused = false;
      ws.onmessage = (m) => {
        const d = JSON.parse(m.data);
        if (d.id) return pending.get(d.id)?.(d);
        if (d.method === 'Debugger.paused') isPaused = true;
        if (d.method === 'Debugger.resumed') isPaused = false;
        if (d.method === 'Runtime.exceptionThrown') log('EXCEPTION', (d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text).slice(0, 300));
        if (d.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(d.params.type)) log(`console.${d.params.type}`, d.params.args.map((a) => a.value ?? a.description).join(' ').slice(0, 300));
      };
      await cdp('Runtime.enable');
      return;
    } catch { await wait(2000); }
  }
  throw new Error('no webview');
}
/** Lets go of the page, which the debugger keeps the screen on for. */
export const detach = () => ws?.close();
export async function cdp(method, params = {}, within = 60000) {
  const id = ++n;
  const got = new Promise((r) => pending.set(id, r));
  ws.send(JSON.stringify({ id, method, params }));
  return Promise.race([got, wait(within).then(() => ({ timeout: method }))]);
}
/** What `code` returns, run in the page. */
export async function js(code) {
  const d = await cdp('Runtime.evaluate', { expression: `(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const wait=ms=>new Promise(r=>setTimeout(r,ms));const seen=e=>e.offsetParent||getComputedStyle(e).position==='fixed';${code}})()`, awaitPromise: true, returnByValue: true });
  if (d.timeout) throw new Error('the page did not answer');
  const wrong = d.result?.exceptionDetails;
  if (wrong) throw new Error(wrong.exception?.description ?? wrong.text);
  return d.result?.result?.value;
}
export const text = async () => (await js(`return document.body.innerText.replace(/\\n+/g,' | ')`).catch((e) => e.message))?.slice(0, 900);
export async function pausePage() {
  await cdp('Debugger.enable');
  await cdp('Debugger.pause');
  for (let i = 0; i < 60 && !isPaused; i++) await wait(250);
  if (!isPaused) throw new Error('the page did not stop');
}
export async function resumePage() {
  await cdp('Debugger.resume');
  await cdp('Debugger.disable');
  isPaused = false;
  await wait(1500);
}

// ── The app ──
export const run = (cmd) => adb('shell', `run-as ${ID} sh -c '${cmd}'`);
export const start = async () => { adb('shell', 'monkey', '-p', ID, '-c', 'android.intent.category.LAUNCHER', '1'); await wait(9000); await attach(); await wait(5000); };
export const stop = () => adb('shell', 'am', 'force-stop', ID);
export const again = async () => { stop(); await wait(1000); await start(); await wait(6000); };
export const saved = () => JSON.parse(run('cat auralis.json'));
/** What waits to be told to the server. */
export const unsent = () => { try { if (!run('ls').includes('auralis-commands-')) return []; return Object.values(JSON.parse(run('cat auralis-commands-*.json'))).flat().filter((c) => c?.type || c?.command).map((c) => c.type ?? c.command?.type); } catch (e) { return ['unread: ' + e.message.slice(0, 60)]; } };
export const key = (name) => adb('shell', 'cmd', 'media_session', 'dispatch', name);
export const network = (on) => { adb('shell', 'cmd', 'connectivity', 'airplane-mode', on ? 'disable' : 'enable'); };
export const screen = (on) => { const is = /mWakefulness=Awake/.test(adb('shell', 'dumpsys', 'power')); if (is !== on) adb('shell', 'input', 'keyevent', '26'); if (on) adb('shell', 'wm', 'dismiss-keyguard'); };

/** What Android shows of what plays, its place as of now. */
export function phone() {
  const all = adb('shell', 'dumpsys media_session; echo UP $(cat /proc/uptime)');
  const mine = all.slice(all.indexOf('AudionMediaSession'));
  const m = /state=(\w+)\(\d+\), position=(-?\d+), buffered position=-?\d+, speed=([\d.]+), updated=(\d+)/.exec(mine);
  if (!m) return { state: 'NONE', at: -1, title: '' };
  const up = Number(/UP ([\d.]+)/.exec(all)[1]) * 1000;
  const at = (Number(m[2]) + (m[1] === 'PLAYING' ? (up - Number(m[4])) * Number(m[3]) : 0)) / 1000;
  return { state: m[1], at: Math.round(at * 10) / 10, title: /description=(.*)/.exec(mine)?.[1] ?? '' };
}

/** What Android shows every other second for so long. */
export async function watch(ms) {
  const seen = [];
  for (const from = Date.now(); Date.now() - from < ms; await wait(2000)) seen.push(phone());
  return seen;
}
let uid;
/** The locks by which the app, or the sound it has open, keeps the phone awake. */
export const held = () => {
  uid ??= /uid:(\d+)/.exec(adb('shell', 'pm', 'list', 'packages', '-U', ID))[1];
  return adb('shell', 'dumpsys', 'power').split('\n').filter((l) => /WAKE_LOCK\s/.test(l) && new RegExp(`\\b${uid}\\b`).test(l)).map((l) => l.trim());
};
/** The app's services that are in the foreground. */
export const inFront = () => adb('shell', 'dumpsys', 'activity', 'services', ID).split('* ServiceRecord').slice(1).filter((s) => /isForeground=true/.test(s)).map((s) => /\S+\/\S+/.exec(s)[0]);
/** Plays a track of the library as a car does, whether or not the app is open. */
export const car = (id) => log('car', adb('shell', 'am', 'start', '-S', '-n', 'test.car/.Car', '--es', 'id', `track:${id}`).trim());

// ── The server, asked from here, so that neither the page nor the emulator's network is needed ──
let token;
export async function api(method, path, body) {
  token ??= saved().token;
  const r = await fetch(HOST + path, { method, headers: { authorization: `Bearer ${token}`, ...(body && { 'content-type': 'application/json' }) }, body: body && JSON.stringify(body) });
  const t = await r.text();
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${t.slice(0, 200)}`);
  return t ? JSON.parse(t) : null;
}
export const session = () => api('GET', '/api/sessions/this');
export const nameOf = (e) => (e ? e.title + (e.chapter === undefined ? '' : ` #${e.chapter}`) : null);
/** The queues on the server, by title. */
export async function server() {
  const s = await session();
  const of = (q) => ({ now: nameOf(q.current), at: q.position && Math.round(q.position.ms / 100) / 10, user: q.user.map(nameOf), context: (q.context?.items ?? []).map(nameOf), line: q.line.map(nameOf), from: q.groups?.map((g) => g.from?.title ?? null) });
  return { active: s.active, style: s.style, shuffle: s.shuffle, repeat: s.repeat, music: of(s.queues.music), spoken: of(s.queues.spoken), upcoming: s.upcoming.map(nameOf) };
}
export const waiting = (q) => [...q.user, ...q.context, ...q.line];
const serverLog = () => fs.readFileSync('try/server.log', 'utf8');
export const refs = () => Object.fromEntries([...serverLog().matchAll(/^ {2}([a-z ]+): +((?:abs|jellyfin):\S+)$/gm)].map((m) => [m[1], m[2]]));
export const ref = (key) => { const [source, ...id] = key.split(':'); return { source, id: id.join(':') }; };
let db;
export const rows = (sql, ...a) => { db ??= new DatabaseSync(/database: (\S+)/.exec(serverLog())[1], { readOnly: true }); return db.prepare(sql).all(...a).map((r) => ({ ...r })); };
const calls = () => (fs.existsSync('try/calls.log') ? fs.readFileSync('try/calls.log', 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)) : []);
/** What the server told Audiobookshelf. */
export const listens = () => calls().filter((c) => c.to === 'abs');
/** Starts the server of the checkout `dir` in place of the one that runs, on what that kept. */
export const serve = (dir) => log('server', dir, x('try/serve.sh', [dir], { encoding: 'utf8' }));
const flag = (name, said) => (said === undefined ? fs.rmSync(`try/${name}`, { force: true }) : fs.writeFileSync(`try/${name}`, said));
/** Has files come at once as far as this second, and from there on only as fast as they play. */
export const slowly = (from) => flag('slow', from?.toString());
/** Has an episode's file end after ten minutes. */
export const shorter = (on) => flag('short', on ? '' : undefined);
/** All that was played, as the server keeps it: in its own history, for Home, and by what it told Jellyfin. */
export function counts() {
  return {
    history: rows('SELECT queue, upstream_id AS id, chapter, skipped, played_at AS at FROM play_history ORDER BY played_at, seq'),
    home: rows("SELECT track_id AS id, played_ms, skipped, planned, at FROM imported_plays WHERE source = 'airwyrm' ORDER BY at"),
    jellyfin: calls().filter((c) => c.to === 'jellyfin' && c.call === '/Sessions/Playing'),
    abs: listens(),
  };
}
/** What was added to those since `before`. */
export function since(before) {
  const now = counts();
  return Object.fromEntries(Object.keys(now).map((key) => [key, now[key].slice(before[key].length)]));
}

// ── What is found ──
const results = [];
export const result = (what, ok, detail = '') => { results.push([ok ? 'PASS' : 'FAIL', what]); log(ok ? 'PASS' : 'FAIL', what, detail); return ok; };
/** Waits until `is` finds what it looks for, and says so. It gives what it saw as its second. */
export async function until(what, is, within = 20000, quiet = false) {
  const from = Date.now();
  let last;
  for (;;) {
    try { last = await is(); } catch (e) { last = [false, e.message.slice(0, 300)]; }
    if (last[0] || Date.now() - from > within) break;
    await wait(400);
  }
  const took = `${((Date.now() - from) / 1000).toFixed(1)} s`;
  if (!quiet || !last[0]) result(what, !!last[0], [took, last[1]]);
  return !!last[0];
}
/** Android shows that `title` plays, its place moves on, and the server says that it is current. */
export async function plays(what, title, { queue = 'music', within = 30000, picture = true, onServer = true, shown = title } = {}) {
  const ok = await until(`${what}: ${shown} sounds`, () => { const p = phone(); return [p.state === 'PLAYING' && p.title.startsWith(shown) && p.at > 0.3, p]; }, within);
  // Android counts on from the press while the sound is fetched, and is set back once when it comes: hence a third look.
  if (ok) {
    const seen = [phone()];
    const moves = () => { const [a, b] = seen.slice(-2); return b.at > a.at || b.title !== a.title; };
    do { await wait(1500); seen.push(phone()); } while (!moves() && seen.length < 3);
    if (!moves()) result(`${what}: it moves on`, false, seen);
  }
  if (onServer) await until(`${what}: ${title} is the server's current`, async () => { const s = await server(); return [s.active === queue && s[queue].now?.startsWith(title), [s.active, s[queue].now, s[queue].at]]; }, 15000);
  if (picture) shot(what);
  return ok;
}
export const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
/** The page and the server have the same to come. */
export async function agree(what, within = 20000) {
  return until(`${what}: the phone's queue is the server's`, async () => {
    const [now, s] = [await snapshot(), await server()];
    const mine = now.following.filter((r) => !r.autoplay && r.queue === now.active && !r.again).map(nameOf);
    const its = waiting(s[now.active]);
    return [same(mine, its.slice(0, mine.length)) && its.length === mine.length + Object.values(now.frames[now.active].more).reduce((a, b) => a + b, 0) && nameOf(now.currents[now.active]) === s[now.active].now, { mine: mine.slice(0, 8), its: its.slice(0, 8), of: [mine.length, its.length] }];
  }, within);
}
export const snapshot = () => js(`return inv('auralis_queue_now')`);
export const attempt = async (what, fn) => { log(`\n── ${what}`); try { await fn(); } catch (e) { result(what, false, [e.message.slice(0, 400), await text()]); shot(`fail-${what}`); if (isPaused) await resumePage().catch(() => {}); try { screen(true); network(true); } catch {} } };
export const only = process.env.TRY_ONLY?.split(',').filter(Boolean) ?? [];
export const scene = (name, what, fn) => (only.length && !only.includes(name) ? undefined : attempt(what, fn));

let logcat;
export function begin() {
  adb('logcat', '-G', '16M');
  adb('logcat', '-c');
  logcat = spawn('adb', ['logcat', '-v', 'time'], { stdio: ['ignore', fs.openSync('try/logcat.txt', 'w'), 'ignore'] });
}
export function end() {
  const said = fs.readFileSync('try/logcat.txt', 'utf8').split('\n');
  const mine = said.filter((l) => /panicked at|FATAL EXCEPTION|Fatal signal|ForegroundServiceDidNotStart|ForegroundServiceStartNotAllowed|ANR in io\.github\.patakihara|Process: io\.github\.patakihara|JNI DETECTED ERROR/.test(l) && !/com\.google\.android|com\.android\./.test(l));
  result('no panic, no crash and no stopped notification service', mine.length === 0, mine.slice(0, 12));
  const errors = [...new Set(said.filter((l) => /ERROR.*AURALIS|\bE\/.*(Auralis|MediaNotification|Audion|RustStdout)/i.test(l)).map((l) => l.replace(/^\S+ \S+ /, '').slice(0, 220)))];
  log('errors said in the log', errors.length, errors.slice(0, 15));
  logcat?.kill();
  log('\nRESULTS\n' + results.map((r) => r.join('  ')).join('\n'));
  process.exit(results.some((r) => r[0] === 'FAIL') ? 1 : 0);
}

// ── What a person does ──
/** In the page: goes down the list, which draws only the rows near what is seen. */
const DOWN = `{const first=[...document.querySelectorAll('.track-row')].find(seen);let p=first?.parentElement;while(p&&!(p.scrollHeight>p.clientHeight+50&&/auto|scroll/.test(getComputedStyle(p).overflowY)))p=p.parentElement;if(first&&i>3)p?.scrollBy(0,500)}`;
export async function click(sel, has = '', { exact = false, after = 1200, nth = 0 } = {}) {
  const got = await js(`let e;for(let i=0;i<20&&!e;i++){e=[...document.querySelectorAll(${JSON.stringify(sel)})].filter(e=>seen(e)&&(${exact}?[e.textContent.trim(),e.getAttribute('aria-label')].includes(${JSON.stringify(has)}):(e.textContent+' '+(e.getAttribute('aria-label')??'')).includes(${JSON.stringify(has)})))[${nth}];if(!e){${sel.includes('.track-row')?DOWN:''}await wait(300)}}if(!e)return false;e.scrollIntoView({block:'center'});await wait(350);e.click();await wait(${after});return true`);
  if (!got) throw new Error(`not found: ${sel} ${has}`);
}
export const tab = (name) => click('nav.bottom-nav button', name);
export const sub = (name) => click('.lib-tab', name, { exact: true, after: 1800 });
export const closeAll = async () => { for (let i = 0; i < 4; i++) { const open = await js(`return !!document.querySelector('.fullscreen-player,.queue-panel,.context-menu,.mobile-menu-sheet')`); if (!open) return; adb('shell', 'input', 'keyevent', '4'); await wait(900); } };
/** The songs that Search finds, whatever is asked for: those the test server has recorded. */
export async function search(q = 'never gonna give you up') {
  await closeAll();
  await tab('Discover');
  await js(`const i=[...document.querySelectorAll('input')].find(e=>e.offsetParent);i.focus();i.value=${JSON.stringify(q)};i.dispatchEvent(new Event('input',{bubbles:true}));await wait(3500);i.blur()`);
  await click('.tab', 'Songs').catch(() => click('.tab', 'Tracks'));
  await wait(800);
}
export const openAlbum = async (name) => { await closeAll(); await tab('Library'); await sub('Albums'); await click('.media-card', name, { after: 2500 }); };
export const openList = async (name) => { await closeAll(); await tab('Library'); await sub('Playlists'); await click('.playlist-card,.playlist-item,.media-card,[role=button],button', name, { after: 2500 }); };
export const openSpoken = async (kind, name) => { await closeAll(); await tab('Library'); await sub(kind); await click('.media-card', name, { after: 3000 }); };
export const menuItem = (label) => click('.context-menu .menu-item', label, { after: 1500 });
/** The row's menu, by a long press as Android tells the page of one. */
export const rowMenu = async (sel, has) => { const ok = await js(`let e;for(let i=0;i<20&&!e;i++){e=[...document.querySelectorAll(${JSON.stringify(sel)})].find(e=>seen(e)&&e.textContent.includes(${JSON.stringify(has)}));if(!e){${sel.includes('.track-row')?DOWN:''}await wait(300)}}if(!e)return false;e.scrollIntoView({block:'center'});await wait(400);const r=e.getBoundingClientRect();e.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:r.x+40,clientY:r.y+20}));await wait(900);return true`); if (!ok) throw new Error(`not found: ${sel} ${has}`); };
export const toasts = () => js(`return [...document.querySelectorAll('.toast')].map(e=>e.innerText.trim())`);
export async function openPlayer() { await closeAll(); await click('.mobile-mini-player .track-info-group', '', { after: 1500 }); }
export async function openQueue() { await openPlayer(); await click('.fullscreen-player .mobile-header-btns button', 'Queue', { after: 1800 }); }
/** Presses `label` in the dialog that Android shows. */
export async function dialog(label) {
  for (let i = 0; i < 8; i++) {
    adb('shell', 'uiautomator', 'dump', '/sdcard/ui.xml');
    const m = new RegExp(`text="${label}"[^>]*bounds="\\[(\\d+),(\\d+)\\]\\[(\\d+),(\\d+)\\]"`, 'i').exec(adb('shell', 'cat', '/sdcard/ui.xml'));
    if (m) return adb('shell', 'input', 'tap', String((+m[1] + +m[3]) >> 1), String((+m[2] + +m[4]) >> 1));
    await wait(700);
  }
  throw new Error(`no dialog with ${label}`);
}

export async function signIn(apk) {
  log('install', adb('install', '-g', apk).trim());
  await start();
  let u = await js(`return inv('auralis_sign_in',{server:'http://10.0.2.2:8787'})`);
  const jar = '/tmp/jar';
  for (let i = 0; i < 8 && u.startsWith('http'); i++)
    u = x('curl', ['-s', '-o', '/dev/null', '-c', jar, '-b', jar, '-w', '%{redirect_url}', u.replace('10.0.2.2', '127.0.0.1')], { encoding: 'utf8' });
  fs.rmSync(jar, { force: true });
  adb('shell', `am start -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d '${u}'`);
  await until('signs in', async () => [await js(`return (await inv('auralis_status')).signed_in`), ''], 25000);
  await wait(2000);
  token = undefined;
}
/** Empties the queue, whatever earlier scenes left in it. */
export const clear = async () => { await js(`await inv('auralis_queue',{tap:{type:'clear'}})`); await until('emptied', async () => [waiting((await server()).music).length === 0, ''], 10000, true); };
export const settings = (change) => api('PUT', '/api/settings', change);
/** A playlist of these songs of the search, or of the library's by their refs. */
export async function makeList(name, songs) {
  const made = await api('POST', '/api/lists', { kind: 'music', name });
  const id = made.id ?? made.list?.id;
  for (const s of songs) await api('POST', `/api/lists/${id}/items`, { ref: s });
  return id;
}
export const found = async () => (await api('GET', '/api/search?q=never&remember=no&from=songs')).songs;
export const tracksOf = async (key) => (await api('GET', `/api/items/${key}`)).tracks;
