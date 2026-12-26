// Simple JSON state persistence for player settings
import { get } from 'svelte/store';
import {
    volume, currentTrack, queue, queueIndex, userQueueCount,
    shuffle, repeat, shuffledIndices, shuffledIndex,
    playbackContext, currentTime, isPlaying, duration, type PlaybackContext
} from './player';
import { lyricsVisible } from './lyrics';
import { updateSmtcMetadata, updateSmtcPlaybackState } from './player';
import { syncPlayerQueue } from './player/playback';
import { isWindowHidden } from './offstage';
import { catchUpReckoning } from './player/reckoning';
import type { Track } from '$lib/api/tauri';
import { ownsQueue } from '$lib/auralis/owner';

const STORAGE_KEY = 'rlist_player_state';
const SAVE_MS = 5000;
const HIDDEN_SAVE_MS = 60_000;

export interface PersistedState {
    volume: number;           // Slider value (0-1), linear
    lyricsVisible: boolean;
    queue: Track[];
    queueIndex: number;
    userQueueCount: number;
    shuffle: boolean;
    repeat: 'none' | 'one' | 'all';
    shuffledIndices: number[];
    shuffledIndex: number;
    playbackContext: PlaybackContext | null;
    currentTime: number;
    duration: number;
    lastTrack: {
        id: number;
        path: string;
        title: string | null;
        artist: string | null;
        album: string | null;
    } | null;
}

// Default state
const defaultState: PersistedState = {
    volume: 0.7,
    lyricsVisible: false,
    queue: [],
    queueIndex: 0,
    userQueueCount: 0,
    shuffle: false,
    repeat: 'none',
    shuffledIndices: [],
    shuffledIndex: 0,
    playbackContext: null,
    currentTime: 0,
    duration: 0,
    lastTrack: null
};

// Load state from localStorage
export function loadPersistedState(): PersistedState {
    if (typeof window === 'undefined') return defaultState;

    try {
        const stored = localStorage.getItem(STORAGE_KEY);
        if (stored) {
            const parsed = JSON.parse(stored);
            return { ...defaultState, ...parsed };
        }
    } catch (error) {
        console.error('[Persist] Failed to load state:', error);
    }

    return defaultState;
}

// Save current state to localStorage
export function savePersistedState(): void {
    if (typeof window === 'undefined') return;

    try {
        const track = get(currentTrack);
        const state: PersistedState = {
            volume: get(volume),
            lyricsVisible: get(lyricsVisible),
            queue: get(queue),
            queueIndex: get(queueIndex),
            userQueueCount: get(userQueueCount),
            shuffle: get(shuffle),
            repeat: get(repeat),
            shuffledIndices: get(shuffledIndices),
            shuffledIndex: get(shuffledIndex),
            playbackContext: get(playbackContext),
            currentTime: get(currentTime),
            duration: get(duration),
            lastTrack: track ? {
                id: track.id,
                path: track.path,
                title: track.title,
                artist: track.artist,
                album: track.album
            } : null
        };

        // Auralis's queue is not this device's to keep.
        const { volume: level, lyricsVisible: lyrics } = state;
        const kept = ownsQueue() ? { ...defaultState, volume: level, lyricsVisible: lyrics } : state;
        localStorage.setItem(STORAGE_KEY, JSON.stringify(kept));
    } catch (error) {
        console.error('[Persist] Failed to save state:', error);
    }
}

// Initialize stores from persisted state
//
// pendingJumpListTrackId: if the app was cold-started via a jump list click, pass the target track id here
// we still restore the queue/shuffle/context
// skip others. since the jump list track will go through the normal play track path, it wil updated there
export function initializeFromPersistedState(pendingJumpListTrackId: number | null = null): void {
    const state = loadPersistedState();

    console.log('[Persist] Restoring state:', state);

    volume.set(state.volume);
    lyricsVisible.set(state.lyricsVisible);

    // Restore queue and playback state, unless the page goes on with what plays already
    if (!ownsQueue() && !get(currentTrack) && state.queue && state.queue.length > 0) {
        queue.set(state.queue);
        queueIndex.set(state.queueIndex || 0);
        userQueueCount.set(state.userQueueCount || 0);

        // Restore shuffle state
        shuffle.set(state.shuffle);
        repeat.set(state.repeat);

        // Restore shuffle indices if shuffle is on (or even if off, for consistency)
        if (state.shuffledIndices && state.shuffledIndices.length > 0) {
            shuffledIndices.set(state.shuffledIndices);
            shuffledIndex.set(state.shuffledIndex || 0);
        }

        // player.rs may have been given the queue while it was empty still
        void syncPlayerQueue();

        // Restore context
        if (state.playbackContext) {
            playbackContext.set(state.playbackContext);
        }

        if (pendingJumpListTrackId !== null) {
            // jump list track is about to take over. don't display anything
            return;
        }

        // Restore current track based on queue and index
        // We do this to ensure the track object matches the one in queue
        // (though simple object equality might not matter, reference equality helps)
        let trackToRestore = state.lastTrack as Track | null;

        // If we have a valid queue index, use that track
        const idx = state.shuffle ?
            (state.shuffledIndices[state.shuffledIndex] ?? state.queueIndex) :
            state.queueIndex;

        // Actually, queueIndex is the canonical source of truth for "current track" in normal mode
        // In shuffle mode, shuffledIndices[shuffledIndex] -> queue index -> queue[index]
        // But player.ts updates queueIndex even in shuffle mode to match the playing track.
        // So queue[queueIndex] should be the current track.

        if (state.queue[state.queueIndex]) {
            trackToRestore = state.queue[state.queueIndex];
        }

        if (trackToRestore) {
            currentTrack.set(trackToRestore);
        }

        // Restore time
        if (state.currentTime > 0) {
            currentTime.set(state.currentTime);
        }

        // Restore duration
        if (state.duration > 0) {
            duration.set(state.duration);
        }

        // push restored metadata into SMTC so OS media controls show the
        // last playing track
        if (trackToRestore) {
            updateSmtcMetadata(trackToRestore).catch(() => { });
            updateSmtcPlaybackState('paused');
        }
    }
}

// Auto-save on changes (debounced)
let saveTimeout: ReturnType<typeof setTimeout> | null = null;

export function scheduleStateSave(): void {
    if (saveTimeout) {
        clearTimeout(saveTimeout);
    }
    saveTimeout = setTimeout(() => {
        savePersistedState();
        saveTimeout = null;
    }, 1000); // Debounce 1 second
}

// Subscribe to store changes for auto-save
export function setupAutoSave(): void {
    volume.subscribe(() => scheduleStateSave());
    lyricsVisible.subscribe(() => scheduleStateSave());
    // Trigger save on track change
    currentTrack.subscribe(() => scheduleStateSave());
    // Trigger save on shuffle/repeat toggle
    shuffle.subscribe(() => scheduleStateSave());
    repeat.subscribe(() => scheduleStateSave());
    // Trigger save on queue changes (might be frequent for big adds, but debounced)
    queue.subscribe(() => scheduleStateSave());

    // The place in the song, in case the app is closed while it plays. Out of sight, where the clock rests, it is
    // brought up to now first, and seldom, as each save writes the whole queue.
    let saved = 0;
    setInterval(() => {
        const hidden = get(isWindowHidden);
        if (!get(isPlaying) || ownsQueue() || (hidden && Date.now() - saved < HIDDEN_SAVE_MS)) return;
        saved = Date.now();
        if (hidden) catchUpReckoning();
        scheduleStateSave();
    }, SAVE_MS);
}
