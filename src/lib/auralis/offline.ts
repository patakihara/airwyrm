/** What a page does about being offline: it opens the downloads, and offers the other place once both are known again. */
import { _ } from 'svelte-i18n';
import { get } from 'svelte/store';
import { isTauri } from '$lib/api/tauri';
import { isPlaying, togglePlay } from '$lib/stores/player';
import { addToast } from '$lib/stores/toast';
import { currentView, goToDownloads, navigationHistory } from '$lib/stores/view';
import { refKey } from './api';
import { alsoSeen, downloads, followDownloads, type Download } from './downloads';
import { clock } from './format';
import { playItem, playingKey, seekItem } from './play';
import { spokenError } from './spoken';

export const alsoWords = ({ ms, here }: NonNullable<Download['also']>) =>
    get(_)(here ? 'auralis.downloads.alsoHere' : 'auralis.downloads.alsoElsewhere', { values: { time: clock(ms / 1000) } });

/** Plays it from the other place. */
export async function goToAlso({ ref, also }: Download): Promise<void> {
    if (!also) return;
    const key = refKey(ref);
    void alsoSeen(ref);
    if (get(playingKey) === key) {
        await seekItem(also.ms / 1000);
        if (!get(isPlaying)) void togglePlay();
    } else await playItem(key, { at: also.ms / 1000 });
}

let offered = new Set<string>();
const offerOf = ({ ref, also }: Download) => `${refKey(ref)} ${also?.ms}`;

/** Offers each other place once. One known from an earlier start is on the item's page only. */
function offer(items: Download[]): void {
    const those = items.filter(({ also }) => also);
    for (const item of those.filter((item) => !offered.has(offerOf(item)))) {
        addToast(`“${item.title}”: ${alsoWords(item.also!)}`, 'info', 12_000, {
            label: get(_)('auralis.downloads.goThere'),
            run: () => void goToAlso(item),
        });
    }
    offered = new Set(those.map(offerOf));
}

export async function initOffline(): Promise<void> {
    if (!isTauri()) return;
    await followDownloads();
    offered = new Set(get(downloads).items.filter(({ also }) => also).map(offerOf));
    downloads.subscribe(({ items }) => offer(items));
    // The app was opened with the server out of reach: what plays now is in the downloads.
    let isDone = false;
    spokenError.subscribe((error) => {
        if (isDone || !error || error.startsWith('The server answered')) return;
        isDone = true;
        const isFirst = !get(navigationHistory).canGoBack && ['home', 'library-all', 'audiobooks', 'podcasts'].includes(get(currentView).type);
        if (isFirst && get(downloads).items.some(({ state }) => state === 'done')) goToDownloads();
    });
}
