import { beforeEach, describe, expect, it, vi } from 'vitest';
import { writable } from 'svelte/store';

const at = vi.hoisted(() => ({ went: [] as string[], items: {} as Record<string, unknown>, said: [] as string[], asked: [] as string[] }));
vi.mock('$lib/stores/player', () => ({ currentTrack: writable(null) }));
vi.mock('$lib/stores/toast', () => ({ addToast: (text: string) => at.said.push(text) }));
vi.mock('svelte-i18n', () => ({ _: writable((key: string) => key) }));
vi.mock('$lib/stores/view', () => ({
    currentView: writable({ type: 'home' }),
    goToArtistDetail: (name: string) => at.went.push(`artist ${name}`),
    goToItem: (key: string) => at.went.push(`item ${key}`),
}));
vi.mock('./api', () => ({
    refKey: (ref: { source: string; id: string }) => `${ref.source}:${ref.id}`,
    item: async (key: string) => {
        at.asked.push(key);
        return at.items[key] ?? Promise.reject(new Error('away'));
    },
}));
vi.mock('./play', () => ({ itemOf: (track: any) => (track?.spoken ? track.external_id.split('#')[0] : null) }));
vi.mock('./spoken', () => ({ books: writable([{ ref: { source: 'abs', id: 'book' } }]) }));

import { currentTrack } from '$lib/stores/player';
import { currentView } from '$lib/stores/view';
import { goToBy, wordOfBy } from './by';

const spoken = (id: string) => ({ spoken: true, artist: 'YouTube • Someone', external_id: `abs:${id}#0` }) as any;

describe('who a track is by', () => {
    beforeEach(() => {
        at.went.length = at.said.length = at.asked.length = 0;
        at.items = { 'abs:episode 2': { episode: { show: { source: 'abs', id: 'show' } } }, 'abs:episode': { episode: { show: { source: 'abs', id: 'show' } } } };
    });

    it('is an artist for a song, the podcast for an episode and the book for a book', async () => {
        await goToBy('Fugazi', { artist: 'Fugazi' } as any);
        await goToBy('YouTube • Someone', spoken('episode'));
        await goToBy('An author', spoken('book'));
        expect(at.went).toEqual(['artist Fugazi', 'item abs:show', 'item abs:book']);
        expect([{} as any, spoken('episode'), spoken('book')].map(wordOfBy))
            .toEqual(['contextMenu.goToArtist', 'auralis.goToPodcast', 'auralis.goToBook']);
    });

    it('is the episode itself without an answer, and nothing once the person went elsewhere', async () => {
        await goToBy('', spoken('unknown'));
        expect(at.went).toEqual(['item abs:unknown']);
        const late = goToBy('', spoken('episode 2'));
        currentView.set({ type: 'tracks' } as any);
        await late;
        expect(at.went).toEqual(['item abs:unknown']);
    });

    it('is known by the time that what plays is tapped, and a slow answer is said to be on its way', async () => {
        at.items['abs:playing'] = { episode: { show: { source: 'abs', id: 'its show' } } };
        (currentTrack as any).set(spoken('playing'));
        await Promise.resolve();
        expect(at.asked).toEqual(['abs:playing']);
        await goToBy('');
        expect([at.asked.length, at.went, at.said]).toEqual([1, ['item abs:its show'], []]);

        vi.useFakeTimers();
        at.items['abs:slow'] = new Promise((done) => setTimeout(() => done({ episode: { show: { source: 'abs', id: 'late' } } }), 1000));
        const going = goToBy('', spoken('slow'));
        await vi.advanceTimersByTimeAsync(500);
        expect(at.said).toEqual(['recs.loading']);
        await vi.advanceTimersByTimeAsync(600);
        await going;
        vi.useRealTimers();
        expect(at.went.at(-1)).toBe('item abs:late');
    });

    it('is the episode itself when the answer takes too long, which then leads nowhere', async () => {
        vi.useFakeTimers();
        at.items['abs:stuck'] = new Promise((done) => setTimeout(() => done({ episode: { show: { source: 'abs', id: 'late' } } }), 9000));
        const going = goToBy('', spoken('stuck'));
        await vi.advanceTimersByTimeAsync(4900);
        expect(at.went).toEqual([]);
        await vi.advanceTimersByTimeAsync(5000);
        await going;
        vi.useRealTimers();
        expect(at.went).toEqual(['item abs:stuck']);
    });
});
