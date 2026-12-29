/**
 * The music and playlists on Auralis, as part of Audion's library: `src-tauri/src/auralis/library.rs` keeps them in the
 * database, this says when.
 */
import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getTrackById, type Track } from '$lib/api/tauri';
import { currentTrack, isPlaying, queue, queueIndex, removeFromQueue, userQueueCount } from '$lib/stores/player';
import { session } from './api';
import { follow, listsRead, look } from './lists';
import { ownsQueue } from './owner';
import { AURALIS } from './paths';
import { loadRequests, moves, requests } from './requests';
import { loadMixes } from './mixes';
import { loadNext, loadSpoken } from './spoken';

/** How long an open app waits before it asks again, when it comes back into view. */
const STALE = 10 * 60 * 1000;
/** How often the requests under way are asked about while no page shows them. */
const LOOK_AGAIN = 30 * 1000;

export const syncing = writable(false);
export const syncError = writable('');

async function reload(): Promise<void> {
    const [{ loadLibrary, loadPlaylists }, { loadLikedTracks }, { loadActivityData }] = await Promise.all([
        import('$lib/stores/library'), import('$lib/stores/liked'), import('$lib/stores/activity'),
    ]);
    await Promise.all([loadLibrary(), loadPlaylists(true), loadLikedTracks(), loadActivityData()]);
    listsRead.update((n) => n + 1);
}

/** Takes the songs the server no longer has out of the queue. One that plays is let finish. */
async function dropGone(): Promise<void> {
    // Auralis's queue is not the phone's to change.
    if (ownsQueue()) return;
    const gone = new Set<string>();
    for (const t of get(queue)) {
        const key = t.external_id;
        if (t.source_type !== AURALIS || !key?.startsWith('jellyfin:') || gone.has(key)) continue;
        if ((await getTrackById(t.id))?.external_id !== key) gone.add(key);
    }
    if (gone.size === 0) return;
    const isGone = (t: Track | null | undefined) => !!t?.external_id && gone.has(t.external_id);
    for (let i = get(queue).length - 1; i >= 0; i--) {
        const at = get(queueIndex);
        if (!isGone(get(queue)[i]) || (i === at && get(isPlaying))) continue;
        if (i > at && i <= at + get(userQueueCount)) userQueueCount.update((n) => n - 1);
        removeFromQueue(i);
    }
    if (get(isPlaying) || !isGone(get(currentTrack))) return;
    const left = get(queue);
    if (get(queueIndex) >= left.length) queueIndex.set(0);
    currentTrack.set(left[get(queueIndex)] ?? null);
}

let last = 0;
let first = true;
export async function syncLibrary(): Promise<void> {
    if (get(syncing) || !get(session).signed_in) return;
    syncing.set(true);
    last = Date.now();
    try {
        const { getDownloadLocation } = await import('$lib/services/downloadService');
        const { changed, importing } = await invoke<{ changed: boolean; importing: boolean }>('auralis_sync_library', { downloads: getDownloadLocation() });
        syncError.set('');
        follow(importing);
        if (changed) await reload();
        if (changed || first) await dropGone();
        first = false;
    } catch (e) {
        syncError.set(String(e));
        console.warn('[Auralis] library not synced:', e);
    } finally {
        syncing.set(false);
    }
}

function refresh(): void {
    void syncLibrary();
    void loadSpoken('books');
    void loadSpoken('podcasts');
}

/** Keeps the library in step from now on: at the start, after a sign-in, and when the app is looked at again. */
export function initAuralisLibrary(): void {
    let signedIn = false;
    session.subscribe((s) => {
        if (s.signed_in === signedIn) return;
        signedIn = s.signed_in;
        // Signing out has emptied it already.
        if (signedIn) void loadRequests();
        void (signedIn ? syncLibrary() : reload());
    });
    void listen('auralis-covers', reload);
    // A request leaves the list when what it asked for is in the library, or was cancelled.
    let waiting = 0;
    requests.subscribe((list) => {
        const count = list?.length ?? 0;
        if (list && count < waiting) refresh();
        waiting = count;
    });
    setInterval(() => {
        if (!document.hidden && get(requests)?.some(moves)) void loadRequests();
    }, LOOK_AGAIN);
    document.addEventListener('visibilitychange', () => {
        if (document.hidden || !get(session).signed_in) return;
        void loadRequests();
        void loadNext();
        void loadMixes();
        if (Date.now() - last > STALE) refresh();
        // A playlist may have been imported or changed on the website meanwhile.
        else void look();
    });
}
