/** What was paused for something of the other kind, and waits to be brought back: in either of Auralis's queues or in Audion's own. */
import { derived } from 'svelte/store';
import { resolveTrackCover } from '$lib/stores/library';
import { pausedOf, resumeWords, type Waiting, type Words } from './layers';
import { aside, toPlay } from './own';
import { queueOwned, queueOwner, snapshot } from './owner';

export interface Resumable extends Waiting {
    words: Words;
    /** Its cover, when that is Audion's to show. */
    cover?: string | null;
}

export const resumable = derived([snapshot, queueOwned, aside], ([s, isAuralis, own]): Resumable | null => {
    // Songs that only this device has wait in Audion's queue, whatever Auralis's music is at.
    if (own && isAuralis && s?.active !== 'music') {
        const [track, ...rest] = toPlay(own);
        if (track) {
            const { title, artist } = track;
            return {
                queue: 'music', words: { key: 'auralis.queue.resume.music' }, row: { title: title ?? '', sub: artist, art: null },
                at: own.currentTime >= 1 ? own.currentTime : null, more: rest.length, cover: resolveTrackCover(track, null),
            };
        }
    }
    const waiting = s && (isAuralis ? pausedOf(s) : pausedOf(s, 'spoken'));
    return waiting && { ...waiting, words: resumeWords(waiting, s.frames[waiting.queue]) };
});

export const bringBack = ({ queue }: Waiting): Promise<void> => queueOwner.bringBack(queue);
