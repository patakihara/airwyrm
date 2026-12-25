import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

vi.mock('./ui', async () => {
    const { writable } = await import('svelte/store');
    return {
        isFullScreen: writable(false),
    };
});

vi.mock('$lib/stores/settings', async () => {
    const { writable } = await import('svelte/store');
    return {
        appSettings: writable({ crossfadeSeconds: 0, replayGainEnabled: false }),
    };
});

vi.mock('$lib/services/html5-audio', () => ({
    html5GetState: vi.fn(() => ({ position: 0, duration: 180 })),
    html5SetReplayGainEnabled: vi.fn(),
}));

describe('offstage window-hidden freeze & reckoning throttling', () => {
    let rafCallbacks: Array<(t: number) => void> = [];
    let rafMock: ReturnType<typeof vi.fn>;
    let cancelRafMock: ReturnType<typeof vi.fn>;

    beforeEach(() => {
        rafCallbacks = [];
        let nextId = 1;
        rafMock = vi.fn((cb: (t: number) => void) => {
            rafCallbacks.push(cb);
            return nextId++;
        });
        cancelRafMock = vi.fn();
        vi.stubGlobal('requestAnimationFrame', rafMock);
        vi.stubGlobal('cancelAnimationFrame', cancelRafMock);
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        vi.resetModules();
    });

    it('isBackgroundFrozen follows isWindowHidden unless manually overridden', async () => {
        const offstage = await import('./offstage');

        offstage.resetBackgroundFrozen();
        offstage.isWindowHidden.set(false);
        expect(get(offstage.isBackgroundFrozen)).toBe(false);

        offstage.isWindowHidden.set(true);
        expect(get(offstage.isBackgroundFrozen)).toBe(true);

        offstage.setBackgroundFrozen(false);
        expect(get(offstage.isBackgroundFrozen)).toBe(false);

        offstage.resetBackgroundFrozen();
        expect(get(offstage.isBackgroundFrozen)).toBe(true);
        offstage.isWindowHidden.set(false);
    });

    it('the place in the song counts on while the window shows, rests while it is hidden, and is right again after', async () => {
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] });
        const offstage = await import('./offstage');
        const stores = await import('./player/stores');
        const reckoning = await import('./player/reckoning');
        stores.duration.set(200);
        stores.isPlaying.set(true);
        offstage.isWindowHidden.set(false);
        const seen: number[] = [];
        const stop = stores.currentTime.subscribe((t) => seen.push(t));

        reckoning._startReckoning(10);
        seen.length = 0;
        vi.advanceTimersByTime(1000);
        expect(seen.length).toBeLessThanOrEqual(5);
        expect(seen.at(-1)).toBeCloseTo(11, 1);

        offstage.isWindowHidden.set(true);
        seen.length = 0;
        vi.advanceTimersByTime(5000);
        expect(seen).toEqual([]);

        offstage.isWindowHidden.set(false);
        expect(seen.at(-1)).toBeCloseTo(16, 1);

        reckoning.followLyrics(true);
        vi.advanceTimersByTime(300);
        seen.length = 0;
        vi.advanceTimersByTime(1000);
        expect(seen.length).toBeGreaterThanOrEqual(19);

        reckoning.followLyrics(false);
        reckoning._stopReckoning();
        stop();
        vi.useRealTimers();
    });
});
