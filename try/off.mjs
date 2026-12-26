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
      ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id) return pending.get(d.id)?.(d);
        if (d.method === 'Runtime.exceptionThrown') log('EXCEPTION', (d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text).slice(0, 300));
        if (d.method === 'Runtime.consoleAPICalled' && d.params.type === 'error') log('console.error', d.params.args.map((a) => a.value ?? a.description).join(' ').slice(0, 300)); };
      ws.send(JSON.stringify({ id: ++n, method: 'Runtime.enable' }));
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
const library = () => js(`const a=await inv('get_albums_paginated',{limit:500,offset:0});const o=[];for(const x of a){const t=await inv('get_tracks_by_album',{albumId:x.id});const d={};t.forEach(s=>d[s.disc_number]=(d[s.disc_number]||0)+1);o.push(x.name+' / '+x.artist+' / '+JSON.stringify(d))}return o.sort()`);
let k = 0;
const see = async (what, ms = 3000) => { await wait(ms); shot(`${String(++k).padStart(2, '0')}-${what.replace(/[^a-z0-9.]+/gi, '-')}`); log(`## ${what}:`, await text()); };
const way = async (what, fn, ms) => { try { await fn(); await see(what, ms); } catch (e) { log(`## ${what}: FAILED`, e.message, await text()); shot(`${++k}-fail`); } };
const must = async (code) => { const r = await js(code); if (/not found|Error/.test(r)) throw new Error(r); return r; };
const click = (sel, t = '') => must(`const e=[...document.querySelectorAll(${JSON.stringify(sel)})].find(e=>e.offsetParent&&e.textContent.includes(${JSON.stringify(t)}));if(!e)return 'not found '+${JSON.stringify(sel + ' ' + t)};e.scrollIntoView({block:'center'});await wait(400);e.click();await wait(1500);return 'ok'`);
const hearts = async (where) => log('hearts', where, await js(`return [...document.querySelectorAll('button,li')].filter(b=>b.offsetParent&&/\\b(like|unlike|liked|favou?rite)/i.test((b.getAttribute('aria-label')||'')+' '+(b.title||'')+' '+b.innerText.slice(0,40))).map(b=>b.className+':'+(b.getAttribute('aria-label')||b.innerText).slice(0,40))`));
const stop = () => adb('shell', 'am', 'force-stop', ID);
const openAlbum = async (name) => { await tab('Library'); await sub('Albums'); await click('.media-card', name); };
const playIt = () => must(`const b=[...document.querySelectorAll('button')].find(b=>b.offsetParent&&/play/i.test(b.className)&&/^(play|play all)/i.test((b.getAttribute('aria-label')||b.title||b.textContent).trim()));if(!b)return 'not found play';b.click();await wait(6000);return 'ok'`);
const menu = () => must(`const e=[...document.querySelectorAll('.track-row')].find(e=>e.offsetParent);if(!e)return 'not found row';const r=e.getBoundingClientRect();e.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:r.x+20,clientY:r.y+20}));await wait(900);return 'ok'`);

const playing = () => adb('shell','dumpsys','media_session').split('\n').filter(l=>/state=Play|description=/i.test(l)).slice(0,4).join(' / ').slice(0,500);
const at = () => { const m = playing().match(/state=(\w+)\(\d\), position=(\d+)/); return m ? { state: m[1], ms: +m[2] } : { state: 'none', ms: -1 }; };
const title = () => (playing().match(/description=([^/]*)/)?.[1] ?? '').trim();
const results = [];
const result = (what, ok, detail) => { results.push([ok ? 'PASS' : 'FAIL', what, detail]); log(ok ? 'PASS' : 'FAIL', what, detail); };
/** Plays when the phone says so and the place moves on by itself. */
const plays = async (what, want = '') => {
  const t = Date.now(); let a = at();
  while (Date.now() - t < 45000 && !(a.state === 'PLAYING' && a.ms > 0 && title().includes(want))) { await wait(400); a = at(); }
  const took = Date.now() - t; await wait(3000);
  const s = JSON.stringify([took + ' ms', a, at(), title()]);
  result(what, a.state === 'PLAYING' && a.ms > 0 && title().includes(want), s);
  shot(`${String(++k).padStart(2, '0')}-${what.replace(/[^a-z0-9.]+/gi, '-')}`);
};
const session = async (where) => log('SERVER SESSION', where, await js(`const r=await inv('auralis_request',{method:'GET',path:'/api/sessions/this'});const n=(e)=>e&&((e.item?.title??e.title??'')+' ['+(e.status??'')+']');const b=r.body?.session??r.body;const q=b?.queues??{};return {status:r.status,active:b?.active,current:[n(b?.currents?.music),n(b?.currents?.spoken)],queues:JSON.stringify(q).slice(0,500)}`));
const api = async (path) => JSON.parse(await js(`return (await inv('auralis_request',{method:'GET',path:${JSON.stringify(path)}})).body`));
const search = (q) => js(`const i=[...document.querySelectorAll('input')].find(e=>e.offsetParent);i.focus();i.value=${JSON.stringify(q)};i.dispatchEvent(new Event('input',{bubbles:true}));await wait(6000)`);
const book = async (which, name) => { await tab('Home'); await tab('Library'); await sub(which);
  await must(`let e;for(let i=0;i<40&&!e;i++){e=[...document.querySelectorAll('.media-card')].find(e=>(e.getAttribute('aria-label')||e.textContent).includes(${JSON.stringify(name)}));if(!e){const s=[...document.querySelectorAll('*')].filter(x=>x.scrollHeight>x.clientHeight+50&&x.clientHeight>300).pop();if(s)s.scrollTop+=500;await wait(300)}}if(!e)return 'not found card';e.scrollIntoView({block:'center'});await wait(300);e.click();await wait(2500);return 'ok'`); };
const attempt = async (what, fn) => { try { await fn(); } catch (e) { result(what, false, e.message + ' ' + (await text()).slice(0, 500)); shot(`${++k}-fail`); } };
const refs = Object.fromEntries([...fs.readFileSync('try/server.log', 'utf8').matchAll(/^ {2}([a-z ]+): +((?:abs|jellyfin):\S+)$/gm)].map((m) => [m[1], m[2]]));
const steps = async () => {
  log('install', adb('install', '-g', 'try/new.apk').trim()); await start();
  let u = JSON.parse(await js(`return inv('auralis_sign_in',{server:'http://10.0.2.2:8787'})`));
  const jar = 'try/jar';
  for (let i = 0; i < 8 && u.startsWith('http'); i++)
    u = x('curl', ['-s', '-o', '/dev/null', '-c', jar, '-b', jar, '-w', '%{redirect_url}', u.replace('10.0.2.2', '127.0.0.1')], { encoding: 'utf8' });
  fs.rmSync(jar, { force: true });
  adb('shell', `am start -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d '${u}'`); await wait(7000);
  result('signs in', (await js(`return (await inv('auralis_status')).signed_in`)) === 'true', '');
  await js(`await inv('auralis_request',{method:'PUT',path:'/api/settings',body:{showEveryonesLibrary:true}})`); stop(); await start(); await wait(10000);
  log('refs', JSON.stringify(refs));
  const name = {}; for (const [w, r] of Object.entries(refs)) { const b = await api('/api/items/' + r); name[w] = b.title ?? b.item?.title ?? b.media?.title; } log('names', JSON.stringify(name));
  await session('fresh');

  await attempt('song from search', async () => {
    await tab('Discover'); await search('karma police radiohead');
    await must(`const e=[...document.querySelectorAll('.discover-content .row,.discover-content .track-row,.discover-content [role=button]')].find(e=>e.offsetParent&&e.textContent.includes('Karma Police'));if(!e)return 'not found row';e.scrollIntoView({block:'center'});await wait(400);e.click();return 'ok'`);
    await plays('song from search', 'Karma Police'); await session('song from search');
  });
  await attempt('playlist', async () => {
    log('list', await js(`const r=await inv('auralis_request',{method:'POST',path:'/api/lists',body:{kind:'music',name:'Road songs'}});const id=r.body.id||r.body.list?.id;const out=[r.status];for(const q of ['creep radiohead','no surprises radiohead','high and dry radiohead']){const s=(await inv('auralis_request',{method:'GET',path:'/api/search?q='+encodeURIComponent(q)+'&remember=no&from=songs'})).body.songs[0];out.push(s.title,(await inv('auralis_request',{method:'POST',path:'/api/lists/'+id+'/items',body:{ref:s.ref}})).status)}return out`));
    stop(); await start(); await wait(12000);
    await tab('Library'); await sub('Playlists'); await click('.playlist-card,.playlist-item,.media-card,[role=button],button', 'Road songs'); await wait(2500);
    await must(`const e=document.querySelector('.track-row');if(!e)return 'not found row';e.click();return 'ok'`);
    await plays('playlist, first song', 'Creep'); await session('playlist');
    key('next'); await plays('playlist, next', 'No Surprises');
    const t = Date.now(); while (Date.now() - t < 75000 && !title().includes('High')) await wait(500);
    await plays('playlist, the next song follows by itself', 'High'); key('previous'); await wait(4000); log('after previous', playing()); await session('after the playlist');
  });
  await attempt('found album', async () => {
    await tab('Discover'); await search('arcade fire funeral'); await click('.tab', 'Albums'); await wait(1500);
    await click('.discover-content [role=button],.discover-content button,.discover-content .row', 'Funeral'); await wait(3000);
    await click('.detail-page .btn-primary', 'Play All'); await plays('album not in the library'); await session('found album');
  });
  await attempt('library album', async () => {
    await openAlbum(name.album); await wait(2000);
    await must(`const e=document.querySelector('.track-row');if(!e)return 'not found row';e.click();return 'ok'`); await wait(6000);
    log('library album: only the recorded track has sound', playing(), await text()); await session('library album');
  });
  const act = (w) => must(`const b=[...document.querySelectorAll('.page .fab,.page .btn-primary.play')].find(b=>b.offsetParent);if(!b)return 'not found play';b.click();return 'ok'`);
  await attempt('book of four files', async () => {
    await book('Audiobooks', name['four files']); await act(); await plays('book of four files', '');
    const from = title(); await wait(9000); log('across the files', from, '->', playing()); await session('book of four files');
  });
  await attempt('episode', async () => {
    await book('Podcasts', name.show); shot('show-page');
    await must(`const e=[...document.querySelectorAll('.page button.row')].find(e=>(e.getAttribute('aria-label')||'').includes(${JSON.stringify(name.episode)}));if(!e)return 'not found episode';e.scrollIntoView({block:'center'});await wait(400);e.click();return 'ok'`); await wait(2500);
    if (at().state !== 'PLAYING') await act().catch(() => {});
    await plays('episode', ''); await session('episode');
  });
  await attempt('song after a book', async () => {
    await tab('Discover'); await search('paranoid android radiohead');
    log('rows', await js(`return [...document.querySelectorAll('.discover-content [class*=row]')].slice(0,12).map(e=>e.className+': '+e.textContent.slice(0,50))`));
    await must(`const e=[...document.querySelectorAll('.discover-content .track-row')].find(e=>e.offsetParent&&e.textContent.includes('Paranoid Android'));if(!e)return 'not found row';e.click();return 'ok'`);
    await plays('song after a book', 'Paranoid Android'); await session('song after a book');
  });
  stop(); await start(); await wait(8000); await see('after a cold start', 500); await session('after a cold start');
  await tab('Home'); await see('Home at the end', 3000);
};
try { await steps(); } catch (e) { log('FAILED', e.stack); try { shot('fail'); } catch {} process.exitCode = 1; }
log('\nRESULTS\n' + results.map((r) => r.join('  ')).join('\n'));
fs.writeFileSync('try/logcat.txt', adb('logcat', '-d'));
if (results.some((r) => r[0] === 'FAIL')) process.exitCode = 1;
process.exit(process.exitCode ?? 0);
