/** Play next and Play last, from menus and pages: what they are called, and what is said once something is in the queue. */
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import type { PlaybackContext } from '$lib/stores/player';
import { addToast } from '$lib/stores/toast';
import type { ContextMenuItem } from '$lib/stores/ui';
import { session, type Item, type MediaRef } from './api';
import type { Words } from './layers';
import { putInOwn } from './own';
import { ownsQueue, queueOwner, snapshot, type How } from './owner';
import { queueItem } from './play';
import type { QueueType, Snapshot } from './player';
import { isIn, saidOf } from './said';

/** svelte-i18n's `$_`. */
export type Translate = (key: string, options?: { default?: string; values?: Record<string, string | number> }) => string;

export type Action = Extract<ContextMenuItem, { label: string }>;

/** How long the player may take to say where something went. After that nothing is said of it. */
const SAID_WITHIN = 5000;

/** The queue as it is once something more is in `queue`. */
function onceIn(before: Snapshot, queue: QueueType): Promise<Snapshot | null> {
    return new Promise((done) => {
        let stop = () => {};
        const end = (now: Snapshot | null) => {
            clearTimeout(timer);
            stop();
            done(now);
        };
        const timer = setTimeout(() => end(null), SAID_WITHIN);
        stop = snapshot.subscribe((now) => now && now !== before && isIn(before, now, queue) && end(now));
    });
}

/** Has `puts` put something in `queue`, and says when it plays. `n` of them go by `title`. */
async function put(puts: () => Promise<void> | void, queue: QueueType, how: How, title: string, n: number, t: Translate): Promise<void> {
    const before = ownsQueue() ? get(snapshot) : null;
    const isThere = before && onceIn(before, queue);
    await puts();
    let words: Words | null = { key: how === 'next' ? 'auralis.queue.said.next' : 'auralis.queue.said.added' };
    if (ownsQueue() && isThere) {
        const now = await isThere;
        words = now && saidOf(before, now, queue);
    }
    if (words) addToast(t(words.key, { values: { ...words.values, title, n } }), 'success');
}

/** Puts songs in the queue. Those of an album or a playlist, which `context` names, go in as one whole. */
export async function putInQueue(tracks: Track[], how: How, t: Translate, context?: PlaybackContext): Promise<void> {
    if (tracks.length === 0) return;
    const name = context?.displayName ?? (tracks.length === 1 ? tracks[0].title || t('player.unknownTitle') : null);
    const title = name ? t('auralis.queue.named', { values: { title: name } }) : t('auralis.queue.songs', { values: { n: tracks.length } });
    const puts = () => (ownsQueue() ? queueOwner.addToQueue(tracks, context, how) : putInOwn(tracks, how));
    await put(puts, 'music', how, title, name ? 1 : tracks.length, t);
}

/** Puts a book or an episode in the queue. */
export const putItemInQueue = (it: Item, how: How, t: Translate): Promise<void> =>
    put(() => queueItem(it, how), 'spoken', how, t('auralis.queue.named', { values: { title: it.title } }), 1, t);

export interface Look {
    /** What the menu makes of a label, such as with how many songs are selected. */
    named?: (label: string) => string;
    disabled?: boolean;
    /** Whether the menu has icons. */
    icons?: boolean;
}

export const startRadio = (t: Translate, { disabled, icons = true }: Omit<Look, 'named'>, action: () => void): Action =>
    ({ label: t('auralis.queue.startRadio'), icon: icons ? 'radio' : undefined, disabled, action });

/** Start Radio, for an episode or a podcast, where the server has one of those. */
export const spokenRadio = (t: Translate, ref: MediaRef, look: Omit<Look, 'named'> = {}): Action[] =>
    queueOwner?.takesItem() && get(session).episode_radio ? [startRadio(t, look, () => void queueOwner.playSpokenRadio(ref))] : [];

/** What a menu has for the queue: Play next and Play last, which `put` does. */
export function queueItems(t: Translate, put: (how: How) => unknown, { named = (label) => label, disabled, icons = true }: Look = {}): Action[] {
    const as = (key: string, how: How): Action => ({
        label: named(t(key)), icon: icons ? (how === 'next' ? 'skip-forward' : 'queue') : undefined, disabled,
        action: () => void put(how),
    });
    return [as('auralis.queue.playNext', 'next'), as('auralis.queue.playLast', 'end')];
}
