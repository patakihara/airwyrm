/**
 * The player of Auralis's queue, as the page speaks with it: `src-tauri/src/auralis/queue.rs` decides what plays, and
 * these are its shapes. All that is asked of it goes through here.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Track } from '$lib/api/tauri';
import type { Chapter, EpisodeSort, Listen, MediaRef, Speed } from './api';

export type QueueType = 'music' | 'spoken';
export type Repeat = 'off' | 'queue' | 'one';
export type Style = 'youtube' | 'spotify' | 'auralis';
/** Where an entry waits: what plays right after, what is played from, or what is lined up behind it. */
export type List = 'user' | 'context' | 'line';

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
    /** The show an episode is of, or the album a song is on. An older server leaves it out. */
    parent?: { ref: MediaRef } | null;
    queue: QueueType;
    /** Picked by Autoplay. */
    autoplay: boolean;
    /** Only where it is still to come. */
    list?: List;
    /** The whole thing it came with, one of its queue's `groups`. */
    group?: string;
    /** It comes once the other queue, in which it was put last, has nothing left. */
    called?: boolean;
}

/** A whole thing that entries came from. */
export interface Origin {
    kind: 'album' | 'playlist' | 'book' | 'show' | 'radio';
    title: string | null;
    /** The id of a playlist or a mix. */
    list?: string;
}

/** What a queue has besides its entries. */
export interface Frame {
    /** What it plays from. */
    from: Origin | null;
    /** The show, the mix or the radio that keeps it going. */
    going: Origin | null;
    groups: { id: string; from: Origin | null }[];
    /** How many entries of each list are not among those shown. */
    more: Record<List, number>;
    /** How many wait after the item it is on, all in all. */
    waits: number;
    /** Of the queue that does not play: at what second that item is. */
    place: number | null;
}

/** What a part of a YouTube episode is, as SponsorBlock's viewers marked it. */
export type SkipKind = 'sponsor' | 'selfpromo' | 'reminder' | 'intro' | 'outro' | 'preview' | 'hook' | 'filler' | 'offtopic';

/** A part of an episode, in seconds from its start. */
export interface Skip { kind: SkipKind; start: number; end: number }

export type Notice =
    | { kind: 'skipped' | 'stopped'; title: string; inARow: number }
    | { kind: 'ranOut'; title: string }
    | { kind: 'noOutput'; message: string }
    /** Auralis can't be reached, and this song is not on this device: it waits, or with `offline` so does all that follows it. */
    | { kind: 'waits' | 'offline'; title: string }
    /** Auralis could not be asked for what is to play, or has it no more, or the mix has nothing left, or there is no radio of that. */
    | { kind: 'unreached' | 'gone' | 'mixDone' | 'noRadio' }
    /** A book or an episode that cannot play on, `forGood` when it never will here. */
    | { kind: 'halted'; title: string; forGood: boolean }
    /** Part of a YouTube episode was passed over, up to the second `to`. */
    | { kind: 'passed'; what: SkipKind; seconds: number; to: number };

/** A whole book or episode. */
export interface Whole {
    title: string;
    /** A book's author, or an episode's podcast. */
    by: string | null;
    /** In seconds. */
    length: number;
    chapters: Chapter[];
}

/** The show whose page an episode was tapped on, as that page has it. */
export interface OfShow {
    kind: 'show';
    ref: MediaRef;
    sort?: EpisodeSort;
    seed?: number;
}

/** The page of the album or playlist that songs were taken from, by the library's id of it. */
export interface Page {
    kind: 'album' | 'playlist';
    id: number;
}

/** All there is to show, whole each time. The position is that of the moment. */
export interface Snapshot {
    active: QueueType;
    style: Style;
    currents: Record<QueueType, Row | null>;
    frames: Record<QueueType, Frame>;
    /** Goes up with each item begun. */
    begun: number;
    heard: Row[];
    following: Row[];
    shuffle: boolean;
    repeat: Repeat;
    stopsAfterThis: boolean;
    playing: boolean;
    loading: boolean;
    /** In seconds from its start, and in a book from the book's. */
    position: number;
    /** What plays, when that is a book or an episode and the server has said all of it. */
    whole: Whole | null;
    /** Where the current chapter ends. */
    ends: number | null;
    /** Of the current book or episode, whether or not it is what plays. */
    speed: Speed | null;
    /** The parts of the episode that plays which a button passes over. */
    asks: Skip[];
    notice: Notice | null;
}

export type Tap =
    /** With `shuffle`, all of it plays in an order by chance, and with false in its own. Without, as it was left. */
    | { type: 'playList'; songs: Song[]; from: number; page?: Page; shuffle?: boolean }
    | { type: 'playNow'; song: Song }
    /** The song, and then songs like it without end. */
    | { type: 'playRadio'; song: Song }
    /** The episode, or what comes next of the show, and then episodes of shows like it without end. */
    | { type: 'playSpokenRadio'; ref: MediaRef }
    | { type: 'playNext' | 'addToQueue'; songs: Song[]; page?: Page }
    /** With `of` the show itself, the server picks the episode. */
    | { type: 'playItem'; ref: MediaRef; from?: number; of?: OfShow }
    /** A mix or a digest, from its title or episode `start`, or from the one whose turn it is. */
    | { type: 'playMix'; list: string; start?: MediaRef }
    | { type: 'playListen'; ref: MediaRef; listen: Pick<Listen, 'id' | 'ref'> }
    | { type: 'queueItem'; item: Song; chapters: Chapter[]; how: 'next' | 'end' }
    | { type: 'next' | 'back' | 'clear' | 'play' | 'pause' | 'stop' }
    | { type: 'jump'; id: string; again?: number }
    | { type: 'remove'; ids: string[] }
    | { type: 'move'; id: string; before: string | null }
    /** Right behind another, as the last of its list. */
    | { type: 'move'; id: string; after: string }
    | { type: 'shuffle' | 'stopAfterThis'; on: boolean }
    | { type: 'repeat'; mode: Repeat }
    | { type: 'switch'; queue: QueueType }
    | { type: 'seek'; to: number }
    | { type: 'skip'; by: number }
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

/** How fast music plays, and what is spoken where Auralis has said no speed for it. */
export const setSpeeds = (speeds: { spoken: number; music: number }) => invoke<void>('auralis_queue_speeds', speeds);

/** How many times as loud as their files books and podcasts play, and music. */
export const setBoosts = (boosts: { spoken: number; music: number }) => invoke<void>('auralis_queue_boosts', boosts);

/** Whether what plays is a book or an episode: while Audion's own queue plays, only the page knows. */
export const setPageSpoken = (spoken: boolean) => invoke<void>('auralis_page_plays', { spoken });

/** What there is to show now; null without a session. */
export const readSnapshot = () => invoke<Snapshot | null>('auralis_queue_now');

export const onSnapshot = (show: (snapshot: Snapshot | null) => void) =>
    listen<Snapshot | null>('auralis-queue', ({ payload }) => show(payload));

/** The player took the engine back by itself, as for a song tapped in a car. */
export const onTaken = (then: () => void) => listen('auralis-queue-taken', then);

/** The player broke, and let go of the engine. */
export const onBroke = (then: () => void) => listen('auralis-queue-broke', then);

/** The player cannot do this tap, as it has no session and no server to get one from. */
export const onGivesUp = (then: (tap: Tap) => void) => listen<Tap>('auralis-queue-gives-up', ({ payload }) => then(payload));

/** Whether another device is controlled from here, which is then shown outside the page too. */
export const setElsewhere = (on: boolean) => invoke<void>('auralis_elsewhere', { on });

/** Whether nobody sees this page. The player then writes its place down more seldom. */
export const setOutOfSight = (on: boolean) => invoke<void>('auralis_out_of_sight', { on });

/** The network is there again. On Android the app hears of that by itself. */
export const sayOnline = () => invoke<void>('auralis_online');

/** What Audion's own queue has the engine play or has paused, by the ids of its tracks. */
export interface OwnPlays {
    ids: number[];
    index: number;
    repeat: 'off' | 'all' | 'one';
    shuffle: boolean;
    shuffledIndices: number[];
    shuffledIndex: number;
    /** Those the library has. */
    tracks: Track[];
    position: number;
    playing: boolean;
}

/** That, or null when it has nothing, or not the engine. */
export const ownPlays = () => invoke<OwnPlays | null>('auralis_own_plays');

/** The library's own tracks for these refs, those it has. */
export const libraryTracks = (keys: string[]) => invoke<Track[]>('auralis_queue_tracks', { keys });
