/** Auralis's queue as a whole, on the emulator: `node try/queue.mjs music|away|spoken|update`. */
import {
  tab,
  PART, adb, again, agree, api, begin, clear, click, closeAll, counts, dialog, end, found, js, key, log, makeList, menuItem, nameOf, network,
  openAlbum, openList, openPlayer, openQueue, openSpoken, pausePage, phone, plays, ref, refs, result, resumePage, rowMenu, same, scene, screen,
  search, server, session, setSwitch, settings, shot, signIn, since, snapshot, start, stop, text, toasts, tracksOf, unsent, until,
  wait, waiting,
} from './lib.mjs';

const ALBUM = 'The Rise and Fall of a Midwest Princess';
let album, songs, book, show, episodes;
const fab = () => click('.mobile-fab-play', '', { after: 800 });
const inPlayer = (label, after = 1200) => click('.fullscreen-player .buttons button', label, { exact: true, after });
/** Next and Previous in the player, the second before the song is three seconds in. */
async function nextAndBack(what, next, back) {
  await openPlayer();
  await inPlayer('Next', 0);
  await until(`${what}, Next`, () => { const p = phone(); return [p.state === 'PLAYING' && p.title.startsWith(next) && p.at > 0.2, p]; });
  await inPlayer('Previous', 0);
  await plays(`${what}, Previous`, back);
  await closeAll();
}
const told = (within = 25000) => until('nothing waits to be told', () => { const waits = unsent(); return [waits.length === 0, waits]; }, within, true);
const mine = async () => (await snapshot()).following.filter((r) => !r.autoplay).map(nameOf);

async function known() {
  const names = refs();
  album = (await tracksOf(names.album)).map((t) => t.title);
  songs = await found();
  book = await api('GET', `/api/items/${names['four files']}`);
  show = await api('GET', `/api/items/${names.show}`);
  episodes = show.episodes;
  log('album', album.slice(0, 6), 'songs', songs.map((s) => s.title), 'episodes', episodes.map((e) => e.title));
}

async function begins() {
  begin();
  await signIn('try/new.apk', true);
  await start();
  await known();
  await settings({ showEveryonesLibrary: true, queueStyle: 'youtube', autoplay: { music: false, spoken: false } });
  await makeList('Road songs', songs.slice(0, 7).map((s) => s.ref));
  await again();
  await wait(6000);
  const status = await js(`return inv('auralis_status')`);
  result('the switch is on, and Auralis has the queue', status.server_queue && status.owns_queue, { server_queue: status.server_queue, owns_queue: status.owns_queue });
}

async function music() {
  await begins();
  const [first, second, third] = songs.map((s) => s.title);

  await scene('song', 'a song from the search, and Autoplay after it', async () => {
    await settings({ autoplay: { music: true } });
    await search();
    shot('search');
    await click('.item-row', second, { after: 300 });
    await plays('song from search', second);
    let next;
    await until('Autoplay has picked what follows', async () => { const s = await snapshot(); next = s.following[0]; return [next?.autoplay, s.following.slice(0, 3).map(nameOf)]; });
    await plays('Autoplay’s pick follows by itself', next.title, { within: 45000 });
    await settings({ autoplay: { music: false } });
  });

  await scene('album', 'an album', async () => {
    await openAlbum(ALBUM);
    const before = counts();
    await fab();
    await plays('album', album[0]);
    await agree('album');
    await plays('album, the second follows by itself', album[1], { within: 45000 });
    await plays('album, the third follows by itself', album[2], { within: 45000 });
    key('pause');
    await until('pause', () => { const p = phone(); return [p.state === 'PAUSED', p]; });
    await told();
    await wait(1500);
    const { history, home, jellyfin } = since(before);
    const ids = (await tracksOf(refs().album)).map((t) => t.ref.id);
    // What played before the album is in it too.
    const heard = history.filter((h) => ids.includes(h.id));
    result('two songs heard to the end are in the history once each', same(heard.map((h) => h.id), ids.slice(0, 2)) && heard.every((h) => !h.skipped), history.map((h) => [ids.indexOf(h.id), h.skipped]));
    result('and for Home once each', [0, 1].every((i) => home.filter((h) => h.id === `jellyfin:${ids[i]}` && !h.skipped && h.planned).length === 1), home.map((h) => [ids.indexOf(h.id.slice(9)), h.played_ms, h.skipped, h.planned]));
    result('and told to Jellyfin once each', [0, 1, 2].every((i) => jellyfin.filter((c) => c.id === ids[i]).length === 1), jellyfin.map((c) => ids.indexOf(c.id)));
    key('play');
    await until('play', () => { const p = phone(); return [p.state === 'PLAYING', p]; });
    await nextAndBack('album', album[3], album[2]);
    await agree('after Previous');
    await click('.mobile-mini-player .next-btn');
    await plays('album, Next after Previous', album[3]);
  });

  await scene('playlist', 'a playlist', async () => {
    await openList('Road songs');
    await fab();
    await plays('playlist', first);
    await agree('playlist');
    await click('.mobile-mini-player .next-btn');
    await plays('playlist, Next', second);
    await plays('playlist, the third follows by itself', third, { within: 45000 });
    await nextAndBack('playlist', songs[3].title, third);
  });

  for (const style of ['youtube', 'spotify', 'auralis']) await scene(style, `Play Next and Play Last in the style ${style}`, async () => {
    await settings({ queueStyle: style });
    await clear();
    await again();
    await openAlbum(ALBUM);
    await click('.track-row', album[0]);
    await plays(`${style}: the album`, album[0]);
    const [next, last, later] = [songs[3].title, songs[4].title, songs[5].title];
    await search();
    const put = async (title, how) => {
      await rowMenu('.item-row', title);
      if (title === next) shot(`${style} menu`);
      await menuItem(how);
      log('said', await toasts());
    };
    await put(next, 'Play Next');
    await put(later, 'Play Next');
    await put(last, 'Play Last');
    await agree(`${style}: after both`);
    const s = await server();
    const rest = album.slice(1);
    const expected = { youtube: [later, next, ...rest, last], spotify: [later, next, last, ...rest], auralis: [next, later, ...rest, last] }[style];
    const now = await mine();
    // The styles of YouTube Music and Spotify have the newest first. The first songs may have gone by meanwhile.
    const from = expected.indexOf(now[0]);
    result(`${style}: they stand where the style has them`, s.style === style && from >= 0 && same(now, expected.slice(from)), { now: now.slice(0, 5), last: now.at(-1), user: s.music.user.slice(0, 4), context: s.music.context.slice(0, 2), line: s.music.line });
    await openQueue();
    shot(`${style} queue`);
    log('queue page', await js(`return document.querySelector('.queue-panel')?.innerText.replace(/\\n+/g,' | ').slice(0,700)`));
    await closeAll();
    const coming = await mine();
    await click('.mobile-mini-player .next-btn');
    await plays(`${style}: what was put next plays`, coming[0]);
    await click('.mobile-mini-player .next-btn');
    await plays(`${style}: then what follows it`, coming[1]);
    await agree(`${style}: in the end`);
  });

  await scene('whole', 'a whole playlist put next and last in the style auralis', async () => {
    await settings({ queueStyle: 'auralis' });
    await clear();
    await openAlbum(ALBUM);
    await click('.track-row', album[9]);
    await plays('the album from its tenth', album[9]);
    await openList('Road songs');
    await click('.mobile-action-left button', 'More', { after: 900 });
    shot('playlist menu');
    await menuItem('Play Next');
    log('said', await toasts());
    await agree('a playlist put next');
    const list = songs.slice(0, 7).map((s) => s.title);
    const now = await mine();
    result('the list follows the rest of the album', same(now, [...album.slice(album.indexOf(now[0])), ...list]), now);
    await openList('Road songs');
    await click('.mobile-action-left button', 'More', { after: 900 });
    await menuItem('Play Last');
    log('said', await toasts());
    await agree('a playlist put last');
    result('and once more at the end', same((await mine()).slice(-14), [...list, ...list]), await mine());
    await openQueue();
    shot('playlist put next and last, queue');
  });

  await scene('queue', 'the queue page: a jump, a removal, shuffle and Clear', async () => {
    await settings({ queueStyle: 'auralis' });
    await clear();
    await openAlbum(ALBUM);
    await click('.track-row', album[0]);
    await plays('the album again', album[0]);
    await openQueue();
    await click('.layers .row .jump', `Play ${album[4]}`).catch(() => click('.layers .row .jump', album[4]));
    await plays('a jump in the queue page', album[4]);
    await agree('after the jump');
    await click('.layers .row .remove', album[5]);
    await until('a removed song is gone from the server', async () => { const s = await server(); return [!waiting(s.music).includes(album[5]), waiting(s.music).slice(0, 3)]; });
    await openPlayer();
    await click('.fullscreen-player .shuffle-repeat', 'Shuffle');
    await until('shuffle is on at the server', async () => { const s = await server(); return [s.shuffle, waiting(s.music)]; });
    await agree('shuffled');
    const mixed = await mine();
    result('shuffle changed the order and lost nothing', !same(mixed, album.slice(6)) && same([...mixed].sort(), album.slice(6).sort()), mixed);
    await openQueue();
    shot('shuffled queue');
    await openPlayer();
    await inPlayer('Next');
    await plays('Next while shuffled', mixed[0]);
    await openPlayer();
    await click('.fullscreen-player .shuffle-repeat', 'Shuffle');
    await until('shuffle is off at the server', async () => { const s = await server(); return [!s.shuffle, waiting(s.music)]; });
    await agree('shuffle off');
    log('order after', await mine());
    await openQueue();
    const before = (await snapshot()).currents.music.title;
    // The page waits for the answer to its question.
    void js(`setTimeout(()=>document.querySelector('.queue-panel .clear-btn').click(),50)`);
    await wait(1800);
    shot('clear asks');
    await dialog('OK');
    await until('Clear empties the queue on both', async () => { const s = await server(); return [waiting(s.music).length === 0 && (await mine()).length === 0, waiting(s.music)]; });
    result('and what plays goes on', (await snapshot()).currents.music.title === before && phone().state === 'PLAYING', [before, phone()]);
    shot('cleared');
  });
}

/** Which of the album's songs the library has as files, known as Auralis's still. */
const onPhone = () => js(`return (await inv('get_tracks_paginated',{limit:500,offset:0})).filter(t=>t.local_src&&t.external_id?.startsWith('jellyfin:')).map(t=>t.title)`);

async function away() {
  await begins();
  const list = songs.slice(0, 7).map((s) => s.title);
  await scene('asleep', 'the screen off and the page stopped, five streamed songs', async () => {
    await openList('Road songs');
    await wait(500);
    const before = counts();
    await fab();
    await plays('the playlist', list[0]);
    await pausePage();
    screen(false);
    log('screen', adb('shell', 'dumpsys power | grep mWakefulness=').trim());
    const seen = [phone().title];
    for (const title of list.slice(1, 6)) {
      const ok = await plays(`asleep, ${title}`, title, { within: 45000, picture: false });
      if (!ok) break;
      seen.push(phone().title);
    }
    result('five songs followed each other with the page stopped', seen.length === 6, seen);
    log('history while asleep', since(before).history.length);
    const { home } = since(before);
    result('each was counted for Home once', list.slice(0, 5).every((_, i) => home.filter((h) => h.id === `ytmusic:${songs[i].ref.id}` && !h.skipped).length === 1), home.map((h) => [h.id, h.played_ms, h.skipped]));

    log('\n── the buttons outside the page, still asleep');
    key('next');
    await until('asleep, next', () => { const p = phone(); return [p.state === 'PLAYING' && p.title.startsWith(list[6]) && p.at > 0.2, p]; });
    key('previous');
    await plays('asleep, previous', list[5], { picture: false });
    await wait(3000);
    key('previous');
    await until('asleep, previous again starts the song anew', () => { const p = phone(); return [p.title.startsWith(list[5]) && p.at < 2.5, p]; }, 4000);
    key('pause');
    await until('asleep, pause', () => { const p = phone(); return [p.state === 'PAUSED', p]; });
    const [a] = [phone(), await wait(2500)];
    result('and it stands still', phone().at === a.at, [a, phone()]);
    key('play');
    await until('asleep, play goes on from there', () => { const p = phone(); return [p.state === 'PLAYING' && p.at >= a.at && p.title === a.title, p]; });
    key('play-pause');
    await until('asleep, the one button pauses', () => { const p = phone(); return [p.state === 'PAUSED', p]; });
    key('play-pause');
    await until('and plays', () => { const p = phone(); return [p.state === 'PLAYING', p]; });
    screen(true);
    await wait(1500);
    shot('lock screen or app');
    await resumePage();
    await wait(2500);
    await until('awake, the page shows what plays', async () => { const shown = await js(`return document.querySelector('.mobile-mini-player .track-title')?.textContent`); return [phone().title.startsWith(shown), [shown, phone().title]]; });
    shot('awake');
  });

  await scene('offline', 'without a network', async () => {
    screen(true);
    await settings({ queueStyle: 'auralis' });
    await openAlbum(ALBUM);
    await click('.mobile-icon-action', 'Download', { after: 500 });
    await until('the album is on the phone', async () => { const saved = await onPhone(); return [saved.length === album.length, saved.length]; }, 90000);
    const twice = await js(`const all=(await inv('get_tracks_paginated',{limit:500,offset:0})).map(t=>t.title);return all.filter((t,i)=>all.indexOf(t)!==i&&${JSON.stringify(album)}.includes(t))`);
    result('and each song is there once', twice.length === 0, twice);
    shot('downloaded');
    await click('.track-row', album[0]);
    await plays('offline: the album begins', album[0]);
    await told();
    const before = counts();
    network(false);
    await wait(2000);
    log('ping', adb('shell', 'ping -c1 -W2 10.0.2.2 >/dev/null 2>&1; echo $?').trim());
    await plays('offline, the second follows', album[1], { within: 45000, onServer: false });
    // Changes meanwhile: one is taken out, one is put next, one is put last.
    await openQueue();
    await click('.layers .row .remove', album[4]);
    shot('offline queue');
    await openAlbum(ALBUM);
    await rowMenu('.track-row', album[8]);
    await menuItem('Play Next');
    log('said', await toasts());
    await rowMenu('.track-row', album[1]);
    await menuItem('Play Last');
    log('said', await toasts());
    await plays('offline, what was put next plays', album[8], { within: 45000, onServer: false });
    await plays('offline, then the album goes on', album[2], { within: 45000, onServer: false });
    const s = await server();
    result('the server heard nothing of it yet', s.music.now === album[0], s.music.now);
    log('waits to be told', unsent());
    network(true);
    await until('all is told once the network is back', () => { const waits = unsent(); return [waits.length === 0, waits]; }, 90000);
    await until('and what plays is the server’s current', async () => { const now = await server(); return [now.music.now === (await snapshot()).currents.music.title, now.music.now]; }, 30000);
    await agree('back online');
    const now = await mine();
    result('the queue has the changes', !now.includes(album[4]) && now.at(-1) === album[1], now);
    const { history } = since(before);
    const ids = (await tracksOf(refs().album)).map((t) => t.ref.id);
    const at = (id) => album[ids.indexOf(id)];
    result('the history has what was heard, once and in its order', same(history.slice(0, 3).map((h) => at(h.id)), [album[0], album[1], album[8]]) && history.every((h) => !h.skipped), history.map((h) => [at(h.id), h.skipped]));
    await wait(4000);
    const { home: later, jellyfin } = since(before);
    result('each counts for Home once', [0, 1, 8].every((i) => later.filter((h) => h.id === `jellyfin:${ids[i]}` && !h.skipped).length === 1), later.map((h) => [at(h.id.slice(9)), h.played_ms, h.skipped]));
    result('and at Jellyfin once', [0, 1, 8].every((i) => jellyfin.filter((c) => c.id === ids[i]).length === 1), jellyfin.map((c) => at(c.id)));
  });

  await scene('mixed', 'without a network, songs in between that are not on the phone', async () => {
    const library = await tracksOf(refs().album);
    // One that has not been heard yet: what was streamed once may be in the app's cache.
    const beyond = songs[7];
    await makeList('Mixed songs', [library[9].ref, library[10].ref, beyond.ref, library[11].ref, library[12].ref]);
    await again();
    await wait(8000);
    result('after a start the album is on the phone still', (await onPhone()).length === album.length, (await onPhone()).length);
    await clear();
    await openList('Mixed songs');
    await fab();
    await plays('mixed: the list begins', album[9]);
    await told();
    network(false);
    await plays('mixed, offline: the second', album[10], { within: 45000, onServer: false });
    await plays('mixed, offline: the next on the phone', album[11], { within: 60000, onServer: false });
    shot('mixed offline');
    await openQueue();
    shot('mixed offline queue');
    const kept = await mine();
    result('the one passed over is still to come', kept.includes(beyond.title), kept);
    network(true);
    await until('mixed: all is told', () => { const waits = unsent(); return [waits.length === 0, waits]; }, 90000);
    await agree('mixed: back online');
    result('and the server has it to come', waiting((await server()).music).includes(beyond.title), waiting((await server()).music));
  });

  await scene('reopened', 'opened without a network', async () => {
    const was = await snapshot();
    key('pause');
    await wait(3000);
    network(false);
    await again();
    await until('offline start: the queue is there', async () => { const now = await snapshot(); return [now?.currents.music?.title === was.currents.music.title, nameOf(now?.currents.music)]; });
    shot('offline start');
    network(true);
    await wait(12000);
    await agree('online again');
  });
}

async function spoken() {
  await begins();
  const [one, two] = [episodes[0].title, episodes[1].title];
  await scene('podcast', 'a podcast over music, and back', async () => {
    await openAlbum(ALBUM);
    await click('.track-row', album[3]);
    await plays('music', album[3]);
    await wait(5000);
    await openSpoken('Podcasts', show.title);
    shot('podcast page');
    await click('.page .go', `Play ${two}`).catch(() => click('.page .go', two));
    await plays('the episode', two, { queue: 'spoken' });
    const left = (await server()).music;
    result('the music waits where it was', left.now === album[3] && left.at > 3, left.now + ' at ' + left.at);
    await js(`return inv('auralis_queue',{tap:{type:'seek',to:900}})`);
    await until('a seek in the episode', () => { const p = phone(); return [p.state === 'PLAYING' && p.at >= 900 && p.at < 960, p]; });
    key('fast-forward');
    await until('30 s forward from outside', () => { const p = phone(); return [p.at >= 930, p]; }, 8000);
    await wait(7000);
    const at = phone().at;
    await openQueue();
    shot('queue over music');
    log('queue page', await js(`return document.querySelector('.queue-panel')?.innerText.replace(/\\n+/g,' | ').slice(0,500)`));
    log('killed at', at);
    await again();
    await until('killed and reopened: the episode is there, paused, at its place', async () => { const now = await snapshot(); return [now?.active === 'spoken' && nameOf(now.currents.spoken) === two && !now.playing && Math.abs(now.position - at) < 12, [nameOf(now?.currents.spoken), now?.position]]; });
    await tab('Home');
    await wait(1500);
    shot('home after the start');
    await click('.mobile-mini-player .play-pause-btn');
    await plays('the episode goes on', two, { queue: 'spoken' });
    result('from its place', Math.abs(phone().at - at) < 20, [phone().at, at]);
    await openQueue();
    await click('.queue-panel .other button', 'Resume music');
    await plays('Resume music', album[3]);
    result('the music goes on from its place', phone().at >= left.at - 1.5 && phone().at < left.at + 12, [phone().at, left.at]);
    await agree('music again');
    await openQueue();
    shot('queue over the podcast');
    await click('.queue-panel .other button', 'Resume');
    await plays('Resume the podcast', two, { queue: 'spoken' });
    result('the episode from its place', phone().at > at - 5, [phone().at, at]);
  });

  const { chapters } = book;
  const play = async () => {
    await openSpoken('Audiobooks', book.title);
    // The button pauses a book that plays.
    if (!(phone().state === 'PLAYING' && phone().title.startsWith(book.title))) await click('.page .fab', '', { after: 500 });
  };
  const seek = (to) => js(`return inv('auralis_queue',{tap:{type:'seek',to:${to}}})`);
  const chapterIs = (what, i, within = 30000) => until(what, async () => { const [now, s, p] = [await snapshot(), await server(), phone()]; return [now.currents.spoken?.chapter === i && s.spoken.now?.endsWith(`#${i}`) && now.playing && p.state === 'PLAYING' && p.title.startsWith(book.title), { phone: nameOf(now.currents.spoken), at: now.position, server: s.spoken.now, android: p }]; }, within);
  await scene('book', 'a book of several files and chapters', async () => {
    log('chapters', chapters.map((c) => [c.title, Math.round(c.start)]));
    await play();
    await chapterIs('the book begins', 0);
    shot('book');
    await chapterIs('into the next chapter by itself, in the same file', 1, 45000);
    const before = counts();
    key('rewind');
    await chapterIs('15 s back, over the start of the chapter', 0, 10000);
    let p = phone();
    result('to 15 s before', p.at > chapters[1].start - 16 && p.at < chapters[1].start, p);
    result('that is no play', since(before).history.length === 0, since(before).history);
    await agree('after 15 s back');
    await seek(chapters[1].end - 8);
    await chapterIs('a seek into the second chapter', 1);
    await chapterIs('into the next file by itself', 2, 30000);
    p = phone();
    result('the sound goes on there', p.at >= chapters[2].start - 1 && p.at < chapters[2].start + 12, [p, chapters[2].start]);
    key('rewind');
    await chapterIs('15 s back, over the start of the file', 1, 10000);
    p = phone();
    result('to 15 s before that', p.at > chapters[2].start - 16 && p.at < chapters[2].start, p);
    await chapterIs('and into the next file again', 2, 30000);
    await agree('in the third chapter');
    log('the server counts as played', counts().history.filter((h) => h.queue === 'spoken').map((h) => [h.id.slice(0, 6), h.chapter, h.skipped]));
  });
  await scene('put', 'an episode put next over the book', async () => {
    await play();
    await wait(2500);
    await seek(chapters[2].start + 20);
    await chapterIs('the book in its third chapter', 2);
    await openSpoken('Podcasts', show.title);
    await click('.page li button.more', '', { after: 900 });
    shot('episode menu');
    await menuItem('Play Next');
    log('said', await toasts());
    await agree('an episode put next');
    await openQueue();
    shot('episode put next over a book');
    log('queue page', await js(`return document.querySelector('.queue-panel')?.innerText.replace(/\\n+/g,' | ').slice(0,500)`));
    await seek(chapters[2].end - 8);
    const episode = (await snapshot()).following[0].title;
    await plays('the episode after the chapter', episode, { queue: 'spoken' });
    // The test server plays the one recorded episode for each, which is the longest.
    const long = Math.max(...episodes.map((e) => e.duration));
    await seek(Math.floor(long - 9));
    await chapterIs('then the book goes on with its next chapter', 3, 60000);
    result('from that chapter’s start', phone().at >= chapters[3].start - 1 && phone().at < chapters[3].start + 15, [phone(), chapters[3].start]);
    await openPlayer();
    shot('book in the player');
    await agree('the book again');
    log('listening records opened', counts().abs.filter((c) => c.call === 'play').map((c) => c.id.slice(-20)));
  });
  await scene('over', 'an episode played over a chapter, and the book after it', async () => {
    await play();
    await wait(2500);
    await seek(chapters[3].start + 30);
    await chapterIs('in the fourth chapter', 3);
    await wait(4000);
    const at = phone().at;
    const was = (await server()).spoken;
    await openSpoken('Podcasts', show.title);
    await click('.page .go', two);
    await plays('the episode at once', two, { queue: 'spoken' });
    const s = await server();
    log('before', was, 'after', s.spoken);
    await openQueue();
    shot('the book behind the episode');
    log('queue page', await js(`return document.querySelector('.queue-panel')?.innerText.replace(/\\n+/g,' | ').slice(0,500)`));
    await agree('the book waits');
    const goesOn = (await mine())[0];
    if (goesOn?.endsWith('#3')) {
      await seek(Math.floor(episodes[1].duration - 9));
      await chapterIs('the book goes on where it was cut short', 3, 60000);
      result('from its place', Math.abs(phone().at - at) < 15, [phone().at, at]);
    } else log('what follows instead', goesOn);
    await stopAndReopen('book');
  });
  async function stopAndReopen(what) {
    const [was, p] = [await snapshot(), phone()];
    await again();
    await until(`${what}: the place is kept over the app's end`, async () => { const now = await snapshot(); return [nameOf(now?.currents.spoken) === nameOf(was.currents.spoken) && Math.abs(now.position - p.at) < 12, [nameOf(now?.currents.spoken), now?.position, p.at]]; });
  }
}

/** The switch off, as the app is released: it plays by Audion's own queue. */
async function off() {
  begin();
  await signIn('try/new.apk');
  await start();
  await known();
  await settings({ showEveryonesLibrary: true, autoplay: { music: false, spoken: false } });
  await makeList('Road songs', songs.slice(0, 7).map((s) => s.ref));
  await again();
  await wait(6000);
  const own = { onServer: false };
  const status = await js(`return inv('auralis_status')`);
  result('the switch is off', !status.server_queue && !status.owns_queue, { server_queue: status.server_queue });
  const [first, second, third] = songs.map((s) => s.title);
  await scene('song', 'off: a song from the search', async () => {
    await search();
    await click('.item-row', second, { after: 300 });
    await plays('off: song from search', second, own);
    await rowMenu('.item-row', third);
    shot('off menu');
    const items = await js(`return [...document.querySelectorAll('.context-menu .menu-item-label')].map(e=>e.textContent)`);
    result('off: the menu has Add to Queue alone', items.includes('Add to Queue') && !items.includes('Play Next'), items);
    await menuItem('Add to Queue');
    await closeAll();
    await click('.mobile-mini-player .next-btn');
    await plays('off: what was added plays next', third, own);
  });
  await scene('album', 'off: an album', async () => {
    const before = counts();
    await openAlbum(ALBUM);
    await click('.track-row', album[0]);
    await plays('off: album', album[0], own);
    await plays('off: the second follows by itself', album[1], { within: 45000, ...own });
    await openPlayer();
    await inPlayer('Next', 0);
    await plays('off: Next', album[2], own);
    await openQueue();
    shot('off queue');
    await closeAll();
    key('pause');
    await until('off: pause from outside', () => { const p = phone(); return [p.state === 'PAUSED', p]; });
    key('play');
    await until('off: play from outside', () => { const p = phone(); return [p.state === 'PLAYING', p]; });
    key('next');
    await plays('off: next from outside', album[3], own);
    await wait(4000);
    const { home, jellyfin } = since(before);
    const ids = (await tracksOf(refs().album)).map((t) => t.ref.id);
    result('off: a song heard to its end counts for Home once', home.filter((h) => h.id === `jellyfin:${ids[0]}` && !h.skipped).length === 1, home.map((h) => [ids.indexOf(h.id.slice(9)), h.skipped]));
    result('off: and at Jellyfin', jellyfin.filter((c) => c.id === ids[0]).length === 1, jellyfin.map((c) => ids.indexOf(c.id)));
  });
  await scene('playlist', 'off: a playlist', async () => {
    await openList('Road songs');
    await fab();
    await plays('off: playlist', first, own);
    await plays('off: playlist, the next by itself', second, { within: 45000, ...own });
  });
  await scene('spoken', 'off: a podcast, a book, and a start anew', async () => {
    await openSpoken('Podcasts', show.title);
    await click('.page .go', episodes[1].title);
    await plays('off: episode', episodes[1].title, own);
    await openSpoken('Audiobooks', book.title);
    await click('.page .fab', '', { after: 500 });
    await until('off: book', () => { const p = phone(); return [p.state === 'PLAYING' && p.title.startsWith(book.title.slice(0, 11)) && p.at > 0.5, p]; }, 30000);
    shot('off book');
    await wait(12000);
    const at = phone().at;
    await again();
    await click('.mobile-mini-player .play-pause-btn');
    await until('off: the book from its place after a start', () => { const p = phone(); return [p.state === 'PLAYING' && Math.abs(p.at - at) < 25 && p.at > 3, [p, at]]; }, 30000);
    await openAlbum(ALBUM);
    await click('.track-row', album[5]);
    await plays('off: a song after the book', album[5], own);
  });
}

async function update() {
  begin();
  await signIn('try/old.apk');
  await start();
  await known();
  await settings({ showEveryonesLibrary: true, queueStyle: 'auralis', autoplay: { music: false, spoken: false } });
  await again();
  await wait(6000);
  await scene('update', 'an update over the released version', async () => {
    log('old', adb('shell', `dumpsys package io.github.patakihara.player | grep -m1 versionName`).trim());
    await openAlbum(ALBUM);
    await click('.track-row', album[2]);
    await plays('released: the album', album[2], { onServer: false });
    await wait(7000);
    await click('.mobile-mini-player .play-pause-btn');
    await until('released: paused', () => { const p = phone(); return [p.state === 'PAUSED', p]; });
    const at = phone().at;
    await wait(4000);
    shot('released, paused');
    stop();
    log('update', adb('install', '-r', '-g', 'try/new.apk').trim());
    await start();
    await wait(4000);
    const bar = () => js(`return [...document.querySelectorAll('.mobile-mini-player .track-title,.mobile-mini-player .mini-progress-fill')].map(e=>e.textContent||e.style.width)`);
    result('updated, the switch off: signed in still, the song is there', (await js(`return inv('auralis_status')`)).signed_in && (await bar())[1] === album[2], await bar());
    shot('updated, switch off');
    await click('.mobile-mini-player .play-pause-btn');
    await plays('updated, the switch off: it plays on', album[2], { onServer: false });
    await click('.mobile-mini-player .next-btn');
    await plays('updated, the switch off: Next', album[3], { onServer: false });
    await wait(5000);
    await click('.mobile-mini-player .play-pause-btn');
    await wait(4000);
    const left = phone().at;
    setSwitch(true);
    await start();
    await until('the switch on: Auralis has the queue that was saved, paused at its place', async () => { const now = await snapshot(); return [now?.currents.music?.title === album[3] && !now.playing && Math.abs(now.position - left) < 6, [nameOf(now?.currents.music), now?.position, left, at]]; });
    await agree('the saved queue', 40000);
    const now = await mine();
    result('all that followed is there', same(now, album.slice(4)), now);
    await openQueue();
    shot('the saved queue');
    await closeAll();
    await click('.mobile-mini-player .play-pause-btn');
    await plays('it plays on', album[3]);
    await plays('and into the next by itself', album[4], { within: 45000 });
    await again();
    await until('and is Auralis’s after another start', async () => { const s = await snapshot(); return [s?.currents.music?.title === album[4], nameOf(s?.currents.music)]; });
  });
}

try { await { music, away, spoken, update, off }[PART](); } catch (e) { result(`the part ${PART}`, false, [e.stack.slice(0, 600), await text()]); shot('fail'); }
end();
