/**
 * How long an episode takes at the speed of its podcast, which is what its times show: 60 minutes at 1.5x are 40. Only what
 * is shown changes: everywhere else a time is in seconds of the sound. A book's times are of the sound too.
 */
import { derived, get, writable } from 'svelte/store';
import { formatDuration, type Track } from '$lib/api/tauri';
import { currentTrack } from '$lib/stores/player';
import { spokenSpeed } from '$lib/stores/player/speed';
import { readSpeeds, refKey, session, type MediaRef, type Speed } from './api';
import { itemOf } from './play';

const KEY = 'airwyrm_speeds';

type Rates = Record<string, number>;
const ratesOf = (speeds: Speed[]): Rates => Object.fromEntries(speeds.map(({ of, rate }) => [refKey(of), rate]));

function kept(): Rates {
    try {
        return JSON.parse(localStorage.getItem(KEY) ?? '{}');
    } catch {
        return {};
    }
}

/** The speed of each podcast and book that has one, as last heard of. */
const rates = writable<Rates>(kept());

function keep(now: Rates): void {
    rates.set(now);
    localStorage.setItem(KEY, JSON.stringify(now));
}

// That of what plays is known first here, as it may be chosen here.
spokenSpeed.subscribe((own) => {
    if (own && get(rates)[refKey(own.of)] !== own.rate) keep({ ...get(rates), ...ratesOf([own]) });
});

/** Hears of speeds chosen on other devices. Without an answer, as from an older server, those known stay. */
export async function askSpeeds(): Promise<void> {
    const all = await readSpeeds().catch(() => null);
    const own = get(spokenSpeed);
    if (all) keep(ratesOf(own ? [...all, own] : all));
}

let signedIn = false;
session.subscribe((now) => {
    if (now.signed_in && !signedIn) void askSpeeds();
    signedIn = now.signed_in;
});

/** How long `seconds` of an episode of `show` take. */
export const takes = derived(rates, (rates) => <T extends number | null>(seconds: T, show: MediaRef | null | undefined) =>
    (seconds && show ? seconds / (rates[refKey(show)] ?? 1) : seconds) as T);

/** How fast what plays goes where it is an episode, else 1. */
export const episodeRate = derived([currentTrack, spokenSpeed, rates], ([track, own, rates]) => {
    if (!track?.spoken) return 1;
    if (track.show) return rates[track.show] ?? 1;
    // One from the feed of a podcast that is not followed names none. A book's speed is kept for the book itself.
    return own && refKey(own.of) !== itemOf(track) ? own.rate : 1;
});

/** A time in what plays, as the players show it. */
export const shownTime = derived(episodeRate, (rate) => (seconds: number | null) => formatDuration(seconds && seconds / rate));

/** The length of a track in a list. */
export const shownLength = derived(rates, (rates) => ({ duration, spoken, show }: Track) =>
    formatDuration(duration && spoken && show ? duration / (rates[show] ?? 1) : duration));
