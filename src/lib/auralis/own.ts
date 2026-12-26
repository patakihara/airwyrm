/**
 * Audion's own queue, which holds what Auralis's cannot: as it goes on from Auralis's, as it is set aside while a book
 * or a podcast plays, and as it is once nobody is signed in. The set aside one outlives the app.
 */
import { get, writable } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import {
    currentTime, currentTrack, duration, playbackContext, queue, queueIndex, repeat, shuffle, shuffledIndex, shuffledIndices,
    addToQueue, userQueueCount, type PlaybackContext,
} from '$lib/stores/player';
import { syncPlayerQueue } from '$lib/stores/player/playback';
import type { How } from './owner';

export interface OwnQueue {
    queue: Track[];
    queueIndex: number;
    userQueueCount: number;
    shuffle: boolean;
    /** Places in `queue`, in the order they play while it is shuffled. */
    shuffledIndices: number[];
    shuffledIndex: number;
    repeat: 'none' | 'one' | 'all';
    playbackContext: PlaybackContext | null;
    currentTime: number;
}

const ASIDE = 'auralis_own_queue_aside';

const now = (): OwnQueue => ({
    queue: get(queue), queueIndex: get(queueIndex), userQueueCount: get(userQueueCount), shuffle: get(shuffle),
    shuffledIndices: get(shuffledIndices), shuffledIndex: get(shuffledIndex), repeat: get(repeat),
    playbackContext: get(playbackContext), currentTime: get(currentTime),
});

/** Has Audion hold `own`, without a word of what plays. */
export function hold(own: OwnQueue): void {
    queue.set(own.queue);
    queueIndex.set(own.queueIndex);
    userQueueCount.set(own.userQueueCount);
    shuffledIndices.set(own.shuffledIndices);
    shuffledIndex.set(own.shuffledIndex);
    shuffle.set(own.shuffle);
    repeat.set(own.repeat);
    playbackContext.set(own.playbackContext);
}

/** Has Audion show its current song too, paused where it was. */
function show(own: OwnQueue): void {
    hold(own);
    const track = own.queue[own.queueIndex] ?? null;
    currentTrack.set(track);
    currentTime.set(own.currentTime);
    duration.set(track?.duration ?? 0);
}

/** Puts tracks in Audion's queue, right after its current one or last. Without `how`, behind what was put there before. */
export function putInOwn(tracks: Track[], how?: How): void {
    if (!how) return addToQueue(tracks);
    // Audion puts them behind as many as it counts.
    const added = get(userQueueCount);
    const length = get(queue).length;
    userQueueCount.set(how === 'next' ? 0 : Math.max(0, length - get(queueIndex) - 1));
    addToQueue(tracks);
    userQueueCount.set(how === 'next' ? added + tracks.length : added);
    if (how === 'next' || !get(shuffle)) return;
    shuffledIndices.update((order) => [...order.filter((i) => i < length), ...order.filter((i) => i >= length)]);
    void syncPlayerQueue();
}

/** The songs from the current one on, in the order they play. A queue that repeats goes round. */
export function toPlay(own: OwnQueue): Track[] {
    const order = own.shuffle && own.shuffledIndices.length > 0 ? own.shuffledIndices : own.queue.map((_, i) => i);
    const at = Math.max(0, order.indexOf(own.queueIndex));
    const round = own.repeat === 'all' ? order.slice(0, at) : [];
    return [...order.slice(at), ...round].map((i) => own.queue[i]).filter(Boolean);
}

/**
 * What is left once the tracks that are `gone` are taken out. When the current one is, the next that stays stands in its
 * place, from its start. Null when nothing is left.
 */
export function without(own: OwnQueue, gone: (track: Track) => boolean): OwnQueue | null {
    const stays = own.queue.map((track) => !gone(track));
    if (!stays.includes(true)) return null;
    // Places in the queue as it becomes.
    const place = stays.map((_, i) => stays.slice(0, i).filter(Boolean).length);
    const order = own.shuffle && own.shuffledIndices.length > 0 ? own.shuffledIndices : own.queue.map((_, i) => i);
    const at = Math.max(0, order.indexOf(own.queueIndex));
    const current = [...order.slice(at), ...order.slice(0, at)].find((i) => stays[i])!;
    const shuffled = own.shuffledIndices.filter((i) => stays[i]).map((i) => place[i]);
    const added = own.queue.slice(own.queueIndex + 1, own.queueIndex + 1 + own.userQueueCount);
    return {
        ...own, queue: own.queue.filter((_, i) => stays[i]), queueIndex: place[current],
        userQueueCount: current === own.queueIndex ? added.filter((track) => !gone(track)).length : 0,
        shuffledIndices: shuffled, shuffledIndex: Math.max(0, shuffled.indexOf(place[current])),
        currentTime: current === own.queueIndex ? own.currentTime : 0,
    };
}

// ── Set aside ───────────────────────────────────────────────────────────────

const isMusic = (own: OwnQueue) => own.queue.length > 0 && !own.queue[own.queueIndex]?.spoken;

function keep(own: OwnQueue | null): void {
    aside.set(own);
    if (own) localStorage.setItem(ASIDE, JSON.stringify(own));
    else localStorage.removeItem(ASIDE);
}

/** The music set aside, or null. */
export function ownAside(): OwnQueue | null {
    try {
        return JSON.parse(localStorage.getItem(ASIDE) ?? 'null');
    } catch {
        return null;
    }
}

/** The same, for a page to show. */
export const aside = writable<OwnQueue | null>(null);

/** Sets Audion's queue of music aside, before something else takes its place. A book after a book leaves the music. */
export function setOwnAside(): void {
    const own = now();
    if (isMusic(own)) keep(own);
}

/** The music set aside is not to come back. */
export const dropOwnAside = (): void => keep(null);

/** Puts the music set aside back, paused where it was. False when there is none. */
export function bringOwnBack(): boolean {
    const own = ownAside();
    if (!own) return false;
    show(own);
    dropOwnAside();
    return true;
}

export function dropFromAside(gone: (track: Track) => boolean): void {
    const aside = ownAside();
    if (aside) keep(without(aside, gone));
}

/** Leaves nothing `gone` in Audion's queue. `stop` is called when what plays is. */
export function dropFromOwn(gone: (track: Track) => boolean, stop: () => void): void {
    const own = now();
    if (!own.queue.some(gone) && !gone(get(currentTrack) ?? ({} as Track))) return;
    const left = without(own, gone);
    const plays = get(currentTrack);
    if (left && plays && !gone(plays)) return hold(left);
    stop();
    show(left ?? { ...own, queue: [], queueIndex: 0, userQueueCount: 0, shuffledIndices: [], shuffledIndex: 0, currentTime: 0 });
}
