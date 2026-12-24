import { describe, expect, it, vi } from 'vitest';
import type { Track } from '$lib/api/tauri';

vi.hoisted(() => vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} }));
// These and the player import each other, which only the app's own order of loading survives.
vi.mock('$lib/stores/plugin-store', () => ({ pluginStore: { getRuntime: () => null } }));
vi.mock('$lib/stores/websocket', async () => {
    const { writable } = await import('svelte/store');
    return { activeRemoteDevice: writable(null), wsStore: { send: vi.fn(), onMessage: () => () => {} } };
});

import { toPlay, without, type OwnQueue } from './own';

const track = (title: string) => ({ title }) as Track;
/** Capitals are the phone's own. */
const own = (titles: string, more: Partial<OwnQueue> = {}): OwnQueue => ({
    queue: [...titles].map(track), queueIndex: 0, userQueueCount: 0, shuffle: false, shuffledIndices: [], shuffledIndex: 0,
    repeat: 'none', playbackContext: null, currentTime: 9, ...more,
});
const isAuralis = ({ title }: Track) => title === title!.toLowerCase();
const titles = (tracks: Track[]) => tracks.map(({ title }) => title).join('');

describe('what an own queue is to play', () => {
    it('is the current song and those after it', () => expect(titles(toPlay(own('abcd', { queueIndex: 1 })))).toBe('bcd'));
    it('goes round when it repeats', () => expect(titles(toPlay(own('abcd', { queueIndex: 1, repeat: 'all' })))).toBe('bcda'));
    it('goes by the shuffled order', () => {
        const order = { shuffle: true, shuffledIndices: [2, 0, 3, 1], shuffledIndex: 1 };
        expect(titles(toPlay(own('abcd', order)))).toBe('adb');
    });
});

describe('an own queue without Auralis’s songs', () => {
    const left = (queue: OwnQueue) => {
        const it = without(queue, isAuralis);
        return it && { queue: titles(it.queue), at: it.queueIndex, from: it.currentTime, added: it.userQueueCount };
    };

    it('stays where it is when its current song does', () => {
        expect(left(own('aBcDe', { queueIndex: 1, userQueueCount: 2 }))).toEqual({ queue: 'BD', at: 0, from: 9, added: 1 });
    });
    it('is at the next that stays, from its start, and else at the first', () => {
        expect(left(own('AbcD', { queueIndex: 1 }))).toEqual({ queue: 'AD', at: 1, from: 0, added: 0 });
        expect(left(own('ABc', { queueIndex: 2 }))).toEqual({ queue: 'AB', at: 0, from: 0, added: 0 });
    });
    it('keeps its shuffled order', () => {
        const it = without(own('aBcD', { queueIndex: 2, shuffle: true, shuffledIndices: [3, 2, 0, 1], shuffledIndex: 1 }), isAuralis)!;
        expect([titles(it.queue), it.shuffledIndices, it.shuffledIndex, it.queueIndex]).toEqual(['BD', [1, 0], 1, 0]);
    });
    it('is none when nothing stays', () => expect(left(own('abc'))).toBeNull());
});
