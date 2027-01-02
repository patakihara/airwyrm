/** An episode's times follow its podcast's speed: `node try/times.mjs times`. */
import { api, again, begin, click, closeAll, end, js, log, openPlayer, openQueue, openSpoken, phone, refs, result, rows, scene, shot, signIn, until, wait } from './lib.mjs';

/** As the app writes a length. */
const words = (s) => { const m = Math.max(1, Math.round(s / 60)); const h = Math.floor(m / 60); return [h && `${h} h`, m % 60 && `${m % 60} min`].filter(Boolean).join(' '); };
const secs = (t) => t.split(':').reduce((a, n) => a * 60 + Number(n), 0);
const near = (a, b, by = 2) => Math.abs(a - b) <= by;
const metas = () => js(`return [...document.querySelectorAll('li .name small')].filter(seen).map(e=>e.innerText.trim())`);
const times = () => js(`return [...document.querySelectorAll('.fullscreen-player .time')].filter(seen).map(e=>e.innerText.trim())`);
const choose = async (rate) => {
  await openPlayer();
  await js(`[...document.querySelectorAll('.fullscreen-player .mobile-header-btns button')].at(-1).click();await wait(1500)`);
  await click('.sheet-timer-btn', `${rate}×`, { exact: true, after: 1500 });
};

begin();
await signIn('try/new.apk');
const show = refs().show;
await api('PUT', `/api/subscriptions/${show}`).catch((e) => log(e.message));
await again();
const page = await api('GET', `/api/items/${show}`);
const { episodes } = page;
const open = () => openSpoken('Podcasts', page.title);
/** Every length in the list is that of the sound at this speed. */
async function listAt(rate, name) {
  await open();
  const seen = await metas();
  const all = episodes.filter((e) => e.duration).map((e) => words(e.duration / rate));
  const right = seen.filter((m) => all.some((w) => m.split(' • ').includes(w)));
  result(`the list at ${rate}x`, seen.length > 0 && right.length === seen.length, { seen: seen.slice(0, 5), expected: all.slice(0, 5), sound: episodes.slice(0, 5).map((e) => e.duration) });
  shot(name);
}
await scene('one', 'at 1x all is as long as the sound', async () => listAt(1, 'list-1x'));
let total;
await scene('playing', 'at 1.5x the player shows two thirds', async () => {
  await click('button.go', '', { nth: 1, after: 4000 });
  await until('it sounds', () => { const p = phone(); return [p.state === 'PLAYING' && p.at > 1, p]; }, 40000);
  await openPlayer();
  total = secs((await times())[1]);
  log('at 1x', await times());
  shot('player-1x');
  await choose(1.5);
  await until('the server keeps it', async () => { const all = await api('GET', '/api/speeds'); return [all.speeds.length === 1 && all.speeds[0].rate === 1.5, all]; });
  await openPlayer();
  const [at, of] = await times();
  result('the whole is two thirds', near(secs(of), total / 1.5), { total, of });
  result('so is the place', near(secs(at), phone().at / 1.5, 3), { at, phone: phone() });
  await wait(1000);
  const a = secs((await times())[0]); const from = Date.now(); await wait(12000);
  const b = secs((await times())[0]); const real = (Date.now() - from) / 1000;
  result('it counts one second a second', near(b - a, real, 1.6), { counted: b - a, real });
  shot('player-1.5x');
});
await scene('seek', 'a tap in the middle goes to the middle', async () => {
  const box = await js(`const e=document.querySelector('.fullscreen-player [role=slider]');const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]`);
  log('bar', box);
  await js(`const e=document.querySelector('.fullscreen-player [role=slider]');const r=e.getBoundingClientRect();const o={bubbles:true,cancelable:true,pointerId:1,clientX:r.x+r.width/2,clientY:r.y+r.height/2,button:0,buttons:1,isPrimary:true};e.setPointerCapture=()=>{};e.dispatchEvent(new PointerEvent('pointerdown',o));await wait(80);e.dispatchEvent(new PointerEvent('pointerup',{...o,buttons:0}))`);
  await wait(4000);
  const [at, of] = await times();
  result('the sound is at its middle', near(phone().at, total / 2, 25), { phone: phone(), total });
  result('and the time shown at its own', near(secs(at), secs(of) / 2, 20), { at, of });
});
await scene('queue', 'the queue has them too', async () => {
  await openQueue();
  const seen = await js(`return [...document.querySelectorAll('.queue-panel .track-duration,.queue-panel .length')].filter(seen).map(e=>e.innerText.trim())`);
  const all = episodes.filter((e) => e.duration).map((e) => e.duration / 1.5);
  result('each is an episode at 1.5x', seen.length > 0 && seen.every((t) => all.some((d) => near(secs(t), d))), { seen, all: all.slice(0, 6) });
  shot('queue');
});
await scene('lists', 'the podcast and the episode', async () => {
  await listAt(1.5, 'list-1.5x');
  await click('li button.row', '', { nth: 1, after: 2500 });
  log('episode page', await js(`return document.querySelector('.meta')?.innerText`));
  shot('episode');
});
await scene('elsewhere', 'a speed chosen on another device', async () => {
  const session = await api('GET', '/api/speeds');
  // as another device would have it kept
  log('kept', session, rows('SELECT * FROM speeds'));
  await js(`localStorage.removeItem('airwyrm_speeds')`);
  await again();
  await until('the list has it from the server', async () => { await open(); const seen = await metas(); return [seen[1]?.split(' • ').includes(words(episodes[1].duration / 1.5)), seen.slice(0, 3)]; }, 30000);
});
await scene('back', 'back at 1x', async () => { await closeAll(); await choose(1); await listAt(1, 'list-back'); });
end();
