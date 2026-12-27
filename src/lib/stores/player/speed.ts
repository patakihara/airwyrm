/**
 * How fast things play. Auralis keeps a speed for each book and show, on every device. Where it says none, as an older
 * one does, they share one that this device remembers. Music has its own, which starts at 1x each time the app does.
 */
import { derived, get, writable } from 'svelte/store';
import { nativeAudioSetSpeed } from '$lib/services/native-audio';
import { html5SetSpeed } from '$lib/services/html5-audio';
import { isTauri } from '$lib/api/tauri';
import { keepSpeed, type Speed } from '$lib/auralis/api';
import { currentTrack } from './stores';

export const SPEEDS = [0.8, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
const KEY = 'airwyrm_spoken_speed';

function remembered(): number {
    const speed = typeof localStorage === 'undefined' ? NaN : Number(localStorage.getItem(KEY));
    return SPEEDS.includes(speed) ? speed : 1;
}

/** That of the book or episode that plays, as Auralis said it. Null when it said none. */
export const spokenSpeed = writable<Speed | null>(null);
const shared = writable(remembered());
const music = writable(1);

export const speeds = derived([shared, music], ([spoken, music]) => ({ spoken, music }));

/** The speed of what is playing now. */
export const playbackSpeed = derived(
    [currentTrack, spokenSpeed, speeds], ([track, own, all]) => (track?.spoken ? (own?.rate ?? all.spoken) : all.music));

export function setSpeed(rate: number): void {
    if (!get(currentTrack)?.spoken) return music.set(rate);
    const now = get(spokenSpeed);
    if (!now) {
        shared.set(rate);
        localStorage.setItem(KEY, String(rate));
        return;
    }
    const speed = { ...now, rate };
    spokenSpeed.set(speed);
    keepSpeed(speed).catch((e) => console.error('[Player] speed not kept:', e));
}

let told = 1;
playbackSpeed.subscribe((speed) => {
    if (speed === told) return;
    told = speed;
    html5SetSpeed(speed);
    if (isTauri()) nativeAudioSetSpeed(speed).catch((e) => console.error('[Player] speed not set:', e));
});
