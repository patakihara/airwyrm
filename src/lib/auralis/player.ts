/**
 * The player of Auralis's queue, as the page speaks with it: `src-tauri/src/auralis/queue.rs` decides what plays, and
 * these are its shapes. All that is asked of it goes through here.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Track } from '$lib/api/tauri';
import type { MediaRef } from './api';

export type QueueType = 'music' | 'spoken';
export type Repeat = 'off' | 'queue' | 'one';

export interface Song {
    ref: MediaRef;
    title: string;
    /** Its artists. */
    sub: string | null;
    /** In seconds. */
    duration: number | null;
    art: string | null;
}

/** An entry of the queue. */
export interface Row extends Song {
    itemId: string;
    chapter?: number;
    /** Which round of a repeated queue it is there for. */
    again?: number;
    youtube?: boolean;
    queue: QueueType;
    /** Picked by Autoplay. */
    autoplay: boolean;
}

export type Notice =
    | { kind: 'skipped' | 'stopped'; title: string; inARow: number }
    | { kind: 'ranOut'; title: string }
    | { kind: 'noOutput'; message: string };

/** The page of the album or playlist that songs were taken from, by the library's id of it. */
export interface Page {
    kind: 'album' | 'playlist';
    id: number;
}

/** All there is to show, whole each time. The position is that of the moment. */
export interface Snapshot {
    active: QueueType;
    currents: Record<QueueType, Row | null>;
    /** Goes up with each item begun. */
    begun: number;
    heard: Row[];
    following: Row[];
    shuffle: boolean;
    repeat: Repeat;
    stopsAfterThis: boolean;
    playing: boolean;
    loading: boolean;
    position: number;
    notice: Notice | null;
}

export type Tap =
    /** With `shuffle`, all of it plays in an order by chance, and with false in its own. Without, as it was left. */
    | { type: 'playList'; songs: Song[]; from: number; page?: Page; shuffle?: boolean }
    | { type: 'playNow'; song: Song }
    | { type: 'playNext' | 'addToQueue'; songs: Song[]; page?: Page }
    | { type: 'next' | 'back' | 'clear' | 'play' | 'pause' | 'stop' }
    | { type: 'jump'; id: string; again?: number }
    | { type: 'remove'; ids: string[] }
    | { type: 'move'; id: string; before: string | null }
    | { type: 'shuffle' | 'stopAfterThis'; on: boolean }
    | { type: 'repeat'; mode: Repeat }
    | { type: 'switch'; queue: QueueType }
    | { type: 'seek'; to: number }
    | { type: 'takeList'; songs: Song[]; at: number; shuffle: boolean; repeat: Repeat }
    | { type: 'goOn' };

/** What Audion's queue goes on from. */
export interface Handed extends Snapshot {
    /** The ids of the music still to come, in the order it has when it is not shuffled. */
    unshuffled: string[];
}

/** What the engine has of the current song as Audion's queue takes it over. */
export interface Adopted {
    sounds: boolean;
    ended: boolean;
    playing: boolean;
    position: number;
}

let last: Promise<unknown> = Promise.resolve();

/** Passes a tap on, each after the one before it has arrived. Settles once this one has. */
export const tap = async (what: Tap): Promise<void> => void (await inTurn(what.type, 'auralis_queue', { tap: what }));

/** Has the player let go of the engine until the next tap. With `clear`, no music that was still to come is kept. */
export const setAside = async (clear: boolean): Promise<void> => void (await inTurn('aside', 'auralis_queue_aside', { clear }));

/** Begins to hand what plays over to Audion's queue. Null when the player does not have it. */
export const handOver = () => inTurn<Handed>('hand over', 'auralis_queue_hand_over');

/**
 * Audion's queue is ready, and has the engine from here on. Null when the player went on by itself meanwhile. Unless it
 * `tells`, songs are about to be told no more.
 */
export const handedOver = (tells: boolean) => inTurn<Adopted>('handed over', 'auralis_queue_handed_over', { tells });

function inTurn<T>(name: string, command: string, given?: Record<string, unknown>): Promise<T | null> {
    const answer = last.then(() => invoke<T | null>(command, given)).catch((e) => {
        console.error(`[Auralis] The queue did not take "${name}":`, e);
        return null;
    });
    last = answer;
    return answer;
}

/** How loudness is evened out. */
export const setLoudness = (loudness: { album: boolean; preamp: number; preventClipping: boolean }) =>
    invoke<void>('auralis_queue_loudness', { loudness });

/** What there is to show now; null without a session. */
export const readSnapshot = () => invoke<Snapshot | null>('auralis_queue_now');

export const onSnapshot = (show: (snapshot: Snapshot | null) => void) =>
    listen<Snapshot | null>('auralis-queue', ({ payload }) => show(payload));

/** The player took the engine back by itself, as for a song tapped in a car. */
export const onTaken = (then: () => void) => listen('auralis-queue-taken', then);

/** Whether another device is controlled from here, which is then shown outside the page too. */
export const setElsewhere = (on: boolean) => invoke<void>('auralis_elsewhere', { on });

/** The network is there again. On Android the app hears of that by itself. */
export const sayOnline = () => invoke<void>('auralis_online');

/** The library's own tracks for these refs, those it has. */
export const libraryTracks = (keys: string[]) => invoke<Track[]>('auralis_queue_tracks', { keys });
