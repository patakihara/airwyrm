/**
 * Who a track is by, as somewhere to go. A song has artists. An episode has its podcast or channel, and a book its own
 * page, as nothing here lists an author's books.
 */
import { get } from 'svelte/store';
import { _ } from 'svelte-i18n';
import type { Track } from '$lib/api/tauri';
import { currentTrack } from '$lib/stores/player';
import { addToast } from '$lib/stores/toast';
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

/** The show of each episode asked about, or the answer on its way, by the episodes' keys. */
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
    if (key && !isBook(key)) void showOf(key);
});

/** How long a tap waits for the server before it says so. */
const PATIENCE = 400;
/** How long it waits at all, as a slow server's answer may take a minute. */
const LIMIT = 5000;
let asked = 0;

/** Goes to who `track` is by, of whose artists `name` is one. */
export async function goToBy(name: string, track: Track | null = get(currentTrack)): Promise<void> {
    const mine = ++asked;
    const key = itemOf(track);
    if (!key) return goToArtistDetail(name);
    if (isBook(key)) return goToItem(key);
    const from = get(currentView);
    // Without an answer its own page is as near as this gets, and says what is wrong.
    const tooLate = new Promise<undefined>((done) => setTimeout(done, LIMIT));
    const slow = setTimeout(() => addToast(get(_)('recs.loading', { default: 'Loading…' }), 'info'), PATIENCE);
    const show = await Promise.race([showOf(key), tooLate]);
    clearTimeout(slow);
    // Gone elsewhere meanwhile.
    if (mine === asked && get(currentView) === from) goToItem(show ?? key);
}
