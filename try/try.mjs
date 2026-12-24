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


  const sh = (cmd) => x('bash', ['-c', cmd], { encoding: 'utf8' });
  const inServer = (file) => sh(`cd auralis/server && node_modules/.bin/tsx ../../try/${file}`);
  const rows = (what) => log(`-- the server has (${what}):\n` + x('python3', ['try/rows.py'], { encoding: 'utf8' }).trim());
  const kept = () => log('   the phone keeps:', sh(`adb shell "run-as ${ID} find . -name auralis-plays.json -exec cat {} +"`).replace(/\s+/g, ' '));
  const plans = () => (fs.readFileSync('try/server.log', 'utf8').match(/"url":"\/api\/play"/g) ?? []).length;
  inServer('pool.mts');
  adb('shell', 'am', 'force-stop', ID); await start(); await wait(4000);
  const ids = JSON.parse(await js(`const r=await inv('auralis_request',{method:'GET',path:'/api/feed/shelves'});return r.body.shelves.flatMap(s=>s.songs).map(s=>s.ref.id)`));
  const [B, C, D, E, F, G, H] = [...new Set(ids)].reverse();
  const play = (id) => js(`const s=await inv('auralis_status');await inv('audio_play',{path:s.media_base+'/api/media/ytmusic:${id}/tracks/0?item=ytmusic:${id}&at=0',trackId:null,replayGainDb:null});return 'playing ${id}'`);
  const stop = () => js(`await inv('audio_stop')`);

  log('## 1 a pick from Home, to its end', await js(`const s=[...document.querySelectorAll('.carousel-section')].find(s=>s.querySelector('.section-title')?.innerText.includes('Quick'));const c=s.querySelector('.spotify-card');c.scrollIntoView({block:'center'});await wait(400);c.querySelector('.card-play-btn').click();return c.innerText`));
  await wait(62000); log(session()); shot('1-pick'); rows('1'); kept();
  log('## 2 left after 12 s, then one heard 36 s of 50'); await play(B); await wait(12000); await play(C); await wait(3000); rows('2: B 12 s, skipped');
  log('## 3 screen off, on to its end'); adb('shell', 'input', 'keyevent', 'KEYCODE_SLEEP'); await wait(55000); log(adb('shell', 'dumpsys power | grep mWakefulness=').trim()); rows('3: C whole');
  adb('shell', 'input', 'keyevent', 'KEYCODE_WAKEUP'); await wait(1500); adb('shell', 'wm', 'dismiss-keyguard'); await wait(1500);
  log('## 4 the same song twice, as repeat does'); await play(D); await wait(47000); await play(D); await wait(8000); await stop(); await wait(3000); rows('4: D 47 s, then D 8 s');
  await js(`await inv('auralis_request',{method:'PUT',path:'/api/settings',body:{showEveryonesLibrary:true}})`);
  const lib = fs.readFileSync('try/server.log', 'utf8').match(/music: +(jellyfin:\w+)/)[1];
  log('## 4b a song of the library', lib); log(await js(`const s=await inv('auralis_status');await inv('audio_play',{path:s.media_base+'/api/media/${lib}/tracks/0?item=${lib}&at=0',trackId:null,replayGainDb:null});return 'ok'`)); await wait(9000); await stop(); await wait(3000); rows('4b');
  log('## 5 a pause is not listening'); await play(E); await wait(9000); await js(`await inv('audio_pause')`); await wait(15000); await js(`await inv('audio_resume')`); await wait(4000); await stop(); await wait(3000); rows('5: E about 13 s');
  log('## 6 offline'); adb('shell', 'cmd', 'connectivity', 'airplane-mode', 'enable'); await wait(4000);
  log(await play(C)); await wait(35000); log(await play(D)); await wait(6000); await stop(); await wait(2000); kept(); rows('6: nothing new');
  adb('shell', 'cmd', 'connectivity', 'airplane-mode', 'disable'); await wait(12000);
  await play(F); await wait(5000); await stop(); await wait(8000); kept(); rows('6b: C 35 s and D 6 s once, F 5 s');
  log('## 7 turned off in Settings'); shot('7-before');
  log(await js(`localStorage.setItem('audion_settings_open_tab','library');const b=[...document.querySelectorAll('button')].find(b=>/settings/i.test((b.getAttribute('aria-label')||'')+(b.title||'')));if(!b)return 'no settings button';b.click();await wait(2500);const r=document.querySelector('#setting-auralis-learn');if(!r)return 'no row';r.scrollIntoView({block:'center'});await wait(600);return r.innerText`)); shot('7-settings-on');
  await js(`document.querySelector('#setting-auralis-learn button').click();await wait(900)`); shot('7-settings-off');
  log('learns', await js(`return (await inv('auralis_status')).learns`));
  const before = plans(); await play(G); await wait(34000); await play(H); await wait(4000); kept(); rows('7: nothing new'); log('plans asked meanwhile', plans() - before);
  log('back on during H'); await js(`document.querySelector('#setting-auralis-learn button').click();await wait(900)`); await wait(5000); await stop(); await wait(3000); rows('7b: H only from then, about 6 s');
  log('## 8 the app ends mid-song'); await play(G); await wait(24000); kept(); adb('shell', 'am', 'force-stop', ID); await wait(1000); await start(); await wait(4000); rows('8: G about 15 s'); kept();
  log('## 9 where Home starts'); log(inServer('seeds.mts'));
};
try { await steps(); } catch (e) { log('FAILED', e.stack); try { shot('fail'); } catch {} process.exitCode = 1; }
fs.writeFileSync('try/logcat.txt', adb('logcat', '-d'));
process.exit(process.exitCode ?? 0);
