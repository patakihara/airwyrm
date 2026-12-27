import { derived, get } from 'svelte/store';
import { ownsControls, queueOwned } from '$lib/auralis/owner';
import { playItem, skipsByTime } from '$lib/auralis/play';
import { activeBackend, currentTrack, isPlaying, togglePlay, nextTrack, previousTrack, currentTime, duration, shuffle, repeat, toggleShuffle, cycleRepeat, playTrackById, playbackSpeed } from '$lib/stores/player';
import { nativeAudioStop } from '$lib/services/native-audio';
import { catchUpReckoning } from '$lib/stores/player/reckoning';
import { html5Stop } from '$lib/services/html5-audio';
import { resolveTrackCover } from '$lib/stores/library';
import { formatDuration } from '$lib/api/tauri';
import { isAndroid, isTauri } from '$lib/api/tauri';
import { currentTrackLiked, toggleCurrentTrackLike } from '$lib/stores/liked';

interface AndroidInterface {
    /** What the next notification goes by: whether Next and Back skip by time, and how fast it plays. */
    setPlayback(skipsByTime: boolean, speed: number): void;
    startNotification(
        title: string,
        artist: string,
        album: string,
        isPlaying: boolean,
        isLoved: boolean,
        artUrl: string | null,
        currentTime: string,
        duration: string,
        isShuffled: boolean,
        repeatMode: string
    ): void;
    updateNotification(
        title: string,
        artist: string,
        album: string,
        isPlaying: boolean,
        isLoved: boolean,
        artUrl: string | null,
        currentTime: string,
        duration: string,
        isShuffled: boolean,
        repeatMode: string
    ): void;
    stopNotification(): void;
}


declare global {
    interface Window {
        AndroidMediaNotification?: AndroidInterface;
        __audionMediaAction?: (action: 'playPause' | 'play' | 'pause' | 'next' | 'previous' | 'love' | 'stop' | 'toggleShuffle' | 'cycleRepeat') => void;
        // called from MediaSessionCompat.onPlayFromMediaId when a track is
        // tapped in android auto's browse/search UI => mediaId is one of our
        // own "track:<id>" node ids from the android_auto rust interpreter
        __audionPlayTrackId?: (mediaId: string) => void;
        /** Plays the book or episode a car named, which Auralis's queue does not take. */
        __auralisPlayFromCar?: (id: string) => void;
    }
}


let notificationInitialized = false;
let lastArtUrl: string | null = null;
let lastArtBase64: string | null = null;
let told: { pos: number; dur: number; playing: boolean; speed: number; at: number } | null = null;

/** Whether Android, which counts on from what it was last told, still shows the right place. */
function countsOn(pos: number, dur: number): boolean {
    // Auralis's queue has it show the place then, and it does not hear the page.
    if (ownsControls()) {
        told = null;
        return true;
    }
    const now = { pos: pos || 0, dur: Math.floor(dur || 0), playing: get(isPlaying), speed: get(playbackSpeed), at: performance.now() };
    if (told && told.dur === now.dur && told.playing === now.playing && told.speed === now.speed) {
        const shown = told.pos + (told.playing ? ((now.at - told.at) / 1000) * told.speed : 0);
        // it is told whole seconds
        if (Math.abs(shown - now.pos) < 1.5) return true;
    }
    told = now;
    return false;
}
let trackChangeGen = 0;
let unsubscribers: (() => void)[] = [];

export function stopAndroidNotification() {
    trackChangeGen++;
    unsubscribers.forEach(u => u());
    unsubscribers = [];
    notificationInitialized = false;
    window.AndroidMediaNotification?.stopNotification();
}

export async function initAndroidNotification() {
    if (!isAndroid() || !isTauri() || notificationInitialized) return;

    console.log('[Android Notification] Initializing service bridge...');

    // Setup action handler (called from Android)
    window.__audionMediaAction = (action) => {
        console.log('[Android Notification] Action received:', action);
        catchUpReckoning();
        switch (action) {
            case 'playPause':
                togglePlay();
                break;
            case 'play':
                if (!get(isPlaying)) togglePlay();
                break;
            case 'pause':
                if (get(isPlaying)) togglePlay();
                break;
            case 'next':
                nextTrack();
                break;
            case 'previous':
                previousTrack();
                break;
            case 'love':
                toggleCurrentTrackLike();
                break;
            case 'stop':
                html5Stop();
                nativeAudioStop().catch(() => { });
                activeBackend.set('none');
                isPlaying.set(false);
                break;
            case 'toggleShuffle':
                toggleShuffle();
                break;
            case 'cycleRepeat':
                cycleRepeat();
                break;
        }
    };

    window.__audionPlayTrackId = (mediaId) => {
        const match = mediaId.match(/^track:(\d+)$/);
        if (!match) {
            console.warn('[Android Notification] Unrecognized media id:', mediaId);
            return;
        }
        playTrackById(parseInt(match[1], 10));
    };

    window.__auralisPlayFromCar = (id) => {
        // An episode may come with its show, `<ref> of <ref>`, which only Auralis's queue has a use for.
        void playItem(id.split(' of ')[0]).catch((e) => console.error('[Auralis] What the car chose did not play:', e));
    };

    unsubscribers.push(derived([skipsByTime, playbackSpeed, queueOwned], (now) => now).subscribe(([byTime, speed]) => {
        window.AndroidMediaNotification?.setPlayback(byTime, speed);
        if (notificationInitialized) pushSessionUpdate();
    }));

    // Subscribe to player state changes
    unsubscribers.push(currentTrack.subscribe(async (track) => {
        const gen = ++trackChangeGen;
        if (!track) {
            lastArtUrl = null;
            lastArtBase64 = null;
            told = null;
            // Not for the instant without one when the queue goes over to another owner.
            await new Promise((done) => setTimeout(done));
            // At the start there may be one of something that played without the page, which is not the page's to stop.
            if (gen === trackChangeGen && gen > 1) window.AndroidMediaNotification?.stopNotification();
            return;
        }

        const artUrl = resolveTrackCover(track);

        console.log('[Android Notification][Art] track changed:', {
            title: track.title,
            track_cover_path: track.track_cover_path ?? null,
            track_cover_len: track.track_cover ? track.track_cover.length : null,
            cover_url: track.cover_url ?? null,
            resolvedArtUrl: artUrl,
        });

        let artData: string | null = null;
        // Optimize art loading: if URL changed, resolve it to base64 or pass through if http
        if (artUrl !== lastArtUrl) {
            if (artUrl) {
                const isRealHttpUrl = artUrl.startsWith('http') && !artUrl.includes('asset.localhost');

                if (isRealHttpUrl) {
                    artData = artUrl;
                } else {
                    // Local asset/file URL - fetch and convert to base64
                    try {
                        const response = await fetch(artUrl);
                        if (!response.ok) throw new Error(`HTTP ${response.status}`);
                        const blob = await response.blob();
                        artData = await new Promise<string | null>((resolve) => {
                            const reader = new FileReader();
                            reader.onloadend = () => resolve(reader.result as string);
                            reader.onerror = () => resolve(null);
                            reader.readAsDataURL(blob);
                        });
                    } catch (e) {
                        console.warn('[Android Notification] Failed to load art:', e);
                        artData = null;
                    }
                }
            } else {
                console.log('[Android Notification][Art] no artUrl for this track - clearing art');
            }
            if (gen !== trackChangeGen) return;
            lastArtUrl = artUrl;
            lastArtBase64 = artData;
        } else {
            artData = lastArtBase64;
        }

        if (gen !== trackChangeGen) return;

        // read only now, as playback may have begun while the cover was read
        window.AndroidMediaNotification?.startNotification(
            track.title || 'Unknown Title',
            track.artist || 'Unknown Artist',
            track.album || '',
            get(isPlaying),
            get(currentTrackLiked),
            artData,
            formatDuration(get(currentTime)),
            formatDuration(get(duration)),
            get(shuffle),
            get(repeat)
        );
    }));

    unsubscribers.push(isPlaying.subscribe(async (playing) => {
        const track = get(currentTrack);
        if (track) {
            const loved = get(currentTrackLiked);
            const pos = get(currentTime);
            const dur = get(duration);
            window.AndroidMediaNotification?.updateNotification(
                track.title || 'Unknown Title',
                track.artist || 'Unknown Artist',
                track.album || '',
                playing,
                loved,
                lastArtBase64,
                formatDuration(pos),
                formatDuration(dur),
                get(shuffle),
                get(repeat)
            );
        }
    }));

    unsubscribers.push(currentTime.subscribe((pos) => {
        const track = get(currentTrack);
        if (!track) return;

        const dur = get(duration);
        if (countsOn(pos, dur)) return;

        window.AndroidMediaNotification?.updateNotification(
            track.title || 'Unknown Title',
            track.artist || 'Unknown Artist',
            track.album || '',
            get(isPlaying),
            get(currentTrackLiked),
            lastArtBase64,
            formatDuration(pos),
            formatDuration(dur),
            get(shuffle),
            get(repeat)
        );
    }));

    unsubscribers.push(duration.subscribe((dur) => {
        const track = get(currentTrack);
        if (!track) return;

        const pos = get(currentTime);
        if (countsOn(pos, dur)) return;

        window.AndroidMediaNotification?.updateNotification(
            track.title || 'Unknown Title',
            track.artist || 'Unknown Artist',
            track.album || '',
            get(isPlaying),
            get(currentTrackLiked),
            lastArtBase64,
            formatDuration(pos),
            formatDuration(dur),
            get(shuffle),
            get(repeat)
        );
    }));

    // pushes shuffle/repeat toggles made in-app (not from android auto) to the
    // session too, so auto's shuffle/repeat icons stay in sync either direction
    unsubscribers.push(shuffle.subscribe(() => pushSessionUpdate()));
    unsubscribers.push(repeat.subscribe(() => pushSessionUpdate()));

    // pushes like/unlike made from any surface (desktop, mobile, this
    // notification itself) so the notification's heart stays in sync
    unsubscribers.push(currentTrackLiked.subscribe(() => pushSessionUpdate()));

    function pushSessionUpdate() {
        const track = get(currentTrack);
        if (!track) return;

        window.AndroidMediaNotification?.updateNotification(
            track.title || 'Unknown Title',
            track.artist || 'Unknown Artist',
            track.album || '',
            get(isPlaying),
            get(currentTrackLiked),
            lastArtBase64,
            formatDuration(get(currentTime)),
            formatDuration(get(duration)),
            get(shuffle),
            get(repeat)
        );
    }

    notificationInitialized = true;
}
