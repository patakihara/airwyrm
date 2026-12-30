/**
 * Who a track is by, as somewhere to go. A song has artists. An episode has its podcast or channel, and a book its own
 * page, as nothing here lists an author's books. So has an episode whose podcast is not followed.
 */
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { currentTrack } from '$lib/stores/player';
import { goToArtistDetail, goToItem } from '$lib/stores/view';
import { item, refKey } from './api';
import { isFromFeed } from './paths';
import { itemOf } from './play';
import { books } from './spoken';
import { onceKnown, tapped } from './tap';

export const isBook = (key: string) => !!get(books)?.some((card) => refKey(card.ref) === key);

/** Whether its own page is all there is to go to. */
const hasOwnPage = (key: string) => isBook(key) || isFromFeed(key);

/** The word for it on a menu. */
export function wordOfBy(track: Track | null): string {
    const key = itemOf(track);
    if (!key) return 'contextMenu.goToArtist';
    if (isFromFeed(key)) return 'auralis.goToEpisode';
    return isBook(key) ? 'auralis.goToBook' : 'auralis.goToPodcast';
}

/** The show of each episode asked about, as its track did not say, or the answer on its way, by the episodes' keys. */
const shows = new Map<string, Promise<string | undefined>>();

function showOf(key: string): Promise<string | undefined> {
    const known = shows.get(key);
    if (known) return known;
    const show = item(key).then((it) => it.episode && refKey(it.episode.show), () => undefined);
    shows.set(key, show);
    void show.then((found) => { if (!found) shows.delete(key); });
    return show;
}

// Asked for as an episode starts, so that a tap on it goes there at once.
currentTrack.subscribe((track) => {
    const key = itemOf(track);
    if (key && !track?.show && !hasOwnPage(key)) void showOf(key);
});

/** Goes to who `track` is by, of whose artists `name` is one. */
export async function goToBy(name: string, track: Track | null = get(currentTrack)): Promise<void> {
    tapped();
    const key = itemOf(track);
    if (!key) return goToArtistDetail(name);
    if (hasOwnPage(key)) return goToItem(key);
    if (track?.show) return goToItem(track.show);
    // Without an answer its own page is as near as this gets, and says what is wrong.
    await onceKnown(showOf(key), (show) => goToItem(show ?? key));
}
