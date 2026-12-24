import { execFileSync as x } from 'child_process';
import fs from 'fs';
const ID = 'io.github.patakihara.player';
const adb = (...a) => x('adb', a, { encoding: 'utf8', maxBuffer: 1 << 28 });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = (n) => fs.writeFileSync(`try/${n}.png`, x('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 28 }));
const log = (...a) => { console.log(...a); fs.appendFileSync('try/out.txt', a.join(' ') + '\n'); };
let ws, n = 0;
const pending = new Map();
async function attach() {
  for (let i = 0; i < 60; i++) {
    try {
      const pid = adb('shell', 'pidof', ID).trim();
      adb('forward', 'tcp:9222', `localabstract:webview_devtools_remote_${pid}`);
      const pages = await (await fetch('http://127.0.0.1:9222/json')).json();
      const page = pages.find((p) => p.type === 'page');
      ws = new WebSocket(page.webSocketDebuggerUrl);
      await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
      ws.onmessage = (m) => { const d = JSON.parse(m.data); pending.get(d.id)?.(d); };
      return;
    } catch { await wait(2000); }
  }
  throw new Error('no webview');
}
async function js(code) {
  const id = ++n;
  const got = new Promise((r) => pending.set(id, r));
  ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression: `(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const wait=ms=>new Promise(r=>setTimeout(r,ms));const B=t=>[...document.querySelectorAll('button')].filter(b=>b.offsetParent&&b.textContent.includes(t));${code}})()`, awaitPromise: true, returnByValue: true } }));
  const d = await Promise.race([got, wait(60000).then(() => ({ timeout: 1 }))]);
  return JSON.stringify(d.result?.exceptionDetails?.exception?.description ?? d.result?.result?.value ?? d);
}
const text = () => js(`return document.body.innerText.replace(/\\n+/g,' | ').slice(0,1500)`);
const start = async () => { adb('shell', 'monkey', '-p', ID, '-c', 'android.intent.category.LAUNCHER', '1'); await wait(14000); await attach(); await wait(5000); };
const tab = (n) => js(`[...document.querySelectorAll('nav.bottom-nav button')].find(b=>b.innerText.includes('${n}')).click();await wait(1800)`);
const sub = (n) => js(`[...document.querySelectorAll('.lib-tab')].find(b=>b.innerText.includes('${n}')).click();await wait(1800)`);
const now = () => js(`const s=await inv('native_audio_get_state').catch(e=>'ERR '+e);return s`);
const key = (k) => adb('shell', 'cmd', 'media_session', 'dispatch', k);
const session = () => { const all = adb('shell', 'dumpsys', 'media_session'); const at = all.indexOf('package=' + ID); const part = all.slice(at, at + 3000); return (part.match(/state=PlaybackState.*/)?.[0] ?? 'NO SESSION') + '\n' + (part.match(/metadata:.*/)?.[0] ?? ''); };
const steps = async () => {
  adb('install', '-g', 'try/app.apk');
  await start();
  let u = JSON.parse(await js(`return inv('auralis_sign_in',{server:'http://10.0.2.2:8787'})`));
  const jar = 'try/jar';
  for (let i = 0; i < 8 && u.startsWith('http'); i++)
    u = x('curl', ['-s', '-o', '/dev/null', '-c', jar, '-b', jar, '-w', '%{redirect_url}', u.replace('10.0.2.2', '127.0.0.1')], { encoding: 'utf8' });
  fs.rmSync(jar, { force: true });
  adb('shell', `am start -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d '${u}'`);
  await wait(7000);
  log('signed in', await js(`const s=await inv('auralis_status');return s.signed_in`));

  const full = async () => { await js(`if(!document.querySelector('.mobile-player-container'))document.querySelector('.mobile-mini-player').click();await wait(1500)`); };
  const page = () => js(`const v=e=>e&&e.offsetParent;const d=[...document.querySelectorAll('.artist-detail')].find(v);if(d)return 'PAGE '+d.innerText.replace(/\\n+/g,' | ').slice(0,900);return 'OTHER '+document.body.innerText.replace(/\\n+/g,' | ').slice(0,500)`);
  let k = 0;
  const see = async (what, ms = 6000) => { await wait(ms); shot(`${String(++k).padStart(2, '0')}-${what.replace(/[^a-z]+/gi, '-')}`); log(`## ${what}:`, await page()); };
  const way = async (what, fn) => { try { await fn(); await see(what); } catch (e) { log(`## ${what}: FAILED`, e.message, await page()); shot(`${++k}-fail`); } };
  const must = async (code) => { const r = await js(code); if (/not found|Error/.test(r)) throw new Error(r); return r; };
  const click = (sel, t = '') => must(`const e=[...document.querySelectorAll(${JSON.stringify(sel)})].find(e=>e.offsetParent&&e.textContent.includes(${JSON.stringify(t)}));if(!e)return 'not found '+${JSON.stringify(sel + ' ' + t)};e.scrollIntoView({block:'center'});await wait(400);e.click();await wait(1500);return e.textContent.trim().slice(0,80)`);
  const menuOn = (sel) => must(`const e=[...document.querySelectorAll(${JSON.stringify(sel)})].find(e=>e.offsetParent);if(!e)return 'not found '+${JSON.stringify(sel)};e.scrollIntoView({block:'center'});await wait(400);const r=e.getBoundingClientRect();e.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:r.x+20,clientY:r.y+20}));await wait(900);return [...document.querySelectorAll('button,[role=menuitem]')].filter(b=>b.offsetParent&&/artist/i.test(b.textContent)).map(b=>b.className+':'+b.textContent.trim().slice(0,40)).join(' ; ')`);
  const goTo = () => must(`const e=[...document.querySelectorAll('button,[role=menuitem]')].reverse().find(b=>b.offsetParent&&/^\\s*Go to artist/i.test(b.textContent));if(!e)return 'not found go to artist';e.click();await wait(900);return 'ok'`);
  await js(`await inv('auralis_request',{method:'PUT',path:'/api/settings',body:{showEveryonesLibrary:true}})`); adb('shell', 'am', 'force-stop', ID); await start(); await wait(8000);
  log('artists in the library', await js(`return (await inv('get_library_paged',{limit:500,offset:0}).catch(e=>String(e)))`).then((s) => s.slice(0, 1500)));
  await tab('Library'); await sub('Artists').catch(() => {}); await see('Library Artists', 2000);
  const names = JSON.parse(await js(`return [...document.querySelectorAll('.artist-grid *,.artists *')].map(e=>e.innerText).filter(Boolean).slice(0,3)`)); log('grid', JSON.stringify(names));
  await way('owned artist from Library', () => must(`const e=[...document.querySelectorAll('.media-card,.artist-card,.collection-row,.artist-row')].find(e=>e.offsetParent);if(!e)return 'not found card';e.click();await wait(500);return e.innerText`));
  for (const t of ['Tracks', 'Songs', 'About']) await way('owned artist tab ' + t, () => click('.artist-detail .tab', t));
  await tab('Library'); await sub('Albums'); await see('Library Albums', 1500);
  await way('an album', () => must(`const e=[...document.querySelectorAll('.media-card,.album-card')].find(e=>e.offsetParent);if(!e)return 'not found card';e.click();await wait(500);return e.innerText`));
  await way('artist from an album page', () => click('.artist-links button,.artist-link,.artist-chip'));
  await tab('Library'); await sub('Songs').catch(() => {}); await see('Library Songs', 1500);
  await way('artist from a song row', () => click('.track-row .artist-links button,.track-row .artist-link,.track-row .artist-chip'));
  await tab('Library'); await sub('Songs').catch(() => {});
  await way('artist from a song menu', async () => { log(await menuOn('.track-row')); await goTo(); });
  await tab('Home'); await wait(3000);
  await way('unowned artist from a Quick Picks menu', async () => { log(await menuOn('.carousel-section .spotify-card')); await goTo(); });
  await tab('Home'); await wait(2000);
  await js(`const c=document.querySelector('.carousel-section .spotify-card');c.scrollIntoView({block:'center'});await wait(400);c.querySelector('.card-play-btn').click();await wait(9000)`);
  await see('Home after Play', 500); await full(); await see('full player', 1000);
  await way('unowned artist from the full player', () => click('.mobile-player-container .artist-links button,.mobile-player-container .artist-link,.mobile-player-container .artist-chip'));
  await full(); await js(`document.querySelector('.more-btn').click();await wait(1200)`);
  await way('unowned artist from the player sheet', goTo);
  await full(); log('buttons', await js(`return [...document.querySelectorAll('.mobile-player-container button')].map(b=>b.className+'/'+b.getAttribute('aria-label')).join(' ; ')`));
  await way('unowned artist from the queue', async () => { await must(`const b=[...document.querySelectorAll('.mobile-player-container button')].find(b=>/queue/i.test(b.className+b.getAttribute('aria-label')));if(!b)return 'not found queue';b.click();await wait(1500)`); shot('queue'); await click('.queue-panel .artist-links button,.queue-panel .artist-link,.queue-panel .artist-chip,[class*=queue] .artist-link'); });
  for (const q of ['chappell roan', 'fleetwood mac', 'radiohead']) {
    await tab('Discover'); await must(`const i=[...document.querySelectorAll('input')].find(i=>i.offsetParent);if(!i)return 'not found input';const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;set.call(i,${JSON.stringify(q)});i.dispatchEvent(new Event('input',{bubbles:true}));await wait(9000)`); await see('Discover ' + q, 1000);
    await way(q + ' from Discover Artists', async () => { await click('.search-tabs button,.tab-btn,button', 'Artists'); await wait(4000); await click('.discover-content .media-card,.discover-content .artist-card', ''); await wait(7000); });
    await way(q + ' album', async () => { await click('.discover-content .media-card'); await wait(6000); });
    await way(q + ' from its album page', async () => { await click('.discover-content .artist-link,.discover-content .artist-links button,.discover-content .album-artist'); await wait(7000); });
  }
};
try { await steps(); } catch (e) { log('FAILED', e.stack); try { shot('fail'); } catch {} process.exitCode = 1; }
fs.writeFileSync('try/logcat.txt', adb('logcat', '-d'));
process.exit(process.exitCode ?? 0);
