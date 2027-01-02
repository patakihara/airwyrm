/**
 * Who has the queue: Audion's own code, or Auralis's queue behind `queue.ts`. Audion's functions ask here first and
 * hand over what was asked of them. This imports next to nothing, as Audion's player and queue both need it.
 */
import { get, writable } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { activeBackend, type PlaybackContext } from '$lib/stores/player/stores';
import type { Item, Listen, MediaRef } from './api';
import type { OfShow, QueueType, Skip, Snapshot, Whole } from './player';

/** Play next, or Play last. */
export type How = 'next' | 'end';

/** Audion's functions that Auralis's queue answers in their place. */
export interface QueueOwner {
    playTrack(track: Track, startTime: number): Promise<void>;
    /** `shuffled` is what a page's Shuffle button asks for, or one that plays its list in order. */
    playTracks(tracks: Track[], startIndex: number, context?: PlaybackContext, startTime?: number, shuffled?: boolean): void;
    /** Plays the song, or goes on with it, and then songs like it without end. */
    playRadio(track: Track): Promise<void>;
    /** Whether Auralis knows the song, and has the queue or takes it back to play it. */
    hasRadio(track: Track): boolean;
    /** Plays the episode, or what comes next of the show, or goes on with it, and then episodes of shows like it without end. */
    playSpokenRadio(ref: MediaRef): Promise<void>;
    playFromQueue(index: number, startTime: number): Promise<void>;
    togglePlay(): Promise<void>;
    pause(): Promise<void>;
    resume(): Promise<void>;
    nextTrack(): void;
    previousTrack(): Promise<void>;
    /** `position` is a share of the whole, `previous` the second it was at. */
    seek(position: number, previous?: number): Promise<void>;
    /** By so many seconds, through all of a book. */
    skip(seconds: number): Promise<void>;
    /** Plays a book, an episode, or what comes next of a show, from `at` seconds or from where the person is. A `listen` has its own place. */
    playItem(key: string, from?: { at?: number; of?: OfShow; listen?: Pick<Listen, 'id' | 'ref'> }): Promise<void>;
    /** Plays the mix or the digest `list`, from its title or episode `start`, or from the one whose turn it is. */
    playMix(list: string, start?: MediaRef): Promise<void>;
    /** Whether it has the queue, or takes it back to play a book, an episode or a mix. */
    takesItem(): boolean;
    /** Play next or Play last, for a book or an episode. */
    queueItem(item: Item, how: How): Promise<void>;
    dismissPlayer(): void;
    toggleShuffle(): void;
    cycleRepeat(): void;
    addToQueue(tracks: Track[], context?: PlaybackContext, how?: How): Promise<void>;
    removeFromQueue(index: number): void;
    reorderQueue(fromIndex: number, toIndex: number): void;
    clearUpcoming(): void;
    /** Has what waits in the queue that does not play go on, whole and from where it was. */
    bringBack(queue: QueueType): Promise<void>;
    /** Has it stop once the current song is over, or not after all. */
    stopAfterThis(on: boolean): void;
    /** Runs this once Audion's own queue goes on with what plays. Never, when the queue is not on its way there. */
    later(then: () => void): void;
    /** Whether music goes on from Auralis's picks, now that Audion's queue ran out. Without any, `otherwise` runs. */
    goesOn(otherwise: () => void): boolean;
    /** Whether it has the queue again for these tracks, after Audion's played something it cannot hold. */
    takesBack(tracks: Track[]): boolean;
}

/** Whether Auralis has the queue. `queue.ts` sets it. */
export const queueOwned = writable(false);

/** All there is to show of Auralis's queue, once the stores show it. It keeps that while Audion's own queue plays. */
export const snapshot = writable<Snapshot | null>(null);

/** All of the book or episode that Auralis's queue plays, and where its current chapter ends. */
export const whole = writable<Whole | null>(null);
export const chapterEnd = writable<number | null>(null);
/** The parts of that episode which a button passes over. */
export const asks = writable<Skip[]>([]);
/** The book, the episode, the show or the mix that was asked for and is still to play. */
export const opening = writable<string | null>(null);

export let queueOwner: QueueOwner;

export function registerQueueOwner(owner: QueueOwner): void {
    queueOwner = owner;
}

export const ownsQueue = (): boolean => get(queueOwned);

/** Whether it has the queue, or takes it back to play these. */
export const ownsFor = (tracks: Track[]): boolean => ownsQueue() || !!queueOwner?.takesBack(tracks);

/** Whether the controls are for Auralis's queue too, and not for another device that is controlled from here. */
export const ownsControls = (): boolean => ownsQueue() && get(activeBackend) !== 'remote';
