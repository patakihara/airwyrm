/** What a page does about being offline: it opens the downloads, and offers the other place once both are known again. */
import { _ } from 'svelte-i18n';
import { get } from 'svelte/store';
import { isTauri } from '$lib/api/tauri';
import { isPlaying, togglePlay } from '$lib/stores/player';
import { mobileSearchOpen } from '$lib/stores/mobile';
import { tracks } from '$lib/stores/library';
import { searchQuery } from '$lib/stores/search';
import { addToast } from '$lib/stores/toast';
import { currentView, goToDownloads, navigationHistory } from '$lib/stores/view';
import { refKey } from './api';
import { alsoSeen, downloads, followDownloads, type Download } from './downloads';
import { clock } from './format';
import { playItem, playingKey, seekItem } from './play';
import { books, podcasts, spokenError } from './spoken';

export const alsoWords = ({ ms, here }: NonNullable<Download['also']>) =>
    get(_)(here ? 'auralis.downloads.alsoHere' : 'auralis.downloads.alsoElsewhere', { values: { time: clock(ms / 1000) } });

/** Plays it from the other place. */
export async function goToAlso({ ref, also }: Download): Promise<void> {
    if (!also) return;
    const key = refKey(ref);
    if (get(playingKey) === key) {
        await seekItem(also.ms / 1000);
        if (!get(isPlaying)) void togglePlay();
    } else if (!(await playItem(key, { at: also.ms / 1000 }))) return;
    await alsoSeen(ref);
}

let offered = new Set<string>();
const offerOf = ({ ref, also }: Download) => `${refKey(ref)} ${also?.ms}`;

/** Offers each other place once. One known from an earlier start is on the item's page only. */
function offer(items: Download[]): void {
    const those = items.filter(({ also }) => also);
    for (const item of those.filter((item) => !offered.has(offerOf(item)))) {
        addToast(`${alsoWords(item.also!)}: “${item.title}”`, 'info', 12_000, {
            label: get(_)('auralis.downloads.goThere'),
            run: () => void goToAlso(item),
        });
    }
    offered = new Set(those.map(offerOf));
}

/** For how long after the start the page may still change by itself. */
const STARTS = 10_000;

export async function initOffline(): Promise<void> {
    if (!isTauri()) return;
    const start = Date.now();
    await followDownloads();
    offered = new Set(get(downloads).items.filter(({ also }) => also).map(offerOf));
    downloads.subscribe(({ items }) => offer(items));
    // The app was opened with the server out of reach: what plays now is in the downloads. Only the first word of the
    // server's counts, or the page would change while it is used.
    let isDone = false;
    const isThere = (cards: unknown) => {
        isDone ||= cards !== null;
    };
    books.subscribe(isThere);
    podcasts.subscribe(isThere);
    spokenError.subscribe(async (error) => {
        if (isDone || !error) return;
        isDone = true;
        if (error.startsWith('The server answered')) return;
        const isHere = () => get(downloads).items.some(({ state }) => state === 'done') || get(tracks).some((track) => track.local_src && track.external_id);
        // The songs may be read later than the server is found to be away.
        while (!isHere() && Date.now() - start < STARTS) await new Promise((done) => setTimeout(done, 100));
        if (Date.now() - start > STARTS || get(books) || get(podcasts)) return;
        if (get(searchQuery) || get(mobileSearchOpen)) return;
        const isFirst = !get(navigationHistory).canGoBack && ['home', 'library-all', 'audiobooks', 'podcasts', 'mixes'].includes(get(currentView).type);
        if (isFirst) goToDownloads();
    });
}
