/**
 * Auralis's queue in Audion's screens: what the player in `src-tauri/src/auralis/queue.rs` shows is put in Audion's
 * stores, and what is asked of Audion's functions becomes a tap for it. Audion speaks of places in its queue, the
 * player of entries by their id.
 *
 * What Auralis cannot name plays from Audion's own queue, which then has the engine until a list of songs that Auralis
 * can name is played. `src-tauri/src/auralis/shell.rs` decides which of the two has it, and here `queueOwned` follows
 * that: it changes only once the engine is let go of, and what is asked for until then waits.
 */
import { _ } from 'svelte-i18n';
import { get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { isAndroid, submitLastfmNowPlaying, submitListenbrainzListen, type Track } from '$lib/api/tauri';
import { recordRecentPlayContext, recordTrackPlay } from '$lib/stores/activity';
import { loadPersistedState, savePersistedState, type PersistedState } from '$lib/stores/persist';
import {
    activeBackend, bufferedProgress, clearUpcoming, currentTime, currentTrack, cycleRepeat, dismissPlayer,
    duration, goOn, isPlaying, isStreaming, isTrackLoading, nextTrack, pause, playbackContext, playFromQueue, playTrack, playTracks,
    pluginEvents, previousTrack, queue, queueIndex, removeFromQueue, reorderQueue, repeat, resume, seek, shuffle,
    shuffledIndex, shuffledIndices, togglePlay, toggleShuffle, userQueueCount, type PlaybackContext,
} from '$lib/stores/player';
import {
    updateMediaSessionMetadata, updateMediaSessionPlaybackState, updateMediaSessionPosition, updateSmtcMetadata,
    updateSmtcPlaybackState,
} from '$lib/stores/player/media-session';
import { shuffleArray } from '$lib/stores/player/queue';
import { _scrobblePrev, adoptPlayback, broadcastState, syncPlayerQueue } from '$lib/stores/player/playback';
import { _startReckoning, _stopReckoning } from '$lib/stores/player/reckoning';
import { speeds, spokenSpeed } from '$lib/stores/player/speed';
import { isWindowHidden } from '$lib/stores/offstage';
import { isOnline } from '$lib/stores/network';
import { searchQuery } from '$lib/stores/search';
import { appSettings } from '$lib/stores/settings';
import { expireTimer, sleepTimerMode, stopAfterCurrentTrack } from '$lib/stores/sleepTimer';
import { addToast } from '$lib/stores/toast';
import { currentView } from '$lib/stores/view';
import { byline, refKey, session, setLearning, type MediaRef, type Session } from './api';
import { loadChoices } from './choices';
import { aside, bringOwnBack, dropFromAside, dropFromOwn, dropOwnAside, hold, ownAside, putInOwn, setOwnAside, toPlay, type OwnQueue } from './own';
import { asks, chapterEnd, opening, queueOwned, registerQueueOwner, snapshot as onPage, whole, type QueueOwner } from './owner';
import { coverPath, isCover, trackPath } from './paths';
import {
    handedOver, handOver, libraryTracks, onBroke, onGivesUp, onSnapshot, onTaken, ownPlays, readSnapshot, sayOnline, setAside, setElsewhere, setLoudness, setOutOfSight,
    setBoosts, setPageSpoken, setSpeeds, tap, type Handed, type Page, type Repeat, type Row, type Snapshot, type Song, type Tap,
} from './player';
import { songTrack } from './provider';

const REPEATS = { off: 'none', queue: 'all', one: 'one' } as const;
const REPEAT_OF = { none: 'off', all: 'queue', one: 'one' } satisfies Record<string, Repeat>;
const REPEAT_AFTER = { none: 'queue', all: 'one', one: 'off' } satisfies Record<string, Repeat>;

let shown: Snapshot | null = null;
/** What Audion's queue holds, place by place. Null while it is not from here. */
let rows: Row[] | null = null;
/** Which play Audion's current track is of. */
let drawn: number | null = null;
/** The player was put away, until something plays again. */
let dismissed = false;

const currentOf = (s: Snapshot): Row | null => s.currents[s.active];

// ── Entries and tracks ──────────────────────────────────────────────────────

/** The songs met so far as Audion has them, which is more than an entry says: their id, album and cover. */
const known = new Map<string, Track>();
/** The songs that the library was asked for. */
const asked = new Set<string>();

const know = (tracks: Track[]) => tracks.forEach((track) => track.external_id && known.set(track.external_id, track));

function trackOf(row: Row): Track {
    const mine = row.queue === 'music' && known.get(refKey(row.ref));
    if (mine) return mine;
    const spoken = row.queue === 'spoken';
    const by = spoken ? byline(row.sub, row.youtube) : row.sub;
    const bare = songTrack({
        ref: row.ref, title: row.title, artists: by ? [by] : [], album: null, duration: row.duration ?? 0, art: row.art,
        availability: { kind: 'streamable' },
    });
    // As `play.ts` names a file of a book or an episode, all of which this is.
    return spoken ? { ...bare, spoken, external_id: `${refKey(row.ref)}#0`, show: row.parent ? refKey(row.parent.ref) : undefined } : bare;
}

/** What plays. Of a book that is the whole book, whichever chapter it is in, once all of it is known. */
function currentTrackOf(s: Snapshot, row: Row): Track {
    const track = trackOf(row);
    if (row.queue === 'music' || (!s.whole && row.chapter === undefined)) return track;
    const { title, by, length } = s.whole ?? { title: row.sub ?? row.title, by: row.title, length: s.ends ?? track.duration };
    const artist = byline(by, row.youtube);
    return { ...track, title, artist, artists: artist ? [artist] : [], album: title, duration: length };
}

/** `track` as Auralis names it, or null when it cannot: a file of the phone's, another server's song, or a book. */
function songOf(track: Track): Song | null {
    const [, source, id] = /^(abs|jellyfin|ytmusic):([^#]+)$/.exec(track.external_id ?? '') ?? [];
    if (!id || track.spoken) return null;
    return {
        ref: { source, id }, title: track.title ?? '', sub: track.artist, duration: track.duration || null,
        art: isCover(track.cover_url) ? coverPath(track.cover_url) : null,
    };
}

function songsOf(tracks: Track[]): Song[] | null {
    const songs = tracks.map(songOf);
    if (!songs.every((song) => song !== null)) return null;
    know(tracks);
    return songs;
}

/** Has the library say what it knows of the songs shown that were not met yet. */
async function askLibrary(): Promise<void> {
    const keys = (rows ?? []).filter((row) => row.queue === 'music').map((row) => refKey(row.ref));
    const wanted = [...new Set(keys)].filter((key) => !known.has(key) && !asked.has(key));
    if (wanted.length === 0) return;
    wanted.forEach((key) => asked.add(key));
    try {
        const found = await libraryTracks(wanted);
        if (found.length === 0) return;
        know(found);
        filledIn(found);
    } catch (e) {
        wanted.forEach((key) => asked.delete(key));
        console.warn('[Auralis] The library did not say what it has of the queue:', e);
    }
}

/** Puts the library's tracks where only what the entry says stood. */
function filledIn(found: Track[]): void {
    const by = new Map(found.map((track) => [track.external_id, track]));
    if (play) play.track = by.get(play.track.external_id) ?? play.track;
    if (!rows || !shown || get(activeBackend) === 'remote') return;
    queue.update((all) => all.map((track) => by.get(track.external_id) ?? track));
    const now = by.get(get(currentTrack)?.external_id);
    if (now && drawn === shown.begun) {
        currentTrack.set(now);
        showTrack(now);
    }
}

// ── Audion's own queue ──────────────────────────────────────────────────────

/** Whether Audion's queue plays although Auralis has one, until that is given a list. */
let lent = false;
/** Whether Auralis's queue was shuffled when it was last heard of. */
let shuffled = false;
/** What Auralis's queue is to have again when it plays next. None after a handover: it takes what Audion's has then. */
let before: { shuffle: boolean; repeat: Repeat } | null = null;

interface Waiting {
    /** Whether it has something play. */
    plays: boolean;
    does: () => unknown;
    /** Something else is to play instead. */
    drop?: () => void;
    /** It is what became of the song meanwhile, which comes before what is asked for. */
    isNews?: boolean;
}
/** While the queue goes over to Audion's, what is asked for then, and only for that long. */
let waiting: Waiting[] | null = null;
/** Whether the stores show Audion's queue already, while it goes over. */
let isReady = false;
let over: Promise<void> = Promise.resolve();

/**
 * Has the queue go over to Audion's by `way`, and then does what was asked for, `first` before all. What `way` gives is
 * done last.
 */
async function goOver(way: () => Promise<void | (() => void)>, first?: Waiting): Promise<void> {
    waiting = first ? [first] : [];
    let last: (() => void) | undefined;
    const went = (async () => {
        try {
            last = (await way()) || undefined;
        } catch (e) {
            console.error('[Auralis] The queue did not go over:', e);
        }
    })();
    over = went;
    await went;
    const asked = waiting;
    waiting = null;
    isReady = false;
    for (const { does } of [...asked.filter((it) => it.isNews), ...asked.filter((it) => !it.isNews)]) does();
    last?.();
}

/** Audion's queue has the engine from here on, and the stores are its own. */
function isOwn(): void {
    shown = rows = drawn = play = null;
    lent = get(session).owns_queue;
    queueOwned.set(false);
    void showWaiting();
    savePersistedState();
}

/** Has Audion's own queue `start` what Auralis's cannot hold, once that is silent. */
function lend(start: () => unknown): Promise<void> {
    return goOver(async () => {
        before = { shuffle: shuffled, repeat: shown?.repeat ?? 'off' };
        await setAside(true);
        show(null);
        repeat.set('none');
        isOwn();
    }, { plays: true, does: start });
}

/** Has Audion's own queue play what Auralis's player gave up, as far as it is on this device. */
async function playWithout(asked: Tap): Promise<void> {
    const [songs, from] = asked.type === 'playList' ? [asked.songs, asked.from] : asked.type === 'playNow' || asked.type === 'playRadio' ? [[asked.song], 0] : [[], 0];
    const keys = songs.map((song) => refKey(song.ref));
    const found = keys.length > 0 ? await libraryTracks([...new Set(keys)]) : [];
    const here = new Map(found.filter((track) => track.local_src).map((track) => [track.external_id!, track]));
    const start = here.get(keys[from]);
    if (!start) {
        opening.set(null);
        return addToast('Can’t reach Auralis to play that', 'error');
    }
    const tracks = keys.flatMap((key) => here.get(key) ?? []);
    const at = keys.slice(0, from).filter((key) => here.has(key)).length;
    const mixed = asked.type === 'playList' && asked.shuffle === true;
    kept = null;
    await lend(() => {
        hold({
            queue: tracks, queueIndex: at, userQueueCount: 0, shuffle: mixed, shuffledIndex: 0,
            shuffledIndices: mixed ? [at, ...shuffleArray(tracks.map((_, i) => i).filter((i) => i !== at))] : [],
            repeat: 'none', playbackContext: get(playbackContext), currentTime: 0,
        });
        void syncPlayerQueue();
        return playTrack(start);
    });
}

/** Auralis's queue as Audion's own, without what Autoplay picked. */
function ownFrom(from: Handed): OwnQueue {
    const now = from.currents.music;
    const [heard, following] = from.active === 'music' ? [from.heard, from.following] : [[], []];
    // One that repeats goes round by itself: what was heard comes again after the rest.
    const coming = following.filter((row) => row.queue === 'music' && !row.autoplay && row.itemId !== now?.itemId);
    const played = [...(from.repeat === 'queue' ? [] : heard), ...(now ? [now] : [])];
    const place = new Map(from.unshuffled.map((id, i) => [id, i]));
    const at = (row: Row) => place.get(row.itemId) ?? place.size;
    const inOrder = from.shuffle ? [...coming].sort((a, b) => at(a) - at(b)) : coming;
    const all = [...played, ...inOrder];
    return {
        queue: all.map(trackOf), queueIndex: Math.max(0, played.length - 1), userQueueCount: 0, shuffle: from.shuffle,
        shuffledIndices: from.shuffle ? [...played, ...coming].map((row) => all.indexOf(row)) : [],
        shuffledIndex: from.shuffle ? Math.max(0, played.length - 1) : 0, repeat: REPEATS[from.repeat],
        playbackContext: get(playbackContext), currentTime: from.position,
    };
}

/** Audion's queue goes on with what plays, without a stop in the sound. */
async function handItOver(tells = true): Promise<void | (() => void)> {
    const handed = await handOver();
    const from = handed ?? (shown && { ...shown, unshuffled: [] });
    if (!from) {
        await setAside(true);
        return isOwn();
    }
    // The song may have changed since it was last shown.
    show(from);
    isReady = true;
    if (rows) know(get(queue));
    hold(ownFrom(from));
    const startedAt = play ? Date.now() - play.heard : 0;
    await syncPlayerQueue();
    let has = handed && (await handedOver(tells));
    if (!has) {
        await setAside(true);
        has = { sounds: false, ended: false, playing: from.playing, position: from.position };
    }
    // What was current may have been a book, which does not go over. It plays on from there the old way.
    const isMusic = from.active === 'music';
    const book = currentOf(from);
    if (!isMusic) currentTrack.set(get(queue)[0] ?? null);
    const track = get(currentTrack);
    if (!has.sounds) {
        shown = null;
        count();
        activeBackend.set('none');
    }
    before = null;
    isOwn();
    stopAfterCurrentTrack();
    adoptPlayback(has.sounds ? startedAt : 0);
    isTrackLoading.set(false);
    isPlaying.set(has.playing);
    place(isMusic ? has.position : 0);
    updateMediaSessionPlaybackState(state());
    if (!isMusic) {
        const at = has.position;
        if (!book || !from.playing) return;
        return async () => {
            const { playItem } = await import('./play');
            await goOn(() => playItem(refKey(book.ref), { at }));
        };
    }
    if (has.sounds || !has.playing || !track) return;
    const { ended, position } = has;
    // Unless something else was asked for meanwhile.
    return () => {
        if (get(currentTrack) !== track || get(activeBackend) !== 'none' || get(isTrackLoading) || !get(isPlaying)) return;
        if (!ended) void playTrack(track, false, position);
        else if (get(sleepTimerMode) === 'end_of_track') void expireTimer();
        else nextTrack();
    };
}

/** Has Auralis's queue again, for something that is asked of it next. For a book, its music stays as it is. */
function takeBack(isMusic = true): void {
    dismissPlayer();
    if (before?.shuffle) shuffle.set(true);
    const mode = before ? before.repeat : isMusic ? REPEAT_OF[get(repeat)] : 'off';
    lent = false;
    queueOwned.set(true);
    // It lost that when it was emptied.
    if (mode !== 'off') void tap({ type: 'repeat', mode });
}

/** What plays when Auralis has nothing to go on with, from when it was asked until something plays. */
let otherwise: (() => void) | null = null;
const PICKS_TAKE = 10_000;

function withoutPicks(): void {
    const start = otherwise;
    otherwise = null;
    if (start && get(queueOwned)) void lend(start);
}

/** Auralis gets a queue, or has none any more. What Audion's is at now goes on until a list is played. */
function give(on: boolean, waits: boolean): void {
    lent = on && waits;
    if (on) before = null;
    else kept = null;
    queueOwned.set(on && !lent);
    mark();
    if (!get(queueOwned)) void showWaiting();
}

/** Has the page know what waits in Auralis's queue while Audion's own has the engine. */
async function showWaiting(): Promise<void> {
    const waits = lent ? await readSnapshot().catch(() => null) : null;
    if (!get(queueOwned)) onPage.set(waits);
}

/** Whether songs played are told. Off, music goes on from Audion's queue, and nothing of it reaches the server. */
export async function setLearns(on: boolean): Promise<void> {
    await over;
    if (on || !get(queueOwned)) return setLearning(on);
    await goOver(async () => {
        const then = await handItOver(false);
        await setLearning(false);
        return then;
    });
}

// ── Which of the two has it after a start of the app ────────────────────────

const OWNER = 'auralis_queue_owner';
/** The queue Audion kept from before Auralis had one, until it is known whether that can hold it. */
let kept: PersistedState | null = null;

function mark(): void {
    if (get(session).owns_queue && !kept) localStorage.setItem(OWNER, get(queueOwned) ? 'auralis' : 'own');
}

/**
 * Has the page go on with what Audion's own queue plays already, as when a car started it. False when there is nothing,
 * or when it holds something the page does not know.
 */
async function goOnWithOwn(): Promise<boolean> {
    const own = await ownPlays().catch((e) => console.warn('[Auralis] What plays could not be asked:', e));
    if (!own) return false;
    const by = new Map([...loadPersistedState().queue, ...own.tracks].map((track) => [track.id, track]));
    const tracks = own.ids.map((id) => by.get(id));
    const track = tracks[own.index];
    if (!track || track.spoken || !tracks.every((track) => track !== undefined)) return false;
    hold({
        queue: tracks, queueIndex: own.index, userQueueCount: 0, shuffle: own.shuffle, shuffledIndices: own.shuffledIndices,
        shuffledIndex: own.shuffledIndex, repeat: own.repeat === 'off' ? 'none' : own.repeat, playbackContext: null,
        currentTime: own.position,
    });
    currentTrack.set(track);
    duration.set(track.duration ?? 0);
    activeBackend.set('native');
    isPlaying.set(own.playing);
    place(own.position);
    void syncPlayerQueue();
    adoptPlayback(own.playing ? Date.now() - own.position * 1000 : 0);
    showTrack(track);
    updateMediaSessionPlaybackState(state());
    return true;
}

/** Has the queue be whose it was when the app ended, or whose music plays already. */
async function startAsLeft(): Promise<void> {
    const goesOn = await goOnWithOwn();
    if (!get(session).owns_queue) return;
    if (goesOn) return give(true, true);
    const owner = localStorage.getItem(OWNER);
    const saved = loadPersistedState();
    if (owner !== 'own' && (owner || saved.queue.length === 0)) return give(true, false);
    await setAside(false);
    if (!owner) kept = saved;
    give(true, true);
    if (kept) giveKept(await readSnapshot());
}

/** Gives Auralis the queue Audion kept, paused where it was, once there is a session for it. */
function giveKept(snapshot: Snapshot | null): void {
    if (!kept || !snapshot) return;
    const own = kept;
    kept = null;
    const songs = songsOf(toPlay(own));
    const [now, all] = [get(currentTrack), get(queue)];
    const isTouched = get(activeBackend) !== 'none' || get(isTrackLoading)
        || (now !== null && now.id !== own.queue[own.queueIndex]?.id) || (all.length > 0 && all.length !== own.queue.length);
    if (!songs?.length || isTouched) return mark();
    lent = false;
    void tap({ type: 'takeList', songs, at: own.currentTime, shuffle: own.shuffle, repeat: REPEAT_OF[own.repeat] });
    queueOwned.set(true);
}

// ── What the player shows ───────────────────────────────────────────────────

function show(snapshot: Snapshot | null): void {
    const before = shown;
    shown = snapshot;
    count();
    draw();
    onPage.set(shown);
    announce();
    if (!snapshot) return;
    if (!snapshot.loading) opening.set(null);
    say(snapshot, before);
    void askLibrary();
    if (snapshot.playing) otherwise = null;
    else if (snapshot.notice?.kind === 'ranOut') withoutPicks();
}

/** While another device is controlled from here, the stores show that one. */
function draw(): void {
    if (get(activeBackend) === 'remote') return;
    drawQueue();
    const row = shown && currentOf(shown);
    if (!shown || !row) {
        if (get(currentTrack)) hide();
        return;
    }
    if (dismissed && !shown.playing) return;
    dismissed = false;
    whole.set(shown.whole);
    chapterEnd.set(shown.ends);
    asks.set(shown.asks);
    spokenSpeed.set(shown.speed);
    if (drawn !== shown.begun || isNewOf(shown, row)) {
        drawn = shown.begun;
        const track = currentTrackOf(shown, row);
        currentTime.set(shown.position);
        duration.set(track.duration ?? 0);
        bufferedProgress.set(isStreaming(track) ? 0 : 1);
        currentTrack.set(track);
        showTrack(track);
    }
    activeBackend.set('native');
    isTrackLoading.set(shown.loading);
    isPlaying.set(shown.playing);
    place(shown.position);
    updateMediaSessionPlaybackState(state());
    updateSmtcPlaybackState(state(), { shuffle: shown.shuffle, repeatMode: shown.repeat === 'queue' ? 'all' : shown.repeat });
    broadcastState(true);
}

/** Whether more is known of the book or episode that plays than is shown. */
function isNewOf(s: Snapshot, row: Row): boolean {
    if (row.queue === 'music') return false;
    const [now, wanted] = [get(currentTrack), currentTrackOf(s, row)];
    return now?.title !== wanted.title || now?.artist !== wanted.artist || now?.duration !== wanted.duration;
}

/** The queue is only set when something in it changed, as every list of it is drawn anew then. */
function drawQueue(): void {
    const { heard = [], following = [] } = shown ?? {};
    const now = shown && currentOf(shown);
    const all = [...heard, ...(now ? [now] : []), ...following];
    const nameOf = (row: Row) => `${row.queue} ${refKey(row.ref)} ${row.chapter ?? ''}`;
    const same = rows?.length === all.length && all.every((row, i) => nameOf(row) === nameOf(rows![i]));
    const moved = get(queueIndex) !== heard.length;
    if (!same) {
        // Audion fills in what it learns of a song on the queue's own tracks.
        if (rows) know(get(queue));
        queue.set(all.map(trackOf));
    }
    rows = all;
    queueIndex.set(heard.length);
    userQueueCount.set(0);
    if (shown) {
        const order = shown.shuffle ? all.map((_, i) => i) : [];
        if (get(shuffledIndices).length !== order.length || !same) shuffledIndices.set(order);
        shuffledIndex.set(shown.shuffle ? heard.length : 0);
        shuffled = shown.shuffle;
        shuffle.set(shuffled);
        repeat.set(REPEATS[shown.repeat]);
    }
    if (!same || moved) pluginEvents.emit('queueChange', { queue: get(queue), index: heard.length });
}

const state = () => (get(isPlaying) && !get(isTrackLoading) ? 'playing' : 'paused');

function showTrack(track: Track): void {
    updateMediaSessionMetadata(track).catch(() => {});
    updateSmtcMetadata(track).catch(() => {});
}

/** Has Audion's clock count on from `position`. */
function place(position: number): void {
    currentTime.set(position);
    if (state() === 'playing') _startReckoning(position);
    else _stopReckoning(position);
    updateMediaSessionPosition();
}

/** Shows no player. */
function hide(): void {
    drawn = null;
    isTrackLoading.set(false);
    isPlaying.set(false);
    _stopReckoning(0);
    activeBackend.set('none');
    currentTrack.set(null);
    duration.set(0);
    bufferedProgress.set(0);
    whole.set(null);
    chapterEnd.set(null);
    asks.set([]);
    updateMediaSessionPlaybackState('none');
    updateSmtcPlaybackState('paused');
    if (typeof navigator !== 'undefined' && 'mediaSession' in navigator) navigator.mediaSession.metadata = null;
    broadcastState(true);
}

function say({ notice, stopsAfterThis, playing }: Snapshot, before: Snapshot | null): void {
    if (before?.stopsAfterThis && !stopsAfterThis && !playing && get(sleepTimerMode) === 'end_of_track') void expireTimer();
    if (!notice || JSON.stringify(notice) === JSON.stringify(before?.notice)) return;
    if (notice.kind === 'skipped') addToast(`Can’t play “${notice.title}”, so it was skipped`, 'warning');
    else if (notice.kind === 'stopped') addToast('Playback stopped after multiple track errors', 'error');
    else if (notice.kind === 'noOutput') addToast(`Audio error: ${notice.message}`, 'error');
    else if (notice.kind === 'waits') addToast(`Can’t reach Auralis, so “${notice.title}” waits in the queue`);
    else if (notice.kind === 'offline') addToast('Can’t reach Auralis, and nothing that follows is on this device', 'warning');
    else if (notice.kind === 'unreached') addToast('Can’t reach Auralis to play that', 'error');
    else if (notice.kind === 'gone') addToast('Auralis no longer has that', 'error');
    else if (notice.kind === 'mixDone') addToast('Nothing left to play in that mix');
    else if (notice.kind === 'noRadio') addToast(get(_)('auralis.queue.noRadio'), 'error');
    else if (notice.kind === 'halted') {
        addToast(`Can’t play “${notice.title}”${notice.forGood ? '' : ' right now'}. Your place is kept.`, 'error');
    } else if (notice.kind === 'passed' && before) {
        addToast(get(_)('auralis.skips.passed', { values: { what: get(_)(`auralis.skips.named.${notice.what}`), seconds: notice.seconds } }));
    }
}

// ── What Audion does with each song heard ───────────────────────────────────

interface Play {
    begun: number;
    track: Track;
    /** For how many milliseconds it was heard, and since when it is again. */
    heard: number;
    since: number | null;
    announced: boolean;
}
let play: Play | null = null;
let announcedLast: Track | null = null;

/** Keeps for how long the current song is heard, and records it once it is over. */
function count(): void {
    const now = Date.now();
    if (play && play.since !== null) play.heard += now - play.since;
    const row = shown && currentOf(shown);
    if (play && (!row || play.begun !== shown!.begun)) {
        const seconds = Math.floor(play.heard / 1000);
        if (seconds > 5) {
            void recordTrackPlay(play.track.id, play.track.album_id ?? null, seconds);
            _scrobblePrev(play.track, seconds);
        }
        play = null;
    }
    if (!row) return;
    play ??= { begun: shown!.begun, track: currentTrackOf(shown!, row), heard: 0, since: null, announced: false };
    play.since = shown!.playing && !shown!.loading ? now : null;
}

/** Tells plugins and the scrobblers of a song when it first plays, so not of one that is only there after a start. */
function announce(): void {
    if (!play || play.announced || !shown?.playing) return;
    play.announced = true;
    const { track } = play;
    pluginEvents.emit('trackChange', { track, previousTrack: announcedLast });
    announcedLast = track;
    const { listenBrainzEnabled, lastFmEnabled } = get(appSettings);
    const [artist, title] = [track.artist ?? 'Unknown Artist', track.title ?? 'Unknown'];
    if (listenBrainzEnabled) {
        submitListenbrainzListen(artist, title, track.album, track.duration, true)
            .catch((e) => console.warn('[ListenBrainz] Now-playing failed:', e));
    }
    if (lastFmEnabled) {
        submitLastfmNowPlaying(artist, title, track.album, track.duration)
            .catch((e) => console.warn('[Last.fm] Now-playing failed:', e));
    }
}

// ── What is asked of Audion's functions ─────────────────────────────────────

/** Has the stores show this device again, as something is to play on it. */
function playHere(): void {
    if (get(activeBackend) === 'remote') activeBackend.set('native');
}

async function startAt(seconds: number, what: Tap): Promise<void> {
    const started = tap(what);
    await (seconds > 0 ? tap({ type: 'seek', to: seconds }) : started);
}

/** The album or playlist of the library's that `context` is about. */
function pageOf(context?: PlaybackContext): Page | null {
    if (context?.type === 'album' && context.albumId !== undefined) return { kind: 'album', id: context.albumId };
    if (context?.type === 'playlist' && context.playlistId !== undefined) return { kind: 'playlist', id: context.playlistId };
    return null;
}

/** Whether songs stand beside each other on the page because they were found, and not as a list that plays on. */
function isAmongFinds(): boolean {
    return get(searchQuery) !== '' || ['home', 'discover'].includes(get(currentView).type);
}

/** Whether `song` is what music was paused on for a book, on the same page. It goes on from there, with its queue. */
function isPaused(song: Song, context?: PlaybackContext): boolean {
    const now = shown?.active === 'spoken' && shown.currents.music;
    const same = (a: unknown, b: unknown) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
    return !!now && refKey(now.ref) === refKey(song.ref) && (!context || same(context, get(playbackContext)));
}

/** The first place in the queue of what is still to play. */
const ahead = () => (shown ? shown.heard.length + (currentOf(shown) ? 1 : 0) : 0);

/** Whether Next and Back go by seconds. */
const isBook = () => get(currentTrack)?.spoken === true;

const auralis: QueueOwner = {
    async playTrack(track, startTime) {
        if (track.spoken && track.external_id) return auralis.playItem(track.external_id.split('#')[0]);
        const songs = songsOf([track]);
        if (!songs) return lend(() => playTrack(track, false, startTime));
        playHere();
        if (startTime === 0 && isPaused(songs[0])) return tap({ type: 'switch', queue: 'music' });
        await startAt(startTime, { type: 'playNow', song: songs[0] });
    },
    playTracks(tracks, startIndex, context, startTime = 0, asked) {
        if (startIndex >= tracks.length) return;
        const first = tracks[startIndex];
        if (first.spoken && first.external_id) return void auralis.playItem(first.external_id.split('#')[0]);
        const alone = !context && asked === undefined && isAmongFinds() ? songsOf([tracks[startIndex]]) : null;
        const songs = alone ?? songsOf(tracks);
        if (!songs) return void lend(() => goOn(() => playTracks(tracks, startIndex, context, startTime, asked)));
        dropOwnAside();
        playHere();
        const again = asked === undefined && startTime === 0 && isPaused(songs[alone ? 0 : startIndex], context);
        if (again) return void tap({ type: 'switch', queue: 'music' });
        playbackContext.set(context ?? null);
        if (context) recordRecentPlayContext(context);
        if (alone) return void startAt(startTime, { type: 'playNow', song: alone[0] });
        const page = pageOf(context);
        // Audion's own queue may have been shuffled, or not any more, since. An album or a playlist has its own order.
        const on = get(shuffle);
        const mixed = asked ?? (page || on === shuffled ? undefined : on);
        void startAt(startTime, {
            type: 'playList', songs, from: startIndex, ...(page && { page }), ...(mixed !== undefined && { shuffle: mixed }),
        });
    },
    async playRadio(track) {
        const songs = songsOf([track]);
        if (!songs) return;
        if (!get(queueOwned)) takeBack();
        dropOwnAside();
        playHere();
        playbackContext.set(null);
        await tap({ type: 'playRadio', song: songs[0] });
    },
    hasRadio: (track) => songOf(track) !== null && auralis.takesItem(),
    async playFromQueue(index, startTime) {
        const row = rows?.[index];
        if (!row || !shown) return;
        const wasHeard = index < get(queueIndex);
        // The player knows what was heard by its song only.
        const { ref, title, sub, duration, art } = row;
        if (wasHeard && row.queue === 'spoken') return auralis.playItem(refKey(ref));
        playHere();
        await startAt(startTime, wasHeard
            ? { type: 'playNow', song: { ref, title, sub, duration, art } }
            : { type: 'jump', id: row.itemId, again: row.again });
    },
    togglePlay: () => (shown?.playing ? auralis.pause() : auralis.resume()),
    pause: () => tap({ type: 'pause' }),
    async resume() {
        if (get(currentTrack)) await tap({ type: 'play' });
    },
    nextTrack: () => void (isBook() ? auralis.skip(15) : tap({ type: 'next' })),
    previousTrack: () => (isBook() ? auralis.skip(-30) : tap({ type: 'back' })),
    skip: (by) => tap({ type: 'skip', by }),
    takesItem: () => get(queueOwned) || waiting !== null || lent,
    async playItem(key, { at, of, listen } = {}) {
        if (!get(queueOwned)) {
            setOwnAside();
            takeBack(false);
        }
        playHere();
        const [source, ...id] = key.split(':');
        opening.set(key);
        const ref = { source, id: id.join(':') } as MediaRef;
        if (listen) return tap({ type: 'playListen', ref, listen });
        await tap({ type: 'playItem', ref, ...(at !== undefined && { from: at }), ...(of && { of }) });
    },
    async playMix(list, start) {
        if (!get(queueOwned)) {
            setOwnAside();
            takeBack(false);
        }
        playHere();
        opening.set(list);
        await tap({ type: 'playMix', list, ...(start && { start }) });
    },
    async playSpokenRadio(ref) {
        if (!get(queueOwned)) {
            setOwnAside();
            takeBack(false);
        }
        playHere();
        const now = shown && currentOf(shown);
        // What is on plays on, and is not opened.
        if (!now || refKey(now.ref) !== refKey(ref)) opening.set(refKey(ref));
        await tap({ type: 'playSpokenRadio', ref });
    },
    async queueItem({ ref, title, sub, duration, art, chapters }, how) {
        await tap({ type: 'queueItem', item: { ref, title, sub, duration, art }, chapters, how });
    },
    async seek(position, previous = get(currentTime)) {
        if (!get(currentTrack)) return;
        const length = get(duration);
        const to = position * length;
        place(to);
        updateSmtcPlaybackState(state(), { seekDirection: to > previous ? 'forward' : to < previous ? 'backward' : undefined });
        broadcastState(true);
        pluginEvents.emit('seeked', { currentTime: to, duration: length });
        await tap({ type: 'seek', to });
    },
    dismissPlayer() {
        dismissed = true;
        void tap({ type: 'stop' });
        hide();
    },
    toggleShuffle: () => void tap({ type: 'shuffle', on: !get(shuffle) }),
    cycleRepeat: () => void tap({ type: 'repeat', mode: REPEAT_AFTER[get(repeat)] }),
    async addToQueue(tracks, context, how) {
        const songs = songsOf(tracks);
        const page = pageOf(context);
        if (!songs && shown?.active === 'spoken') addToast('Songs that are only on this device can’t follow what plays', 'warning');
        else if (!songs) await goOver(() => handItOver(), { plays: false, does: () => putInOwn(tracks, how) });
        else if (songs.length > 0) await tap({ type: how === 'next' ? 'playNext' : 'addToQueue', songs, ...(page && { page }) });
    },
    removeFromQueue(index) {
        // What was heard stays, and what plays is not taken from under the listener.
        if (rows?.[index] && index >= ahead()) void tap({ type: 'remove', ids: [rows[index].itemId] });
    },
    reorderQueue(fromIndex, toIndex) {
        const first = ahead();
        const row = rows?.[fromIndex];
        if (!rows || !row || !rows[toIndex] || fromIndex < first || fromIndex === toIndex) return;
        const others = rows.filter((other, i) => i >= first && other !== row);
        // A place among Autoplay's picks, or in what plays after this queue, is the end of it.
        const before = others.slice(Math.max(0, toIndex - first)).find((other) => other.queue === row.queue && !other.autoplay);
        void tap({ type: 'move', id: row.itemId, before: before?.itemId ?? null });
    },
    clearUpcoming: () => void tap({ type: 'clear' }),
    async bringBack(queue) {
        if (queue === 'music' && get(aside)) {
            return lend(() => {
                bringOwnBack();
                const track = get(currentTrack);
                return track && playTrack(track, false, get(currentTime));
            });
        }
        const isCurrent = !get(queueOwned) && get(onPage)?.active === queue;
        if (!get(queueOwned)) {
            setOwnAside();
            takeBack(false);
        }
        playHere();
        await tap(isCurrent ? { type: 'play' } : { type: 'switch', queue });
    },
    stopAfterThis: (on) => void tap({ type: 'stopAfterThis', on }),
    later: () => {},
    goesOn(then) {
        if (!lent || get(currentTrack)?.spoken) return false;
        takeBack();
        otherwise = then;
        void tap({ type: 'goOn' });
        setTimeout(() => otherwise === then && withoutPicks(), PICKS_TAKE);
        return true;
    },
    takesBack(tracks) {
        if (tracks.length === 0) return false;
        if (tracks[0].spoken) setOwnAside();
        else dropOwnAside();
        if (!lent || !songsOf(tracks)) return false;
        takeBack();
        return true;
    },
};

type Asked = { [name in keyof QueueOwner]?: (...given: Parameters<QueueOwner[name]>) => () => unknown };

/** The place in the queue where the track is by then that is at `index` now. */
function placeOf(index: number): () => number {
    const track = get(queue)[index];
    return () => get(queue).indexOf(track);
}

/** What is asked for while the queue goes over to Audion's, as Audion's function is asked for it once it has. */
const LATER: Asked = {
    playTrack: (track, startTime) => () => playTrack(track, false, startTime),
    playTracks: (...given) => () => goOn(() => playTracks(...given)),
    playRadio: (track) => () => (auralis.hasRadio(track) ? auralis.playRadio(track) : playTrack(track, false, 0)),
    playFromQueue(index, startTime) {
        const at = placeOf(index);
        return () => goOn(() => playFromQueue(at(), startTime));
    },
    togglePlay: () => togglePlay,
    pause: () => pause,
    resume: () => resume,
    nextTrack: () => nextTrack,
    previousTrack: () => previousTrack,
    seek: (...given) => () => seek(...given),
    skip: (seconds) => () => auralis.skip(seconds),
    playItem: (key, from) => async () => {
        const { playItem } = await import('./play');
        // Audion's own queue knows no listens, but plays from the place of one.
        const listen = from?.listen;
        await goOn(() => (listen ? playItem(refKey(listen.ref), { at: from.at }) : playItem(key, from)));
    },
    playMix: (list, start) => () => (auralis.takesItem() ? auralis.playMix(list, start) : addToast('Can’t reach Auralis to play that', 'error')),
    playSpokenRadio: (ref) => () => (auralis.takesItem() ? auralis.playSpokenRadio(ref) : addToast('Can’t reach Auralis to play that', 'error')),
    queueItem: (...given) => async () => void (await (await import('./play')).queueItem(...given)),
    dismissPlayer: () => dismissPlayer,
    toggleShuffle: () => toggleShuffle,
    cycleRepeat: () => cycleRepeat,
    addToQueue: (tracks, _, how) => () => putInOwn(tracks, how),
    removeFromQueue(index) {
        const at = placeOf(index);
        return () => at() >= 0 && removeFromQueue(at());
    },
    reorderQueue(fromIndex, toIndex) {
        const [from, to] = [placeOf(fromIndex), placeOf(toIndex)];
        return () => reorderQueue(from(), to());
    },
    clearUpcoming: () => clearUpcoming,
    // The sleep timer sees to that itself.
    stopAfterThis: () => () => {},
    later: (then) => then,
};
const PLAYS = ['playTrack', 'playTracks', 'playRadio', 'playFromQueue', 'playItem', 'playMix', 'playSpokenRadio'];

const owner = new Proxy(auralis, {
    get(_, name: keyof QueueOwner) {
        const later = LATER[name] as ((...given: unknown[]) => () => unknown) | undefined;
        return (...given: unknown[]) => {
            if (name !== 'later' && name !== 'goesOn' && name !== 'takesBack' && name !== 'takesItem' && name !== 'hasRadio') otherwise = null;
            if (!waiting || !later) return (auralis[name] as (...given: unknown[]) => unknown)(...given);
            const plays = PLAYS.includes(name);
            // Only the last that is to play does.
            if (plays) {
                waiting.filter((asked) => asked.plays).forEach((asked) => asked.drop?.());
                waiting = waiting.filter((asked) => !asked.plays);
            }
            const does = later(...given);
            return new Promise<void>((done) => waiting!.push({ plays, does: () => done(does() as void), drop: done, isNews: name === 'later' }));
        };
    },
});

/** Follows the player from now on, for as long as Auralis has the queue. Whether it has is known once this is done. */
export async function initAuralisQueue(): Promise<void> {
    registerQueueOwner(owner);
    aside.set(ownAside());
    let told = 0;
    void onSnapshot((snapshot) => {
        told++;
        if (get(queueOwned)) {
            if (!isReady) show(snapshot);
            return;
        }
        if (snapshot) shuffled = snapshot.shuffle;
        if (lent) onPage.set(snapshot);
        giveKept(snapshot);
    });
    queueOwned.subscribe(async (on) => {
        // Signed out, as its last word may come after this.
        if (!on && shown) show(null);
        shown = rows = drawn = play = null;
        dismissed = false;
        mark();
        if (!on) return;
        // A timer from before a start of the app.
        if (get(sleepTimerMode) === 'end_of_track') auralis.stopAfterThis(true);
        const before = told;
        try {
            const snapshot = await readSnapshot();
            // One that was sent meanwhile is newer.
            if (get(queueOwned) && told === before) show(snapshot);
        } catch (e) {
            console.error('[Auralis] The queue could not be read:', e);
        }
    });
    void onTaken(() => {
        if (!lent) return;
        dropOwnAside();
        takeBack();
    });
    void onBroke(() => {
        if (get(queueOwned) && !waiting) void goOver(() => handItOver());
    });
    void onGivesUp((tap) => void playWithout(tap).catch((e) => console.error('[Auralis] What was given up did not play:', e)));
    let wasOnline = true;
    if (!isAndroid()) isOnline.subscribe((on) => {
        if (on && !wasOnline) void sayOnline().catch((e) => console.warn('[Auralis] The network’s return was not passed on:', e));
        wasOnline = on;
    });
    isWindowHidden.subscribe((on) => {
        void setOutOfSight(on).catch((e) => console.warn('[Auralis] The player did not hear whether the page is seen:', e));
    });
    let away = false;
    activeBackend.subscribe((backend) => {
        const isBack = away && backend !== 'remote';
        if (away !== (backend === 'remote')) {
            away = !away;
            void setElsewhere(away).catch((e) => console.warn('[Auralis] The other device did not get the buttons:', e));
        }
        if (!isBack || !get(queueOwned)) return;
        drawn = null;
        draw();
    });
    appSettings.subscribe(({ replayGainMode, replayGainPreampDb, replayGainPreventClipping }) => {
        const loudness = { album: replayGainMode === 'album', preamp: replayGainPreampDb, preventClipping: replayGainPreventClipping };
        void setLoudness(loudness).catch((e) => console.warn('[Auralis] The loudness settings did not arrive:', e));
    });
    let boosted = '';
    appSettings.subscribe(({ boostSpoken, boostMusic }) => {
        const now = `${boostSpoken} ${boostMusic}`;
        if (now === boosted) return;
        boosted = now;
        void setBoosts({ spoken: boostSpoken / 100, music: boostMusic / 100 }).catch((e) => console.warn('[Auralis] The boosts did not arrive:', e));
    });
    // Said at the start too: the player may have what an earlier page said.
    let spoken: boolean | undefined;
    currentTrack.subscribe((track) => {
        const now = !!track?.spoken;
        if (now === spoken) return;
        spoken = now;
        void setPageSpoken(spoken).catch((e) => console.warn('[Auralis] What plays did not arrive:', e));
    });
    speeds.subscribe((now) => void setSpeeds(now).catch((e) => console.warn('[Auralis] The speeds did not arrive:', e)));
    try {
        session.set(await invoke<Session>('auralis_status'));
    } catch (e) {
        console.error('[Auralis] not available:', e);
    }
    let was = get(session);
    // The player takes from the answer whether Autoplay is on, for when Auralis can't be reached.
    if (was.owns_queue) void loadChoices();
    await startAsLeft();
    session.subscribe((now) => {
        const { signed_in, owns_queue, learns, username } = was;
        was = now;
        const isOther = !now.signed_in || (username !== null && now.username !== null && username !== now.username);
        if (now.owns_queue && (!owns_queue || isOther)) void loadChoices();
        // Music goes on when it may be told of again, until a list is played.
        if (now.owns_queue !== owns_queue) give(now.owns_queue, get(currentTrack) !== null || (signed_in && !learns));
        // Nobody gets another's songs. What only this device has stays.
        if (!signed_in || !isOther) return;
        // A book's files too, which no song of the queue is.
        const isNamed = (track: Track) => /^(abs|jellyfin|ytmusic):/.test(track.external_id ?? '');
        dropFromAside(isNamed);
        if (get(queueOwned)) return;
        dropFromOwn(isNamed, dismissPlayer);
        void syncPlayerQueue();
    });
}
