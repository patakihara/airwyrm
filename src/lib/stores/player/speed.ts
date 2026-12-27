/**
 * How fast things play. Auralis keeps a speed for each book and show, on every device; music has one of its own, which
 * starts at 1x each time the app does.
 */
import { derived, get, writable } from 'svelte/store';
import { nativeAudioSetSpeed } from '$lib/services/native-audio';
import { html5SetSpeed } from '$lib/services/html5-audio';
import { isTauri } from '$lib/api/tauri';
import { keepSpeed, type Speed } from '$lib/auralis/api';
import { currentTrack } from './stores';

export const SPEEDS = [0.8, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];

/** That of the book or episode that plays, as Auralis said it. Null when it said none. */
export const spokenSpeed = writable<Speed | null>(null);
export const musicSpeed = writable(1);

/** The speed of what is playing now. */
export const playbackSpeed = derived(
    [currentTrack, spokenSpeed, musicSpeed], ([track, spoken, music]) => (track?.spoken ? (spoken?.rate ?? 1) : music));

export function setSpeed(rate: number): void {
    if (!get(currentTrack)?.spoken) return musicSpeed.set(rate);
    const now = get(spokenSpeed);
    if (!now) return;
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
