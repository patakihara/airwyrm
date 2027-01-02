import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { addMessages, locale } from 'svelte-i18n';
import en from '$lib/i18n/locales/en.json';
import type { Track } from '$lib/api/tauri';
import type { Adopted, Frame, Handed, Row, Snapshot, Tap } from './player';

addMessages('en', en);
void locale.set('en');

const { rust, spies, network } = vi.hoisted(() => {
    const none = () => vi.fn(async () => {});
    const kept = new Map<string, string>();
    vi.stubGlobal('localStorage', {
        getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value),
        removeItem: (key: string) => kept.delete(key),
    });
    return {
        network: { tell: (_: boolean) => {} },
        /** What the Rust side has and gets. */
        rust: {
            now: null as unknown, library: [] as unknown[], taps: [] as unknown[], asked: [] as string[][],
            asides: [] as boolean[], loudness: [] as unknown[], speeds: [] as unknown[],
            /** What it hands over, and what the engine then has. Each answers once the test lets it. */
            handed: null as unknown, adopted: null as unknown, lets: null as Promise<void> | null,
            /** What it is asked, but for taps, in order. */
            did: [] as string[],
            tell: (_: { payload: unknown }) => {},
            takeBack: () => {},
            broke: () => {},
            givesUp: (_: { payload: unknown }) => {},
            direct: (_: { payload: unknown }) => {},
            /** Audion's own queue at its end asks the server what follows an episode. */
            follows: null as Promise<void> | null,
            /** The answer to what plays of a book or an episode. */
            plans: null as Promise<void> | null,
        },
        spies: {
            recordTrackPlay: none(), recordRecentPlayContext: vi.fn(), start: vi.fn(), stop: vi.fn(),
            listenbrainz: none(), nowPlaying: none(), scrobble: none(), addToast: vi.fn(), metadata: none(),
        },
    };
});
vi.mock('@tauri-apps/api/core', () => ({
    convertFileSrc: (path: string) => path,
    isTauri: () => true,
    invoke: vi.fn(async (command: string, given: { tap: unknown; keys: string[]; clear: boolean }) => {
        if (command === 'auralis_queue') rust.taps.push(given.tap);
        else if (/^(audio_(play|pause|resume|stop|preload)|player_|auralis_(learn|online|elsewhere|queue_(aside|hand)))/.test(command)) rust.did.push(command);
        if (command === 'auralis_out_of_sight') rust.did.push(`${command} ${(given as unknown as { on: boolean }).on}`);
        if (command === 'auralis_queue_hand_over') {
            await rust.lets;
            return rust.handed;
        }
        if (command === 'auralis_queue_handed_over') return rust.adopted;
        if (command === 'auralis_queue_now') return rust.now;
        if (command === 'auralis_queue_aside') rust.asides.push(given.clear);
        if (command === 'auralis_queue_loudness') rust.loudness.push((given as unknown as { loudness: unknown }).loudness);
        if (command === 'auralis_speed') rust.speeds.push((given as unknown as { speed: unknown }).speed);
        if (command === 'auralis_status') return { server: '', signed_in: false, owns_queue: false };
        if (command === 'auralis_play') {
            await rust.plans;
            const { item } = given as unknown as { item: string };
            const url = `http://127.0.0.1:1/api/media/${item}/tracks/0?item=${item}&at=0`;
            return {
                meta: { title: item, sub: 'The show', art: null, variant: 'spoken' }, chapters: [], startAt: 61,
                tracks: [{ url, mime: 'audio/mpeg', duration: 900, offset: 0 }],
                speed: { of: { source: 'abs', id: 'show' }, rate: 1.5 },
            };
        }
        if (command === 'auralis_request') {
            rust.did.push((given as unknown as { path: string }).path);
            await rust.follows;
            const next = { ref: { source: 'abs', id: 'ep2' }, kind: 'episode', title: 'ep2', sub: 'The show', art: null, progress: null };
            return { status: 200, body: { items: [next] } };
        }
        if (command === 'auralis_queue_tracks') {
            rust.asked.push(given.keys);
            return rust.library.filter((track) => given.keys.includes((track as Track).external_id!));
        }
        return null;
    }),
}));
vi.mock('@tauri-apps/api/event', () => ({
    listen: vi.fn(async (name: string, heard: typeof rust.tell) => {
        if (name === 'auralis-queue') rust.tell = heard;
        if (name === 'player://event') rust.direct = heard;
        if (name === 'auralis-queue-taken') rust.takeBack = heard as () => void;
        if (name === 'auralis-queue-broke') rust.broke = heard as () => void;
        if (name === 'auralis-queue-gives-up') rust.givesUp = heard;
        return () => {};
    }),
}));
// These and the player import each other, which only the app's own order of loading survives.
vi.mock('$lib/stores/plugin-store', () => ({ pluginStore: { getRuntime: () => null } }));
vi.mock('$lib/stores/websocket', async () => {
    const { writable } = await import('svelte/store');
    return { activeRemoteDevice: writable(null), wsStore: { send: vi.fn(), onMessage: () => () => {} } };
});
vi.mock('$lib/stores/lyrics', async () => ({ lyricsVisible: (await import('svelte/store')).writable(false) }));
vi.mock('$lib/services/html5-audio', async (original) => {
    const real = await original<typeof import('$lib/services/html5-audio')>();
    return Object.fromEntries(Object.entries(real).map(([name, it]) => [name, typeof it === 'function' ? vi.fn(async () => {}) : it]));
});
vi.mock('$lib/api/tauri', async (original) => ({
    ...(await original<typeof import('$lib/api/tauri')>()),
    convertFileSrc: (path: string) => path, submitListenbrainzListen: spies.listenbrainz,
    submitLastfmNowPlaying: spies.nowPlaying, submitLastfmScrobble: spies.scrobble,
}));
vi.mock('$lib/stores/activity', () => ({
    recordTrackPlay: spies.recordTrackPlay, recordRecentPlayContext: spies.recordRecentPlayContext,
}));
vi.mock('$lib/stores/network', async () => {
    const store = (await import('svelte/store')).writable(true);
    network.tell = store.set;
    return { isOnline: store };
});
vi.mock('$lib/stores/toast', () => ({ addToast: spies.addToast }));
vi.mock('$lib/stores/player/reckoning', async (original) => ({
    ...(await original<typeof import('$lib/stores/player/reckoning')>()), _startReckoning: spies.start, _stopReckoning: spies.stop,
}));
vi.mock('$lib/stores/player/media-session', async (original) => ({
    ...(await original<typeof import('$lib/stores/player/media-session')>()),
    updateMediaSessionMetadata: spies.metadata, updateMediaSessionPlaybackState: vi.fn(), updateMediaSessionPosition: vi.fn(),
    updateSmtcMetadata: vi.fn(async () => {}), updateSmtcPlaybackState: vi.fn(),
}));

import { html5Play } from '$lib/services/html5-audio';
import * as player from '$lib/stores/player';
import { searchQuery } from '$lib/stores/search';
import { isWindowHidden } from '$lib/stores/offstage';
import { appSettings } from '$lib/stores/settings';
import { sleepTimerMode, sleepTimerRemainingMs, startSleepTimerEndOfTrack, stopSleepTimer } from '$lib/stores/sleepTimer';
import { currentView } from '$lib/stores/view';
import { session } from './api';
import { queueOwned, queueOwner } from './owner';
import { bringOwnBack, ownAside } from './own';
import type { Item } from './api';
import {
    chapters, comingUp, initAuralisPlayback, itemTime, opening, playingKey, playItem, queueItem, refreshComing, seekItem,
    skipsByTime, stepChapter,
} from './play';
import { putInQueue, putItemInQueue, queueItems } from './put';
import { itemMenu, playCard } from './spoken';
import { initAuralisQueue, setLearns } from './queue';
import { bringBack, resumable } from './resume';
import { initPlayerBridge } from '$lib/stores/player/player';

const toggleScrobbling = () => {
    appSettings.toggleListenBrainz();
    appSettings.toggleLastFm();
};
const settled = () => vi.advanceTimersByTimeAsync(0);
const song = (id: string, more: Partial<Track> = {}) => ({
    id: Number(id.replace(/\D/g, '')) || 1, title: id, artist: 'Her', album: 'Its album', duration: 200, album_id: 5,
    path: `auralis://jellyfin:${id}`, source_type: 'auralis', external_id: `jellyfin:${id}`, ...more,
}) as Track;
const row = (id: string, more: Partial<Row> = {}): Row => ({
    itemId: `e-${id}`, ref: { source: 'jellyfin', id }, title: id, sub: 'Her', duration: 200, art: null, queue: 'music',
    autoplay: false, ...more,
});
const wanted = (id: string) => ({ ref: { source: 'jellyfin', id }, title: id, sub: 'Her', duration: 200, art: null });
const frame = (waits: number, more: Partial<Frame> = {}): Frame =>
    ({ from: null, going: null, groups: [], more: { user: 0, context: 0, line: 0 }, waits, place: null, ...more });
/** "s1" and "s2" were heard, "s3" plays, "s4" to "s6" follow. */
const snapshot = (more: Partial<Snapshot> = {}): Snapshot => ({
    active: 'music', style: 'youtube', frames: { music: frame(3), spoken: frame(0) },
    currents: { music: row('s3'), spoken: null }, begun: 3, heard: [row('s1'), row('s2')],
    following: [row('s4'), row('s5'), row('s6')], shuffle: false, repeat: 'off', stopsAfterThis: false, playing: true,
    loading: false, position: 12, whole: null, ends: null, speed: null, asks: [], notice: null, ...more,
});
const playing = (id: string, begun: number, more: Partial<Snapshot> = {}) =>
    snapshot({ currents: { music: row(id), spoken: null }, begun, position: 0, ...more });
const told = async (now: Snapshot | null) => {
    rust.tell({ payload: now });
    await settled();
};
const taps = async (): Promise<Tap[]> => {
    await settled();
    return rust.taps.splice(0) as Tap[];
};
const chapter = (n: number) => row('b1', {
    itemId: `c${n}`, ref: { source: 'abs', id: 'b1' }, chapter: n, title: ['One', 'Two', 'Three'][n], sub: 'Tale', queue: 'spoken',
});
/** A book of 50 minutes plays, in its second chapter. */
const reading = (more: Partial<Snapshot> = {}) => snapshot({
    active: 'spoken', currents: { music: row('s3'), spoken: chapter(1) }, begun: 8, heard: [], following: [chapter(2)], position: 700,
    ends: 1200, whole: {
        title: 'Tale', by: 'Ann', length: 3000,
        chapters: [{ title: 'One', start: 0, end: 600 }, { title: 'Two', start: 600, end: 1200 }, { title: 'Three', start: 1200, end: 3000 }],
    }, ...more,
});
/** Without what the page reads for its lists. */
const did = () => rust.did.filter((what) => !what.startsWith('/api/'));
const titles = () => get(player.queue).map((track) => track.title);

vi.useFakeTimers();
await initAuralisQueue();

beforeEach(async () => {
    vi.spyOn(console, 'log').mockImplementation(() => {});
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    Object.assign(rust, { now: snapshot(), library: [], taps: [], asked: [], asides: [], did: [], lets: null, follows: null, plans: null });
    currentView.set({ type: 'tracks' });
    searchQuery.set('');
    player.shuffle.set(false);
    player.activeBackend.set('none');
    player.currentTrack.set(null);
    player.repeat.set('none');
    session.update((s) => ({ ...s, signed_in: true, learns: true, owns_queue: true, username: 'kara' }));
    await settled();
    rust.taps = [];
    vi.clearAllMocks();
});

afterEach(async () => {
    // It counts no song of the test before.
    await told(null);
    session.update((s) => ({ ...s, signed_in: false, owns_queue: false }));
    await settled();
    localStorage.removeItem('auralis_own_queue_aside');
    vi.restoreAllMocks();
});

describe('what the player shows, in Audion’s stores', () => {
    it('is what was heard, what plays and what follows', () => {
        expect(titles()).toEqual(['s1', 's2', 's3', 's4', 's5', 's6']);
        expect(get(player.queueIndex)).toBe(2);
        expect(get(player.userQueueCount)).toBe(0);
        expect(get(player.currentTrack)).toMatchObject({ title: 's3', artist: 'Her', external_id: 'jellyfin:s3', source_type: 'auralis' });
        expect([get(player.isPlaying), get(player.isTrackLoading), get(player.activeBackend)]).toEqual([true, false, 'native']);
        expect([get(player.currentTime), get(player.duration)]).toEqual([12, 200]);
    });

    it('has the shuffled order as the queue’s own', async () => {
        await told(snapshot({ shuffle: true }));
        expect(get(player.shuffle)).toBe(true);
        expect(get(player.shuffledIndices)).toEqual([0, 1, 2, 3, 4, 5]);
        expect(get(player.shuffledIndex)).toBe(2);
        await told(snapshot());
        expect([get(player.shuffle), get(player.shuffledIndices)]).toEqual([false, []]);
    });

    it.each([['off', 'none', 'queue'], ['queue', 'all', 'one'], ['one', 'one', 'off']] as const)(
        'repeat %s is %s, and the button goes on to %s', async (mode, audions, next) => {
            await told(snapshot({ repeat: mode }));
            expect(get(player.repeat)).toBe(audions);
            player.cycleRepeat();
            expect(await taps()).toEqual([{ type: 'repeat', mode: next }]);
        });

    it('does not count on while it loads or is paused', async () => {
        await told(snapshot({ loading: true }));
        expect([get(player.isPlaying), get(player.isTrackLoading)]).toEqual([true, true]);
        expect(spies.start).not.toHaveBeenCalled();
        expect(spies.stop).toHaveBeenLastCalledWith(12);
        await told(snapshot({ position: 14 }));
        expect(spies.start).toHaveBeenLastCalledWith(14);
        await told(snapshot({ playing: false, position: 15 }));
        expect(get(player.isPlaying)).toBe(false);
        expect(spies.stop).toHaveBeenLastCalledWith(15);
    });

    it('draws no list anew for a position, a pause, or an entry’s new id', async () => {
        const drawn = vi.fn();
        const changed = vi.fn();
        const stop = [player.queue.subscribe(drawn), player.shuffledIndices.subscribe(drawn), player.currentTrack.subscribe(drawn)];
        player.pluginEvents.on('queueChange', changed);
        drawn.mockClear();
        await told(snapshot({ position: 60 }));
        await told(snapshot({ position: 61, playing: false }));
        await told(snapshot({ currents: { music: row('s3', { itemId: 'given' }), spoken: null }, following: [row('s4', { itemId: 'too' }), row('s5'), row('s6')] }));
        expect(drawn).not.toHaveBeenCalled();
        expect(changed).not.toHaveBeenCalled();
        player.playFromQueue(3);
        expect(await taps()).toEqual([{ type: 'jump', id: 'too' }]);
        await told(snapshot({ following: [row('s4')] }));
        expect(changed).toHaveBeenCalledOnce();
        stop.forEach((off) => off());
        player.pluginEvents.off('queueChange', changed);
    });

    it('keeps what was filled in on the current track and in the queue', async () => {
        player.currentTrack.update((track) => ({ ...track!, id: 77, cover_url: 'https://pictures.example/77.jpg' }));
        player.queue.update((all) => all.map((track) => (track.title === 's5' ? { ...track, format: 'flac' } : track)));
        await told(snapshot({ position: 30, following: [row('s5'), row('s6')] }));
        expect(get(player.currentTrack)).toMatchObject({ id: 77, cover_url: 'https://pictures.example/77.jpg' });
        expect(get(player.queue)[3]).toMatchObject({ title: 's5', format: 'flac' });
    });

    it('has the library’s own tracks as soon as it says them, and asks for each once', async () => {
        const mine = song('s21', { id: 21, album: 'Mine' });
        rust.library = [mine];
        const now = playing('s21', 4, { following: [row('s22')] });
        await told(now);
        expect(rust.asked).toEqual([['s21', 's22'].map((id) => `jellyfin:${id}`)]);
        expect(get(player.currentTrack)).toEqual(mine);
        expect(get(player.queue)[2]).toEqual(mine);
        await told({ ...now, playing: false });
        expect(rust.asked).toHaveLength(1);
    });

    it('shows a book as one, apart from the music', async () => {
        const chapter = row('b1', { ref: { source: 'abs', id: 'b1' }, chapter: 2, queue: 'spoken' });
        await told(snapshot({ active: 'spoken', currents: { music: row('s3'), spoken: chapter }, begun: 4 }));
        expect(get(player.currentTrack)).toMatchObject({ external_id: 'abs:b1#0', spoken: true });
        expect(rust.asked.flat()).not.toContain('abs:b1');
    });

    it('shows all of a book, once that is known, whichever chapter it is in', async () => {
        await told(reading());
        expect(get(player.currentTrack)).toMatchObject({ title: 'Tale', artist: 'Ann', artists: ['Ann'], duration: 3000 });
        expect([get(player.duration), get(player.currentTime)]).toEqual([3000, 700]);
        expect([get(playingKey), get(itemTime), get(chapters).length, get(skipsByTime)]).toEqual(['abs:b1', 700, 3, true]);
        const drawn = vi.fn();
        const stop = player.currentTrack.subscribe(drawn);
        drawn.mockClear();
        await told(reading({ position: 1300, currents: { music: row('s3'), spoken: chapter(2) }, ends: 3000 }));
        expect(drawn).not.toHaveBeenCalled();
        stop();
        await told(playing('s3', 9));
        expect(get(chapters)).toEqual([]);
    });

    it('fades and counts down to the end of the chapter', async () => {
        await told(reading());
        startSleepTimerEndOfTrack();
        expect(await taps()).toEqual([{ type: 'stopAfterThis', on: true }]);
        expect(get(sleepTimerRemainingMs)).toBe(500_000);
        stopSleepTimer(false);
        await taps();
    });

    it.each([
        [{ kind: 'unreached' }, 'Can’t reach Auralis to play that'],
        [{ kind: 'gone' }, 'Auralis no longer has that'],
        [{ kind: 'halted', title: 'Two', forGood: false }, 'Can’t play “Two” right now. Your place is kept.'],
        [{ kind: 'halted', title: 'Two', forGood: true }, 'Can’t play “Two”. Your place is kept.'],
    ] as const)('says that a book did not play: %o', async (notice, text) => {
        await told(reading({ notice }));
        expect(spies.addToast).toHaveBeenCalledExactlyOnceWith(text, 'error');
    });

    it('says what was passed over, and not when the page has only just begun', async () => {
        const notice = { kind: 'passed', what: 'sponsor', seconds: 45, to: 90 } as const;
        await told(null);
        await told(reading({ notice }));
        expect(spies.addToast).not.toHaveBeenCalled();
        await told(reading({ notice: { ...notice, to: 300 } }));
        expect(spies.addToast).toHaveBeenCalledExactlyOnceWith('Skipped a sponsor (45 s)');
    });

    it('is nothing once there is no session', async () => {
        await told(null);
        expect([titles(), get(player.currentTrack), get(player.isPlaying)]).toEqual([[], null, false]);
    });

    it('is read when Auralis gets the queue, unless something newer was told', async () => {
        queueOwned.set(false);
        await told(playing('s9', 9));
        expect(get(player.currentTrack)).toBeNull();
        rust.now = playing('s7', 7);
        queueOwned.set(true);
        rust.tell({ payload: playing('s8', 8) });
        await settled();
        expect(get(player.currentTrack)?.title).toBe('s8');
    });

    it('waits while another device is controlled from here', async () => {
        player.activeBackend.set('remote');
        player.currentTrack.set(song('theirs'));
        await told(playing('s4', 4));
        expect(get(player.currentTrack)?.title).toBe('theirs');
        player.activeBackend.set('none');
        expect([get(player.currentTrack)?.title, get(player.activeBackend)]).toEqual(['s4', 'native']);
    });

    it('says once that a song was skipped', async () => {
        const notice = { kind: 'skipped', title: 's2', inARow: 1 } as const;
        await told(snapshot({ notice }));
        await told(snapshot({ notice, position: 20 }));
        expect(spies.addToast).toHaveBeenCalledOnce();
        await told(snapshot({ notice: { ...notice, inARow: 2 } }));
        expect(spies.addToast).toHaveBeenCalledTimes(2);
    });

    it('says that a song waits while Auralis can’t be reached, and why nothing plays any more', async () => {
        await told(snapshot({ notice: { kind: 'waits', title: 's2' } }));
        expect(spies.addToast).toHaveBeenLastCalledWith('Can’t reach Auralis, so “s2” waits in the queue');
        await told(snapshot({ playing: false, notice: { kind: 'offline', title: 's1' } }));
        expect(spies.addToast.mock.lastCall![0]).toBe('Can’t reach Auralis, and nothing that follows is on this device');
        expect(spies.addToast).toHaveBeenCalledTimes(2);
    });
});

describe('what is asked of Audion’s functions, as taps', () => {
    it('a song in an album plays it from that song on', async () => {
        const context = { type: 'album', albumId: 5 } as const;
        const outside = song('x', { external_id: 'ytmusic:x', cover_url: 'auralis-cover:///api/art/x' });
        const mine = song('s31', { cover_url: 'auralis-cover://jellyfin:s31' });
        player.playTracks([outside, mine], 1, context);
        expect(await taps()).toEqual([{
            type: 'playList', from: 1, page: { kind: 'album', id: 5 }, songs: [
                { ref: { source: 'ytmusic', id: 'x' }, title: 'x', sub: 'Her', duration: 200, art: '/api/art/x' },
                { ...wanted('s31'), art: '/api/media/jellyfin:s31/art' },
            ],
        }]);
        expect(get(player.playbackContext)).toEqual(context);
        expect(spies.recordRecentPlayContext).toHaveBeenCalledWith(context);
        // What the page knew of a song, the entry does not say.
        await told(playing('s31', 4));
        expect(get(player.currentTrack)).toBe(mine);
    });

    it.each([
        ['an album', { type: 'album', albumId: 5 }, { kind: 'album', id: 5 }],
        ['a playlist', { type: 'playlist', playlistId: 7 }, { kind: 'playlist', id: 7 }],
        ['an artist', { type: 'artist', artistName: 'Her' }, undefined],
        ['an album that is not in the library', { type: 'album', displayName: 'Out' }, undefined],
        ['a plugin’s list', { type: 'playlist', displayName: 'Radio' }, undefined],
        ['no page', undefined, undefined],
    ] as const)('%s played or queued says so when the library can tell which it is', async (_, context, page) => {
        player.playTracks([song('s1'), song('s2')], 0, context);
        player.addToQueue([song('s1'), song('s2')], context);
        const [plays, waits] = await taps();
        expect([plays, waits]).toEqual([
            { type: 'playList', from: 0, songs: [wanted('s1'), wanted('s2')], ...(page && { page }) },
            { type: 'addToQueue', songs: [wanted('s1'), wanted('s2')], ...(page && { page }) },
        ]);
    });

    it.each([true, false])('a button that shuffles its list or not says so, whatever the queue is: %s', async (on) => {
        const context = { type: 'album', albumId: 5 } as const;
        for (const shuffle of [true, false]) {
            await told(snapshot({ shuffle }));
            player.playTracks([song('s1')], 0, context, 0, on);
            player.playTracks([song('s1')], 0, undefined, 0, on);
            expect(await taps()).toMatchObject([{ type: 'playList', shuffle: on }, { type: 'playList', shuffle: on }]);
        }
    });

    it.each([
        ['Home', 'home', ''], ['Discover', 'discover', ''], ['the search', 'tracks', 'her'],
    ] as const)('one song of those that %s shows plays alone, and a list from there whole', async (_, type, query) => {
        currentView.set({ type });
        searchQuery.set(query);
        const found = [song('s1', { external_id: null }), song('s2'), song('s3')];
        player.playTracks(found, 1, undefined, 30);
        expect(await taps()).toEqual([{ type: 'playNow', song: wanted('s2') }, { type: 'seek', to: 30 }]);
        expect(get(queueOwned)).toBe(true);
        player.playTracks(found.slice(1), 0, { type: 'album', albumId: 5 });
        player.playTracks(found.slice(1), 0, undefined, 0, true);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList', 'playList']);
        player.playTracks(found, 0);
        expect([await taps(), titles(), get(queueOwned)]).toEqual([[], ['s1', 's2', 's3'], false]);
    });

    it('a place in the queue is its entry, and a song heard before plays again', async () => {
        await told(snapshot({ following: [row('s4'), row('s3', { again: 1 })] }));
        player.playFromQueue(3);
        player.playFromQueue(4);
        player.playFromQueue(1);
        player.playFromQueue(9);
        expect(await taps()).toEqual([
            { type: 'jump', id: 'e-s4' }, { type: 'jump', id: 'e-s3', again: 1 }, { type: 'playNow', song: wanted('s2') },
        ]);
    });

    it('one track alone plays now, from where it is asked to', async () => {
        player.playTrack(song('s1'), false, 40);
        expect(await taps()).toEqual([{ type: 'playNow', song: wanted('s1') }, { type: 'seek', to: 40 }]);
    });

    it('songs added play last, and what follows can be taken out, moved and cleared', async () => {
        player.addToQueue([song('s1'), song('s2')]);
        player.removeFromQueue(4);
        player.removeFromQueue(0);
        player.removeFromQueue(2);
        player.clearUpcoming();
        expect(await taps()).toEqual([
            { type: 'addToQueue', songs: [wanted('s1'), wanted('s2')] }, { type: 'remove', ids: ['e-s5'] }, { type: 'clear' },
        ]);
    });

    it.each([
        ['down', 3, 4, 'e-s4', 'e-s6'], ['to the end', 3, 5, 'e-s4', null], ['up', 5, 3, 'e-s6', 'e-s4'],
        ['above what plays', 5, 0, 'e-s6', 'e-s4'],
    ])('a move %s names the entry that then follows', async (_, from, to, id, before) => {
        player.reorderQueue(from, to);
        expect(await taps()).toEqual([{ type: 'move', id, before }]);
    });

    it('a move among Autoplay’s picks is to the end, and what was heard stays where it is', async () => {
        await told(snapshot({ following: [row('s4'), row('s5'), row('p1', { autoplay: true }), row('p2', { autoplay: true })] }));
        player.reorderQueue(3, 5);
        player.reorderQueue(1, 4);
        player.reorderQueue(2, 4);
        expect(await taps()).toEqual([{ type: 'move', id: 'e-s4', before: null }]);
    });

    it('the controls', async () => {
        player.togglePlay();
        await told(snapshot({ playing: false }));
        player.togglePlay();
        player.pause();
        player.resume();
        player.nextTrack();
        player.previousTrack();
        player.toggleShuffle();
        expect(await taps()).toEqual([
            { type: 'pause' }, { type: 'play' }, { type: 'pause' }, { type: 'play' }, { type: 'next' }, { type: 'back' },
            { type: 'shuffle', on: true },
        ]);
    });

    it('a seek shows at once, and tells plugins', async () => {
        const seeked = vi.fn();
        player.pluginEvents.on('seeked', seeked);
        player.seek(0.5);
        expect(get(player.currentTime)).toBe(100);
        expect(seeked).toHaveBeenCalledWith({ currentTime: 100, duration: 200 });
        expect(await taps()).toEqual([{ type: 'seek', to: 100 }]);
    });

    it('a player put away is stopped, and comes back when something plays', async () => {
        player.dismissPlayer();
        expect(await taps()).toEqual([{ type: 'stop' }]);
        await told(snapshot({ playing: false }));
        expect([get(player.currentTrack), get(player.activeBackend)]).toEqual([null, 'none']);
        player.resume();
        expect(await taps()).toEqual([]);
        await told(playing('s4', 4));
        expect(get(player.currentTrack)?.title).toBe('s4');
    });

    it('the player hears of another device that is controlled, and of the network’s return', async () => {
        rust.did = [];
        player.activeBackend.set('remote');
        player.activeBackend.set('native');
        player.activeBackend.set('none');
        expect(rust.did).toEqual(['auralis_elsewhere', 'auralis_elsewhere']);
        rust.did = [];
        for (const name of ['online', 'offline', 'online']) network.tell(name === 'online');
        await settled();
        expect(rust.did).toEqual(['auralis_online']);
    });

    it('the player hears whether anyone sees the page', async () => {
        rust.did = [];
        isWindowHidden.set(true);
        isWindowHidden.set(false);
        await settled();
        expect(rust.did).toEqual(['auralis_out_of_sight true', 'auralis_out_of_sight false']);
    });

    it('a list plays here also when another device was controlled', async () => {
        player.activeBackend.set('remote');
        player.playTracks([song('s1')], 0);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
        await told(playing('s1', 4));
        expect(get(player.currentTrack)?.title).toBe('s1');
    });

    it('a Shuffle button shuffles a list that plays from the phone’s own queue too', async () => {
        player.playTracks([song('s1'), song('s2', { external_id: null })], 1, undefined, 0, true);
        await settled();
        expect([get(queueOwned), get(player.shuffle), get(player.shuffledIndices)]).toEqual([false, true, [1, 0]]);
    });

    it.each([
        ['a file of the phone’s', { external_id: null }],
        ['another server’s song', { external_id: '1234', source_type: 'subsonic' }],
        ['a file of a book', { external_id: 'abs:b1#0' }],
    ])('a list with %s plays from the phone’s own queue', async (_, more) => {
        const other = song('s2', more);
        await told(snapshot({ repeat: 'one' }));
        player.playTracks([song('s1'), other], 1);
        expect(await taps()).toEqual([]);
        expect(rust.asides).toEqual([true]);
        expect([titles(), get(player.currentTrack)?.title, get(player.repeat)]).toEqual([['s1', 's2'], 's2', 'none']);
        expect(get(queueOwned)).toBe(false);
        await told(snapshot());
        expect(titles()).toEqual(['s1', 's2']);
    });
});

describe('books and podcasts', () => {
    const ref = { source: 'abs', id: 'b1' } as const;
    const book = {
        ref, kind: 'book', title: 'Tale', sub: 'Ann', art: null, duration: 3000, chapters: reading().whole!.chapters,
    } as unknown as Item;

    it('play from Auralis’s queue, which says where they start', async () => {
        await playItem('abs:b1');
        await playItem('abs:b1', { at: 600 });
        expect(await taps()).toEqual([{ type: 'playItem', ref }, { type: 'playItem', ref, from: 600 }]);
        expect([did(), get(opening)]).toEqual([[], 'abs:b1']);
        await told(snapshot({ loading: true }));
        expect(get(opening)).toBe('abs:b1');
        await told(reading());
        expect(get(opening)).toBeNull();
    });

    it('a podcast’s next episode is for the server to pick, from its page as that is', async () => {
        const show = { source: 'abs', id: 'show' } as const;
        await playCard({ ref: show, kind: 'show' });
        await playCard({ ref: show, kind: 'show' }, { kind: 'show', ref: show, sort: 'newest' });
        await playItem('abs:e1', { of: { kind: 'show', ref: show, sort: 'oldest' } });
        expect(await taps()).toEqual([
            { type: 'playItem', ref: show, of: { kind: 'show', ref: show } },
            { type: 'playItem', ref: show, of: { kind: 'show', ref: show, sort: 'newest' } },
            { type: 'playItem', ref: { source: 'abs', id: 'e1' }, of: { kind: 'show', ref: show, sort: 'oldest' } },
        ]);
    });

    it('go in the queue last, and it stays Auralis’s', async () => {
        queueItem(book, 'end');
        const item = { ref, title: 'Tale', sub: 'Ann', duration: 3000, art: null };
        expect(await taps()).toEqual([{ type: 'queueItem', item, chapters: book.chapters, how: 'end' }]);
        expect(get(queueOwned)).toBe(true);
        const queues = (kind: 'book' | 'episode') =>
            itemMenu({ ref, kind }, (key) => key).flatMap((it) => ('label' in it && /queue/i.test(it.label) ? [it.label.split('.').at(-1)] : []));
        expect([queues('book'), queues('episode')]).toEqual([['playNext', 'playLast'], ['playNext', 'playLast']]);
        queueOwned.set(false);
        expect([queues('book'), queues('episode')]).toEqual([[], ['playNext', 'playLast']]);
    });

    it('are sought and skipped through by the player, over all of a book', async () => {
        await told(reading());
        await seekItem(1300);
        expect(get(player.currentTime)).toBe(1300);
        await player.seek(0.5);
        player.nextTrack();
        await player.previousTrack();
        expect(await taps()).toEqual([
            { type: 'seek', to: 1300 }, { type: 'seek', to: 1500 }, { type: 'skip', by: 15 }, { type: 'skip', by: -30 },
        ]);
    });

    it('go to the next chapter, to the start of this one, and to the one before', async () => {
        await told(reading());
        stepChapter(1);
        await told(reading({ position: 700 }));
        stepChapter(-1);
        await told(reading({ position: 601 }));
        stepChapter(-1);
        expect(await taps()).toEqual([1200, 600, 0].map((to) => ({ type: 'seek', to })));
    });

    it('play on, and again from what was heard', async () => {
        await told(reading({ playing: false, heard: [row('e1', { ref: { source: 'abs', id: 'e1' }, queue: 'spoken' })] }));
        await player.resume();
        void player.playFromQueue(0);
        expect(await taps()).toEqual([{ type: 'play' }, { type: 'playItem', ref: { source: 'abs', id: 'e1' } }]);
    });

    it('give way to the song they paused, which goes on with its queue', async () => {
        await told(reading());
        player.playTracks([song('s2'), song('s3')], 1);
        expect(await taps()).toEqual([{ type: 'switch', queue: 'music' }]);
        player.playTracks([song('s2'), song('s3')], 0);
        player.playTracks([song('s2'), song('s3')], 1, { type: 'album', albumId: 9 });
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList', 'playList']);
        void player.playTrack(song('s3'));
        expect(await taps()).toEqual([{ type: 'switch', queue: 'music' }]);
        // It is a list like any other once it plays.
        await told(snapshot());
        player.playTracks([song('s2'), song('s3')], 1);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
    });

    it('are not stopped by a song of the phone’s that is queued', async () => {
        await told(reading());
        player.addToQueue([song('mine', { external_id: null })]);
        await settled();
        expect([get(queueOwned), did(), await taps()]).toEqual([true, [], []]);
        expect(spies.addToast).toHaveBeenCalledOnce();
    });

    it('are shown whole once the player knows all of them, though the same one plays', async () => {
        await told(reading({ whole: null }));
        const brief = get(player.currentTrack)!;
        await told(reading());
        expect(brief.duration).not.toBe(3000);
        expect([get(player.currentTrack)?.title, get(player.currentTrack)?.duration, get(player.duration)]).toEqual(['Tale', 3000, 3000]);
    });

    it('grow quiet towards a chapter’s end when the sleep timer waits for it', async () => {
        await told(reading({ position: 1196 }));
        startSleepTimerEndOfTrack();
        const before = get(player.volume);
        await vi.advanceTimersByTimeAsync(1000);
        const during = get(player.volume);
        stopSleepTimer();
        expect(during).toBeLessThan(before);
    });

    it('each play at the speed kept for them, and a new one is kept', async () => {
        const of = { source: 'abs', id: 'b1' };
        await told(reading({ speed: { of, rate: 1.5 } }));
        expect(get(player.playbackSpeed)).toBe(1.5);
        player.setSpeed(2);
        await settled();
        expect([get(player.playbackSpeed), rust.speeds.splice(0)]).toEqual([2, [{ of, rate: 2 }]]);
        await told(reading({ begun: 9, speed: { of: { source: 'abs', id: 'b2' }, rate: 1 } }));
        expect(get(player.playbackSpeed)).toBe(1);
        // An older Auralis says none, and one is remembered here.
        await told(reading({ begun: 10 }));
        player.setSpeed(1.75);
        await told(reading({ begun: 11 }));
        expect([get(player.playbackSpeed), rust.speeds]).toEqual([1.75, []]);
        player.setSpeed(1);
        // Music goes on at its own.
        await told(snapshot({ begun: 12, speed: { of, rate: 2 } }));
        expect(get(player.playbackSpeed)).toBe(1);
        player.setSpeed(1.25);
        expect([get(player.playbackSpeed), rust.speeds]).toEqual([1.25, []]);
        player.setSpeed(1);
    });
});

describe('whose queue it is', () => {
    const file = song('s2', { external_id: null });
    const owns = async (on: boolean) => {
        session.update((s) => ({ ...s, owns_queue: on }));
        await settled();
    };

    it('is Auralis’s again once a list of songs plays', async () => {
        player.playTracks([file], 0);
        await taps();
        expect(get(queueOwned)).toBe(false);
        player.addToQueue([song('s1')]);
        expect(await taps()).toEqual([]);
        player.playTracks([song('s1')], 0);
        expect(get(queueOwned)).toBe(true);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
    });

    it('is Auralis’s again once the player says that a song tapped in a car plays there', async () => {
        player.playTracks([file], 0);
        await taps();
        rust.takeBack();
        await told(playing('s1', 4));
        expect([get(queueOwned), get(player.currentTrack)?.title]).toEqual([true, 's1']);
        rust.takeBack();
        expect(get(player.currentTrack)?.title).toBe('s1');
    });

    it('is Auralis’s when a song is asked for before the phone’s file has started', async () => {
        player.playTracks([file], 0);
        player.playTracks([song('s1')], 0);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
        expect([rust.asides, get(queueOwned)]).toEqual([[true], true]);
        expect(get(player.currentTrack)?.title).not.toBe('s2');
    });

    it('is as the sign-in says, and a song that plays goes on until another does', async () => {
        await told(null);
        await owns(false);
        await owns(true);
        expect(get(queueOwned)).toBe(true);
        await owns(false);
        expect(get(queueOwned)).toBe(false);
        player.currentTrack.set(file);
        player.repeat.set('all');
        await owns(true);
        expect([get(queueOwned), get(player.currentTrack)]).toEqual([false, file]);
        // A book takes nothing of the phone's queue over to the music that waits.
        await playItem('abs:b1');
        expect((await taps()).map((tap) => tap.type)).toEqual(['playItem']);
        await owns(false);
        player.currentTrack.set(file);
        player.repeat.set('none');
        await owns(true);
        player.playTracks([song('s1')], 0);
        expect(get(queueOwned)).toBe(true);
        await owns(false);
    });

    it('has the player know whether Autoplay is on, at each sign-in and for another person', async () => {
        const reads = () => rust.did.filter((did) => did === '/api/settings').length;
        await told(null);
        await owns(false);
        rust.did = [];
        await owns(true);
        expect(reads()).toBe(1);
        session.update((s) => ({ ...s, username: 'kara', learns: true }));
        expect(reads()).toBe(1);
        session.update((s) => ({ ...s, username: 'mia' }));
        expect(reads()).toBe(2);
        await owns(false);
        expect(reads()).toBe(2);
    });

    it('shows nothing of it once it is Auralis’s no more', async () => {
        queueOwned.set(false);
        await told(null);
        expect([get(player.currentTrack), get(player.isPlaying), get(player.queue)]).toEqual([null, false, []]);
    });

    it('hears how loudness is evened out', () => {
        rust.loudness = [];
        appSettings.setReplayGainMode('album');
        appSettings.setReplayGainMode('track');
        expect(rust.loudness).toMatchObject([{ album: true, preamp: 0, preventClipping: true }, { album: false }]);
    });

    it('stops after this song by the sleep timer, which is over then', async () => {
        startSleepTimerEndOfTrack();
        stopSleepTimer();
        startSleepTimerEndOfTrack();
        const on = (value: boolean) => ({ type: 'stopAfterThis', on: value });
        expect(await taps()).toEqual([on(true), on(false), on(true)]);
        await told(snapshot({ stopsAfterThis: true, position: 199.9 }));
        await vi.advanceTimersByTimeAsync(1000);
        expect(get(sleepTimerMode)).toBe('end_of_track');
        await told(playing('s4', 4, { playing: false }));
        expect(get(sleepTimerMode)).toBeNull();
    });
});

describe('what Auralis’s player gives up, as it has no session and no server', () => {
    const [s1, s2, s3] = ['s1', 's2', 's3'].map((id) => song(id, { local_src: `/music/${id}.mp3` }));
    const givesUp = async (tap: Tap) => {
        rust.givesUp({ payload: tap });
        await settled();
    };
    const list = (ids: string[], from: number, more: object = {}) => ({ type: 'playList', songs: ids.map(wanted), from, ...more }) as Tap;
    beforeEach(() => told(null));

    it('plays from the phone’s own queue, as far as it is on this phone, and Auralis’s has it at the next tap', async () => {
        rust.library = [s1, song('s4'), s2, s3];
        await givesUp(list(['s1', 's4', 's2', 's3'], 2));
        expect([get(queueOwned), titles(), get(player.queueIndex)]).toEqual([false, ['s1', 's2', 's3'], 1]);
        expect(get(player.currentTrack)?.local_src).toBe('/music/s2.mp3');
        expect(rust.asides).toEqual([true]);
        expect([await taps(), localStorage.getItem('auralis_queue_owner')]).toEqual([[], 'own']);
        // Once the server is there, what plays goes on.
        await told(snapshot());
        expect([get(queueOwned), get(player.currentTrack)?.title]).toEqual([false, 's2']);
        player.playTracks([s3], 0);
        expect([get(queueOwned), (await taps()).map((tap) => tap.type)]).toEqual([true, ['playList']]);
    });

    it('plays one song alone, and a list by chance as it was asked for', async () => {
        rust.library = [s1, s2, s3];
        await givesUp({ type: 'playNow', song: wanted('s2') });
        expect([titles(), get(player.currentTrack)?.title]).toEqual([['s2'], 's2']);
        player.playTracks([s3], 0);
        await givesUp(list(['s1', 's2', 's3'], 1, { shuffle: true }));
        expect([titles(), get(player.currentTrack)?.title, get(player.shuffle)]).toEqual([['s1', 's2', 's3'], 's2', true]);
        expect([get(player.shuffledIndices)[0], [...get(player.shuffledIndices)].sort()]).toEqual([1, [0, 1, 2]]);
    });

    it.each([list(['s4', 's1'], 0), { type: 'playItem', ref: { source: 'abs', id: 'b1' } } as Tap])(
        'says so when it is not on this phone: %o', async (tap) => {
            rust.library = [s1, song('s4')];
            opening.set('abs:b1');
            await givesUp(tap);
            expect(spies.addToast).toHaveBeenCalledExactlyOnceWith('Can’t reach Auralis to play that', 'error');
            expect([get(queueOwned), rust.asides, get(opening)]).toEqual([true, [], null]);
        });
});

it('what plays goes on from the phone’s own queue, where it was, when Auralis’s player broke', async () => {
    Object.assign(rust, { handed: null, adopted: null });
    await told(snapshot({ position: 40 }));
    rust.broke();
    await settled();
    expect([get(queueOwned), titles(), get(player.queueIndex)]).toEqual([false, ['s1', 's2', 's3', 's4', 's5', 's6'], 2]);
    expect(get(player.currentTrack)?.title).toBe('s3');
    expect(vi.mocked(html5Play)).toHaveBeenCalledOnce();
    expect(get(player.currentTime)).toBeGreaterThanOrEqual(40);
    // It breaks with nobody there to hear of it twice.
    rust.did = [];
    rust.broke();
    await settled();
    expect(did()).toEqual([]);
});

describe('what waits in the queue not in use', () => {
    it('is brought back by the player, whole', async () => {
        expect(get(resumable)).toBeNull();
        await told(reading({ frames: { music: frame(3, { place: 42 }), spoken: frame(1) } }));
        expect(get(resumable)).toMatchObject({ queue: 'music', words: { key: 'auralis.queue.resume.music' }, row: { title: 's3' }, at: 42, more: 3 });
        player.activeBackend.set('remote');
        await bringBack(get(resumable)!);
        expect(await taps()).toEqual([{ type: 'switch', queue: 'music' }]);
        expect(get(player.activeBackend)).not.toBe('remote');
    });

    it('is nobody’s once signed out', async () => {
        await told(reading());
        await told(null);
        session.update((s) => ({ ...s, signed_in: false, owns_queue: false }));
        await settled();
        expect(get(resumable)).toBeNull();
    });
});

describe('Play next and Play last', () => {
    const say = (key: string, given?: { values?: Record<string, unknown> }) => [key.replace('auralis.queue.', ''), ...Object.values(given?.values ?? {})].join(' ');
    const said = () => spies.addToast.mock.calls.splice(0).map(([words]) => words);
    const blue = { type: 'album' as const, albumId: 5, displayName: 'Blue' };
    const own = async () => {
        session.update((s) => ({ ...s, owns_queue: false }));
        await settled();
        player.playTracks([song('s1'), song('s2'), song('s3')], 0);
        await vi.advanceTimersByTimeAsync(10);
        said();
    };

    it('put songs in, those of an album as one whole', async () => {
        await Promise.all([putInQueue([song('s7')], 'next', say), putInQueue([song('s7'), song('s8')], 'end', say, blue), vi.advanceTimersByTimeAsync(5000)]);
        expect(await taps()).toEqual([
            { type: 'playNext', songs: [wanted('s7')] }, { type: 'addToQueue', songs: [wanted('s7'), wanted('s8')], page: { kind: 'album', id: 5 } },
        ]);
        await putInQueue([], 'next', say);
        // Without a word of where they went there is none to be said.
        expect([await taps(), said()]).toEqual([[], []]);
    });

    it('say when it plays, once the player has it', async () => {
        const next = putInQueue([song('s7')], 'next', say);
        await told(snapshot({ position: 13 }));
        expect(said()).toEqual([]);
        await told(snapshot({ following: [row('s7'), row('s4'), row('s5'), row('s6')], frames: { music: frame(4), spoken: frame(0) } }));
        await next;
        expect(said()).toEqual(['said.next named s7 1']);
        const last = putInQueue([song('s8'), song('s9')], 'end', say);
        await told(snapshot({ following: [row('s7'), row('s8'), row('s9')] }));
        await last;
        expect(said()).toEqual(['said.behind s7 songs 2 2']);
        const whole = putInQueue([song('s8'), song('s9')], 'end', say, blue);
        await told(snapshot({ following: [row('s7'), row('s6'), row('s5')] }));
        await whole;
        expect(said()).toEqual(['said.behind s7 named Blue 1']);
    });

    it('put a book or an episode in, and say what it waits for', async () => {
        const it = { ref: { source: 'abs', id: 'ep' }, title: 'Pilot', sub: 'The show', duration: 900, art: null, chapters: [] } as unknown as Item;
        const next = putItemInQueue(it, 'next', say);
        await told(snapshot({ following: [row('ep', { queue: 'spoken' })], frames: { music: frame(3), spoken: frame(1) } }));
        await next;
        expect(await taps()).toMatchObject([{ type: 'queueItem', how: 'next' }]);
        expect(said()).toEqual(['said.afterCurrent s3 named Pilot 1']);
    });

    it('say only why not, where a song cannot be put', async () => {
        await told(reading());
        const no = putInQueue([song('mine', { external_id: null })], 'next', say);
        await vi.advanceTimersByTimeAsync(5000);
        await no;
        expect([await taps(), said()]).toEqual([[], ['Songs that are only on this device can’t follow what plays']]);
    });

    it('are right after the current song and at the very end of Audion’s own queue too', async () => {
        await own();
        await putInQueue([song('s4')], 'next', say);
        await putInQueue([song('s5')], 'next', say);
        await putInQueue([song('s6')], 'end', say);
        expect(titles()).toEqual(['s1', 's5', 's4', 's2', 's3', 's6']);
        expect(get(player.userQueueCount)).toBe(2);
        expect(said()).toEqual(['said.next named s4 1', 'said.next named s5 1', 'said.added named s6 1']);
        // As Audion's own button does it: behind what was put there before.
        player.addToQueue([song('s7')]);
        expect(titles()).toEqual(['s1', 's5', 's4', 's7', 's2', 's3', 's6']);
    });

    it('are so too when that is shuffled', async () => {
        await own();
        player.toggleShuffle();
        await putInQueue([song('s4')], 'next', say);
        await putInQueue([song('s5')], 'end', say);
        const order = get(player.shuffledIndices).map((i) => titles()[i]);
        const at = get(player.shuffledIndex);
        expect([order[at], order[at + 1], order.at(-1), order.length]).toEqual(['s1', 's4', 's5', 5]);
    });

    it('are called in a menu as it calls its other items', () => {
        const named = (label: string) => `${label} (3)`;
        const items = queueItems((key) => key, () => {}, { named, disabled: true }).map(({ label, icon, disabled }) => [label, icon, disabled]);
        expect(items).toEqual([['auralis.queue.playNext (3)', 'skip-forward', true], ['auralis.queue.playLast (3)', 'queue', true]]);
    });
});

describe('a song only the phone has joins', () => {
    const file = song('mine', { external_id: null, source_type: null, path: '/music/mine.mp3', id: 900 });
    const hands = (more: Partial<Handed> = {}, has: Partial<Adopted> = {}) => {
        const from = { ...snapshot({ following: [row('s4'), row('s5'), row('p1', { autoplay: true })] }), unshuffled: ['e-s4', 'e-s5'], ...more };
        rust.handed = from;
        rust.adopted = { sounds: true, ended: false, playing: from.playing, position: from.position, ...has };
    };
    /** Holds the answer back, as while the engine still opens the next song. */
    const heldBack = () => {
        let go = () => {};
        rust.lets = new Promise((done) => (go = () => done()));
        return async () => {
            go();
            await settled();
        };
    };
    const plays = () => get(player.currentTrack)?.title;

    it('its queue goes on with what plays, that song next, and without Autoplay’s picks', async () => {
        hands();
        await vi.advanceTimersByTimeAsync(20_000);
        player.addToQueue([file]);
        await settled();
        expect(get(queueOwned)).toBe(false);
        expect(titles()).toEqual(['s1', 's2', 's3', 'mine', 's4', 's5']);
        expect([plays(), get(player.queueIndex), get(player.userQueueCount)]).toEqual(['s3', 2, 1]);
        expect([get(player.isPlaying), get(player.activeBackend), get(player.currentTime)]).toEqual([true, 'native', 12]);
        // The engine is told nothing but what follows, and that only once it is Audion's.
        const before = did().slice(0, did().indexOf('auralis_queue_handed_over') + 1);
        expect(before).toEqual(['auralis_queue_hand_over', 'player_sync_queue', 'auralis_queue_handed_over']);
        expect(rust.did.filter((did) => /audio_(play|stop|pause|resume)$/.test(did))).toEqual([]);
        expect(rust.did.at(-1)).toBe('player_sync_queue');
        expect(rust.did).toContain('audio_preload');
        expect(await taps()).toEqual([]);
        // It was heard once, from its start on.
        expect(spies.recordTrackPlay).not.toHaveBeenCalled();
    });

    it('it is kept at once, for a start of the app', async () => {
        hands();
        player.addToQueue([file]);
        await settled();
        expect(localStorage.getItem('auralis_queue_owner')).toBe('own');
        expect(JSON.parse(localStorage.getItem('rlist_player_state')!)).toMatchObject({ queueIndex: 2, currentTime: 12 });
    });

    it('a shuffled queue keeps the order it plays in, and has the one from before for when it is not', async () => {
        hands({ shuffle: true, following: [row('s5'), row('s4')], unshuffled: ['e-s4', 'e-s5'] });
        player.addToQueue([file]);
        await settled();
        expect(titles()).toEqual(['s1', 's2', 's3', 'mine', 's4', 's5']);
        const order = get(player.shuffledIndices).map((i) => titles()[i]);
        expect(order).toEqual(['s1', 's2', 's3', 'mine', 's5', 's4']);
        expect([get(player.shuffle), get(player.shuffledIndex)]).toEqual([true, 2]);
    });

    it('a queue that repeats goes on round, each song once', async () => {
        hands({ repeat: 'queue', following: [row('s4'), row('s1', { again: 1 }), row('s2', { again: 1 }), row('s3', { again: 1 })], unshuffled: [] });
        player.addToQueue([file]);
        await settled();
        expect(titles()).toEqual(['s3', 'mine', 's4', 's1', 's2']);
        expect([get(player.repeat), get(player.queueIndex)]).toEqual(['all', 0]);
    });

    it('one paused stays paused', async () => {
        await told(snapshot({ playing: false }));
        hands({ playing: false });
        player.addToQueue([file]);
        await settled();
        expect([get(player.isPlaying), plays(), get(player.activeBackend)]).toEqual([false, 's3', 'native']);
        expect(rust.did.filter((did) => /audio_(play|resume)/.test(did))).toEqual([]);
    });

    it('one that ended just then goes on to that song', async () => {
        hands({}, { sounds: false, ended: true, position: 0 });
        player.addToQueue([file]);
        await settled();
        expect(rust.did.at(-1)).toBe('player_advance');
        expect(rust.did.indexOf('player_advance')).toBeGreaterThan(rust.did.lastIndexOf('player_sync_queue') - 1);
    });

    it('one that waits to be tried again, or is not open yet, is played by Audion from where it was', async () => {
        hands({ loading: true, position: 40 }, { sounds: false, position: 40 });
        player.addToQueue([file]);
        await settled();
        expect([plays(), get(player.currentTime)]).toEqual(['s3', 40]);
        expect(html5Play).toHaveBeenCalledOnce();
    });

    it('and not when it was paused meanwhile', async () => {
        const go = heldBack();
        hands({ position: 40 }, { sounds: false, position: 40 });
        player.addToQueue([file]);
        player.pause();
        await go();
        expect(html5Play).not.toHaveBeenCalled();
        expect([plays(), get(player.isPlaying), get(player.currentTime)]).toEqual(['s3', false, 40]);
    });

    it('the engine goes on to the next song meanwhile, and that is the one it goes on with', async () => {
        const go = heldBack();
        player.addToQueue([file]);
        await told(playing('s4', 4, { heard: [row('s1'), row('s2'), row('s3')], following: [row('s5')] }));
        expect(plays()).toBe('s4');
        hands({ currents: { music: row('s4'), spoken: null }, begun: 4, heard: [row('s1'), row('s2'), row('s3')], following: [row('s5')], position: 1 });
        await go();
        expect([plays(), titles()]).toEqual(['s4', ['s1', 's2', 's3', 's4', 'mine', 's5']]);
    });

    it('taps made meanwhile are done once it has the queue, in order, and only the last that is to play', async () => {
        const go = heldBack();
        hands();
        player.addToQueue([file]);
        player.addToQueue([song('s7')]);
        player.toggleShuffle();
        player.playTracks([file], 0);
        player.playTracks([song('s8')], 0);
        await settled();
        expect([await taps(), get(queueOwned)]).toEqual([[], true]);
        await go();
        // The last is a list Auralis can name, so it has the queue again.
        expect(get(queueOwned)).toBe(true);
        expect((await taps()).at(-1)).toMatchObject({ type: 'playList', songs: [{ title: 's8' }] });
        expect(rust.did.filter((did) => did === 'auralis_queue_hand_over')).toHaveLength(1);
    });

    it('and a list that Audion’s queue plays for it is no newer tap than the one that waits', async () => {
        const isLast = player.askToPlay();
        player.goOn(() => player.playTracks([file], 0));
        await settled();
        expect([get(queueOwned), plays(), isLast()]).toEqual([false, 'mine', true]);
    });

    it('a change of song by the engine meanwhile is of the queue as it was before those taps', async () => {
        const go = heldBack();
        hands();
        player.addToQueue([file]);
        let then: (string | null)[] = [];
        queueOwner.later(() => (then = titles()));
        await go();
        expect([then, titles()]).toEqual([['s1', 's2', 's3', 's4', 's5'], ['s1', 's2', 's3', 'mine', 's4', 's5']]);
    });

    it('what the player shows while the page gets ready is not drawn over it', async () => {
        const go = heldBack();
        hands();
        player.addToQueue([file]);
        await go();
        await told(snapshot({ position: 80 }));
        expect(titles()).toContain('mine');
        expect(get(player.currentTime)).toBe(12);
    });

    it('the stop after this song goes over too, whichever song it was set at', async () => {
        startSleepTimerEndOfTrack();
        await told(playing('s4', 4));
        hands({ currents: { music: row('s4'), spoken: null }, begun: 4 });
        player.addToQueue([file]);
        await vi.advanceTimersByTimeAsync(2000);
        expect([get(sleepTimerMode), get(player.isPlaying)]).toEqual(['end_of_track', true]);
        player.currentTrack.set(file);
        await vi.advanceTimersByTimeAsync(2000);
        expect(get(sleepTimerMode)).toBeNull();
    });

    it('without an answer from the player, Audion starts the song itself once the engine is silent', async () => {
        rust.handed = rust.adopted = null;
        player.addToQueue([file]);
        await settled();
        expect(rust.asides).toEqual([true]);
        expect([plays(), titles().includes('mine'), get(queueOwned)]).toEqual(['s3', true, false]);
    });

    it('the next list without such a song is Auralis’s, shuffled and repeated as the phone’s queue was', async () => {
        hands({ repeat: 'one' });
        player.addToQueue([file]);
        await settled();
        player.toggleShuffle();
        player.playTracks([song('s8')], 0);
        expect(await taps()).toEqual([
            { type: 'repeat', mode: 'one' }, { type: 'playList', songs: [wanted('s8')], from: 0, shuffle: true },
        ]);
        expect([get(queueOwned), localStorage.getItem('auralis_queue_owner')]).toEqual([true, 'auralis']);
    });

    it('an album is shuffled as it was left, however the phone’s queue was', async () => {
        hands();
        player.addToQueue([file]);
        await settled();
        player.toggleShuffle();
        player.playTracks([song('s8')], 0, { type: 'album', albumId: 5 });
        expect(await taps()).toEqual([{ type: 'playList', songs: [wanted('s8')], from: 0, page: { kind: 'album', id: 5 } }]);
    });

    describe('and its queue runs out', () => {
        const other = vi.fn();
        beforeEach(async () => {
            other.mockClear();
            hands();
            player.addToQueue([file]);
            await settled();
        });

        it('music goes on from Auralis’s picks', async () => {
            expect(queueOwner.goesOn(other)).toBe(true);
            expect(await taps()).toEqual([{ type: 'goOn' }]);
            await told(playing('p1', 9));
            await vi.advanceTimersByTimeAsync(20_000);
            expect([other.mock.calls.length, plays(), get(queueOwned)]).toEqual([0, 'p1', true]);
        });

        it('without any, or without an answer, Audion’s random song plays from the phone’s queue', async () => {
            queueOwner.goesOn(other);
            await told(snapshot({ playing: false, notice: { kind: 'ranOut', title: '' } }));
            expect([other.mock.calls.length, get(queueOwned)]).toEqual([1, false]);
            rust.now = snapshot({ playing: false });
            expect(queueOwner.goesOn(other)).toBe(true);
            await vi.advanceTimersByTimeAsync(9_000);
            expect(other).toHaveBeenCalledTimes(1);
            await vi.advanceTimersByTimeAsync(2_000);
            expect([other.mock.calls.length, get(queueOwned)]).toEqual([2, false]);
        });

        it('something tapped meanwhile is what plays', async () => {
            rust.now = snapshot({ playing: false });
            queueOwner.goesOn(other);
            player.pause();
            await vi.advanceTimersByTimeAsync(20_000);
            expect(other).not.toHaveBeenCalled();
        });

        it('a book’s end is not for Auralis’s music to follow', () => {
            player.currentTrack.set({ ...song('b'), external_id: 'abs:b#0', spoken: true });
            expect(queueOwner.goesOn(other)).toBe(false);
        });
    });

    describe('and an episode joins it there', () => {
        const FOLLOWING = '/api/items/abs%3Aep1/following';
        const episode = { ref: { source: 'abs', id: 'ep1' }, title: 'ep1', sub: 'The show', art: null, duration: 900 } as Item;
        const runsOut = async () => {
            rust.direct({ payload: { type: 'QueueExhausted', data: { generation: 1 } } });
            await settled();
        };
        const isAuralis = () => get(queueOwned);
        let stop = () => {};
        beforeAll(async () => {
            vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
            initAuralisPlayback();
            await initPlayerBridge();
        });
        beforeEach(async () => {
            hands({ following: [], unshuffled: [] });
            player.addToQueue([file]);
            await settled();
            rust.did = [];
            stop = comingUp.subscribe(() => {});
        });
        afterEach(() => stop());
        const comes = () => get(comingUp).map((card) => card.title);

        it('it is asked for once it is reached, and the show goes on once the queue ran out on it', async () => {
            queueItem(episode, 'end');
            await settled();
            expect([isAuralis(), plays(), titles()]).toEqual([false, 's3', ['s1', 's2', 's3', 'mine', 'ep1']]);
            void player.playFromQueue(4);
            await settled();
            expect([plays(), get(player.currentTime), comes()]).toEqual(['ep1', 61, ['ep2']]);
            await runsOut();
            expect([isAuralis(), plays(), titles()]).toEqual([false, 'abs:ep2', ['abs:ep2']]);
            // A seek beyond what is known of it stays there too.
            await seekItem(1e6);
            expect(isAuralis()).toBe(false);
            expect(await taps()).toEqual([]);
        });

        it('after a break while paused it goes on from where it was moved to, and unmoved from where the server has it', async () => {
            queueItem(episode, 'end');
            await settled();
            void player.playFromQueue(4);
            await settled();
            const breaks = async () => {
                await player.pause();
                player.activeBackend.set('none');
            };
            await breaks();
            await player.seek(0.5);
            await player.resume();
            await settled();
            expect([get(player.currentTime), isAuralis()]).toEqual([450, false]);
            await breaks();
            await player.resume();
            await settled();
            expect(get(player.currentTime)).toBe(61);
        });

        it('it plays at its show’s speed, and a new one is kept', async () => {
            queueItem(episode, 'next');
            await settled();
            void player.playFromQueue(get(player.queue).findIndex((track) => track.spoken));
            await settled();
            expect([isAuralis(), get(player.playbackSpeed)]).toEqual([false, 1.5]);
            player.setSpeed(2);
            expect([get(player.playbackSpeed), rust.speeds.splice(0)]).toEqual([2, [{ of: { source: 'abs', id: 'show' }, rate: 2 }]]);
        });

        it('music after it goes on from Auralis’s picks, with Autoplay on', async () => {
            appSettings.setAutoplay(true);
            queueItem(episode, 'next');
            player.addToQueue([song('s9')]);
            await settled();
            void player.playFromQueue(4);
            await settled();
            void player.playFromQueue(5);
            await settled();
            await runsOut();
            appSettings.setAutoplay(false);
            expect([isAuralis(), await taps()]).toEqual([true, [{ type: 'goOn' }]]);
        });

        it('what follows an episode is the server’s to say once Auralis has the queue', async () => {
            queueItem(episode, 'end');
            await settled();
            void player.playFromQueue(4);
            await settled();
            rust.now = playing('s8', 7);
            player.playTracks([song('s8')], 0);
            await settled();
            rust.did = [];
            refreshComing();
            await runsOut();
            expect([isAuralis(), plays(), comes()]).toEqual([true, 's8', []]);
            expect(rust.did).toEqual([]);
            // Also when its own queue lists an episode.
            await told(snapshot({ following: [row('ep1', { ref: { source: 'abs', id: 'ep1' }, queue: 'spoken' })] }));
            expect([titles().at(-1), comes()]).toEqual(['ep1', []]);
        });

        it('a list played while the server is asked what follows is what plays', async () => {
            queueItem(episode, 'end');
            await settled();
            void player.playFromQueue(4);
            await settled();
            rust.did = [];
            let answer = () => {};
            rust.follows = new Promise((done) => (answer = () => done()));
            await runsOut();
            expect(rust.did).toContain(FOLLOWING);
            rust.now = playing('s8', 7);
            player.playTracks([song('s8')], 0);
            await settled();
            answer();
            await settled();
            expect([isAuralis(), plays(), get(player.isPlaying)]).toEqual([true, 's8', true]);
            expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
        });

        it('an episode played takes Auralis’s queue back, and what the phone’s held is set aside', async () => {
            await playItem('abs:ep1');
            expect([isAuralis(), await taps()]).toEqual([true, [{ type: 'playItem', ref: { source: 'abs', id: 'ep1' } }]]);
            expect(ownAside()?.queue.map((track) => track.title)).toEqual(['s1', 's2', 's3', 'mine']);
        });
    });

    describe('and a book plays over it', () => {
        const book = song('b1', { external_id: 'abs:b1#0', spoken: true });
        beforeEach(async () => {
            hands({ shuffle: true });
            player.addToQueue([file]);
            await settled();
            player.currentTime.set(77);
        });

        it('it is set aside, over another book too, and can be put back', async () => {
            player.playTracks([book], 0);
            player.playTracks([{ ...book, id: 7 }], 0);
            await settled();
            expect(titles()).toEqual(['b1']);
            expect(bringOwnBack()).toBe(true);
            expect([titles(), plays(), get(player.currentTime)]).toEqual([['s1', 's2', 's3', 'mine', 's4', 's5'], 's3', 77]);
            expect([get(player.shuffle), get(player.shuffledIndices).length]).toEqual([true, 6]);
            expect(bringOwnBack()).toBe(false);
        });

        it('it is what Home offers to resume, and plays on from where it was', async () => {
            await playItem('abs:b1');
            await settled();
            await told(reading());
            expect(get(resumable)).toMatchObject({ queue: 'music', row: { title: 's3', sub: 'Her' }, at: 77, more: 3 });
            rust.did = [];
            await bringBack(get(resumable)!);
            await vi.advanceTimersByTimeAsync(10);
            expect([get(queueOwned), plays(), get(player.currentTime), titles().length]).toEqual([false, 's3', 77, 6]);
            expect(rust.asides).toContain(true);
            expect(vi.mocked(html5Play).mock.lastCall?.[2]).toBe(77);
        });

        it('a book paused in Auralis’s queue meanwhile is offered in its turn', async () => {
            expect(get(resumable)).toBeNull();
            await told(reading({ playing: false }));
            expect(get(resumable)).toMatchObject({ queue: 'spoken', row: { title: 'Two', sub: 'Tale' }, at: 700, words: { values: { title: 'Tale' } } });
            await taps();
            await bringBack(get(resumable)!);
            expect([await taps(), get(queueOwned)]).toEqual([[{ type: 'play' }], true]);
            expect(ownAside()?.currentTime).toBe(77);
            // Unless music was what Auralis had last.
            await told(snapshot());
        });

        it('it is gone once another list of music plays', async () => {
            player.playTracks([book], 0);
            await settled();
            expect(ownAside()?.currentTime).toBe(77);
            player.playTracks([song('s8')], 0);
            expect(ownAside()).toBeNull();
        });
    });

    describe('and somebody signs out', () => {
        beforeEach(async () => {
            hands();
            player.addToQueue([file]);
            await settled();
            rust.did = [];
        });
        const signsOut = async () => {
            session.update((s) => ({ ...s, signed_in: false, owns_queue: false, username: null }));
            await settled();
        };

        it('only the phone’s own songs stay, the next of them paused', async () => {
            await signsOut();
            expect([titles(), plays(), get(player.isPlaying), get(player.currentTime)]).toEqual([['mine'], 'mine', false, 0]);
            expect(rust.did).toContain('audio_stop');
        });

        it('one of the phone’s own plays on', async () => {
            player.currentTrack.set(file);
            player.queueIndex.set(3);
            await signsOut();
            expect([titles(), plays(), get(player.isPlaying), get(player.queueIndex)]).toEqual([['mine'], 'mine', true, 0]);
            expect(rust.did).not.toContain('audio_stop');
        });

        it('the same goes for what was set aside, and when another person signs in instead', async () => {
            player.playTracks([song('b1', { external_id: 'abs:b1#0', spoken: true })], 0);
            await settled();
            session.update((s) => ({ ...s, username: 'omar' }));
            await settled();
            expect([titles(), plays()]).toEqual([[], undefined]);
            expect(ownAside()?.queue.map((track) => track.title)).toEqual(['mine']);
        });
    });

    describe('Learn from What I Play', () => {
        const learns = async (on: boolean) => {
            await setLearns(on);
            session.update((s) => ({ ...s, learns: on, owns_queue: on }));
            await settled();
        };

        it('turned off, hands the queue over before the server is to hear no more, and takes no list back', async () => {
            hands();
            await learns(false);
            expect(rust.did.filter((did) => did.startsWith('auralis'))).toEqual(
                ['auralis_queue_hand_over', 'auralis_queue_handed_over', 'auralis_learn']);
            expect([titles(), plays(), get(player.isPlaying)]).toEqual([['s1', 's2', 's3', 's4', 's5'], 's3', true]);
            player.playTracks([song('s8')], 0);
            expect([await taps(), get(queueOwned), titles()]).toEqual([[], false, ['s8']]);
        });

        it('turned off while a book plays, has that go on from there the old way', async () => {
            hands({ ...reading(), unshuffled: [] } as Partial<Handed>, { sounds: false, playing: false, position: 700 });
            await told(reading());
            const isLast = player.askToPlay();
            await learns(false);
            await settled();
            expect([titles(), get(player.currentTime), get(queueOwned)]).toEqual([['abs:b1'], 700, false]);
            expect(await taps()).toEqual([]);
            // Nobody asked for it anew.
            expect(isLast()).toBe(true);
        });

        it('turned off, a song tapped while a book is still asked for is what plays', async () => {
            hands();
            await learns(false);
            let answer = () => {};
            rust.plans = new Promise((done) => (answer = () => done()));
            const book = playItem('abs:b1');
            await settled();
            player.playTracks([song('s8')], 0);
            answer();
            await settled();
            expect([await book, titles(), get(opening)]).toEqual([false, ['s8'], null]);
        });

        it('turned off while a book is paused, keeps the music that waited, paused', async () => {
            hands({ ...reading({ playing: false }), unshuffled: [] } as Partial<Handed>, { sounds: false, playing: false, position: 700 });
            await told(reading({ playing: false }));
            await learns(false);
            await settled();
            expect([titles(), get(player.isPlaying)]).toEqual([['s3'], false]);
        });

        it('turned on again, changes nothing until a list is played', async () => {
            hands();
            await learns(false);
            player.dismissPlayer();
            await learns(true);
            expect(get(queueOwned)).toBe(false);
            player.playTracks([song('s8')], 0);
            expect(get(queueOwned)).toBe(true);
        });
    });
});

describe('what Audion does with each song heard', () => {
    const heardFor = (seconds: number) => vi.advanceTimersByTimeAsync(seconds * 1000);

    it('a song is recorded once, for as long as it was heard', async () => {
        await told(playing('s41', 10, { loading: true }));
        await heardFor(20);
        await told(playing('s41', 10));
        await heardFor(30);
        await told(playing('s41', 10, { playing: false }));
        await heardFor(500);
        await told(playing('s41', 10, { currents: { music: row('s41', { itemId: 'given' }), spoken: null } }));
        await heardFor(31);
        spies.recordTrackPlay.mockClear();
        await told(playing('s42', 11));
        await told(playing('s42', 11, { shuffle: true }));
        expect(spies.recordTrackPlay).toHaveBeenCalledOnce();
        expect(spies.recordTrackPlay).toHaveBeenCalledWith(expect.any(Number), null, 61);
    });

    it('one passed over at once is not, and one played twice in a row is twice', async () => {
        await told(playing('s43', 12));
        spies.recordTrackPlay.mockClear();
        await heardFor(4);
        await told(playing('s44', 13));
        expect(spies.recordTrackPlay).not.toHaveBeenCalled();
        await heardFor(10);
        await told(playing('s44', 14));
        await heardFor(10);
        await told(playing('s45', 15));
        expect(spies.recordTrackPlay).toHaveBeenCalledTimes(2);
    });

    it('plugins and the scrobblers hear of each song once, when it plays', async () => {
        toggleScrobbling();
        const changed = vi.fn();
        player.pluginEvents.on('trackChange', changed);
        await told(playing('s46', 16, { playing: false }));
        expect(changed).not.toHaveBeenCalled();
        await told(playing('s46', 16, { loading: true }));
        await told(playing('s46', 16));
        expect(changed).toHaveBeenCalledOnce();
        expect(changed.mock.calls[0][0].track.title).toBe('s46');
        expect(spies.nowPlaying).toHaveBeenCalledOnce();
        expect(spies.listenbrainz).toHaveBeenCalledOnce();
        await heardFor(120);
        await told(playing('s47', 17));
        expect(changed.mock.calls[1][0]).toMatchObject({ track: { title: 's47' }, previousTrack: { title: 's46' } });
        expect(spies.scrobble).toHaveBeenCalledOnce();
        expect(spies.scrobble).toHaveBeenCalledWith('Her', 's46', null, 200);
        player.pluginEvents.off('trackChange', changed);
        toggleScrobbling();
    });
});
