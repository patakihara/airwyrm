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

/** All there is to show, whole each time. The position is that of the moment. */
export interface Snapshot {
    active: QueueType;
    currents: Record<QueueType, Row | null>;
    /** Goes up with each item begun. An entry's id may change while it plays. */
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
    | { type: 'playList'; songs: Song[]; from: number }
    | { type: 'playNow'; song: Song }
    | { type: 'playNext' | 'addToQueue'; songs: Song[] }
    | { type: 'next' | 'back' | 'clear' | 'play' | 'pause' }
    | { type: 'jump'; id: string; again?: number }
    | { type: 'remove'; ids: string[] }
    | { type: 'move'; id: string; before: string | null }
    | { type: 'shuffle' | 'stopAfterThis'; on: boolean }
    | { type: 'repeat'; mode: Repeat }
    | { type: 'switch'; queue: QueueType }
    | { type: 'seek'; to: number };

let last: Promise<void> = Promise.resolve();

/** Passes a tap on, each after the one before it has arrived. Settles once this one has. */
export const tap = (what: Tap): Promise<void> => inTurn(what.type, () => invoke('auralis_queue', { tap: what }));

/** Has the player let go of the engine until the next tap. */
export const setAside = (): Promise<void> => inTurn('aside', () => invoke('auralis_queue_aside'));

function inTurn(name: string, ask: () => Promise<void>): Promise<void> {
    last = last.then(ask).catch((e) => console.error(`[Auralis] The queue did not take "${name}":`, e));
    return last;
}

/** How loudness is evened out. */
export const setLoudness = (loudness: { album: boolean; preamp: number; preventClipping: boolean }) =>
    invoke<void>('auralis_queue_loudness', { loudness });

/** What there is to show now; null without a session. */
export const readSnapshot = () => invoke<Snapshot | null>('auralis_queue_now');

export const onSnapshot = (show: (snapshot: Snapshot | null) => void) =>
    listen<Snapshot | null>('auralis-queue', ({ payload }) => show(payload));

/** The library's own tracks for these refs, those it has. */
export const libraryTracks = (keys: string[]) => invoke<Track[]>('auralis_queue_tracks', { keys });
