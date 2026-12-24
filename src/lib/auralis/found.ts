/**
 * What Auralis found for what is searched for in Discover, and the requests made from it. Kept while the app runs,
 * so coming back to Discover shows it again.
 */
import { get, writable } from 'svelte/store';
import { addToast } from '$lib/stores/toast';
import {
    follow, PARTS, refKey, search, session,
    type FoundAlbum, type FoundBook, type FoundShow, type Part, type Request, type RequestMedium, type RequestRef, type RequestStatus, type SearchAnswer,
} from './api';
import { ask, asked as underWay, requestFor, showWords, statusWords } from './requests';
import { loadSpoken } from './spoken';

export const found = writable<SearchAnswer | null>(null);
export const foundError = writable('');
/** The parts of the search that have not answered yet. */
export const finding = writable<Part[]>([]);

const NOTHING: Omit<SearchAnswer, 'query'> = {
    best: null, results: [], books: [], albums: [], podcasts: [], songs: [], artists: [], playlists: [], streaming: 'ok',
};
/** What each part answers with. */
const GIVES: Record<Part, (keyof SearchAnswer)[]> = {
    best: ['best'], library: ['results', 'playlists'], songs: ['songs', 'streaming'], albums: ['albums'], artists: ['artists'],
    books: ['books'], podcasts: ['podcasts', 'youtubeResting'],
};
/** The last searches that were answered whole, so the same words show at once. */
const KEPT_MS = 5 * 60_000;
const kept = new Map<string, { at: number; answer: SearchAnswer }>();

let asked = '';
/** Counts the searches, so that an answer to an older one is dropped. */
let latest = 0;

/** Searches every part at once, each shown as it comes. A search still being typed leaves no recent one. */
export async function find(text: string, { typing = false, again = false } = {}): Promise<void> {
    if (asked === text && !again && get(found) && !get(foundError)) return;
    asked = text;
    const mine = ++latest;
    foundError.set('');
    const before = kept.get(text);
    if (before && !again && Date.now() - before.at < KEPT_MS) {
        finding.set([]);
        found.set(before.answer);
        return;
    }
    // Asked again, what is shown stays until its part answers.
    if (!again) {
        found.set({ ...NOTHING, query: text });
        finding.set([...PARTS]);
    }
    let whole = true;
    await Promise.all(PARTS.map(async (part) => {
        try {
            const got = await search(text, { quiet: typing || again, from: [part] });
            if (mine !== latest) return;
            const own = Object.fromEntries(GIVES[part].map((key) => [key, got[key]]));
            found.update((f) => f && { ...f, ...own });
        } catch (e) {
            whole = false;
            if (mine === latest && !again) foundError.set(e instanceof Error ? e.message : String(e));
        }
        if (mine === latest) finding.update((parts) => parts.filter((one) => one !== part));
    }));
    const answer = get(found);
    if (mine !== latest || !whole || !answer) return;
    kept.delete(text);
    kept.set(text, { at: Date.now(), answer });
    if (kept.size > 30) kept.delete(kept.keys().next().value!);
}

export function forget(): void {
    asked = '';
    latest++;
    found.set(null);
    foundError.set('');
    finding.set([]);
}

const again = async () => {
    kept.clear();
    if (get(found)) await find(asked, { again: true });
};

session.subscribe((s) => {
    if (s.signed_in) return;
    kept.clear();
    forget();
});

// A request that leaves the list is done or cancelled, so what was found has changed.
let before: Request[] = [];
underWay.subscribe((list) => {
    if (!list) return void (before = []);
    const left = before.filter((r) => !list.some((now) => now.id === r.id));
    before = list;
    if (!left.length) return;
    void again();
    if (left.some((r) => r.medium === 'podcast')) void loadSpoken('podcasts');
});

/** The requests made from here, by what each asked for. */
export const made = writable<Record<string, string>>({});

/** Makes a request with `act`, and remembers it under `row`. */
export async function request(row: string, act: () => Promise<Request | null>): Promise<void> {
    const got = await act();
    if (!got) return;
    made.update((m) => ({ ...m, [row]: got.id }));
    // One that is done by the time it is answered, as a podcast can be, never shows on the list.
    if (got.status === 'inLibrary') await Promise.all([again(), loadSpoken('podcasts')]);
}

/** An album's row stays the same when the server learns more of its ids. */
export const rowOf = ({ target: { ids } }: RequestRef) => ids.youtubeAlbumId ?? JSON.stringify(ids);
export const askFor = (ref: RequestRef) => request(rowOf(ref), () => ask(ref));

export async function setFollow(show: FoundShow): Promise<void> {
    if (!show.item) return;
    const following = !show.following;
    try {
        await follow(show.item, following);
        const now = <T extends FoundShow>(s: T): T => (s.item && refKey(s.item) === refKey(show.item!) ? { ...s, following } : s);
        found.update((f) => f && {
            ...f, podcasts: f.podcasts.map(now),
            best: f.best && f.best.map((b) => (b.kind === 'podcast' ? { ...b, podcast: now(b.podcast) } : b)),
        });
    } catch (e) {
        addToast(e instanceof Error ? e.message : String(e), 'error');
    }
}

const line = (...parts: (string | number | false | null | undefined)[]) => parts.filter(Boolean).join(' • ');
const TYPES: Record<string, string> = {
    ep: 'EP', single: 'Single', broadcast: 'Broadcast', live: 'Live', compilation: 'Compilation', soundtrack: 'Soundtrack', remix: 'Remix',
};

export type Outside = 'albums' | 'books' | 'podcasts';
export const MEDIUM: Record<Outside, RequestMedium> = { albums: 'album', books: 'book', podcasts: 'podcast' };

/** What a row says of its request. */
export const rowWords = (row: { status: RequestStatus | null; progress: number | null; reason: string | null; waiting?: string; show: FoundShow | null }) =>
    !row.status ? '' : row.show ? showWords(row.status, row.reason, row.waiting) : statusWords(row.status, row.progress, row.reason);

/** One shape for the three kinds of thing the library lacks and can be asked for. */
export function outside(which: Outside, f: SearchAnswer | null, list: Request[] | null, mine: Record<string, string>) {
    const rows = !f ? [] : which === 'albums'
        ? f.albums.map((a: FoundAlbum) => ({ ...a, meta: line(TYPES[a.type ?? ''], a.artist, a.year), show: null }))
        : which === 'books'
            ? f.books.map((b: FoundBook) => ({ ...b, meta: line(b.author, b.year), show: null }))
            : f.podcasts.map((s: FoundShow) => ({ ...s, progress: null, show: s, year: null,
                meta: line(s.youtube && 'YouTube', s.host, s.episodes === null ? null : `${s.episodes} ${s.episodes === 1 ? 'episode' : 'episodes'}`) }));
    return rows.map((row) => {
        const live = requestFor(list, mine[rowOf(row.ref)], !!row.status, MEDIUM[which], row.ref.target.title, row.ref.target.creator);
        return { ...row, status: live?.status ?? row.status, progress: live?.progress ?? row.progress, reason: live?.reason ?? null, waiting: live?.waiting };
    });
}
