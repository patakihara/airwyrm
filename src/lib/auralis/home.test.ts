import { beforeEach, expect, it, vi } from 'vitest';
import { get, writable } from 'svelte/store';

const { session, home, homeLayout } = vi.hoisted(() => {
    const store = <T>(value: T) => {
        const told = new Set<(v: T) => void>();
        return {
            subscribe: (run: (v: T) => void) => (told.add(run), run(value), () => told.delete(run)),
            set: (v: T) => ((value = v), told.forEach((run) => run(v))),
        };
    };
    return {
        session: store({ signed_in: false, username: 'kara', server: 's' }),
        home: vi.fn(),
        homeLayout: store([{ id: 'recent', visible: true }]),
    };
});
vi.mock('./api', () => ({ session, home, byline: () => '', refKey: (ref: { source: string; id: string }) => `${ref.source}:${ref.id}` }));
vi.mock('./play', () => ({ playingKey: writable(null) }));
vi.mock('./top', () => ({ openOutside: vi.fn(), ownAlbum: () => null }));
vi.mock('$lib/stores/player', () => ({ currentAlbumId: writable(null), currentTrack: writable(null) }));
vi.mock('$lib/stores/activity', () => ({ topAlbums: writable([]) }));
vi.mock('$lib/stores/library', () => ({ albums: writable([]), tracks: writable([]) }));
vi.mock('$lib/stores/view', () => ({ goToAlbumDetail: vi.fn(), goToItem: vi.fn() }));
vi.mock('$lib/stores/homeLayout', () => ({ homeLayout }));

import { forgotten, inJumpBackIn, loadHome, madeHere } from './home';

const kept = new Map<string, string>();
vi.stubGlobal('localStorage', {
    getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v), removeItem: (k: string) => kept.delete(k),
});
const signedIn = (signed_in: boolean) => session.set({ signed_in, username: 'kara', server: 's' });
const book = { ref: { source: 'abs', id: 'old' }, kind: 'book', title: 'Old', sub: null, art: null, progress: 0.4 };

beforeEach(() => signedIn(false));

it('makes the top of Home here when signed out, and when the server has no answer and none is kept', async () => {
    expect(get(madeHere)).toBe(true);
    home.mockRejectedValue(new Error('404'));
    signedIn(true);
    await vi.waitFor(() => expect(get(madeHere)).toBe(true));
    expect(get(forgotten)).toBeNull();

    home.mockResolvedValue({ quick: [], forgotten: [book] });
    await loadHome(true);
    expect(get(madeHere)).toBe(false);
    home.mockRejectedValue(new Error('offline'));
    await loadHome(true);
    expect(get(madeHere)).toBe(false);
});

it('leaves what was begun in Continue Listening when Jump Back In is hidden', async () => {
    home.mockResolvedValue({ quick: [], forgotten: [book] });
    signedIn(true);
    await vi.waitFor(() => expect([...get(inJumpBackIn)]).toEqual(['abs:old']));
    homeLayout.set([{ id: 'recent', visible: false }]);
    expect(get(inJumpBackIn).size).toBe(0);
});
