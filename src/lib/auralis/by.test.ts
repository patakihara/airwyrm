import { beforeEach, describe, expect, it, vi } from 'vitest';
import { writable } from 'svelte/store';

const at = vi.hoisted(() => ({ went: [] as string[], items: {} as Record<string, unknown> }));
vi.mock('$lib/stores/player', () => ({ currentTrack: writable(null) }));
vi.mock('$lib/stores/view', () => ({
    currentView: writable({ type: 'home' }),
    goToArtistDetail: (name: string) => at.went.push(`artist ${name}`),
    goToItem: (key: string) => at.went.push(`item ${key}`),
}));
vi.mock('./api', () => ({
    refKey: (ref: { source: string; id: string }) => `${ref.source}:${ref.id}`,
    item: async (key: string) => at.items[key] ?? Promise.reject(new Error('away')),
}));
vi.mock('./play', () => ({ itemOf: (track: any) => (track?.spoken ? track.external_id.split('#')[0] : null) }));
vi.mock('./spoken', () => ({ books: writable([{ ref: { source: 'abs', id: 'book' } }]) }));

import { currentView } from '$lib/stores/view';
import { goToBy, wordOfBy } from './by';

const spoken = (id: string) => ({ spoken: true, artist: 'YouTube • Someone', external_id: `abs:${id}#0` }) as any;

describe('who a track is by', () => {
    beforeEach(() => {
        at.went.length = 0;
        at.items = { 'abs:episode': { episode: { show: { source: 'abs', id: 'show' } } } };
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
        const late = goToBy('', spoken('episode'));
        currentView.set({ type: 'tracks' } as any);
        await late;
        expect(at.went).toEqual(['item abs:unknown']);
    });
});
