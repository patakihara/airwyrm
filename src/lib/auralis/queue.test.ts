import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import type { Row, Snapshot, Tap } from './player';

const { rust, spies } = vi.hoisted(() => {
    const none = () => vi.fn(async () => {});
    return {
        /** What the Rust side has and gets. */
        rust: {
            now: null as unknown, library: [] as unknown[], taps: [] as unknown[], asked: [] as string[][],
            asides: 0, loudness: [] as unknown[],
            tell: (_: { payload: unknown }) => {},
        },
        spies: {
            recordTrackPlay: none(), recordRecentPlayContext: vi.fn(), start: vi.fn(), stop: vi.fn(),
            listenbrainz: none(), nowPlaying: none(), scrobble: none(), addToast: vi.fn(), metadata: none(),
        },
    };
});
vi.mock('@tauri-apps/api/core', () => ({
    convertFileSrc: (path: string) => path,
    invoke: vi.fn(async (command: string, given: { tap: unknown; keys: string[] }) => {
        if (command === 'auralis_queue') rust.taps.push(given.tap);
        if (command === 'auralis_queue_now') return rust.now;
        if (command === 'auralis_queue_aside') rust.asides++;
        if (command === 'auralis_queue_loudness') rust.loudness.push((given as unknown as { loudness: unknown }).loudness);
        if (command === 'auralis_status') return { server: '', signed_in: false, owns_queue: false };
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
        return () => {};
    }),
}));
// These and the player import each other, which only the app's own order of loading survives.
vi.mock('$lib/stores/plugin-store', () => ({ pluginStore: { getRuntime: () => null } }));
vi.mock('$lib/stores/websocket', async () => {
    const { writable } = await import('svelte/store');
    return { activeRemoteDevice: writable(null), wsStore: { send: vi.fn(), onMessage: () => () => {} } };
});
vi.mock('$lib/api/tauri', async (original) => ({
    ...(await original<typeof import('$lib/api/tauri')>()),
    submitListenbrainzListen: spies.listenbrainz,
    submitLastfmNowPlaying: spies.nowPlaying, submitLastfmScrobble: spies.scrobble,
}));
vi.mock('$lib/stores/activity', () => ({
    recordTrackPlay: spies.recordTrackPlay, recordRecentPlayContext: spies.recordRecentPlayContext,
}));
vi.mock('$lib/stores/toast', () => ({ addToast: spies.addToast }));
vi.mock('$lib/stores/player/reckoning', async (original) => ({
    ...(await original<typeof import('$lib/stores/player/reckoning')>()), _startReckoning: spies.start, _stopReckoning: spies.stop,
}));
vi.mock('$lib/stores/player/media-session', async (original) => ({
    ...(await original<typeof import('$lib/stores/player/media-session')>()),
    updateMediaSessionMetadata: spies.metadata, updateMediaSessionPlaybackState: vi.fn(), updateMediaSessionPosition: vi.fn(),
    updateSmtcMetadata: vi.fn(async () => {}), updateSmtcPlaybackState: vi.fn(),
}));

import * as player from '$lib/stores/player';
import { appSettings } from '$lib/stores/settings';
import { sleepTimerMode, startSleepTimerEndOfTrack, stopSleepTimer } from '$lib/stores/sleepTimer';
import { session } from './api';
import { queueOwned } from './owner';
import { initAuralisQueue } from './queue';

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
/** "s1" and "s2" were heard, "s3" plays, "s4" to "s6" follow. */
const snapshot = (more: Partial<Snapshot> = {}): Snapshot => ({
    active: 'music', currents: { music: row('s3'), spoken: null }, begun: 3, heard: [row('s1'), row('s2')],
    following: [row('s4'), row('s5'), row('s6')], shuffle: false, repeat: 'off', stopsAfterThis: false, playing: true,
    loading: false, position: 12, notice: null, ...more,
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
const titles = () => get(player.queue).map((track) => track.title);

vi.useFakeTimers();
await initAuralisQueue();

beforeEach(async () => {
    vi.spyOn(console, 'log').mockImplementation(() => {});
    Object.assign(rust, { now: snapshot(), library: [], taps: [], asked: [], asides: 0 });
    player.shuffle.set(false);
    player.activeBackend.set('none');
    queueOwned.set(true);
    await settled();
    vi.clearAllMocks();
});

afterEach(async () => {
    // It counts no song of the test before.
    await told(null);
    queueOwned.set(false);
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
        expect(get(player.currentTrack)).toMatchObject({ external_id: 'abs:b1', spoken: true });
        expect(rust.asked.flat()).not.toContain('abs:b1');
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
});

describe('what is asked of Audion’s functions, as taps', () => {
    it('a song in a list replaces the queue from that song on', async () => {
        const context = { type: 'album', albumId: 5 } as const;
        const outside = song('x', { external_id: 'ytmusic:x', cover_url: 'auralis-cover:///api/art/x' });
        const mine = song('s31', { cover_url: 'auralis-cover://jellyfin:s31' });
        player.playTracks([outside, mine], 1, context);
        expect(await taps()).toEqual([{
            type: 'playList', from: 1, songs: [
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

    it('a Shuffle button has it shuffled before the list plays', async () => {
        player.shuffle.set(true);
        player.playTracks([song('s1')], 0);
        expect((await taps()).map((tap) => tap.type)).toEqual(['shuffle', 'playList']);
        await told(snapshot({ shuffle: true }));
        player.playTracks([song('s1')], 0);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
        player.shuffle.set(false);
        player.playTracks([song('s1')], 0);
        expect((await taps())[0]).toEqual({ type: 'shuffle', on: false });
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

    it('songs added play next, and what follows can be taken out, moved and cleared', async () => {
        player.addToQueue([song('s1'), song('s2')]);
        player.removeFromQueue(4);
        player.removeFromQueue(0);
        player.removeFromQueue(2);
        player.clearUpcoming();
        expect(await taps()).toEqual([
            { type: 'playNext', songs: [wanted('s1'), wanted('s2')] }, { type: 'remove', ids: ['e-s5'] }, { type: 'clear' },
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

    it('a player put away is paused, and comes back when something plays', async () => {
        player.dismissPlayer();
        expect(await taps()).toEqual([{ type: 'pause' }]);
        await told(snapshot({ playing: false }));
        expect([get(player.currentTrack), get(player.activeBackend)]).toEqual([null, 'none']);
        player.resume();
        expect(await taps()).toEqual([]);
        await told(playing('s4', 4));
        expect(get(player.currentTrack)?.title).toBe('s4');
    });

    it('a list plays here also when another device was controlled', async () => {
        player.activeBackend.set('remote');
        player.playTracks([song('s1')], 0);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
        await told(playing('s1', 4));
        expect(get(player.currentTrack)?.title).toBe('s1');
    });

    it.each([
        ['a file of the phone’s', { external_id: null }],
        ['another server’s song', { external_id: '1234', source_type: 'subsonic' }],
        ['a file of a book', { external_id: 'abs:b1#0' }],
        ['a chapter', { external_id: 'abs:b1', spoken: true }],
    ])('%s is not added, and plays from the phone’s own queue', async (_, more) => {
        const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
        const other = song('s2', more);
        player.addToQueue([other]);
        expect(warn).toHaveBeenCalledOnce();
        await told(snapshot({ repeat: 'one' }));
        player.playTracks([song('s1'), other], 1);
        // The other queue is silent before this one starts.
        expect([get(queueOwned), get(player.currentTrack), get(player.queue)]).toEqual([false, null, []]);
        expect(await taps()).toEqual([]);
        expect(rust.asides).toBe(1);
        expect([titles(), get(player.currentTrack)?.title, get(player.repeat)]).toEqual([['s1', 's2'], 's2', 'none']);
        await told(snapshot());
        expect(titles()).toEqual(['s1', 's2']);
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

    it('stays shuffled while a book plays, which is not', async () => {
        rust.now = snapshot({ shuffle: true });
        await told(snapshot({ shuffle: true }));
        player.playTracks([song('s2', { external_id: 'abs:b1#0', spoken: true })], 0);
        await taps();
        expect(get(player.shuffle)).toBe(false);
        player.playTracks([song('s1')], 0);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
        expect(get(player.shuffle)).toBe(true);
    });

    it('is Auralis’s when a song is asked for before the phone’s file has started', async () => {
        player.playTracks([file], 0);
        player.playTracks([song('s1')], 0);
        expect((await taps()).map((tap) => tap.type)).toEqual(['playList']);
        expect([rust.asides, get(queueOwned)]).toEqual([1, true]);
        expect(get(player.currentTrack)?.title).not.toBe('s2');
    });

    it('is as the sign-in says, and a song that plays goes on until another does', async () => {
        await told(null);
        queueOwned.set(false);
        await owns(true);
        expect(get(queueOwned)).toBe(true);
        await owns(false);
        expect(get(queueOwned)).toBe(false);
        player.currentTrack.set(file);
        await owns(true);
        expect([get(queueOwned), get(player.currentTrack)]).toEqual([false, file]);
        player.playTracks([song('s1')], 0);
        expect(get(queueOwned)).toBe(true);
        await owns(false);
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
