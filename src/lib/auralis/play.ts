/**
 * Playing what Auralis has. An item's files become the queue: an album's songs, a book's files, or an
 * episode's one file. Where it got to is reported by `src-tauri/src/auralis.rs`, which reads the item and the
 * file's place in it from each file's address.
 */
import { derived, get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/api/tauri';
import {
    activeBackend, currentTime, currentTrack, duration, isPlaying, playTracks, registerItemHooks, seek, shuffle,
    toggleShuffle,
} from '$lib/stores/player';
import { addToast } from '$lib/stores/toast';
import { artUrl, plan, refKey, type Chapter, type Plan } from './api';

/** What `source_type` says on a track from here. */
export const AURALIS = 'auralis';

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
            artist: t.sub ?? p.meta.sub,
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

interface Playing { key: string; plan: Plan }
const playing = writable<Playing | null>(null);

/** The item playing, as its ref's key, or null while something else plays. */
export const playingKey = derived(currentTrack, (t) =>
    t?.source_type === AURALIS ? (t.external_id?.split('#')[0] ?? null) : null,
);

function offsetOf(track: Track | null): number {
    if (track?.source_type !== AURALIS || !track.path) return 0;
    return Number(new URL(track.path).searchParams.get('at') ?? 0);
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

/** Plays an item from where the person left it, or from `at` seconds in, or from its `index`th file. */
export async function playItem(key: string, from: { at?: number; index?: number } = {}): Promise<void> {
    const mine = ++asked;
    opening.set(key);
    try {
        const p = await plan(key);
        if (mine !== asked) return;
        const tracks = tracksOf(key, p);
        if (p.meta.variant === 'spoken' && get(shuffle)) toggleShuffle();
        if (from.index !== undefined) {
            playing.set({ key, plan: p });
            playTracks(tracks, from.index);
            return;
        }
        // An item finished before starts again.
        const last = p.tracks[p.tracks.length - 1];
        const length = last.offset + last.duration;
        const at = from.at ?? (p.startAt >= length - 5 ? 0 : p.startAt);
        let index = p.tracks.findIndex((t) => at < t.offset + t.duration);
        if (index < 0) index = 0;
        playing.set({ key, plan: p });
        playTracks(tracks, index, undefined, Math.max(0, at - p.tracks[index].offset));
    } catch (e) {
        if (mine === asked) addToast(String(e instanceof Error ? e.message : e), 'error');
    } finally {
        if (mine === asked) opening.set(null);
    }
}

/** Moves to `time` in the whole item playing, in another of its files if need be. */
export async function seekItem(time: number): Promise<void> {
    const key = get(playingKey);
    if (!key) return;
    const start = offsetOf(get(currentTrack));
    const length = get(duration);
    const within = time - start;
    if (within >= 0 && within < length) await seek(within / length);
    else await playItem(key, { at: Math.max(0, time) });
}

export const skip = (seconds: number) => seekItem(get(itemTime) + seconds);

/** Next and Back move by chapter inside a book. False when that does not apply. */
function stepChapter(direction: 1 | -1): boolean {
    const list = get(chapters);
    const time = get(itemTime);
    const now = chapterAt(list, time);
    if (list.length < 2 || now < 0) return false;
    let to = now + direction;
    if (direction < 0 && time - list[now].start > 3) to = now;
    if (to >= list.length) return false;
    void seekItem(list[Math.max(0, to)].start);
    return true;
}

/** Plays the book or episode `track` belongs to from where it was left, as its queue does not know. */
function restart(track: Track): boolean {
    const key = track.source_type === AURALIS && track.spoken ? track.external_id?.split('#')[0] : null;
    if (!key) return false;
    void playItem(key);
    return true;
}

/** The queue ran out on something of Auralis: what it says comes next plays, or nothing does. */
function playNextItem(): boolean {
    const key = get(playingKey);
    if (!key) return false;
    const now = get(playing);
    if (now?.key === key && now.plan.next) void playItem(refKey(now.plan.next));
    return true;
}

export function initAuralisPlayback(): void {
    registerItemHooks({ step: stepChapter, ended: playNextItem, restart });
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
            url: here ? track.path : null, position: get(currentTime), playing: here && get(isPlaying),
        }).catch(() => {});
    };
    activeBackend.subscribe(tell);
    isPlaying.subscribe(tell);
    currentTime.subscribe(() => {
        if (Date.now() - last > 1000) tell();
    });
}
