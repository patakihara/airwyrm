/**
 * What Home recommends that the library lacks, as the server's shelves say: songs that play at once, books and
 * podcasts to ask for, each with what it is suggested for.
 */
import { derived, get, writable } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { playTracks } from '$lib/stores/player';
import { goToDiscover, goToItem, goToRequests } from '$lib/stores/view';
import { recommended, refKey, session, type PickShelf, type RequestRef, type SearchAnswer, type Why } from './api';
import { askFor, made, outside, rowOf } from './found';
import { songTrack } from './provider';
import { requests, statusWords } from './requests';

export interface Pick {
    key: string;
    kind: 'track' | 'book' | 'show';
    title: string;
    sub: string;
    art: string | null;
    why: Why;
    /** How its request stands; empty when there is none. */
    status: string;
    /** `ask` makes the request, `watch` opens the requests it is among. */
    act: 'play' | 'ask' | 'watch';
    /** Plays the song and the shelf's after it, or asks for the book or podcast. */
    go: () => unknown;
    open: () => unknown;
}

/** The server's shelves, as Home's sections name them. */
export const SECTIONS = {
    quickPicks: 'quick-picks', because: 'because', moreBooks: 'books', morePodcasts: 'podcasts', lucky: 'lucky',
} as const;
export type Section = keyof typeof SECTIONS;
export const isSection = (id: string): id is Section => id in SECTIONS;
const NAMES = Object.fromEntries(Object.entries(SECTIONS).map(([section, id]) => [id, section])) as Record<PickShelf['id'], Section>;

export interface Shelf {
    section: Section;
    because: Why | null;
    picks: Pick[];
}

const HOUR = 3_600_000;
const shelves = writable<PickShelf[]>([]);
let readAt = 0;

/** Reads the shelves, unless they were read within the hour and nothing `changed` since. */
export async function loadPicks(changed = false): Promise<void> {
    if (!get(session).signed_in || (!changed && Date.now() - readAt < HOUR)) return;
    readAt = Date.now();
    try {
        const got = await recommended();
        if (get(session).signed_in) shelves.set(got);
    } catch (e) {
        readAt = 0;
        // Home still has everything of the library's.
        console.warn('[Auralis] nothing to recommend:', e);
    }
}

session.subscribe((s) => {
    if (s.signed_in) return void loadPicks();
    readAt = 0;
    shelves.set([]);
});

// A request that leaves the list is done or cancelled: what arrived is no longer for asking.
let before = 0;
requests.subscribe((list) => {
    const count = list?.length ?? 0;
    if (list && count < before) void loadPicks(true);
    before = count;
});

/** Asks for a book or a podcast. A podcast can be in the library by the time that is answered. */
async function askForPick(ref: RequestRef): Promise<void> {
    await askFor(ref);
    const id = get(made)[rowOf(ref)];
    if (id && !get(requests)?.some((r) => r.id === id)) await loadPicks(true);
}

function songPicks({ songs }: PickShelf): Pick[] {
    const queue: Track[] = songs.map(songTrack);
    return songs.map((s, i) => {
        const go = () => playTracks(queue, i);
        return {
            key: refKey(s.ref), kind: 'track', title: s.title, sub: s.artists.join(', '), art: s.art,
            why: s.because, status: '', act: 'play', go, open: go,
        };
    });
}

export const picks = derived([shelves, requests, made], ([all, list, mine]): Shelf[] =>
    all.map((shelf) => {
        const asked = (which: 'books' | 'podcasts'): Pick[] => {
            const from = which === 'books' ? shelf.books : shelf.shows;
            const found = { books: shelf.books, podcasts: shelf.shows } as unknown as SearchAnswer;
            return outside(which, found, list, mine).map((row, i) => {
                const watch = !!row.status && row.status !== 'failed';
                const { item } = row;
                return {
                    key: rowOf(row.ref), kind: which === 'books' ? 'book' : 'show', title: row.title, art: row.art,
                    sub: row.ref.target.creator ?? '', why: from[i].because,
                    status: row.status ? statusWords(row.status, row.progress, row.reason) : '',
                    act: watch ? 'watch' : 'ask',
                    go: () => (watch ? goToRequests() : askForPick(row.ref)),
                    open: () => (item ? goToItem(refKey(item)) : goToDiscover(row.title)),
                };
            });
        };
        return { section: NAMES[shelf.id], because: shelf.because, picks: [...songPicks(shelf), ...asked('books'), ...asked('podcasts')] };
    }),
);

type Translate = (key: string, options?: { values?: Record<string, string> }) => string;

export const whyWords = (why: Why, t: Translate) =>
    t(why.heard ? 'auralis.becauseHeard' : 'auralis.becauseOwned', { values: { title: why.title } });

/** The shelf's own title: what it is for, or what it is because of. */
export const shelfTitle = (shelf: Shelf, t: Translate) =>
    shelf.because ? whyWords(shelf.because, t) : t(`home.sections.${shelf.section}`);

export const actionWords = (pick: Pick, t: Translate) =>
    t(pick.act === 'play' ? 'common.play' : pick.act === 'watch' ? 'auralis.requests' : pick.kind === 'show' ? 'auralis.subscribe' : 'auralis.request');

export const actionIcon = (pick: Pick) => (pick.act === 'play' ? 'play' : pick.act === 'watch' ? 'download' : 'plus');
