/** Start Radio in the menu of a track, which is a song, or an episode as the player and the queue have it. */
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { refKey, type MediaRef } from './api';
import { isBook } from './by';
import { queueOwner, snapshot } from './owner';
import { itemOf } from './play';
import { spokenRadio, startRadio, type Action, type Look, type Translate } from './put';

/** The episode in Auralis's queue that `track` is. Null for a book, which has no radio. */
function episodeOf(track: Track): MediaRef | null {
    const s = get(snapshot);
    const key = itemOf(track);
    if (!s || !key || isBook(key)) return null;
    const row = [...s.heard, s.currents.spoken, ...s.following].find((row) => row?.queue === 'spoken' && refKey(row.ref) === key);
    return row && row.chapter === undefined ? row.ref : null;
}

/** For a song or an episode that Auralis can go on from. */
export function radioItems(t: Translate, track: Track, look: Omit<Look, 'named'> = {}): Action[] {
    if (!track.spoken) return queueOwner?.hasRadio(track) ? [startRadio(t, look, () => void queueOwner.playRadio(track))] : [];
    const episode = episodeOf(track);
    return episode ? spokenRadio(t, episode, look) : [];
}
