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
  const P = () => js(`const q=s=>document.querySelector(s);const T=[...document.querySelectorAll('.progress-bar-container .time')].map(e=>e.textContent.trim());const S=t=>t.split(':').reduce((a,b)=>a*60+ +b,0);return {title:q('.track-title')?.textContent.trim(),at:S(T[0]??'0'),of:S(T[1]??'0'),speed:q('.speed')?.textContent.trim(),chapter:q('.chapter-row span')?.textContent,playing:!!q('.play-btn.large')&&/pause/i.test(q('.play-btn.large').getAttribute('aria-label'))}`).then((s) => JSON.parse(s));
  const full = async () => { await js(`if(!document.querySelector('.mobile-player-container'))document.querySelector('.mobile-mini-player').click();await wait(1500)`); };
  const close = () => js(`document.querySelector('.header-back-btn')?.click();await wait(1200)`);
  const press = (label, times = 1, gap = 120) => js(`for(let i=0;i<${times};i++){const b=[...document.querySelectorAll('.mobile-player-container button')].find(b=>(b.getAttribute('aria-label')||'').startsWith(${JSON.stringify(label)}));if(!b)return 'NO BUTTON';b.click();await wait(${gap})}`);
  const to = (f) => js(`const b=document.querySelector('.mobile-player-container .progress-bar');b.setPointerCapture=()=>{};const r=b.getBoundingClientRect();const o={button:0,pointerId:1,clientX:r.left+r.width*${f},clientY:r.top+3,bubbles:true};b.dispatchEvent(new PointerEvent('pointerdown',o));b.dispatchEvent(new PointerEvent('pointerup',o));await wait(700)`);
  const speed = async (x) => { await js(`document.querySelector('.mobile-player-container .speed').click();await wait(900)`); shot(`menu-${x}`); await js(`[...document.querySelectorAll('.context-menu .menu-item')].find(b=>b.innerText.trim()==='${x}×').click();await wait(700)`); };
  const show = async (what) => log(what, JSON.stringify(await P()), '\n   ', session().split('\n')[0].replace(/.*PlaybackState /, '').slice(0, 80));
  const rate = async (what, ms) => { const a = await P(), t = Date.now(); await wait(ms); const b = await P(); log(what, `${b.at - a.at} s of the book in ${((Date.now() - t) / 1000).toFixed(1)} s`, JSON.stringify(b), session().split('\n')[0].replace(/.*PlaybackState /, '')); };
  const book = async (name = 'Three Poems') => { await tab('Library'); await sub('Audiobooks'); await js(`[...document.querySelectorAll('.media-card')].find(e=>e.innerText.includes(${JSON.stringify(name)})).click();await wait(3000)`); };

  x('bash', ['-c', 'cd auralis/server && node_modules/.bin/tsx ../../try/pool.mts'], { stdio: 'inherit' });
  await book(); shot('01-book');
  log('chapters', await js(`return [...document.querySelectorAll('ol li')].map(e=>e.innerText.replace(/\\n+/g,' '))`));
  await js(`document.querySelectorAll('ol li button')[0].click();await wait(9000)`); shot('02-mini');
  await full(); shot('03-full'); await show('playing');
  await rate('at 1x:', 10000);
  await speed(2); shot('04-at-2x'); await rate('at 2x:', 10000);
  log('--- skips'); await press('Back 15', 3); await press('Previous chapter'); await wait(1500); await show('start of the book'); await press('Back 15'); await wait(900); await show('back 15 at the start');
  await press('Forward 30'); await wait(900); await show('forward 30'); await press('Forward 30', 3); await wait(900); await show('forward 30 three times, fast'); await press('Back 15', 2); await wait(900); await show('back 15 twice');
  log('--- the end of a file at 2x');
  const a = await P(); await to(1 - 24 / a.of); const b = await P(); const t = Date.now(); let c = b;
  while (c.title === b.title && Date.now() - t < 40000) { await wait(200); c = await P(); }
  log(`from ${JSON.stringify(b)}: the next file after ${((Date.now() - t) / 1000).toFixed(1)} s`, JSON.stringify(c)); await wait(3000); await show('then'); shot('05-next-file');
  log('--- over a file edge'); await press('Back 15', 2); await wait(5000); await show('back 30, into the file before'); await press('Forward 30', 2); await wait(5000); await show('forward 60, into the next');
  await js(`document.querySelector('.play-btn.large').click();await wait(1500)`); await show('paused'); await press('Back 15', 4); await wait(5000); await show('back 60 while paused'); await press('Forward 30', 1); await wait(3000); await show('forward 30 while paused');
  await js(`document.querySelector('.play-btn.large').click();await wait(3000)`); await show('played on');
  log('--- the end of the book'); await press('Forward 30', 12, 60); await wait(4000); await show('forward 30 twelve times'); shot('06-end'); await wait(5000); await show('left to end'); await js(`document.querySelector('.play-btn.large').click();await wait(4000)`); await show('played on');
  log('--- chapters'); await close(); await js(`document.querySelectorAll('ol li button')[0]?.click();await wait(6000)`); await full(); await show('first'); await press('Next chapter'); await wait(5000); await show('next chapter'); await press('Previous chapter'); await wait(5000); await show('previous chapter');
  log('--- notification'); adb('shell', 'cmd', 'statusbar', 'expand-notifications'); await wait(3000); shot('07-notification');
  const node = (d) => { return { 'Forward 30': ['280', '344'], 'Back 15': ['40', '344'] }[d]; adb('shell', 'uiautomator', 'dump', '/sdcard/u.xml'); const m = adb('shell', 'cat', '/sdcard/u.xml').match(new RegExp(`content-desc="${d}[^>]*bounds="\\[(\\d+),(\\d+)\\]\\[(\\d+),(\\d+)\\]"`)); return m && [(+m[1] + +m[3]) >> 1, (+m[2] + +m[4]) >> 1].map(String); };
  for (const d of ['Forward 30', 'Back 15']) { const p = node(d); log(d, 'is at', p); if (p) { const s = session(); adb('shell', 'input', 'tap', ...p); await wait(1200); log('  before', s.split('\n')[0].match(/position=\d+/)?.[0], 'after', session().split('\n')[0].match(/position=\d+/)?.[0]); } }
  adb('shell', 'cmd', 'statusbar', 'collapse'); await wait(1000);
  log('--- headset keys'); await js(`if(!/pause/i.test(document.querySelector('.play-btn.large').getAttribute('aria-label'))){document.querySelector('.play-btn.large').click();await wait(2000)}`); await show('before'); key('next'); await wait(1200); await show('next'); key('previous'); await wait(1200); await show('previous'); adb('shell', 'input', 'keyevent', 'KEYCODE_MEDIA_FAST_FORWARD'); await wait(1200); await show('fast forward');
  const playing = async () => { if (!(await P()).playing) await js(`document.querySelector('.play-btn.large').click();await wait(2000)`); };
  await playing(); await show('playing on');
  log('--- screen off at 2x: 20 s, next twice, 5 s, pause');
  adb('shell', 'input', 'keyevent', 'KEYCODE_HOME'); adb('shell', 'input', 'keyevent', 'KEYCODE_SLEEP'); const off = session(); await wait(20000); log(off.split('\n')[0].match(/position=\d+/)[0], '->', session().split('\n')[0]); key('next'); key('next'); await wait(5000); log(session().split('\n')[0]); key('pause'); await wait(3000); log(session().split('\n')[0]);
  adb('shell', 'input', 'keyevent', 'KEYCODE_WAKEUP'); await wait(1500); shot('08-lock'); adb('shell', 'wm', 'dismiss-keyguard'); adb('shell', 'monkey', '-p', ID, '-c', 'android.intent.category.LAUNCHER', '1'); await wait(3000); await attach(); await show('back in the app');
  log('--- music'); await close(); await js(`await inv('auralis_request',{method:'PUT',path:'/api/settings',body:{showEveryonesLibrary:true}})`); adb('shell', 'am', 'force-stop', ID); await start(); await wait(5000); 
  await tab('Home'); await wait(3000); await js(`const s=[...document.querySelectorAll('.carousel-section')].find(s=>s.querySelector('.section-title')?.innerText.includes('Quick'));const c=s.querySelectorAll('.spotify-card')[0];c.scrollIntoView({block:'center'});await wait(400);c.querySelector('.card-play-btn').click();await wait(9000)`); await full(); shot('09-song'); log('song', session()); await rate('song:', 6000);
  await js(`document.querySelector('.more-btn').click();await wait(1200)`); shot('10-sheet'); await js(`[...document.querySelectorAll('.sheet-timer-btn')].find(b=>b.innerText.trim()==='1.5×').scrollIntoView({block:'center'});await wait(300)`); shot('10-sheet-speed'); await js(`[...document.querySelectorAll('.sheet-timer-btn')].find(b=>b.innerText.trim()==='1.5×').click();await wait(1200)`); await rate('song at 1.5x:', 8000);
  adb('shell', 'cmd', 'statusbar', 'expand-notifications'); await wait(2500); shot('11-song-notification'); adb('shell', 'cmd', 'statusbar', 'collapse');
  await close(); await book(); await js(`const b=[...document.querySelectorAll('.fab,.btn-primary')].find(e=>e.offsetParent);b.click();await wait(8000)`); await full(); await show('the book after a restart and a song'); await rate('it plays:', 8000); shot('12-book-again');
  log('--- a local file, 40 s long'); await close();
  x('python3', ['-c', "import wave,math,array;w=wave.open('try/t.wav','wb');w.setnchannels(2);w.setsampwidth(2);w.setframerate(44100);a=array.array('h');[a.extend([int(9000*math.sin(i*.06))]*2) for i in range(44100*40)];w.writeframes(a.tobytes())"]);
  adb('shell', 'mkdir', '-p', `/sdcard/Android/data/${ID}/files`); adb('push', 'try/t.wav', `/sdcard/Android/data/${ID}/files/t.wav`); fs.rmSync('try/t.wav');
  for (const s of [1, 2, 0.8]) log(`at ${s}x it ends after`, await js(`const I=window.__TAURI_INTERNALS__;let end;const done=new Promise(r=>end=r);const h=I.transformCallback(e=>{if(/TrackFinished|TrackAdvanced|Error/.test(e.payload.type))end(e.payload.type)});await inv('plugin:event|listen',{event:'audio://event',target:{kind:'Any'},handler:h});await inv('audio_set_speed',{speed:${s}});await inv('audio_play',{path:'/sdcard/Android/data/${ID}/files/t.wav',trackId:null,replayGainDb:null});const t=Date.now();const w=await Promise.race([done,wait(56000).then(()=>'nothing')]);return ((Date.now()-t)/1000).toFixed(1)+' s, '+w`));
};
try { await steps(); } catch (e) { log('FAILED', e.stack); try { shot('fail'); } catch {} process.exitCode = 1; }
fs.writeFileSync('try/logcat.txt', adb('logcat', '-d'));
log(fs.readFileSync('try/server.log', 'utf8').split('\n').filter((l) => l.startsWith('REPORT')).join('\n'));
process.exit(process.exitCode ?? 0);
