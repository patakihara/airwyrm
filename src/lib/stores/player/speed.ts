/**
 * How fast things play. Books and podcasts share a speed that is remembered; music has its own, which starts at
 * 1x each time the app does.
 */
import { derived, get, writable } from 'svelte/store';
import { nativeAudioSetSpeed } from '$lib/services/native-audio';
import { html5SetSpeed } from '$lib/services/html5-audio';
import { isTauri } from '$lib/api/tauri';
import { currentTrack } from './stores';

export const SPEEDS = [0.8, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
const KEY = 'airwyrm_spoken_speed';

function remembered(): number {
    const speed = typeof localStorage === 'undefined' ? NaN : Number(localStorage.getItem(KEY));
    return SPEEDS.includes(speed) ? speed : 1;
}

const spoken = writable(remembered());
const music = writable(1);

/** Each kind's own. */
export const speeds = derived([spoken, music], ([spoken, music]) => ({ spoken, music }));
/** The speed of what is playing now. */
export const playbackSpeed = derived([currentTrack, spoken, music], ([track, s, m]) => (track?.spoken ? s : m));

export function setSpeed(speed: number): void {
    if (!get(currentTrack)?.spoken) return music.set(speed);
    spoken.set(speed);
    localStorage.setItem(KEY, String(speed));
}

let told = 1;
playbackSpeed.subscribe((speed) => {
    if (speed === told) return;
    told = speed;
    html5SetSpeed(speed);
    if (isTauri()) nativeAudioSetSpeed(speed).catch((e) => console.error('[Player] speed not set:', e));
});
