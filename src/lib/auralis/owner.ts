/**
 * Who has the queue: Audion's own code, or Auralis's queue behind `queue.ts`. Audion's functions ask here first and
 * hand over what was asked of them. This imports next to nothing, as Audion's player and queue both need it.
 */
import { get, writable } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { activeBackend, type PlaybackContext } from '$lib/stores/player/stores';

/** Audion's functions that Auralis's queue answers in their place. */
export interface QueueOwner {
    playTrack(track: Track, startTime: number): Promise<void>;
    playTracks(tracks: Track[], startIndex: number, context?: PlaybackContext, startTime?: number): void;
    playFromQueue(index: number, startTime: number): Promise<void>;
    togglePlay(): Promise<void>;
    pause(): Promise<void>;
    resume(): Promise<void>;
    nextTrack(): void;
    previousTrack(): Promise<void>;
    /** `position` is a share of the whole, `previous` the second it was at. */
    seek(position: number, previous?: number): Promise<void>;
    dismissPlayer(): void;
    toggleShuffle(): void;
    cycleRepeat(): void;
    addToQueue(tracks: Track[]): void;
    removeFromQueue(index: number): void;
    reorderQueue(fromIndex: number, toIndex: number): void;
    clearUpcoming(): void;
    /** Has it stop once the current song is over, or not after all. */
    stopAfterThis(on: boolean): void;
    /** Whether it has the queue again for these tracks, after Audion's played something it cannot hold. */
    takesBack(tracks: Track[]): boolean;
}

/** Whether Auralis has the queue. `queue.ts` sets it. */
export const queueOwned = writable(false);

export let queueOwner: QueueOwner;

export function registerQueueOwner(owner: QueueOwner): void {
    queueOwner = owner;
}

export const ownsQueue = (): boolean => get(queueOwned);

/** Whether it has the queue, or takes it back to play these. */
export const ownsFor = (tracks: Track[]): boolean => ownsQueue() || !!queueOwner?.takesBack(tracks);

/** Whether the controls are for Auralis's queue too, and not for another device that is controlled from here. */
export const ownsControls = (): boolean => ownsQueue() && get(activeBackend) !== 'remote';
