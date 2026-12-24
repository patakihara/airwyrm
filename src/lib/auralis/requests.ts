/**
 * What the person has asked for: the list, how each one stands in words, and what they can do to it. The list
 * is read again every few seconds while something on it moves and a page shows it.
 */
import { derived, get, writable } from 'svelte/store';
import { addToast } from '$lib/stores/toast';
import {
    cancelRequest, chooseRelease, keepSong, listRequests, makeRequest, retryRequest, session,
    type MediaRef, type Request, type RequestMedium, type RequestRef, type RequestStatus,
} from './api';

const LOOK_AGAIN = 4000;

const REASONS: Record<string, string> = {
    noRelease: 'No release was found',
    searchFailed: 'The search failed',
    downloadFailed: 'The download failed',
    downloadStalled: 'The download stalled',
    importFailed: 'The import failed',
    notIndexed: 'It never reached the library',
    cancelledUpstream: 'The download was cancelled',
    wrongRelease: 'The release was not this album',
    privateAddress: 'The feed is not on the public internet',
    noPodcastLibrary: 'Audiobookshelf has no Podcasts library',
    feedUnreachable: 'The feed address could not be reached',
};

export const MEDIA: Record<RequestMedium, string> = { book: 'Book', album: 'Album', song: 'Song', podcast: 'Podcast' };

const STATUS: Record<RequestStatus, string> = {
    requested: 'Requested',
    searching: 'Looking for it',
    needsChoice: 'Choose a release',
    queued: 'Waiting to download',
    downloading: 'Downloading',
    importing: 'Adding to the library',
    inLibrary: 'In the library',
    failed: 'Failed',
};

/** How following a podcast stands. */
export const showWords = (status: RequestStatus, reason?: string | null, waiting?: string): string =>
    status === 'failed' ? (reason === 'noRelease' ? 'It has nothing to play yet' : reason === 'searchFailed' ? 'It couldn’t be read' : (REASONS[reason ?? ''] ?? STATUS.failed))
        : status === 'inLibrary' ? STATUS.inLibrary
            : waiting === 'youtube' ? 'Waiting for YouTube' : 'Subscribing…';

export function statusWords(status: RequestStatus, progress: number | null | undefined, reason?: string | null): string {
    if (status === 'downloading' && progress != null) return `Downloading, ${Math.round(progress * 100)}%`;
    if (status === 'failed' && reason) return REASONS[reason] ?? STATUS.failed;
    return STATUS[status];
}

/** Everything asked for and not done, those waiting for a choice first. Null until first read. */
export const requests = writable<Request[] | null>(null);
/** The podcasts on their way into the library. */
export const subscribing = writable<Request[]>([]);
/** Both: whatever a row may have been asked for. */
export const asked = derived([requests, subscribing], ([list, shows]) => list && [...list, ...shows]);
export const requestsError = writable('');
export const waiting = derived(requests, (list) => (list ?? []).filter((r) => r.status === 'needsChoice').length);

export const moves = (r: Request) => r.status !== 'failed' && r.status !== 'needsChoice' && r.status !== 'inLibrary';

let read = 0;
export async function loadRequests(): Promise<void> {
    const mine = ++read;
    try {
        const list = await listRequests();
        if (mine !== read) return;
        subscribing.set(list.subscribing ?? []);
        requests.set([...list.needsChoice, ...list.inFlight]);
        requestsError.set('');
    } catch (e) {
        if (mine === read) requestsError.set(e instanceof Error ? e.message : String(e));
    }
}

session.subscribe((s) => {
    if (!s.signed_in) {
        read++;
        subscribing.set([]);
        requests.set(null);
    }
});

/** Keeps the list fresh while a page shows it. Returns what stops it. */
export function watchRequests(): () => void {
    void loadRequests();
    const timer = setInterval(() => {
        if (document.hidden || !get(session).signed_in) return;
        if (get(requestsError) || get(asked)?.some(moves)) void loadRequests();
    }, LOOK_AGAIN);
    return () => clearInterval(timer);
}

/** Does `act`, says so if it fails, and reads the list again either way. */
async function doing<T>(act: () => Promise<T>): Promise<T | null> {
    try {
        return await act();
    } catch (e) {
        addToast(e instanceof Error ? e.message : String(e), 'error');
        return null;
    } finally {
        await loadRequests();
    }
}

export const ask = (ref: RequestRef) => doing(() => makeRequest(ref));
export const keep = (song: MediaRef) => doing(() => keepSong(song));
export const retry = (id: string) => doing(() => retryRequest(id));
export const cancel = (id: string) => doing(() => cancelRequest(id));
export const choose = (id: string, release: string) => doing(() => chooseRelease(id, release));

/**
 * The request for something a search found: the list knows better than the search how it stands now. `id` is
 * the request made from its row. One made earlier says only its title and creator, which another result may
 * share, so it is looked for only where the search says that there is one.
 */
export const requestFor = (
    list: Request[] | null,
    id: string | undefined,
    known: boolean,
    medium: RequestMedium,
    title: string,
    creator: string | null,
) =>
    list?.find((r) =>
        id ? r.id === id : known && r.medium === medium && r.title === title && (r.creator ?? '') === (creator ?? ''),
    );
