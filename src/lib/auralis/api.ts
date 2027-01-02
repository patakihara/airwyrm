/**
 * Auralis, the backend: what its API answers, and who is signed in. The token never comes here: every call
 * goes through `src-tauri/src/auralis.rs`, which adds it. The shapes are the parts used of
 * `schema/src` in github.com/patakihara/curly-spoon.
 */
import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { isTauri } from '$lib/api/tauri';
import { goToSettings } from '$lib/stores/view';
import type { QueueType, SkipKind, Style } from './player';

export type Medium = 'music' | 'podcasts' | 'books';

export interface MediaRef { source: string; id: string }

export interface Chapter { title: string; start: number; end: number }

export interface Card {
    ref: MediaRef;
    kind: 'book' | 'show' | 'album' | 'episode';
    title: string;
    sub: string | null;
    art: string | null;
    progress: number | null;
    /** A YouTube channel followed as a podcast, or one of its videos. */
    youtube?: boolean;
}

export interface Episode {
    ref: MediaRef;
    title: string;
    description: string | null;
    publishedAt: number | null;
    duration: number | null;
    progress: number | null;
    /** Finished now. Playing it again ends that. */
    finished: boolean;
    /** Finished at least once, a replay under way or not. A server before 0.14.2 does not say. */
    played?: boolean;
}

/** How a podcast's episodes come. Random is one order, which holds until it is asked for again. */
export type EpisodeSort = 'newest' | 'oldest' | 'random';

/** An earlier listen of a book or a podcast: `ref` is the book, or the episode it is on, `position` seconds in. */
export interface Listen {
    id: string;
    ref: MediaRef;
    /** Of the chapter or the episode. */
    title: string | null;
    position: number;
    heardAt: number;
}

export interface Item extends Card {
    duration: number | null;
    chapters: Chapter[];
    episodes: Episode[];
    /** The order a podcast's come in. */
    sort?: EpisodeSort;
    /** What a random one is made of. */
    seed?: number;
    /** Of a book or a podcast, the one heard last first and without the latest. An older server leaves it out. */
    listens?: Listen[];
    /** `show` is the episode itself where that plays from the feed of a podcast that has no page. */
    episode?: { show: MediaRef; description: string | null; publishedAt: number | null; finished: boolean; played?: boolean };
}

/** How fast the person plays a book, or the episodes of a show, on every device. */
export interface Speed { of: MediaRef; rate: number }

/** Every speed the person chose. */
export const readSpeeds = async () => (await read<{ speeds: Speed[] }>('/api/speeds')).speeds;

/** Keeps that, and sends it once Auralis can be reached. */
export const keepSpeed = (speed: Speed) => invoke<void>('auralis_speed', { speed });

export interface Plan {
    /** `parent` is the show an episode is of. An older server leaves it out. */
    meta: { title: string; sub: string | null; art: string | null; youtube?: boolean; parent?: { ref: MediaRef } | null };
    tracks: { url: string; mime: string; duration: number; offset: number; title?: string; sub?: string }[];
    chapters: Chapter[];
    startAt: number;
    next?: MediaRef;
    speed?: Speed;
}

export interface Session {
    server: string;
    signed_in: boolean;
    /** Whether the songs played are told to the server. */
    learns: boolean;
    /** Whether music plays from the person's queue on the server. */
    owns_queue: boolean;
    /** Whether the server is too old to have one. */
    needs_update: boolean;
    /** Whether the server, when last asked, had a radio of an episode or a podcast. */
    episode_radio: boolean;
    username: string | null;
    media_base: string;
}

export const session = writable<Session>({
    server: '', signed_in: false, learns: true, owns_queue: false, needs_update: false, episode_radio: false, username: null, media_base: '',
});
export const signInError = writable<string | null>(null);
/** Settings is being opened for its Auralis section, which then brings itself into view. */
export const signInWanted = writable(false);

export async function initAuralis(): Promise<void> {
    if (!isTauri()) return;
    await listen<Session>('auralis-status', ({ payload }) => {
        session.set(payload);
        if (payload.signed_in) signInError.set(null);
    });
    await listen<string>('auralis-sign-in-failed', ({ payload }) => signInError.set(payload));
    try {
        session.set(await invoke<Session>('auralis_status'));
    } catch (e) {
        console.error('[Auralis] not available:', e);
    }
}

export async function signIn(server: string): Promise<void> {
    signInError.set(null);
    try {
        const page = await invoke<string>('auralis_sign_in', { server });
        const { openUrl } = await import('@tauri-apps/plugin-opener');
        await openUrl(page);
    } catch (e) {
        signInError.set(String(e));
    }
}

/** The way in from the empty pages: to the browser when the server is known, else to Settings to name it. */
export async function startSignIn(): Promise<void> {
    const { server } = get(session);
    if (server) {
        await signIn(server);
        if (!get(signInError)) return;
    }
    signInWanted.set(true);
    localStorage.setItem('audion_settings_open_tab', 'library');
    goToSettings();
}

/** Whether Home learns from the songs played. Off, the server is told nothing of them. */
export const setLearning = (on: boolean) => invoke<void>('auralis_learn', { on });

export const signOut = () => invoke<void>('auralis_sign_out');

async function read<T>(path: string): Promise<T> {
    const { status, body } = await invoke<{ status: number; body: T }>('auralis_request', { method: 'GET', path });
    if (status !== 200) throw new Error(status === 404 ? 'Not found' : `The server answered ${status}`);
    return body;
}

export const refKey = (ref: MediaRef) => `${ref.source}:${ref.id}`;

/** Who something is by, said to be from YouTube where it is. */
export const byline = (sub: string | null, youtube?: boolean) => (youtube ? ['YouTube', sub].filter(Boolean).join(' • ') : sub);
const said = (cards: Card[]) => cards.map((card) => ({ ...card, sub: byline(card.sub, card.youtube) }));

export const library = async (medium: Medium) =>
    said((await read<{ items: Card[] }>(`/api/library/${medium}?sort=title`)).items);

/** Counts the changes made here to what follows an episode. */
export const reordered = writable(0);
async function reorders<T>(change: Promise<T>): Promise<T> {
    const done = await change;
    reordered.update((n) => n + 1);
    return done;
}

/** Has a podcast's episodes come in this order on every device, and follow each other in it; null for its own. */
export const sortEpisodes = (show: string, sort: EpisodeSort | null) =>
    reorders(send<unknown>('PUT', `/api/items/${encodeURIComponent(show)}/sort`, { sort }));

export const item = (key: string) => read<Item>(`/api/items/${encodeURIComponent(key)}`);

/** What plays by itself after the book or episode `ref`, the first of these first. */
export const followingOf = async (ref: string) =>
    said((await read<{ items: Card[] }>(`/api/items/${encodeURIComponent(ref)}/following`)).items);

/** Each of `all` once, by its key: a list on a page that holds one twice can leave the whole page dead. */
export const once = <T>(all: T[], keyOf: (one: T) => string): T[] => {
    const seen = new Set<string>();
    return all.filter((one) => !seen.has(keyOf(one)) && seen.add(keyOf(one)));
};

/** What to go on with: books and episodes under way, and the next ones, each once though two shelves have it. */
export const upNext = async () => {
    const { shelves } = await read<{ shelves: { id: string; items: Card[] }[] }>('/api/feed');
    return once(shelves.flatMap((s) => said(s.items)), (card) => refKey(card.ref));
};

/** Why the server would not play a song from outside the library. */
const REFUSED: Record<string, string> = {
    song_live: 'This song is a live stream, so it can’t play here',
    song_premiere: 'This song hasn’t premiered yet',
    song_no_length: 'This song has no set length, so it can’t play here',
    song_region_blocked: 'This song isn’t available in this country',
    song_members_only: 'This song is only for a channel’s members',
    not_found: 'This is no longer there',
    upstream_failed: 'The server could not get this just now',
    unsupported_format: 'This is in a format that can’t play here',
    youtube_resting: 'YouTube isn’t letting the server in just now. Try again in a while',
    youtube_gone: 'This video is no longer on YouTube',
    streaming_unavailable: 'Streaming is unavailable. Your own music still plays',
};

export const plan = (key: string) =>
    invoke<Plan>('auralis_play', { item: key }).catch((e) => {
        throw new Error(REFUSED[String(e).split(': ').pop() ?? ''] ?? String(e));
    });

/** An address an `<img>` or the notification can load `art` from. */
export function artUrl(art: string | null | undefined): string | null {
    if (art?.startsWith('https://')) return art;
    const base = get(session).media_base;
    return art && base ? `${base}${art}` : null;
}

// ── Search and requests ─────────────────────────────────────────────────────

export type RequestMedium = 'book' | 'album' | 'song' | 'podcast';
export type RequestStatus =
    | 'requested' | 'searching' | 'needsChoice' | 'queued' | 'downloading' | 'importing' | 'inLibrary' | 'failed';

/** What a request asks for, sent back just as a search gave it. */
export interface RequestRef { medium: RequestMedium; target: { title: string; creator: string | null; ids: Record<string, string> } }

export interface Request {
    id: string;
    medium: RequestMedium;
    title: string;
    creator: string | null;
    art: string | null;
    source: string | null;
    size: number | null;
    status: RequestStatus;
    progress: number | null;
    reason: string | null;
    /** What holds it up; it goes on by itself. */
    waiting?: 'youtube';
    verbs: ('retry' | 'cancel' | 'choose' | 'pickAnother')[];
    candidates: { id: string; title: string; source: string; size: number | null }[];
}

export interface Found {
    ref: MediaRef;
    kind: 'track' | 'album' | 'artist' | 'book' | 'author' | 'series' | 'show' | 'episode';
    title: string;
    creators: string[];
    parent: { ref: MediaRef; title: string } | null;
    art: string | null;
    youtube?: boolean;
}

interface Outside { ref: RequestRef; title: string; art: string | null; status: RequestStatus | null; item: MediaRef | null }
export interface FoundBook extends Outside { author: string | null; year: number | null; progress: number | null }
export interface FoundAlbum extends Outside { artist: string | null; year: number | null; type: string | null; progress: number | null }
export interface FoundShow extends Outside { host: string | null; episodes: number | null; following: boolean; youtube?: boolean }
export interface FoundSong {
    ref: MediaRef;
    title: string;
    artists: string[];
    album: string | null;
    duration: number;
    art: string | null;
    availability: { kind: string; status?: RequestStatus; progress?: number };
}

export interface FoundArtist { name: string; art: string | null }

/** One row of the server's one ranking: its kind, and the row under the field of that name alone. */
export type Best =
    | { kind: 'result'; result: Found } | { kind: 'book'; book: FoundBook } | { kind: 'album'; album: FoundAlbum }
    | { kind: 'podcast'; podcast: FoundShow } | { kind: 'song'; song: FoundSong } | { kind: 'artist'; artist: FoundArtist };

/** Where a search looks. Each is asked for on its own, so none waits for another. `best` ranks what all of them find. */
export const PARTS = ['best', 'library', 'songs', 'albums', 'artists', 'books', 'podcasts'] as const;
export type Part = (typeof PARTS)[number];

export interface SearchAnswer {
    query: string;
    /** Every kind in one ranking, best first; null until it is there. */
    best: Best[] | null;
    results: Found[];
    books: FoundBook[];
    albums: FoundAlbum[];
    podcasts: FoundShow[];
    songs: FoundSong[];
    artists: FoundArtist[];
    playlists: { name: string }[];
    streaming: 'ok' | 'unavailable';
    /** YouTube turned the server away lately, so no channel is found or followed for now. */
    youtubeResting?: boolean;
}

/** Marks an episode played or unplayed, for good and on every device. */
export const markPlayed = (key: string, played: boolean) =>
    reorders(send<{ ok: true }>(played ? 'PUT' : 'DELETE', `/api/played/${encodeURIComponent(key)}`));

async function send<T>(method: 'POST' | 'PUT' | 'PATCH' | 'DELETE', path: string, body?: unknown): Promise<T> {
    const answer = await invoke<{ status: number; body: T & { error?: string } }>('auralis_request', { method, path, body });
    if (answer.status >= 200 && answer.status < 300) return answer.body;
    if (answer.body?.error === 'too_many_requests') {
        throw new Error('Too many requests are under way. Cancel one, or wait for one to finish');
    }
    if (answer.body?.error === 'album_unknown') {
        throw new Error('This album can’t be requested: MusicBrainz, which downloads are found by, doesn’t have it');
    }
    throw new Error(answer.status === 404 || answer.status === 409
        ? 'It has changed on the server meanwhile'
        : `The server answered ${answer.status}`);
}

/** The person's own, the same on every device. */
/** Passed over by itself, with a button, or not at all. */
export type SkipMode = 'skip' | 'ask' | 'off';
/** `skips` is missing from a server that is too old to ask about them. */
export interface QueueSettings { queueStyle: Style; autoplay: Record<QueueType, boolean>; skips?: Record<SkipKind, SkipMode> }
export const queueSettings = () => read<QueueSettings>('/api/settings');
export const changeQueueSettings = (change: { queueStyle?: Style; autoplay?: Partial<Record<QueueType, boolean>>; skips?: Partial<Record<SkipKind, SkipMode>> }) =>
    send<QueueSettings>('PUT', '/api/settings', change);

export interface Why { title: string; heard: boolean }

/** A shelf of what the library lacks. Only `lucky` holds more than one kind. */
export interface PickShelf {
    id: 'quick-picks' | 'because' | 'albums' | 'books' | 'podcasts' | 'lucky';
    because: Why | null;
    songs: (FoundSong & { because: Why })[];
    albums: (FoundAlbum & { because: Why })[];
    books: (FoundBook & { because: Why })[];
    shows: (FoundShow & { because: Why })[];
}

/** A book the library lacks, with what there is to tell of it. `released` is null where only its `year` is known. */
export type Feature = FoundBook & { because: Why; description: string; released: string | null; duration: number };

/** The shelves, the books to feature, and the order of Home's rows. An older server features none. */
export const recommended = () => read<{ shelves: PickShelf[]; features?: Feature[]; rows: string[] }>('/api/feed/shelves');

/** An album, a book or a podcast that was played; `ref` is null for an album the library lacks. */
export interface HomeCard {
    ref: MediaRef | null; kind: 'album' | 'book' | 'show'; title: string; sub: string | null; art: string | null; progress: number | null;
}
/** What was played last and most lately, and what was left. */
export const home = () => read<{ quick: HomeCard[]; forgotten: HomeCard[] }>('/api/feed/home');

export type TopPeriod = 'halfYear' | 'all';
/** A song played much; `ref` is null when it was found nowhere. */
export interface TopSong {
    ref: MediaRef | null; title: string; artists: string[]; album: string | null; duration: number | null; art: string | null; plays: number;
}
/** An album played much; `ref` is null when the library lacks it. */
export interface TopAlbum { ref: MediaRef | null; title: string; artist: string; art: string | null; plays: number }
export const topPlayed = (period: TopPeriod) => read<{ songs: TopSong[]; albums: TopAlbum[] }>(`/api/feed/top?period=${period}`);

/** The library's artists who have a picture. */
export const artistPictures = async () => (await read<{ artists: { name: string; art: string }[] }>('/api/library/artists')).artists;

/** `quiet` leaves no recent search on the server; `songs` asks for songs alone, and `from` for some parts alone. */
export const search = (q: string, { quiet = false, songs = false, from = [] as Part[] } = {}) =>
    read<SearchAnswer>(`/api/search?q=${encodeURIComponent(q)}${songs ? '&kinds=track' : ''}${quiet ? '&remember=no' : ''}${from.map((part) => `&from=${part}`).join('')}`);

/** An album from outside the library with its songs; `album` is null when the library holds it. */
export const outsideAlbum = (id: string, title = '', artist = '') => {
    const said = Object.entries({ title, artist }).filter(([, v]) => v).map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&');
    return read<{ album: FoundAlbum | null; songs: FoundSong[] }>(`/api/search/albums/${encodeURIComponent(id)}${said && `?${said}`}`);
};
/** A podcast or channel the library lacks, to look at before following it. */
export interface ShowPage { show: FoundShow; description: string | null; episodes: { title: string; publishedAt: number | null; duration: number | null }[] }
export async function showPage({ target: { ids } }: RequestRef): Promise<ShowPage> {
    const asked = Object.entries(ids).filter(([k]) => ['youtubeChannelId', 'feedUrl', 'itunesId'].includes(k));
    const { status, body } = await invoke<{ status: number; body: ShowPage & { error?: string } }>('auralis_request', {
        method: 'GET', path: `/api/search/shows?${asked.map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&')}`,
    });
    if (status === 200) return body;
    throw new Error(REFUSED[status === 404 ? 'not_found' : (body?.error ?? '')] ?? `The server answered ${status}`);
}

/** An artist's albums, EPs and singles that the library lacks. */
export const artistAlbums = async (name: string) =>
    (await read<{ albums: FoundAlbum[] }>(`/api/search/artists/albums?name=${encodeURIComponent(name)}`)).albums;

/** `subscribing` holds the podcasts on their way. They are no downloads, so the page of requests leaves them out. */
export const listRequests = () => read<{ inFlight: Request[]; needsChoice: Request[]; subscribing?: Request[] }>('/api/requests');
export const makeRequest = (ref: RequestRef) => send<Request>('POST', '/api/requests', { ref });
/** Asks for a song that only streams to be kept in the library. */
export const keepSong = (ref: MediaRef) => send<Request>('POST', '/api/keep', { ref });

const requestPath = (id: string, verb: string) => `/api/requests/${encodeURIComponent(id)}/${verb}`;
export const retryRequest = (id: string) => send<Request>('POST', requestPath(id, 'retry'));
export const cancelRequest = (id: string) => send<unknown>('POST', requestPath(id, 'cancel'));
/** Takes one of a request's releases: the first choice, or another after one failed. */
export const chooseRelease = (id: string, candidate: string) => send<Request>('POST', requestPath(id, 'choose'), { candidate });

export const follow = (show: MediaRef, on: boolean) =>
    send<unknown>(on ? 'PUT' : 'DELETE', `/api/subscriptions/${encodeURIComponent(refKey(show))}`);

// ── Mixes ───────────────────────────────────────────────────────────────────

/** Which of a podcast's episodes come first in a digest. */
export type EpisodeOrder = 'oldest' | 'newest';

/** A mix of books and podcasts, or a digest, which is one of podcasts that plays their new episodes. */
export interface Mix {
    id: string;
    kind: 'mix' | 'digest';
    name: string;
    theDigest: boolean;
    /** Whether Auralis keeps it by itself. An older server leaves it out. */
    fixed?: boolean;
    /** A digest's. */
    order: EpisodeOrder | null;
    count: number;
    counts: Record<'book' | 'show' | 'episode', number>;
    /** At most four. */
    covers: string[];
}

/** A title of a mix. An older server's digests have episodes. */
export interface MixItem {
    ref: MediaRef;
    kind: 'book' | 'show' | 'episode';
    title: string;
    sub: string | null;
    /** The podcast an episode is of. */
    parent?: { ref: MediaRef } | null;
    art: string | null;
    publishedAt: number | null;
    duration: number | null;
    progress: number | null;
    finished: boolean;
    /** What a title plays at its turn, by the title of that. Left out with nothing left. */
    next?: { ref: MediaRef; chapter?: number; title: string };
}

export interface MixPage extends Mix { items: MixItem[] }

const listPath = (id: string, rest = '') => `/api/lists/${encodeURIComponent(id)}${rest}`;
/** All of the person's lists, those of other kinds too. */
export const readLists = async () => (await read<{ lists: Mix[] }>('/api/lists')).lists;
export const listOf = (id: string) => read<MixPage>(listPath(id));
export const makeMix = (name: string) => send<Mix>('POST', '/api/lists', { kind: 'mix', name });
export const changeList = (id: string, change: { name?: string; order?: EpisodeOrder }) => send<unknown>('PATCH', listPath(id), change);
export const deleteList = (id: string) => send<unknown>('DELETE', listPath(id));
export const addToList = (id: string, ref: MediaRef) => send<unknown>('POST', listPath(id, '/items'), { ref });
/** All that is on it from then on, in this order. */
export const putOnList = (id: string, refs: MediaRef[]) => send<unknown>('PUT', listPath(id, '/items'), { refs });
