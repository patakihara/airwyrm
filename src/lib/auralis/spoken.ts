/**
 * The person's audiobooks and podcasts. They stay out of the database, whose lists are for music: these are the
 * server's own lists, kept here while the app runs so that every page that shows them has them at once.
 */
import { derived, get, writable, type Writable } from 'svelte/store';
import { goToItem } from '$lib/stores/view';
import type { ContextMenuItem } from '$lib/stores/ui';
import { addToast } from '$lib/stores/toast';
import { item, library, refKey, session, upNext, type Card } from './api';
import { download, downloadOf, removeDownloads } from './downloads';
import { addToMix } from './mixes';
import { tellSorts, underWay as begunOf, wasPlayed } from './episodes';
import { queueOwned, queueOwner } from './owner';
import { playItem } from './play';
import type { OfShow } from './player';
import { putItemInQueue, queueItems, spokenRadio } from './put';

export type Spoken = 'books' | 'podcasts';

export const books = writable<Card[] | null>(null);
export const podcasts = writable<Card[] | null>(null);
export const spokenError = writable('');
/** What the server says to go on with: things under way, and what follows them. */
const next = writable<Card[]>([]);

const begun = (card: Card) => card.progress !== null && card.progress > 0 && card.progress < 1;
export const underWay = derived(next, (cards) => cards.filter(begun));
export const following = derived(next, (cards) => cards.filter((card) => !begun(card)));

const lists: Record<Spoken, Writable<Card[] | null>> = { books, podcasts };

export async function loadSpoken(which: Spoken): Promise<void> {
    if (!get(session).signed_in) return;
    try {
        const cards = await library(which);
        if (!get(session).signed_in) return;
        lists[which].set(cards);
        spokenError.set('');
    } catch (e) {
        spokenError.set(e instanceof Error ? e.message : String(e));
    }
}

export async function loadNext(): Promise<void> {
    if (!get(session).signed_in) return;
    try {
        next.set(await upNext());
    } catch (e) {
        // The library still has everything these are a shortcut to.
        console.warn('[Auralis] nothing to go on with:', e);
    }
}

session.subscribe((s) => {
    if (s.signed_in) {
        void loadSpoken('books');
        void loadSpoken('podcasts');
        void loadNext();
        tellSorts();
    } else {
        books.set(null);
        podcasts.set(null);
        next.set([]);
    }
});

/**
 * Plays a card. A podcast plays the episode under way, else the first one not heard, in the order chosen for it.
 * Auralis's queue picks it itself, from the page `of` the show when it was asked for there.
 */
export async function playCard(card: Pick<Card, 'ref' | 'kind'>, of: OfShow = { kind: 'show', ref: card.ref }): Promise<void> {
    const key = refKey(card.ref);
    if (card.kind !== 'show') return void (await playItem(key));
    if (queueOwner?.takesItem()) return void (await playItem(key, { of }));
    try {
        const { episodes } = await item(key);
        const pick = episodes.find(begunOf) ?? episodes.find((e) => !wasPlayed(e)) ?? episodes[0];
        if (pick) await playItem(refKey(pick.ref));
    } catch (e) {
        addToast(e instanceof Error ? e.message : String(e), 'error');
    }
}

/** An episode's marks: how it stands, and what to do with a new one. The server that has none leaves them out. */
export interface Marks { finished: boolean; played: boolean; set: (played: boolean) => void }

type Translate = (key: string, options?: { default?: string; values?: Record<string, string | number> }) => string;

/** A book or an episode, with what is known of it while it is not on this device yet. */
type Keepable = Pick<Card, 'ref' | 'kind'> & Partial<Pick<Card, 'title' | 'sub' | 'art'>>;

/** Keeps a book or an episode on this device. */
export async function keepHere({ ref, kind, title, sub, art }: Keepable): Promise<void> {
    try {
        await download({ ref, kind: kind === 'book' ? 'book' : 'episode', title, sub, art });
    } catch (e) {
        addToast(e instanceof Error ? e.message : String(e), 'error');
    }
}

/** What can be done about having it on this device. Audion's own queue can't play it from there, so with that nothing. */
export function downloadItems(card: Keepable, t: Translate): ContextMenuItem[] {
    if ((card.kind !== 'book' && card.kind !== 'episode') || !get(session).owns_queue) return [];
    const mine = get(downloadOf).get(refKey(card.ref));
    const keep: ContextMenuItem = { label: t(mine ? 'auralis.tryAgain' : 'auralis.downloads.download'), icon: 'download', action: () => void keepHere(card) };
    if (!mine) return [keep];
    const remove: ContextMenuItem = {
        label: t(mine.state === 'done' ? 'auralis.downloads.remove' : 'auralis.downloads.stop'),
        icon: 'trash',
        action: () => void removeDownloads([card.ref]),
    };
    return mine.state === 'failed' ? [keep, remove] : [remove];
}

/** Puts a book or a podcast of the library's on a mix. For anything else nothing. */
export function mixItems({ ref, kind, title = '' }: Keepable, t: Translate): ContextMenuItem[] {
    const mine = kind === 'book' ? get(books) : kind === 'show' ? get(podcasts) : null;
    const card = mine?.find((one) => refKey(one.ref) === refKey(ref));
    return card ? [addToMix(ref, title || card.title, t)] : [];
}

/** What a book, a podcast or an episode offers on a long press or a right click. With `again`, what a begun book does on its own page. */
export function itemMenu(card: Keepable & { again?: () => void; progress?: number | null; show?: Card['ref'] | null; marks?: Marks | null }, t: Translate): ContextMenuItem[] {
    const key = refKey(card.ref);
    const play: ContextMenuItem = {
        label: card.progress && card.progress < 1 ? t('common.resume', { default: 'Resume' }) : t('common.play', { default: 'Play' }),
        icon: 'play',
        action: () => void playCard(card),
    };
    const queue: ContextMenuItem[] = card.kind === 'episode' || (card.kind === 'book' && get(queueOwned)) ? queueItems(t, async (how) => {
        try {
            await putItemInQueue(await item(key), how, t);
        } catch (e) {
            addToast(e instanceof Error ? e.message : String(e), 'error');
        }
    }) : [];
    const radio = card.kind === 'episode' || card.kind === 'show' ? spokenRadio(t, card.ref) : [];
    const page: ContextMenuItem = {
        label: { book: t('auralis.goToBook'), show: t('auralis.goToPodcast'), episode: t('auralis.goToEpisode'), album: t('contextMenu.goToAlbum', { default: 'Go to album' }) }[card.kind],
        icon: card.kind === 'book' ? 'headphones' : 'mic-2',
        action: () => goToItem(key),
    };
    const show: ContextMenuItem[] = card.kind === 'episode' && card.show
        ? [{ label: t('auralis.goToPodcast'), icon: 'mic-2', action: () => goToItem(refKey(card.show!)) }]
        : [];
    // Finished before and under way again, it can be marked either way.
    const { marks } = card;
    const mark: ContextMenuItem[] = !marks ? [] : [
        ...(marks.finished ? [] : [{ label: t('auralis.markPlayed'), icon: 'check-circle', action: () => marks.set(true) } as ContextMenuItem]),
        ...(marks.played ? [{ label: t('auralis.markUnplayed'), icon: 'x', action: () => marks.set(false) } as ContextMenuItem] : []),
    ];
    if (card.again) return [{ label: t('auralis.startAgain'), icon: 'rotate-ccw', action: card.again }, ...queue];
    return [play, ...queue, ...radio, ...mark, ...mixItems(card, t), ...downloadItems(card, t), { type: 'separator' }, page, ...show];
}
