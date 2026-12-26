import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { writable } from 'svelte/store';

const s = vi.hoisted(() => ({ caughtUp: 0 }));
vi.mock('./player', () => {
    const at = (v: unknown) => writable(v);
    return {
        volume: at(1), currentTrack: at(null), queue: at([]), queueIndex: at(0), userQueueCount: at(0),
        shuffle: at(false), repeat: at('none'), shuffledIndices: at([]), shuffledIndex: at(0),
        playbackContext: at(null), currentTime: at(0), isPlaying: at(false), duration: at(400),
        updateSmtcMetadata: vi.fn(), updateSmtcPlaybackState: vi.fn(),
    };
});
vi.mock('./lyrics', () => ({ lyricsVisible: writable(false) }));
vi.mock('./offstage', () => ({ isWindowHidden: writable(false) }));
vi.mock('./player/playback', () => ({ syncPlayerQueue: vi.fn() }));
vi.mock('./player/reckoning', async () => {
    const { currentTime } = await import('./player');
    return { catchUpReckoning: () => { s.caughtUp++; currentTime.set(Date.now() / 1000); } };
});

import { setupAutoSave, loadPersistedState } from './persist';
import { isPlaying } from './player';
import { isWindowHidden } from './offstage';
import { queueOwned } from '$lib/auralis/owner';

describe('the place in the song', () => {
    const kept = new Map<string, string>();
    const save = vi.fn((key: string, value: string) => void kept.set(key, value));
    beforeEach(() => {
        vi.useFakeTimers({ now: 0 });
        vi.stubGlobal('window', {});
        vi.stubGlobal('localStorage', { getItem: (key: string) => kept.get(key) ?? null, setItem: save });
    });
    afterEach(() => {
        vi.useRealTimers();
        vi.unstubAllGlobals();
    });

    it('is saved every five seconds in sight, and out of sight once a minute, brought up to now', () => {
        setupAutoSave();
        vi.advanceTimersByTime(2000);
        save.mockClear();

        vi.advanceTimersByTime(60_000);
        expect(save).toHaveBeenCalledTimes(0);

        isPlaying.set(true);
        vi.advanceTimersByTime(60_000);
        expect(save.mock.calls.length).toBeGreaterThanOrEqual(11);
        expect(s.caughtUp).toBe(0);

        isWindowHidden.set(true);
        save.mockClear();
        vi.advanceTimersByTime(300_000);
        expect(save.mock.calls.length).toBeGreaterThanOrEqual(4);
        expect(save.mock.calls.length).toBeLessThanOrEqual(6);
        expect(loadPersistedState().currentTime).toBeGreaterThan(330);

        // Auralis keeps the place of its own queue.
        queueOwned.set(true);
        save.mockClear();
        vi.advanceTimersByTime(300_000);
        isWindowHidden.set(false);
        vi.advanceTimersByTime(60_000);
        expect(save).not.toHaveBeenCalled();
        queueOwned.set(false);
    });
});
