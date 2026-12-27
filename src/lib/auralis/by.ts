/**
 * Who a track is by, as somewhere to go. A song has artists. An episode has its podcast or channel, and a book its own
 * page, as nothing here lists an author's books.
 */
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { currentTrack } from '$lib/stores/player';
import { currentView, goToArtistDetail, goToItem } from '$lib/stores/view';
import { item, refKey } from './api';
import { itemOf } from './play';
import { books } from './spoken';

const isBook = (key: string) => !!get(books)?.some((card) => refKey(card.ref) === key);

/** The word for it on a menu. */
export function wordOfBy(track: Track | null): string {
    const key = itemOf(track);
    if (!key) return 'contextMenu.goToArtist';
    return isBook(key) ? 'auralis.goToBook' : 'auralis.goToPodcast';
}

let asked = 0;

/** Goes to who `track` is by, of whose artists `name` is one. */
export async function goToBy(name: string, track: Track | null = get(currentTrack)): Promise<void> {
    const mine = ++asked;
    const key = itemOf(track);
    if (!key) return goToArtistDetail(name);
    if (isBook(key)) return goToItem(key);
    const from = get(currentView);
    // Without an answer its own page is as near as this gets, and says what is wrong.
    const show = await item(key).then((it) => it.episode?.show, () => undefined);
    // Gone elsewhere meanwhile.
    if (mine === asked && get(currentView) === from) goToItem(show ? refKey(show) : key);
}
