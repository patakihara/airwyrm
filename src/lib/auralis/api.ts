/**
 * Auralis, the backend: what its API answers, and who is signed in. The token never comes here: every call
 * goes through `src-tauri/src/auralis.rs`, which adds it. The shapes are the parts used of
 * `schema/src` in github.com/patakihara/curly-spoon.
 */
import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { isTauri } from '$lib/api/tauri';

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
}

export interface Episode {
    ref: MediaRef;
    title: string;
    description: string | null;
    publishedAt: number | null;
    duration: number | null;
    progress: number | null;
    finished: boolean;
}

export interface AlbumTrack {
    ref: MediaRef;
    number: number | null;
    title: string;
    sub: string | null;
    duration: number | null;
}

export interface Item extends Card {
    duration: number | null;
    chapters: Chapter[];
    episodes: Episode[];
    tracks: AlbumTrack[];
    episode?: { show: MediaRef; description: string | null; publishedAt: number | null; finished: boolean };
}

export interface Plan {
    meta: { title: string; sub: string | null; art: string | null; variant: 'music' | 'spoken' };
    tracks: { url: string; mime: string; duration: number; offset: number; title?: string; sub?: string }[];
    chapters: Chapter[];
    startAt: number;
    next?: MediaRef;
}

export interface Session {
    server: string;
    signed_in: boolean;
    username: string | null;
    media_base: string;
}

export const session = writable<Session>({ server: '', signed_in: false, username: null, media_base: '' });
export const signInError = writable<string | null>(null);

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

export const signOut = () => invoke<void>('auralis_sign_out');

async function read<T>(path: string): Promise<T> {
    const { status, body } = await invoke<{ status: number; body: T }>('auralis_request', { method: 'GET', path });
    if (status !== 200) throw new Error(status === 404 ? 'Not found' : `The server answered ${status}`);
    return body;
}

export const refKey = (ref: MediaRef) => `${ref.source}:${ref.id}`;

export const library = async (medium: Medium) =>
    (await read<{ items: Card[] }>(`/api/library/${medium}?sort=title`)).items;

export const item = (key: string) => read<Item>(`/api/items/${encodeURIComponent(key)}`);

/** What to go on with: books and episodes under way, and the next ones. */
export const upNext = async () =>
    (await read<{ shelves: { id: string; items: Card[] }[] }>('/api/feed')).shelves.flatMap((s) => s.items);

export const plan = (key: string) => invoke<Plan>('auralis_play', { item: key });

/** An address an `<img>` or the notification can load `art` from. */
export function artUrl(art: string | null | undefined): string | null {
    const base = get(session).media_base;
    return art && base ? `${base}${art}` : null;
}
