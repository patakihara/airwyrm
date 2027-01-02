/** A podcast through phone calls: `node try/calls.mjs old|new`, which is the app it tries. */
import { PART, adb, again, api, begin, click, end, key, log, openSpoken, phone, refs, result, scene, shot, signIn, until, wait } from './lib.mjs';

const dial = (...a) => adb('emu', 'gsm', ...a, '5551234');
const mode = () => /mMode\s*[=:]\s*(\w+)|- mode \(internal\) = (\w+)/i.exec(adb('shell', 'dumpsys', 'audio'))?.slice(1).find(Boolean) ?? '?';
const focus = () => { const all = adb('shell', 'dumpsys', 'audio'); const at = all.indexOf('Audio Focus stack'); return all.slice(at, at + 900).split('\n').filter((l) => /pack:/.test(l)).map((l) => `${/pack: (\S+)/.exec(l)?.[1]} ${/gain: (\S+)/.exec(l)?.[1]} ${/loss: (\S+)/.exec(l)?.[1]}`); };
/** Looks every second. What it saw, and how far the podcast got. */
async function look(what, ms) {
  const from = phone().at; const seen = [];
  for (const t = Date.now(); Date.now() - t < ms; await wait(700)) seen.push([((Date.now() - t) / 1000).toFixed(1), phone().state, phone().at, mode(), focus()]);
  log(what, ''); seen.forEach((s) => log('   ', s));
  return { moved: Math.round((phone().at - from) * 10) / 10, states: [...new Set(seen.map((s) => s[1]))], modes: [...new Set(seen.map((s) => s[3]))] };
}
const sounds = (what) => until(`${what}: it plays`, async () => { const a = phone(); await wait(1500); const b = phone(); return [b.state === 'PLAYING' && b.at > a.at, b]; }, 20000);
const through = async (what) => { const seen = await look(what, 15000); result(`${what}: it stays where it was`, seen.moved < 1.5, seen); };

begin();
await signIn(`try/${PART}.apk`);
const show = refs().show;
await api('PUT', `/api/subscriptions/${show}`).catch((e) => log(e.message));
await again();
const page = await api('GET', `/api/items/${show}`);
await scene('play', 'an episode is played', async () => {
  await openSpoken('Podcasts', page.meta?.title ?? page.title ?? '');
  await click('button.go', '', { nth: 1, after: 4000 });
  if (!await sounds('at first')) end();
});
await scene('answered', 'a call that is answered', async () => {
  dial('call'); await wait(3000); await through('while it rings');
  dial('accept'); await wait(1500); shot('in call'); await through('in the call');
  dial('cancel'); await sounds('after the call');
});
await scene('missed', 'a call that is not answered', async () => {
  dial('call'); await wait(2500); await through('while it rings');
  dial('cancel'); await sounds('after it');
});
await scene('silent', 'an answered call with the ringer off', async () => {
  adb('shell', 'cmd', 'notification', 'set_dnd', 'off'); adb('shell', 'cmd', 'audio', 'set-ringer-mode', 'VIBRATE');
  dial('call'); await wait(2500); log('while it rings', await look('rings without a sound', 6000));
  dial('accept'); await wait(1500); await through('in the call');
  dial('cancel'); await sounds('after the call');
  adb('shell', 'cmd', 'audio', 'set-ringer-mode', 'NORMAL');
});
const app = async (steps) => { adb('shell', 'am', 'start', '-n', 'test.call/.Call', '--es', 'do', steps); await wait(1500); };
/** What the phone says it is in, and whom by. */
const modes = () => adb('shell', 'dumpsys', 'audio').split('\n').filter((l) => /\bmode\b.*(NORMAL|CALL|COMMUNICATION|RING)/i.test(l)).slice(0, 6).map((l) => l.trim());
await scene('app', 'a call in an app that gives the sound back at once', async () => {
  log(adb('install', '-g', 'try/call.apk').trim());
  await app('focus,mode'); log('mode', modes());
  await through('the call begins');
  await app('unfocus'); log('mode', modes());
  await through('the sound is given back in the call');
  await app('end'); await sounds('after the call');
});
await scene('no focus', 'a call in an app that never asks for the sound', async () => {
  await app('mode'); await through('in the call');
  await app('end'); await sounds('after the call');
});
await scene('hand', 'played and paused by hand during an app call', async () => {
  await app('focus,mode');
  key('play'); await sounds('played by hand');
  key('pause'); await wait(1500);
  await app('unfocus'); await through('paused by hand');
  await app('end'); await wait(4000);
  result('what was paused by hand stays so after the call', phone().state !== 'PLAYING', phone());
  key('play'); await sounds('played again');
});
await scene('by hand', 'paused before the call', async () => {
  key('pause'); await wait(1500);
  dial('call'); await wait(2500); dial('accept'); await wait(4000); dial('cancel'); await wait(4000);
  result('it does not start by itself', phone().state !== 'PLAYING', phone());
});
end();
