/**
 * Playing the books and podcasts Auralis has. An item's files become the queue: a book's files, or an episode's one
 * file. Where it got to is reported by `src-tauri/src/auralis.rs`, which reads the item and the file's place in it from
 * each file's address.
 */
import { derived, get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/api/tauri';
import {
    activeBackend, askToPlay, currentTime, currentTrack, duration, goOn, isPlaying, isTrackLoading, pause, playbackSpeed, playFromQueue,
    playTracks, queue, queueIndex, registerItemHooks, seek, shuffle, toggleShuffle,
} from '$lib/stores/player';
import { spokenSpeed } from '$lib/stores/player/speed';
import { addToast } from '$lib/stores/toast';
import { artUrl, byline, followingOf, item, plan, refKey, reordered, type Card, type Chapter, type Item, type Listen, type MediaRef, type Plan } from './api';
import { putInOwn } from './own';
import { opening, ownsQueue, queueOwned, queueOwner, whole, type How } from './owner';
import { artPath, AURALIS, isQueuedEpisode, isSpokenKey, streamUrl, trackPath } from './paths';
import type { OfShow } from './player';

/** Ids above Subsonic's range, so a track never looks like one of the phone's own. */
function trackId(url: string): number {
    let h = 5381;
    for (let i = 0; i < url.length; i++) h = ((h << 5) + h + url.charCodeAt(i)) >>> 0;
    return 3_000_000_000 + (h % 999_999_999);
}

function tracksOf(key: string, p: Plan): Track[] {
    return p.tracks.map((t, i) => {
        const title = p.tracks.length > 1 ? `${p.meta.title} (${i + 1} of ${p.tracks.length})` : p.meta.title;
        return {
            id: trackId(new URL(t.url).pathname.split('/').slice(2).join('/')),
            path: t.url,
            title,
            artist: byline(t.sub ?? p.meta.sub, p.meta.youtube),
            album: p.meta.title,
            track_number: i + 1,
            duration: t.duration,
            album_id: null,
            format: null,
            bitrate: null,
            cover_url: artUrl(p.meta.art),
            source_type: AURALIS,
            spoken: true,
            external_id: `${key}#${i}`,
            show: p.meta.parent ? refKey(p.meta.parent.ref) : undefined,
        } as Track;
    });
}

interface Playing {
    key: string;
    plan: Plan;
    /** Put in a queue that something else started: only at its own end is it gone on from. */
    guest?: boolean;
}
const playing = writable<Playing | null>(null);
/** What the queue was started with: what follows it plays once the queue, and what was added to it, ran out. */
const main = writable<Playing | null>(null);

/** The item `track` is a file of. A song of the library is none: only what `playItem` queued has a file's number. */
export function itemOf(track: Track | null): string | null {
    if (track?.source_type !== AURALIS) return null;
    const [key, file] = track.external_id?.split('#') ?? [];
    return file === undefined ? null : key;
}

/** The item playing, as its ref's key, or null while something else plays. */
export const playingKey = derived(currentTrack, itemOf);

function offsetOf(track: Track | null): number {
    if (!itemOf(track) || isQueuedEpisode(track!)) return 0;
    return Number(new URL(track!.path).searchParams.get('at') ?? 0);
}

/** Where in the whole item playback is, in seconds. */
export const itemTime = derived([currentTrack, currentTime], ([track, time]) => offsetOf(track) + time);

export const chapters = derived([playing, playingKey, whole, queueOwned], ([now, key, all, isAuralis]) => {
    if (isAuralis) return all?.chapters ?? [];
    return now && now.key === key ? now.plan.chapters : [];
});

export function chapterAt(list: Chapter[], time: number): number {
    for (let i = list.length - 1; i >= 0; i--) if (time >= list[i].start - 0.5) return i;
    return -1;
}

let asked = 0;
export { opening };

/** Where in the whole item playing it starts: where the person left it, or its start when it was finished. */
function leftAt(p: Plan): number {
    const last = p.tracks[p.tracks.length - 1];
    return p.startAt >= last.offset + last.duration - 5 ? 0 : p.startAt;
}

interface From {
    at?: number;
    /** Keeps the queue around the item, which is in it. */
    inQueue?: boolean;
    /** Asked again before it plays: whether it still should. */
    still?: () => boolean;
    /** The show whose page it was tapped on. */
    of?: OfShow;
    /** Which listen of it, when it is not the latest. */
    listen?: Pick<Listen, 'id' | 'ref'>;
}

/** Goes on with an earlier listen of the book or podcast `title`, or starts a book again. The others keep their places. */
export async function playListen(title: MediaRef, listen?: Listen): Promise<void> {
    const { id, ref, position: at } = listen ?? { id: 'new', ref: title, position: 0 };
    if (queueOwner?.takesItem()) await playItem(refKey(title), { at, listen: { id, ref } });
    else await playItem(refKey(ref), { at });
}

/** Plays an item from where the person left it, or from `at` seconds in. Answers whether it did. */
export async function playItem(key: string, from: From = {}): Promise<boolean> {
    const mine = ++asked;
    const isLast = from.still ? goOn(askToPlay) : askToPlay();
    // What Audion's queue goes on with by itself stays there.
    if (!from.still && !from.inQueue && isSpokenKey(key) && queueOwner?.takesItem()) {
        await queueOwner.playItem(key, from);
        return true;
    }
    opening.set(key);
    try {
        const p = await plan(key);
        if (mine !== asked || !isLast() || from.still?.() === false) return false;
        const tracks = tracksOf(key, p);
        if (get(shuffle) && !ownsQueue()) toggleShuffle();
        const at = from.at ?? leftAt(p);
        let index = p.tracks.findIndex((t) => at < t.offset + t.duration);
        if (index < 0) index = 0;
        const start = Math.max(0, at - p.tracks[index].offset);
        playing.set({ key, plan: p });
        const held = from.inQueue ? filesOf(key).map((f) => f.index) : [];
        if (held.length === tracks.length && get(queue).length > held.length) {
            queue.update((q) => q.map((track, i) => tracks[held.indexOf(i)] ?? track));
            follow({ key, plan: p, guest: held[0] > 0 });
            void goOn(() => playFromQueue(held[index], start));
        } else {
            main.set({ key, plan: p });
            goOn(() => playTracks(tracks, index, undefined, start));
        }
        return true;
    } catch (e) {
        if (mine === asked && isLast()) addToast(String(e instanceof Error ? e.message : e), 'error');
        return false;
    } finally {
        if (mine === asked) opening.set(null);
    }
}

const queued = (key: string) => get(queue).some((track) => itemOf(track) === key);

/** What an episode's track says it is by: its podcast. */
const showOf = ({ plan: { meta } }: Playing) => byline(meta.sub, meta.youtube);

/** What is reached in the queue is gone on from when nothing else is, or when it is of the same podcast. */
function follow(now: Playing): void {
    const from = get(main);
    if (!from || !queued(from.key)) main.set(now);
    else if (showOf(from) !== null && showOf(from) === showOf(now)) main.set({ ...now, guest: from.guest });
}

/** Puts an episode in the queue, after what was put there before or in front of it. In Auralis's, a book too. */
export async function queueItem(it: Item, how: How): Promise<void> {
    if (ownsQueue()) return queueOwner.queueItem(it, how);
    const key = refKey(it.ref);
    putInOwn([{
        id: trackId(key),
        path: trackPath(key),
        title: it.title,
        artist: byline(it.sub, it.youtube),
        album: it.title,
        track_number: 1,
        duration: it.duration,
        album_id: null,
        format: null,
        bitrate: null,
        cover_url: artPath(it.art),
        source_type: AURALIS,
        spoken: true,
        external_id: `${key}#0`,
        show: it.episode && refKey(it.episode.show),
    } as Track], how);
}

/** A queued episode's turn: it plays from where the person left it. */
async function reached(track: Track): Promise<{ url: string; at: number }> {
    const key = itemOf(track)!;
    const p = await plan(key);
    if (get(currentTrack)?.id === track.id) {
        playing.set({ key, plan: p });
        follow({ key, plan: p, guest: true });
    }
    return { url: p.tracks[0].url, at: leftAt(p) };
}

/** Where the last seek is going, until playback has had time to get there: a skip pressed meanwhile adds to it. */
let aim: { key: string; time: number; at: number } | null = null;

function here(key: string): number {
    const settling = aim?.key === key && (get(isTrackLoading) || Date.now() - aim.at < 700);
    return settling ? aim!.time : get(itemTime);
}

/** The files of the item playing, as the queue has them. */
function filesOf(key: string) {
    return get(queue).flatMap((track, index) => {
        if (itemOf(track) !== key) return [];
        const start = offsetOf(track);
        return [{ index, track, start, end: start + (track.duration ?? 0) }];
    });
}

let jumps = 0;
let staysPaused = false;

/** Moves to `time` in the whole item playing, in another of its files if need be. */
export async function seekItem(time: number): Promise<void> {
    const key = get(playingKey);
    const now = get(currentTrack);
    if (!key || !now) return;
    if (ownsQueue()) return seek(time / get(duration));
    aim = { key, time, at: Date.now() };
    const start = offsetOf(now);
    const length = get(duration);
    const within = time - start;
    if (within >= 0 && within < length && !get(isTrackLoading)) return seek(within / length);
    const file = filesOf(key).find((f) => time < f.end);
    if (!file) return void (await playItem(key, { at: Math.max(0, time), inQueue: true }));
    // A file starts by playing. One moved to while paused is paused again, however many skips it took.
    staysPaused ||= !get(isPlaying) && !get(isTrackLoading);
    const jump = ++jumps;
    await playFromQueue(file.index, Math.max(0, time - file.start));
    if (jump !== jumps) return;
    if (staysPaused && get(playingKey) === key) await pause();
    staysPaused = false;
}

/** Skips by time through the whole item, and no further than its ends. */
async function skip(seconds: number): Promise<void> {
    const key = get(playingKey);
    if (!key) return;
    if (ownsQueue()) return queueOwner.skip(seconds);
    const from = here(key);
    const end = Math.max(...filesOf(key).map((f) => f.end)) - 1;
    const to = seconds < 0 ? Math.max(0, from + seconds) : Math.max(from, Math.min(end, from + seconds));
    await seekItem(to);
}

/** Whether Next and Back skip by time now, as they do in a book or an episode, and not by song. */
export const skipsByTime = derived(currentTrack, (track) => track?.spoken === true && itemOf(track) !== null);

/** Skips 30 seconds back or 15 forward in a book or an episode, and says whether one plays. */
export function stepByTime(direction: 1 | -1): boolean {
    if (!get(skipsByTime)) return false;
    void skip(direction > 0 ? 15 : -30);
    return true;
}

/** To the next chapter, or to the start of this one and then the one before. */
export function stepChapter(direction: 1 | -1): void {
    const key = get(playingKey);
    if (!key) return;
    const list = get(chapters);
    const time = here(key);
    const now = chapterAt(list, time);
    let to = now + direction;
    if (direction < 0 && now >= 0 && time - list[now].start > 3) to = now;
    if (to < list.length) void seekItem(list[Math.max(0, to)].start);
}

/** Plays the book or episode `track` belongs to from `at` in that, or from where it was left, as its queue does not know. */
function restart(track: Track, at?: number): boolean {
    const key = track.spoken ? itemOf(track) : null;
    if (!key) return false;
    void playItem(key, { inQueue: true, at: at === undefined ? undefined : offsetOf(track) + at });
    return true;
}

// ── What follows by itself ──

/**
 * The book or episode whose end is gone on from once the queue ran out, as the queue is now; null when none is, and
 * while Auralis's queue plays, as the server says what follows in that.
 */
const leading = derived([main, queue, queueIndex, queueOwned], ([from, tracks, index, isAuralis]) => {
    if (isAuralis || !from || !tracks.some((track) => itemOf(track) === from.key)) return null;
    // One of the same podcast still ahead takes over when it is reached.
    const ahead = tracks.slice(index + 1).filter((track) => isQueuedEpisode(track) && track.artist === showOf(from)).at(-1);
    const key = itemOf(ahead ?? null) ?? from.key;
    return from.guest && itemOf(tracks.at(-1) ?? null) !== key ? null : key;
});

const looked = writable<{ after: string; cards: Card[] } | null>(null);
/** What plays by itself once the queue ran out, the next one first. The next one is what `playNextItem` plays. */
export const comingUp = derived([leading, looked], ([key, now]) => (now && now.after === key ? now.cards : []));

/** Asks Auralis what follows the item, and keeps it for the queue to show. */
async function lookAhead(key: string): Promise<Card[]> {
    let cards: Card[];
    try {
        cards = await followingOf(key);
    } catch {
        // A server without the way to say it names the next one with the plan.
        const from = get(main);
        const next = from?.key === key ? from.plan.next : undefined;
        const known = get(looked);
        if (known?.after === key) cards = known.cards;
        else cards = next ? [await item(refKey(next)).then((it) => ({ ...it, sub: byline(it.sub, it.youtube) }), () => ({ ref: next, kind: 'episode' as const, title: '', sub: null, art: null, progress: null }))] : [];
    }
    if (get(leading) === key || get(main)?.key === key) looked.set({ after: key, cards });
    return cards;
}

/** Brings what the queue shows up to date. */
export function refreshComing(): void {
    const key = get(leading);
    if (key) void lookAhead(key);
}

/** The queue ran out: what Auralis says follows a book or an episode plays. */
function playNextItem(failed: boolean): Promise<boolean> | null {
    const ended = get(currentTrack);
    const from = get(main);
    if (!from || !queued(from.key)) {
        // A queue put back from before the app closed has no plan to go on from.
        return itemOf(ended) ? Promise.resolve(false) : null;
    }
    if (from.guest && itemOf(ended) !== from.key) return null;
    if (failed) return Promise.resolve(false);
    return (async () => {
        const next = (await lookAhead(from.key))[0]?.ref;
        const still = () => !ownsQueue() && get(currentTrack)?.id === ended?.id && get(main) === from;
        return !!next && still() && playItem(refKey(next), { still });
    })();
}

export function initAuralisPlayback(): void {
    playing.subscribe((now) => {
        if (now && !ownsQueue()) spokenSpeed.set(now.plan.speed ?? null);
    });
    leading.subscribe(refreshComing);
    reordered.subscribe(refreshComing);
    registerItemHooks({ step: stepByTime, ended: playNextItem, restart, reached });
    reportWebviewPlayback();
}

/** The few files only the webview can play: `auralis.rs` learns from here what plays, as the engine tells it. */
function reportWebviewPlayback(): void {
    let last = 0;
    let told = false;
    const tell = () => {
        const track = get(currentTrack);
        const here = get(activeBackend) === 'html5' && track?.source_type === AURALIS;
        if (!here && !told) return;
        told = here;
        last = Date.now();
        void invoke('auralis_webview_plays', {
            url: here && !track.local_src ? streamUrl(track.path) : null, position: get(currentTime),
            playing: here && get(isPlaying), speed: get(playbackSpeed),
        }).catch(() => {});
    };
    activeBackend.subscribe(tell);
    isPlaying.subscribe(tell);
    currentTime.subscribe(() => {
        if (Date.now() - last > 1000) tell();
    });
}
