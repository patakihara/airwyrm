/**
 * The person's audiobooks and podcasts. They stay out of the database, whose lists are for music: these are the
 * server's own lists, kept here while the app runs so that every page that shows them has them at once.
 */
import { derived, get, writable, type Writable } from 'svelte/store';
import { goToItem } from '$lib/stores/view';
import type { ContextMenuItem } from '$lib/stores/ui';
import { addToast } from '$lib/stores/toast';
import { item, library, refKey, session, upNext, type Card } from './api';
import { tellSorts } from './episodes';
import { playItem, queueEpisode } from './play';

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

/** Plays a card. A podcast plays the episode under way, else the newest one not heard. */
export async function playCard(card: Pick<Card, 'ref' | 'kind'>): Promise<void> {
    const key = refKey(card.ref);
    if (card.kind !== 'show') return void (await playItem(key));
    try {
        const { episodes } = await item(key);
        const left = episodes.filter((e) => !e.finished);
        const pick = left.find((e) => e.progress) ?? left[0] ?? episodes[0];
        if (pick) await playItem(refKey(pick.ref));
    } catch (e) {
        addToast(e instanceof Error ? e.message : String(e), 'error');
    }
}

type Translate = (key: string, options?: { default?: string; values?: Record<string, string> }) => string;

/** What a book, a podcast or an episode offers on a long press or a right click. */
export function itemMenu(card: Pick<Card, 'ref' | 'kind'> & { progress?: number | null; show?: Card['ref'] | null }, t: Translate): ContextMenuItem[] {
    const key = refKey(card.ref);
    const play: ContextMenuItem = {
        label: card.progress && card.progress < 1 ? t('common.resume', { default: 'Resume' }) : t('common.play', { default: 'Play' }),
        icon: 'play',
        action: () => void playCard(card),
    };
    const queue: ContextMenuItem[] = card.kind === 'episode' ? [{
        label: t('contextMenu.addToQueue'),
        icon: 'queue',
        action: async () => {
            try {
                const it = await item(key);
                queueEpisode(it);
                addToast(t('trackList.addedToQueueWithTitle', { values: { title: it.title } }), 'success');
            } catch (e) {
                addToast(e instanceof Error ? e.message : String(e), 'error');
            }
        },
    }] : [];
    const page: ContextMenuItem = {
        label: { book: t('auralis.goToBook'), show: t('auralis.goToPodcast'), episode: t('auralis.goToEpisode'), album: t('contextMenu.goToAlbum', { default: 'Go to album' }) }[card.kind],
        icon: card.kind === 'book' ? 'headphones' : 'mic-2',
        action: () => goToItem(key),
    };
    const show: ContextMenuItem[] = card.kind === 'episode' && card.show
        ? [{ label: t('auralis.goToPodcast'), icon: 'mic-2', action: () => goToItem(refKey(card.show!)) }]
        : [];
    return [play, ...queue, { type: 'separator' }, page, ...show];
}
