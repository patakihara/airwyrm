/**
 * Playing what Auralis has. An item's files become the queue: an album's songs, a book's files, or an
 * episode's one file. Where it got to is reported by `src-tauri/src/auralis.rs`, which reads the item and the
 * file's place in it from each file's address.
 */
import { derived, get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/api/tauri';
import {
    activeBackend, addToQueue, currentTime, currentTrack, duration, isPlaying, isTrackLoading, pause, playbackSpeed, playFromQueue,
    playTracks, queue, registerItemHooks, seek, shuffle, toggleShuffle,
} from '$lib/stores/player';
import { appSettings } from '$lib/stores/settings';
import { addToast } from '$lib/stores/toast';
import { artUrl, byline, pickAfter, plan, refKey, type Chapter, type Item, type Plan } from './api';
import { artPath, AURALIS, isQueuedEpisode, streamUrl, trackPath } from './paths';

/** Ids above Subsonic's range, so a track never looks like one of the phone's own. */
function trackId(url: string): number {
    let h = 5381;
    for (let i = 0; i < url.length; i++) h = ((h << 5) + h + url.charCodeAt(i)) >>> 0;
    return 3_000_000_000 + (h % 999_999_999);
}

function tracksOf(key: string, p: Plan): Track[] {
    return p.tracks.map((t, i) => {
        const music = p.meta.variant === 'music';
        const part = p.tracks.length > 1 ? `${p.meta.title} (${i + 1} of ${p.tracks.length})` : p.meta.title;
        return {
            id: trackId(new URL(t.url).pathname.split('/').slice(2).join('/')),
            path: t.url,
            title: music ? (t.title ?? p.meta.title) : part,
            artist: byline(t.sub ?? p.meta.sub, p.meta.youtube),
            album: p.meta.title,
            track_number: i + 1,
            duration: t.duration,
            album_id: null,
            format: null,
            bitrate: null,
            cover_url: artUrl(p.meta.art),
            source_type: AURALIS,
            spoken: !music,
            external_id: `${key}#${i}`,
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
let main: Playing | null = null;

/** The item `track` is a file of. A song of the library is none: only what `playItem` queued has a file's number. */
function itemOf(track: Track | null): string | null {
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

export const chapters = derived([playing, playingKey], ([now, key]) => (now && now.key === key ? now.plan.chapters : []));

export function chapterAt(list: Chapter[], time: number): number {
    for (let i = list.length - 1; i >= 0; i--) if (time >= list[i].start - 0.5) return i;
    return -1;
}

let asked = 0;
export const opening = writable<string | null>(null);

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
}

/** Plays an item from where the person left it, or from `at` seconds in. Answers whether it did. */
export async function playItem(key: string, from: From = {}): Promise<boolean> {
    const mine = ++asked;
    opening.set(key);
    try {
        const p = await plan(key);
        if (mine !== asked || from.still?.() === false) return false;
        const tracks = tracksOf(key, p);
        if (p.meta.variant === 'spoken' && get(shuffle)) toggleShuffle();
        const at = from.at ?? leftAt(p);
        let index = p.tracks.findIndex((t) => at < t.offset + t.duration);
        if (index < 0) index = 0;
        const start = Math.max(0, at - p.tracks[index].offset);
        playing.set({ key, plan: p });
        const held = from.inQueue ? filesOf(key).map((f) => f.index) : [];
        if (held.length === tracks.length && get(queue).length > held.length) {
            queue.update((q) => q.map((track, i) => tracks[held.indexOf(i)] ?? track));
            follow({ key, plan: p, guest: held[0] > 0 });
            void playFromQueue(held[index], start);
        } else {
            main = { key, plan: p };
            playTracks(tracks, index, undefined, start);
        }
        return true;
    } catch (e) {
        if (mine === asked) addToast(String(e instanceof Error ? e.message : e), 'error');
        return false;
    } finally {
        if (mine === asked) opening.set(null);
    }
}

const queued = (key: string) => get(queue).some((track) => itemOf(track) === key);

/** What is reached in the queue is gone on from when nothing else is, or when it is of the same podcast. */
function follow(now: Playing): void {
    if (!main || !queued(main.key)) main = now;
    else if (main.plan.meta.sub !== null && main.plan.meta.sub === now.plan.meta.sub) main = { ...now, guest: main.guest };
}

/** Puts an episode in the queue, after what was put there before. */
export function queueEpisode(it: Item): void {
    const key = refKey(it.ref);
    addToQueue([{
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
    } as Track]);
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
export async function skip(seconds: number): Promise<void> {
    const key = get(playingKey);
    if (!key) return;
    const from = here(key);
    const end = Math.max(...filesOf(key).map((f) => f.end)) - 1;
    const to = seconds < 0 ? Math.max(0, from + seconds) : Math.max(from, Math.min(end, from + seconds));
    await seekItem(to);
}

/** Whether Next and Back skip by time now, as they do in a book or an episode, and not by song. */
export const skipsByTime = derived(currentTrack, (track) => track?.spoken === true && itemOf(track) !== null);

function stepByTime(direction: 1 | -1): boolean {
    if (!get(skipsByTime)) return false;
    void skip(direction > 0 ? 30 : -15);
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

/** Plays the book or episode `track` belongs to from where it was left, as its queue does not know. */
function restart(track: Track): boolean {
    const key = track.spoken ? itemOf(track) : null;
    if (!key) return false;
    void playItem(key, { inQueue: true });
    return true;
}

/** The queue ran out: what Auralis says follows a book or an episode plays, and after music if Autoplay is on. */
function playNextItem(failed: boolean): Promise<boolean> | null {
    const ended = get(currentTrack);
    if (!main || !queued(main.key)) {
        // A queue put back from before the app closed has no plan to go on from.
        return itemOf(ended) ? Promise.resolve(false) : null;
    }
    const from = main;
    if (from.guest && itemOf(ended) !== from.key) return null;
    if (failed || (from.plan.meta.variant === 'music' && !get(appSettings).autoplay)) return Promise.resolve(false);
    return (async () => {
        const next = (await pickAfter(from.key).catch(() => null)) ?? from.plan.next;
        const still = () => get(currentTrack)?.id === ended?.id && main === from;
        return !!next && still() && playItem(refKey(next), { still });
    })();
}

export function initAuralisPlayback(): void {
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
            duration: get(duration) || null, playing: here && get(isPlaying), speed: get(playbackSpeed),
        }).catch(() => {});
    };
    activeBackend.subscribe(tell);
    isPlaying.subscribe(tell);
    currentTime.subscribe(() => {
        if (Date.now() - last > 1000) tell();
    });
}
