/**
 * What this device keeps to play with no connection. `src-tauri/src/auralis/offline.rs` fetches it, and goes on while no
 * page is there; this asks for it and shows how far it is.
 */
import { _ } from 'svelte-i18n';
import { derived, get, writable } from 'svelte/store';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { isTauri, type Track } from '$lib/api/tauri';
import { addToast } from '$lib/stores/toast';
import type { Chapter, MediaRef } from './api';

export interface Download {
    ref: MediaRef;
    title: string;
    sub: string | null;
    art: string | null;
    /** A song is listed only until the library has its file. */
    isSong: boolean;
    kind: 'book' | 'episode' | null;
    /** The file of its cover. */
    cover: string | null;
    /** How much of it was heard, from 0 to 1. */
    heard: number | null;
    /** Another place that the person got to in it, `here` or on another device, while the two could not tell each other. */
    also: { ms: number; here: boolean } | null;
    state: 'waiting' | 'loading' | 'done' | 'failed';
    /** From 0 to 1. */
    progress: number;
    /** On this device by now. */
    bytes: number;
    error: string | null;
    addedAt: number;
}

interface Listed {
    items: Download[];
    /** Whether nothing is fetched for now. */
    held: boolean;
    /** Whether a metered network does too, as a phone's own. */
    anyNetwork: boolean;
    /** Whether nothing is fetched until there is Wi-Fi. */
    waitsForWifi: boolean;
    /** Whether what the spoken queue plays next is fetched by itself. */
    ahead: boolean;
    /** Whether a book or an episode goes a day after it was finished. */
    letsGo: boolean;
}

interface SongDone { track: number; path: string | null; error: string | null }

export const downloads = writable<Listed>({ items: [], held: false, anyNetwork: false, waitsForWifi: false, ahead: true, letsGo: true });

const keyOf = (ref: MediaRef) => `${ref.source}:${ref.id}`;

/** Each by its ref's key. */
export const downloadOf = derived(downloads, ({ items }) => new Map(items.map((item) => [keyOf(item.ref), item])));

/** Those who wait for a song's file, by its id in the library. */
const waiting = new Map<number, { done: (path: string) => void; failed: (error: Error) => void }[]>();

let begun: Promise<unknown> | undefined;

/** Listens from the first call on. */
export function followDownloads(): Promise<unknown> {
    if (!isTauri()) return Promise.resolve();
    begun ??= Promise.all([
        listen<Listed>('auralis-downloads', ({ payload }) => downloads.set(payload)),
        listen<SongDone>('auralis-song-downloaded', ({ payload: { track, path, error } }) => {
            const those = waiting.get(track) ?? [];
            waiting.delete(track);
            those.forEach(({ done, failed }) => (path ? done(path) : failed(new Error(error ?? 'The download failed'))));
        }),
    ]).then(async () => downloads.set(await invoke<Listed>('auralis_downloads')));
    return begun;
}

async function ask(items: object[]): Promise<void> {
    await invoke('auralis_download', { items });
    if (items.length > 0 && get(downloads).waitsForWifi) addToast(get(_)('auralis.waitsForWifi'), 'info', 5000);
}

/** Keeps a book or an episode on this device. */
export async function download(item: { ref: MediaRef; kind: 'book' | 'episode'; title?: string; sub?: string | null; art?: string | null }): Promise<void> {
    await followDownloads();
    const { ref, kind, title = '', sub = null, art = null } = item;
    await ask([{ ref, kind, title, sub, art }]);
}

export const removeDownloads = (items: MediaRef[]) => invoke<void>('auralis_download_remove', { items });

/** What is kept of a book or an episode, for its page. Null when it is not all here. */
export const downloaded = (item: MediaRef) =>
    invoke<{ youtube: boolean | null; chapters: Chapter[]; duration: number } | null>('auralis_downloaded', { item });

/** The person knows of the other place in it. */
export const alsoSeen = (item: MediaRef) => invoke<void>('auralis_download_also_seen', { item });

/** An address an `<img>` can load its cover from with no connection. */
export const coverOf = (item: Download | undefined) => (item?.cover ? convertFileSrc(item.cover) : null);

export function sizeOf(bytes: number): string {
    return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.ceil(bytes / 1e6)} MB`;
}

/** Has nothing be fetched for now, or goes on. */
export const holdDownloads = (on: boolean) => invoke<void>('auralis_downloads_hold', { on });

/** Has things be fetched over a metered network too, or not. */
export const downloadOnAnyNetwork = (on: boolean) => invoke<void>('auralis_downloads_any_network', { on });

/** Has what the spoken queue plays next be fetched by itself, or not. */
export const downloadAhead = (on: boolean) => invoke<void>('auralis_downloads_ahead', { on });

/** Has what was heard go a day later, or stay. */
export const letGoOfHeard = (on: boolean) => invoke<void>('auralis_downloads_let_go', { on });

/** The ref of a song of Auralis's in the library, by its path. */
export function songRef(path: string | null | undefined): MediaRef | null {
    const [, source, id] = /^auralis:\/\/([^:]+):(.+)$/.exec(path ?? '') ?? [];
    return source && id ? { source, id } : null;
}

/** Asks for the files of these songs, each to be at its path. Each answer comes once the library has its file. */
export async function downloadSongs(songs: { track: Track; path: string }[]): Promise<Map<number, Promise<string>>> {
    await followDownloads();
    const files = new Map<number, Promise<string>>();
    const items = songs.flatMap(({ track, path }) => {
        const ref = songRef(track.path);
        if (!ref) return [];
        const file = new Promise<string>((done, failed) => {
            waiting.set(track.id, [...(waiting.get(track.id) ?? []), { done, failed }]);
        });
        // Whoever asked may have left by the time it fails.
        file.catch(() => undefined);
        files.set(track.id, file);
        const { title, artist, album } = track;
        const song = {
            track: track.id, path, title: title || null, artist: artist || null, album: album || null,
            number: track.track_number || null, disc: track.disc_number || null, cover: track.cover_url || null,
        };
        return [{ ref, title: title ?? '', sub: artist ?? null, art: null, song }];
    });
    try {
        await ask(items);
    } catch (error) {
        files.forEach((_, id) => waiting.delete(id));
        throw new Error(String(error));
    }
    return files;
}
