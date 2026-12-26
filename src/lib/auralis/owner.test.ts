import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import type { PlayerDirective } from '$lib/stores/player/player';

const { invoke, listeners, getFullTrack } = vi.hoisted(() => ({
    getFullTrack: vi.fn(async (): Promise<unknown> => null),
    invoke: vi.fn(async (_command?: string): Promise<unknown> => null),
    listeners: new Map<string, (event: { payload: unknown }) => void>(),
}));
vi.mock('@tauri-apps/api/core', () => ({ invoke, convertFileSrc: (path: string) => path, isTauri: () => true }));
const listen = async (name: string, heard: (event: { payload: unknown }) => void) => {
    listeners.set(name, heard);
    return () => {};
};
vi.mock('@tauri-apps/api/event', () => ({ listen: (...given: Parameters<typeof listen>) => listen(...given) }));
vi.mock('$lib/api/tauri', async (original) => ({
    ...(await original<typeof import('$lib/api/tauri')>()), listen: (...given: Parameters<typeof listen>) => listen(...given),
}));
vi.mock('$lib/stores/replayGain', () => ({ resolveTrackReplayGainDb: () => null, initReplayGainListeners: async () => {} }));
// These and the player import each other, which only the app's own order of loading survives.
vi.mock('$lib/stores/plugin-store', () => ({ pluginStore: { getRuntime: () => null } }));
vi.mock('$lib/stores/websocket', async () => {
    const { writable } = await import('svelte/store');
    return { activeRemoteDevice: writable(null), wsStore: { send: vi.fn(), onMessage: () => () => {} } };
});
vi.mock('$lib/stores/lyrics', async () => {
    const { writable } = await import('svelte/store');
    return { lyricsVisible: writable(false) };
});
vi.mock('$lib/stores/library', async (original) => ({
    ...(await original<typeof import('$lib/stores/library')>()), getFullTrack,
    loadLibrary: async () => {}, loadPlaylists: async () => {},
}));
vi.mock('$lib/services/html5-audio', async (original) => {
    const real = await original<typeof import('$lib/services/html5-audio')>();
    return Object.fromEntries(Object.entries(real).map(([name, it]) => [name, typeof it === 'function' ? vi.fn() : it]));
});
vi.mock('$lib/services/native-audio', async (original) => ({
    ...(await original<typeof import('$lib/services/native-audio')>()), shouldUseNativeAudio: async () => true,
}));

import * as html5 from '$lib/services/html5-audio';
import { initializeFromPersistedState, savePersistedState } from '$lib/stores/persist';
import * as player from '$lib/stores/player';
import { _schedulePreload, handleTrackEnd, registerItemHooks, trySkipOnPlaybackError } from '$lib/stores/player/playback';
import { initPlayerBridge } from '$lib/stores/player/player';
import { session, type Item } from './api';
import { syncLibrary } from './library';
import { queueOwned, registerQueueOwner, type QueueOwner } from './owner';
import { queueItem } from './play';

const track = (id: number) => ({ id, path: `/music/${id}.flac`, title: `${id}`, artist: 'A', album: 'B', duration: 100 }) as Track;
const list = [track(1), track(2), track(3)];
const context = { type: 'album', albumId: 4 } as const;
const stores = {
    queue: player.queue, queueIndex: player.queueIndex, userQueueCount: player.userQueueCount, shuffle: player.shuffle,
    shuffledIndices: player.shuffledIndices, shuffledIndex: player.shuffledIndex, repeat: player.repeat,
    currentTrack: player.currentTrack, currentTime: player.currentTime, duration: player.duration,
    isPlaying: player.isPlaying, isTrackLoading: player.isTrackLoading, activeBackend: player.activeBackend,
    playbackContext: player.playbackContext, volume: player.volume,
};
const all = () => Object.fromEntries(Object.entries(stores).map(([name, store]) => [name, get(store as typeof player.queue)]));
const owner = new Proxy({} as Record<keyof QueueOwner, ReturnType<typeof vi.fn>>, {
    get: (made, name: keyof QueueOwner) => (made[name] ??= vi.fn()),
});

/** Each of Audion's functions that asks, how it is called, and what the owner then gets. */
const LISTS: [keyof QueueOwner, () => unknown, unknown[]][] = [
    ['playTrack', () => player.playTrack(list[2], false, 7), [list[2], 7]],
    ['playTracks', () => player.playTracks(list, 1, context, 5, true), [list, 1, context, 5, true]],
    ['playFromQueue', () => player.playFromQueue(2, 9), [2, 9]],
    ['dismissPlayer', () => player.dismissPlayer(), []],
    ['addToQueue', () => player.addToQueue([track(5)], context), [[track(5)], context]],
    ['removeFromQueue', () => player.removeFromQueue(2), [2]],
    ['reorderQueue', () => player.reorderQueue(1, 2), [1, 2]],
    ['clearUpcoming', () => player.clearUpcoming(), []],
];
const CONTROLS: [keyof QueueOwner, () => unknown, unknown[]][] = [
    ['togglePlay', () => player.togglePlay(), []],
    ['pause', () => player.pause(), []],
    ['resume', () => player.resume(), []],
    ['nextTrack', () => player.nextTrack(), []],
    ['previousTrack', () => player.previousTrack(), []],
    ['seek', () => player.seek(0.5, 3), [0.5, 3]],
    ['toggleShuffle', () => player.toggleShuffle(), []],
    ['cycleRepeat', () => player.cycleRepeat(), []],
];
/** One song is left, and the page itself sees to what comes after it, not Rust. */
const queueEndsOnThePage = () => {
    vi.stubGlobal('window', { addEventListener: () => {}, removeEventListener: () => {} });
    player.queue.set([list[0]]);
    player.activeBackend.set('html5');
};
const settled = () => new Promise((done) => setTimeout(done, 5));
const html5Calls = () => Object.values(html5).flatMap((it) => (vi.isMockFunction(it) ? it.mock.calls : []));

beforeEach(async () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: { invoke }, addEventListener: () => {}, removeEventListener: () => {} });
    vi.stubGlobal('requestAnimationFrame', () => 1);
    vi.stubGlobal('cancelAnimationFrame', () => {});
    vi.spyOn(console, 'log').mockImplementation(() => {});
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    registerQueueOwner(owner as unknown as QueueOwner);
    queueOwned.set(false);
    player.queue.set([...list]);
    player.queueIndex.set(0);
    player.userQueueCount.set(0);
    player.shuffle.set(false);
    player.shuffledIndices.set([]);
    player.repeat.set('none');
    player.currentTrack.set(list[0]);
    player.currentTime.set(20);
    player.duration.set(100);
    player.isPlaying.set(true);
    player.isTrackLoading.set(false);
    player.playbackContext.set(null);
    player.activeBackend.set('native');
    await settled();
    vi.clearAllMocks();
});

afterEach(() => {
    queueOwned.set(false);
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('while Auralis has the queue', () => {
    it.each([...LISTS, ...CONTROLS])('%s asks it, and does nothing itself', async (name, call, given) => {
        queueOwned.set(true);
        const before = all();
        call();
        await settled();
        expect(owner[name]).toHaveBeenCalledExactlyOnceWith(...given);
        expect(all()).toEqual(before);
        expect(invoke).not.toHaveBeenCalled();
        expect(html5Calls()).toEqual([]);
    });

    it('playTrackById asks it by way of playTracks', async () => {
        getFullTrack.mockResolvedValue(list[1]);
        queueOwned.set(true);
        const before = all();
        await player.playTrackById(2);
        expect(owner.playTracks).toHaveBeenCalledExactlyOnceWith([list[1]], 0, undefined, 0, undefined);
        expect(all()).toEqual(before);
        expect(invoke).not.toHaveBeenCalled();
    });

    it('an episode for the queue is asked of it', async () => {
        queueOwned.set(true);
        const before = all();
        queueItem({ ref: { source: 'abs', id: 'e' }, title: 'E', sub: 'Show', art: null, duration: 9 } as Item, 'end');
        expect(owner.queueItem).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ title: 'E' }), 'end');
        expect(all()).toEqual(before);
    });

    it('Audion’s queue does not run out, so nothing follows it', async () => {
        const hooks = { step: () => false, restart: () => false, ended: vi.fn(() => Promise.resolve(false)), reached: vi.fn() };
        registerItemHooks(hooks);
        queueEndsOnThePage();
        queueOwned.set(true);
        const before = all();
        handleTrackEnd();
        await settled();
        expect([hooks.ended.mock.calls.length, all()]).toEqual([0, before]);
        queueOwned.set(false);
        handleTrackEnd();
        await settled();
        expect(hooks.ended).toHaveBeenCalledOnce();
    });

    it('nor what follows after all, when it got the queue while that was looked for', async () => {
        let answer = (_: boolean) => {};
        registerItemHooks({ step: () => false, restart: () => false, reached: vi.fn(), ended: () => new Promise((done) => (answer = done)) });
        queueEndsOnThePage();
        handleTrackEnd();
        expect(get(player.isTrackLoading)).toBe(true);
        queueOwned.set(true);
        const before = all();
        answer(false);
        await settled();
        expect(all()).toEqual(before);
    });

    it('nothing is loaded ahead, skipped, or moved on to by Audion', async () => {
        await initPlayerBridge();
        queueOwned.set(true);
        const before = all();
        _schedulePreload();
        trySkipOnPlaybackError('decoder');
        const directives: PlayerDirective[] = [
            { type: 'QueueExhausted', data: { generation: 1 } },
            {
                type: 'Advance', data: {
                    generation: 1, reason: 'user_next', queue_index: 1,
                    track: { id: 2, path: '/music/2.flac', duration_secs: 100, is_streaming: false },
                },
            },
        ];
        directives.forEach((payload) => listeners.get('player://event')!({ payload }));
        await settled();
        expect(all()).toEqual(before);
        expect(invoke).not.toHaveBeenCalled();
    });

    it('the engine’s errors are the player’s to answer', async () => {
        await player.initAudioBackend();
        const told = listeners.get('audio://event')!;
        const fail = () => told({ payload: { type: 'Error', data: { message: 'Stream error (http)' } } });
        vi.spyOn(console, 'error').mockImplementation(() => {});
        queueOwned.set(true);
        const before = all();
        fail();
        await settled();
        expect(all()).toEqual(before);
        queueOwned.set(false);
        fail();
        await settled();
        expect(all()).not.toEqual(before);
    });

    it('where the engine is in its file, and that it goes on or ends, is the player’s to show', async () => {
        await player.initAudioBackend();
        const told = listeners.get('audio://event')!;
        player.isPlaying.set(false);
        player.currentTime.set(700);
        player.duration.set(3000);
        const says = async () => {
            told({ payload: { type: 'StateChanged', data: { generation: 1, position: 0 } } });
            told({ payload: { type: 'TrackAdvanced', data: { generation: 2, new_path: 'x', duration: { secs: 90, nanos: 0 } } } });
            told({ payload: { type: 'TrackFinished', data: { generation: 2 } } });
            await settled();
        };
        queueOwned.set(true);
        const before = all();
        await says();
        expect(all()).toEqual(before);
        queueOwned.set(false);
        await says();
        expect(all()).not.toEqual(before);
    });

    it.each(CONTROLS)('%s goes to another device while that is controlled from here', async (name, call) => {
        queueOwned.set(true);
        player.activeBackend.set('remote');
        call();
        await settled();
        expect(owner[name]).not.toHaveBeenCalled();
    });

    it.each([true, false])('and a button that shuffles its list or not does so in Audion’s: %s', (on) => {
        player.shuffle.set(!on);
        player.playTracks(list, 1);
        expect(get(player.shuffle)).toBe(!on);
        player.playTracks(list, 1, undefined, 0, on);
        expect([get(player.shuffle), get(player.queueIndex)]).toEqual([on, 1]);
        expect(owner.playTracks).not.toHaveBeenCalled();
    });

    it('songs gone from the library stay in its queue', async () => {
        const gone = { ...track(6), source_type: 'auralis', external_id: 'jellyfin:gone' };
        player.queue.set([list[0], gone]);
        session.update((s) => ({ ...s, signed_in: true }));
        invoke.mockImplementation(async (command?: string) => (command === 'auralis_sync_library' ? { changed: true, importing: false } : null));
        queueOwned.set(true);
        await syncLibrary();
        expect(owner.removeFromQueue).not.toHaveBeenCalled();
        expect(get(player.queue)).toEqual([list[0], gone]);
        queueOwned.set(false);
        await syncLibrary();
        expect(get(player.queue)).toEqual([list[0]]);
        invoke.mockImplementation(async () => null);
        session.update((s) => ({ ...s, signed_in: false }));
    });

    it('no queue is restored', () => {
        const kept = { volume: 0.4, queue: [track(8)], queueIndex: 0, currentTime: 30 };
        vi.stubGlobal('localStorage', { getItem: () => JSON.stringify(kept), setItem: () => {} });
        queueOwned.set(true);
        initializeFromPersistedState();
        expect(get(player.volume)).toBe(0.4);
        expect(get(player.queue)).toEqual(list);
        expect(get(player.currentTrack)).toEqual(list[0]);
        queueOwned.set(false);
        player.currentTrack.set(null);
        initializeFromPersistedState();
        expect(get(player.queue)).toEqual([track(8)]);
    });
});

it('what Auralis’s queue shows is not kept as the phone’s own', () => {
    let kept = '';
    vi.stubGlobal('localStorage', { getItem: () => kept, setItem: (_: string, value: string) => (kept = value) });
    player.volume.set(0.3);
    queueOwned.set(true);
    savePersistedState();
    expect(JSON.parse(kept)).toMatchObject({ volume: 0.3, queue: [], lastTrack: null, currentTime: 0 });
    queueOwned.set(false);
    savePersistedState();
    expect(JSON.parse(kept)).toMatchObject({ queue: list, currentTime: 20 });
});

describe('while the phone has the queue', () => {
    it.each([...LISTS, ...CONTROLS])('%s does not ask, and does it itself', async (name, call) => {
        const before = JSON.stringify(all());
        call();
        await settled();
        expect(owner[name]).not.toHaveBeenCalled();
        expect(JSON.stringify(all()) !== before || invoke.mock.calls.length > 0).toBe(true);
    });
});
