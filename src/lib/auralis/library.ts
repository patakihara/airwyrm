/**
 * The music on Auralis, as part of Audion's library: `src-tauri/src/auralis/library.rs` keeps it in the database,
 * this says when.
 */
import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { session } from './api';
import { loadRequests, moves, requests } from './requests';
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
    await Promise.all([loadLibrary(), loadPlaylists(), loadLikedTracks(), loadActivityData()]);
}

let last = 0;
export async function syncLibrary(): Promise<void> {
    if (get(syncing) || !get(session).signed_in) return;
    syncing.set(true);
    last = Date.now();
    try {
        const { changed } = await invoke<{ changed: boolean }>('auralis_sync_library');
        syncError.set('');
        if (changed) await reload();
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
        if (Date.now() - last > STALE) refresh();
    });
}
