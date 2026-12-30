/**
 * What Home recommends, as the server's shelves say: songs that play at once, books of the library's that were not begun,
 * and albums, books and podcasts it lacks to ask for, each with what it is suggested for.
 */
import { derived, get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { playTracks } from '$lib/stores/player';
import { setHomeRows } from '$lib/stores/homeLayout';
import { goToDiscover, goToItem, goToOutsideAlbum, goToRequests, goToShow } from '$lib/stores/view';
import { artUrl, once, recommended, refKey, session, type Feature, type PickShelf, type Request, type RequestRef, type SearchAnswer, type Why } from './api';
import { askFor, made, outside, rowOf, rowWords, type Outside } from './found';
import { day, length, words } from './format';
import { kept } from './kept';
import { playItem } from './play';
import { songTrack } from './provider';
import { asked as underWay } from './requests';

export interface Pick {
    key: string;
    kind: 'track' | 'album' | 'book' | 'show';
    title: string;
    sub: string;
    art: string | null;
    why: Why;
    /** Whether it is a book the library has. */
    own?: boolean;
    /** How its request stands; empty when there is none. */
    status: string;
    /** `ask` makes the request, `watch` opens the requests it is among. */
    act: 'play' | 'ask' | 'watch';
    /** Plays the song and the shelf's after it, or the book, or asks for the book or podcast. */
    go: () => unknown;
    open: () => unknown;
}

/** The server's rows, as Home's sections name them. */
const ROWS: Record<string, string> = {
    pinned: 'pinned', quickPlay: 'quickplay', forgotten: 'recent', continue: 'continue', 'quick-picks': 'quickPicks', because: 'because',
    topSongs: 'topTracks', albums: 'newAlbums', topAlbums: 'topAlbums', upNext: 'upNext', added: 'added',
    features1: 'features1', features2: 'features2', features3: 'features3',
    ownBooks: 'audiobooks', ownShows: 'podcasts', ownPodcasts: 'podcasts', books: 'moreBooks', podcasts: 'morePodcasts', lucky: 'lucky',
};
const SHELVES = ['quickPicks', 'because', 'newAlbums', 'moreBooks', 'morePodcasts', 'lucky'] as const;
export type Section = (typeof SHELVES)[number];
export const isSection = (id: string): id is Section => (SHELVES as readonly string[]).includes(id);

/** What is there because of a book or a podcast goes with its kind. */
const sectionOf = (shelf: PickShelf): Section =>
    shelf.id === 'because' && shelf.books.length ? 'moreBooks'
        : shelf.id === 'because' && shelf.shows.length ? 'morePodcasts' : (ROWS[shelf.id] as Section);

export interface Shelf {
    key: string;
    section: Section;
    because: Why | null;
    picks: Pick[];
    /** The songs of a shelf of nothing else, which is drawn as rows that play. */
    songs: PickShelf['songs'] | null;
}

const HOUR = 3_600_000;
const feed = kept('recommendations', HOUR, async () => {
    const { shelves, features = [], rows } = await recommended();
    setHomeRows(rows.flatMap((row) => ROWS[row] ?? []));
    return { shelves, features };
});
/** Reads the shelves, unless they were read within the hour and nothing `changed` since. */
export const loadPicks = feed.load;

/** What there is to say of the shelves, when there are none to show and it is known why. */
export const missing = derived([session, feed.value, feed.going], ([s, all, going]): 'empty' | 'failed' | null =>
    !s.signed_in || all?.shelves.length || all?.features.length || going === 'loading' ? null : going === 'ready' ? 'empty' : 'failed');

// A request that leaves the list is done or cancelled: what arrived is no longer for asking.
let before = 0;
underWay.subscribe((list) => {
    const count = list?.length ?? 0;
    if (list && count < before) void loadPicks(true);
    before = count;
});

/** Asks for an album, a book or a podcast. A podcast can be in the library by the time that is answered. */
async function askForPick(ref: RequestRef): Promise<void> {
    await askFor(ref);
    const id = get(made)[rowOf(ref)];
    if (id && !get(underWay)?.some((r) => r.id === id)) await loadPicks(true);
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

const KINDS = { albums: 'album', books: 'book', podcasts: 'show' } as const;
const openAlbum = ({ title, art, ref: { target } }: { title: string; art: string | null; ref: RequestRef }) =>
    goToOutsideAlbum({ id: target.ids.youtubeAlbumId ?? target.ids.mbid, title, artist: target.creator ?? '', cover_url: artUrl(art) ?? undefined });

/** The picks that are asked for, with how their requests stand. A book the library has plays instead. */
function asking(which: Outside, from: Partial<PickShelf>, list: Request[] | null, mine: Record<string, string>): Pick[] {
    const { albums = [], books = [], shows = [] } = from;
    const all = which === 'albums' ? albums : which === 'books' ? books : shows;
    return outside(which, { albums, books, podcasts: shows } as unknown as SearchAnswer, list, mine).map((row, i) => {
        const going = !!row.status && row.status !== 'failed';
        const { item } = row;
        const own = which === 'books' && item;
        return {
            key: own ? refKey(own) : rowOf(row.ref), kind: KINDS[which], title: row.title, art: row.art,
            sub: row.ref.target.creator ?? '', why: all[i].because,
            status: own ? '' : rowWords(row),
            own: !!own,
            act: own ? 'play' : going ? 'watch' : 'ask',
            go: () => (own ? playItem(refKey(own)) : !going ? askForPick(row.ref) : row.show ? goToShow(row.show) : goToRequests()),
            open: () => (item ? goToItem(refKey(item)) : which === 'albums' ? openAlbum(row) : row.show ? goToShow(row.show) : goToDiscover(row.title)),
        };
    });
}

export const picks = derived([feed.value, underWay, made], ([all, list, mine]): Shelf[] =>
    (all?.shelves ?? []).filter((shelf) => ROWS[shelf.id]).map((shelf, i) => {
        const asked = (which: Outside) => asking(which, shelf, list, mine);
        const others = [...asked('albums'), ...asked('books'), ...asked('podcasts')];
        return {
            // Two songs may have one title.
            key: `${shelf.id} ${shelf.because?.title ?? ''} ${i}`, section: sectionOf(shelf), because: shelf.because,
            picks: once([...songPicks(shelf), ...others], ({ key }) => key), songs: others.length ? null : once(shelf.songs, (s) => refKey(s.ref)),
        };
    }),
);

export interface Featured extends Pick {
    /** Who it is by, when it came out and how long it is. */
    line: string;
    description: string;
}

/** `2024-03-12` as its day here, whatever the time zone. */
const dayOf = (date: string) => day(new Date(`${date}T12:00`).getTime());

const featured = derived([feed.value, underWay, made], ([all, list, mine]): Featured[] => {
    const books: Feature[] = all?.features ?? [];
    return asking('books', { books }, list, mine).map((pick, i) => {
        const { author, released, year, duration, description } = books[i];
        return {
            ...pick,
            // Its paragraphs follow each other in the two lines there are.
            description: words(description.replace(/<\/p>|<br\s*\/?>/gi, '$& ')),
            line: [author, released ? dayOf(released) : year, length(duration)].filter(Boolean).join(' • '),
        };
    });
});

/** Home's rows of books to feature, two in each. */
const FEATURES = ['features1', 'features2', 'features3'];
export const isFeatures = (id: string) => FEATURES.includes(id);
export const features = derived(featured, (all): Record<string, Featured[]> =>
    Object.fromEntries(FEATURES.map((id, i) => [id, once(all, ({ key }) => key).slice(i * 2, i * 2 + 2)])));

type Translate = (key: string, options?: { values?: Record<string, string> }) => string;

export const whyWords = (why: Why, t: Translate) =>
    t(why.heard ? 'auralis.becauseHeard' : 'auralis.becauseOwned', { values: { title: why.title } });

/** The shelf's own title: what it is for, or what it is because of. */
export const shelfTitle = (shelf: Shelf, t: Translate) =>
    shelf.because ? whyWords(shelf.because, t) : t(`home.sections.${shelf.section}`);

export const actionWords = (pick: Pick, t: Translate) =>
    t(pick.act === 'play' ? 'common.play' : pick.act === 'watch' ? 'auralis.requests' : pick.kind === 'show' ? 'auralis.subscribe' : 'auralis.request');

export const actionIcon = (pick: Pick) => (pick.act === 'play' ? 'play' : pick.act === 'watch' ? 'download' : 'plus');
