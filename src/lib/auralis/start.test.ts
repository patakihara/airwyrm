import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import type { PersistedState } from '$lib/stores/persist';
import type { Session } from './api';

/** Whose queue it is when the app, or its page alone, starts anew. */

const { rust, kept } = vi.hoisted(() => {
    const kept = new Map<string, string>();
    vi.stubGlobal('localStorage', {
        getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value),
        removeItem: (key: string) => kept.delete(key),
    });
    return {
        kept,
        rust: {
            status: {} as Record<string, unknown>, now: null as unknown, did: [] as unknown[], engine: null as string[] | null,
            /** What Audion's own queue plays already. */
            own: null as unknown,
            tell: (_: { payload: unknown }) => {},
        },
    };
});
vi.mock('@tauri-apps/api/core', () => ({
    convertFileSrc: (path: string) => path, isTauri: () => true,
    invoke: vi.fn(async (command: string, given?: { tap?: unknown; clear?: boolean; tracks?: { path: string }[] }) => {
        if (command === 'player_sync_queue') rust.engine = given!.tracks!.map((track) => track.path);
        if (command === 'auralis_status') return rust.status;
        if (command === 'auralis_queue_now') return rust.now;
        if (command === 'auralis_own_plays') return rust.own;
        if (/^audio_(play|pause|resume|stop)$/.test(command)) rust.did.push(command);
        if (command === 'auralis_queue') rust.did.push(given!.tap);
        if (command === 'auralis_queue_aside') rust.did.push(`aside, ${given!.clear ? 'cleared' : 'kept'}`);
        return command === 'auralis_queue_tracks' ? [] : null;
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
vi.mock('$lib/stores/lyrics', async () => ({ lyricsVisible: (await import('svelte/store')).writable(false) }));

const song = (id: string) => ({ id: Number(id.slice(1)), title: id, artist: 'Her', duration: 200, external_id: `jellyfin:${id}` }) as Track;
const file = { id: 900, title: 'mine', duration: 100, path: '/music/mine.mp3' } as Track;
const state = (tracks: Track[], more: Partial<PersistedState> = {}) => ({
    queue: tracks, queueIndex: 1, currentTime: 42, repeat: 'none', shuffle: false, shuffledIndices: [], shuffledIndex: 0,
    userQueueCount: 0, volume: 0.5, duration: 200, ...more,
});
const theirs = {
    active: 'music', begun: 1, heard: [], following: [], shuffle: false, repeat: 'off', stopsAfterThis: false, playing: false,
    loading: false, position: 5, notice: null, currents: {
        music: { itemId: 'e', ref: { source: 'jellyfin', id: 'web' }, title: 'web', sub: null, duration: 9, art: null, queue: 'music', autoplay: false },
        spoken: null,
    },
};
const settled = () => new Promise((done) => setTimeout(done, 5));

/** The page starts, with `saved` kept from before and Auralis's word on whose queue it was. */
async function starts(saved: object | null, owner?: string, more: object = {}) {
    kept.clear();
    if (saved) kept.set('rlist_player_state', JSON.stringify(saved));
    if (owner) kept.set('auralis_queue_owner', owner);
    rust.status = { signed_in: true, learns: true, owns_queue: true, needs_update: false, username: 'kara', server: '', media_base: '', ...more };
    vi.resetModules();
    const player = await import('$lib/stores/player');
    const { queueOwned } = await import('./owner');
    const { initAuralisQueue } = await import('./queue');
    const { initializeFromPersistedState } = await import('$lib/stores/persist');
    await initAuralisQueue();
    initializeFromPersistedState();
    await settled();
    return {
        player, owner: () => (get(queueOwned) ? 'auralis' : 'own'), marked: () => kept.get('auralis_queue_owner'),
        shows: () => [get(player.queue).map((track) => track.title), get(player.currentTrack)?.title, get(player.isPlaying)],
        becomes: async (more: Partial<Session>) => {
            (await import('./api')).session.update((s) => ({ ...s, ...more }));
            await settled();
        },
        tells: async (now: unknown) => {
            rust.tell({ payload: now });
            await settled();
        },
    };
}

beforeEach(() => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {}, addEventListener: () => {} });
    vi.spyOn(console, 'log').mockImplementation(() => {});
    Object.assign(rust, { now: null, did: [], engine: null, own: null });
});
afterEach(() => vi.restoreAllMocks());

it('Auralis’s queue is Auralis’s still', async () => {
    rust.now = theirs;
    const app = await starts(state([]), 'auralis');
    expect([app.owner(), app.shows(), rust.did]).toEqual(['auralis', [['web'], 'web', false], []]);
});

it('the phone’s own is the phone’s still, paused where it was, and Auralis’s player lets go', async () => {
    rust.now = theirs;
    const app = await starts(state([song('s1'), song('s2')]), 'own');
    expect([app.owner(), app.shows(), rust.did]).toEqual(['own', [['s1', 's2'], 's2', false], ['aside, kept']]);
    // The engine's player goes by it, for Next and for what follows by itself.
    expect(rust.engine).toHaveLength(2);
    await app.tells(theirs);
    expect([app.owner(), app.shows()[1], app.marked()]).toEqual(['own', 's2', 'own']);
});

describe('a song that a car started before the page was there', () => {
    const mine = (id: string) => ({ ...song(id), local_src: `/music/${id}.mp3` });
    const own = (more: object = {}) => ({
        ids: [1, 2, 3], index: 1, repeat: 'all', shuffle: false, shuffledIndices: [], shuffledIndex: 0,
        tracks: [mine('s1'), mine('s2'), mine('s3')], position: 31, playing: true, ...more,
    });

    it.each([['auralis', state([])], ['own', state([song('s8'), song('s9')])], [undefined, state([song('s8'), song('s9')])]])(
        'plays on from the phone’s own queue, with Auralis’s aside, when that was %s before', async (owner, saved) => {
            rust.now = theirs;
            rust.own = own();
            const app = await starts(saved, owner);
            expect([app.owner(), app.shows(), app.marked()]).toEqual(['own', [['s1', 's2', 's3'], 's2', true], 'own']);
            expect([get(app.player.activeBackend), get(app.player.duration), get(app.player.repeat)]).toEqual(['native', 200, 'all']);
            expect(get(app.player.currentTime)).toBeGreaterThanOrEqual(31);
            expect(get(app.player.volume)).toBe(0.5);
            expect(rust.engine).toEqual(['/music/s1.mp3', '/music/s2.mp3', '/music/s3.mp3']);
            // Nothing is told to stop or start over.
            await app.tells(theirs);
            expect([app.owner(), rust.did.filter((did) => did !== 'aside, kept')]).toEqual(['own', []]);
            await app.player.togglePlay();
            expect([get(app.player.isPlaying), rust.did.at(-1)]).toEqual([false, 'audio_pause']);
            // A list has Auralis's queue again.
            app.player.playTracks([song('s4'), song('s5')], 0, { type: 'album', albumId: 5 });
            await settled();
            expect([app.owner(), rust.did.at(-1)]).toEqual(['auralis', expect.objectContaining({ type: 'playList', from: 0 })]);
        });

    it('and paused is there to go on', async () => {
        rust.own = own({ playing: false });
        const app = await starts(state([]), 'auralis');
        expect([app.owner(), app.shows()[1], app.shows()[2], get(app.player.currentTime)]).toEqual(['own', 's2', false, 31]);
        await app.player.togglePlay();
        expect(rust.did.at(-1)).toBe('audio_resume');
    });

    it('is left alone when the page does not know all of it', async () => {
        rust.own = own({ tracks: [mine('s1'), mine('s2')] });
        rust.now = theirs;
        const app = await starts(state([]), 'auralis');
        expect([app.owner(), app.shows()[1], rust.did]).toEqual(['auralis', 'web', []]);
    });

    it('is there too for who has no queue on Auralis', async () => {
        rust.own = own();
        const app = await starts(null, undefined, { signed_in: false, owns_queue: false });
        expect([app.owner(), app.shows()[1], app.shows()[2], app.marked(), rust.did]).toEqual(['own', 's2', true, undefined, []]);
    });
});

describe('a server without a queue', () => {
    const older = { owns_queue: false, needs_update: true };

    it('leaves the phone its own, and is asked nothing', async () => {
        const app = await starts(state([song('s1'), song('s2')]), undefined, older);
        expect([app.owner(), app.shows()[1], rust.did, app.marked()]).toEqual(['own', 's2', [], undefined]);
    });

    it('may be known for one only once the phone’s queue waits to go there: it stays', async () => {
        const app = await starts(state([song('s1'), song('s2')]));
        await app.becomes(older);
        app.player.playTracks([song('s3'), song('s4')], 0);
        await settled();
        expect([app.owner(), app.shows()[0], app.marked(), rust.did]).toEqual(['own', ['s3', 's4'], undefined, ['aside, kept']]);
        // Once it is newer, what plays goes on until a list is played.
        await app.becomes({ owns_queue: true, needs_update: false });
        await app.tells(theirs);
        expect([app.owner(), app.shows()[0], app.marked()]).toEqual(['own', ['s3', 's4'], 'own']);
        expect(rust.did).toEqual(['aside, kept']);
    });
});

describe('the first time Auralis has a queue', () => {
    it('the one the phone kept goes to it once there is a session, paused where it was', async () => {
        const app = await starts(state([song('s1'), song('s2'), song('s3')], { repeat: 'all' }));
        expect([app.owner(), app.shows(), app.marked()]).toEqual(['own', [['s1', 's2', 's3'], 's2', false], undefined]);
        await app.tells(theirs);
        expect([app.owner(), app.marked()]).toEqual(['auralis', 'auralis']);
        expect(rust.did[1]).toMatchObject({
            type: 'takeList', songs: [{ title: 's2' }, { title: 's3' }, { title: 's1' }], at: 42, shuffle: false, repeat: 'queue',
        });
        expect(rust.did).toHaveLength(2);
    });

    it('in the order it plays in when it is shuffled', async () => {
        rust.now = theirs;
        const app = await starts(state([song('s1'), song('s2'), song('s3')], { shuffle: true, shuffledIndices: [2, 1, 0], shuffledIndex: 1 }));
        expect(app.owner()).toBe('auralis');
        expect(rust.did[1]).toMatchObject({ songs: [{ title: 's2' }, { title: 's1' }], shuffle: true });
    });

    it('one with a song that Auralis cannot name stays the phone’s', async () => {
        const app = await starts(state([song('s1'), file]));
        await app.tells(theirs);
        expect([app.owner(), app.shows()[1], app.marked(), rust.did]).toEqual(['own', 'mine', 'own', ['aside, kept']]);
    });

    it('one that plays already stays too', async () => {
        const app = await starts(state([song('s1'), song('s2')]));
        app.player.activeBackend.set('native');
        app.player.isPlaying.set(true);
        await app.tells(theirs);
        expect([app.owner(), app.marked(), rust.did]).toEqual(['own', 'own', ['aside, kept']]);
    });

    it('with none kept it is Auralis’s at once', async () => {
        const app = await starts(null);
        expect([app.owner(), app.marked(), rust.did]).toEqual(['auralis', 'auralis', []]);
    });
});
