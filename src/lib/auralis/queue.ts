/**
 * Auralis's queue in Audion's screens: what the player in `src-tauri/src/auralis/queue.rs` shows is put in Audion's
 * stores, and what is asked of Audion's functions becomes a tap for it. Audion speaks of places in its queue, the
 * player of entries by their id.
 */
import { get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { submitLastfmNowPlaying, submitListenbrainzListen, type Track } from '$lib/api/tauri';
import { recordRecentPlayContext, recordTrackPlay } from '$lib/stores/activity';
import {
    activeBackend, bufferedProgress, currentTime, currentTrack, duration, isPlaying, isStreaming, isTrackLoading,
    playbackContext, playTrack, playTracks, pluginEvents, dismissPlayer, queue, queueIndex, repeat, shuffle, shuffledIndex,
    shuffledIndices, userQueueCount,
} from '$lib/stores/player';
import {
    updateMediaSessionMetadata, updateMediaSessionPlaybackState, updateMediaSessionPosition, updateSmtcMetadata,
    updateSmtcPlaybackState,
} from '$lib/stores/player/media-session';
import { _scrobblePrev, broadcastState } from '$lib/stores/player/playback';
import { _startReckoning, _stopReckoning } from '$lib/stores/player/reckoning';
import { appSettings } from '$lib/stores/settings';
import { expireTimer, sleepTimerMode } from '$lib/stores/sleepTimer';
import { addToast } from '$lib/stores/toast';
import { byline, refKey, session, type Session } from './api';
import { queueOwned, registerQueueOwner, type QueueOwner } from './owner';
import { coverPath, isCover } from './paths';
import {
    libraryTracks, onSnapshot, readSnapshot, setAside, setLoudness, tap, type Repeat, type Row, type Snapshot, type Song, type Tap,
} from './player';
import { songTrack } from './provider';

const REPEATS = { off: 'none', queue: 'all', one: 'one' } as const;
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
    return spoken ? { ...bare, spoken } : bare;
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

/** Something Auralis's queue cannot hold was to join it. */
async function cannotHold(): Promise<void> {
    console.warn('[Auralis] Not every track can be named for the queue');
}

/** Whether Audion's queue plays for a while, and how often that has changed. */
let lent = false;
let turn = 0;
/** Whether Auralis's queue was shuffled when it was last shown. */
let shuffled = false;

/** Has Audion's own queue play `tracks`, as Auralis's cannot hold them, once that is silent. */
async function lend(tracks: Track[], start: () => unknown): Promise<void> {
    const mine = ++turn;
    lent = true;
    show(null);
    if (tracks.some((track) => track.spoken)) shuffle.set(false);
    repeat.set('none');
    queueOwned.set(false);
    await setAside();
    // A song was asked for since, or something else that Audion's queue is to play.
    if (mine === turn) await start();
}

/** Gives Auralis the queue, or takes it away. What Audion's is at now goes on until a song is played. */
function give(on: boolean): void {
    turn++;
    lent = on && get(currentTrack) !== null;
    queueOwned.set(on && !lent);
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

// ── What the player shows ───────────────────────────────────────────────────

function show(snapshot: Snapshot | null): void {
    const before = shown;
    shown = snapshot;
    count();
    draw();
    announce();
    if (snapshot) {
        say(snapshot, before);
        void askLibrary();
    }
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
    if (drawn !== shown.begun) {
        drawn = shown.begun;
        const track = trackOf(row);
        currentTime.set(shown.position);
        duration.set(row.duration ?? track.duration ?? 0);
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
    play ??= { begun: shown!.begun, track: trackOf(row), heard: 0, since: null, announced: false };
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

/** The first place in the queue of what is still to play. */
const ahead = () => (shown ? shown.heard.length + (currentOf(shown) ? 1 : 0) : 0);

const owner: QueueOwner = {
    async playTrack(track, startTime) {
        const songs = songsOf([track]);
        if (!songs) return lend([track], () => playTrack(track, false, startTime));
        playHere();
        await startAt(startTime, { type: 'playNow', song: songs[0] });
    },
    playTracks(tracks, startIndex, context, startTime = 0) {
        const songs = songsOf(tracks);
        if (!songs) return void lend(tracks, () => playTracks(tracks, startIndex, context, startTime));
        if (startIndex >= songs.length) return;
        // A page's Shuffle button only sets the store before it plays its list.
        const on = get(shuffle);
        playHere();
        playbackContext.set(context ?? null);
        if (context) recordRecentPlayContext(context);
        if (on !== shuffled) void tap({ type: 'shuffle', on });
        void startAt(startTime, { type: 'playList', songs, from: startIndex });
    },
    async playFromQueue(index, startTime) {
        const row = rows?.[index];
        if (!row || !shown) return;
        const wasHeard = index < get(queueIndex);
        // The player knows what was heard by its song only.
        const { ref, title, sub, duration, art } = row;
        if (wasHeard && row.queue === 'spoken') return cannotHold();
        playHere();
        await startAt(startTime, wasHeard
            ? { type: 'playNow', song: { ref, title, sub, duration, art } }
            : { type: 'jump', id: row.itemId, again: row.again });
    },
    togglePlay: () => (shown?.playing ? owner.pause() : owner.resume()),
    pause: () => tap({ type: 'pause' }),
    async resume() {
        const now = shown && currentOf(shown);
        // A book or an episode still plays from Audion's queue.
        if (now?.queue === 'spoken') await (await import('./play')).playItem(refKey(now.ref));
        else if (get(currentTrack)) await tap({ type: 'play' });
    },
    nextTrack: () => void tap({ type: 'next' }),
    previousTrack: () => tap({ type: 'back' }),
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
        void tap({ type: 'pause' });
        hide();
    },
    toggleShuffle: () => void tap({ type: 'shuffle', on: !get(shuffle) }),
    cycleRepeat: () => void tap({ type: 'repeat', mode: REPEAT_AFTER[get(repeat)] }),
    addToQueue(tracks) {
        const songs = songsOf(tracks);
        if (!songs) void cannotHold();
        else if (songs.length > 0) void tap({ type: 'playNext', songs });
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
    stopAfterThis: (on) => void tap({ type: 'stopAfterThis', on }),
    takesBack(tracks) {
        if (!lent || tracks.length === 0 || !songsOf(tracks)) return false;
        dismissPlayer();
        // It is as it was left, unless a Shuffle button was just pressed.
        if (shuffled) shuffle.set(true);
        turn++;
        lent = false;
        queueOwned.set(true);
        return true;
    },
};

/** Follows the player from now on, for as long as Auralis has the queue. Whether it has is known once this is done. */
export async function initAuralisQueue(): Promise<void> {
    registerQueueOwner(owner);
    let told = 0;
    void onSnapshot((snapshot) => {
        told++;
        if (get(queueOwned)) show(snapshot);
    });
    queueOwned.subscribe(async (on) => {
        // Signed out, as its last word may come after this.
        if (!on && shown) show(null);
        shown = rows = drawn = play = null;
        dismissed = false;
        if (!on) return;
        // A timer from before a start of the app.
        if (get(sleepTimerMode) === 'end_of_track') owner.stopAfterThis(true);
        const before = told;
        try {
            const snapshot = await readSnapshot();
            // One that was sent meanwhile is newer.
            if (get(queueOwned) && told === before) show(snapshot);
        } catch (e) {
            console.error('[Auralis] The queue could not be read:', e);
        }
    });
    let away = false;
    activeBackend.subscribe((backend) => {
        const isBack = away && backend !== 'remote';
        away = backend === 'remote';
        if (!isBack || !get(queueOwned)) return;
        drawn = null;
        draw();
    });
    appSettings.subscribe(({ replayGainMode, replayGainPreampDb, replayGainPreventClipping }) => {
        const loudness = { album: replayGainMode === 'album', preamp: replayGainPreampDb, preventClipping: replayGainPreventClipping };
        void setLoudness(loudness).catch((e) => console.warn('[Auralis] The loudness settings did not arrive:', e));
    });
    try {
        session.set(await invoke<Session>('auralis_status'));
    } catch (e) {
        console.error('[Auralis] not available:', e);
    }
    let owns = false;
    session.subscribe(({ owns_queue }) => {
        if (owns_queue === owns) return;
        owns = owns_queue;
        give(owns);
    });
}
