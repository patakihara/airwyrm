/**
 * The person's Auralis playlists: `src-tauri/src/auralis/lists.rs` keeps them in Audion's database and makes each
 * edit on the server first. This says when to look again, and what went wrong in words.
 */
import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { addTrackToPlaylist, createPlaylist, type Track } from '$lib/api/tauri';
import { adjustPlaylistTrackCount, loadPlaylists, playlists } from '$lib/stores/library';
import { session } from './api';

/** How often an import is followed while the app is looked at, and how long to wait after a look that failed. */
const FOLLOW = 15_000;
const REST = 60_000;

/** Goes up when a sync changed playlists, for the page that shows one. */
export const listsRead = writable(0);

export interface ListImport {
    state: 'reading' | 'matching' | 'done' | 'stopped';
    done: number;
    total: number;
    unmatched: { reason: string; title: string | null; artists: string[] }[];
    stopped: string | null;
}

/** Where a playlist's import from Spotify stands, or null for one that was not imported. */
export const listImport = (playlistId: number) => invoke<ListImport | null>('auralis_list_import', { playlistId });

let timer: ReturnType<typeof setTimeout> | undefined;
let looking = false;
let importing = false;

/** Looks again in a while if an import is `under way`. */
export function follow(underWay: boolean, after = FOLLOW): void {
    clearTimeout(timer);
    importing = underWay;
    if (underWay) timer = setTimeout(() => void look(), after);
}

/** Asks for the playlists that changed. While the app is out of sight it waits for `resume`. */
export async function look(): Promise<void> {
    if (looking || document.hidden || !get(session).signed_in) return;
    looking = true;
    clearTimeout(timer);
    try {
        const now = await invoke<{ changed: boolean; importing: boolean }>('auralis_sync_lists');
        if (now.changed) {
            await loadPlaylists(true);
            listsRead.update((n) => n + 1);
        }
        follow(now.importing);
    } catch (e) {
        console.warn('[Auralis] playlists not read:', e);
        follow(importing, REST);
    } finally {
        looking = false;
    }
}

session.subscribe((s) => {
    if (!s.signed_in) follow(false);
});

/** Makes a playlist: in Auralis while signed in, else on this device. */
export const newPlaylist = (name: string): Promise<number> =>
    get(session).signed_in ? invoke<number>('auralis_list_create', { name }) : createPlaylist(name);

export const isAuralisPlaylist = (playlistId: number) =>
    !!get(playlists).find((p) => p.id === playlistId)?.auralis_id;

/** The ref of a song Auralis has, wherever the track came from. What `playItem` queued names a file of an item. */
const refOf = (track: Track) =>
    /^(jellyfin|ytmusic):[^#]+$/.test(track.external_id ?? '') ? track.external_id! : null;

/**
 * Puts a song on a playlist. On an Auralis one it goes by its ref, so a song from a search is not added to the
 * library for it. For one of the device's own, `persist` gives the song's row in the database.
 */
export async function putOnPlaylist(
    playlistId: number, track: Track, persist: (track: Track) => number | Promise<number>,
): Promise<void> {
    if (isAuralisPlaylist(playlistId)) {
        const item = refOf(track);
        if (item) return invoke('auralis_list_add', { playlistId, item });
        if (track.id < 0) throw new Error('Not on Auralis: not_on_auralis');
    }
    await addTrackToPlaylist(playlistId, await persist(track));
}

/** Counts songs put on or taken off a playlist. Auralis keeps a song it has already, so there they are counted again. */
export function counted(playlistId: number, change: number): void {
    if (isAuralisPlaylist(playlistId)) void loadPlaylists(true);
    else adjustPlaylistTrackCount(playlistId, change);
}

/** What the server or the app refused an edit with, as the last word of the error. */
const WHY: Record<string, string> = {
    only_on_phone: 'onlyOnPhone',
    not_on_auralis: 'notOnAuralis',
    list_changed: 'changed',
    importing: 'importing',
    not_found: 'gone',
    list_full: 'full',
    'Could not reach Auralis': 'unreachable',
    'Not signed in to Auralis': 'signedOut',
};

/** Why a playlist could not be changed, in words. */
export function editError(error: unknown, t: (key: string) => string): string {
    const said = error instanceof Error ? error.message : String(error);
    const why = WHY[said.split(': ').pop() ?? ''];
    return why ? t(`auralis.lists.${why}`) : said;
}

/** The same for many songs at once: why the first that failed did. Null when none failed. */
export function firstError(results: PromiseSettledResult<unknown>[], t: (key: string) => string): string | null {
    const failed = results.find((r) => r.status === 'rejected');
    return failed ? editError((failed as PromiseRejectedResult).reason, t) : null;
}
