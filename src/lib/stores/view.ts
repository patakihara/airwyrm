// View store - manages current view/navigation state
import type { FoundShow } from '$lib/auralis/api';
import { HEARTS } from '$lib/hearts';
import { writable, get, derived } from 'svelte/store';
import { appSettings } from './settings';

export type ViewType =
    | 'home'
    | 'library-all'
    | 'tracks'
    | 'tracks-multiselect'
    | 'albums'
    | 'album-detail'
    | 'artists'
    | 'artist-detail'
    | 'playlists'
    | 'playlist-detail'
    | 'liked-songs'
    | 'plugins'
    | 'settings'
    | 'listenbrainz'
    | 'discover'
    | 'audiobooks'
    | 'podcasts'
    | 'mixes'
    | 'requests'
    | 'downloads'
    | 'item'
    | 'mix'
    | 'subsonic'
    | 'subsonic-album'
    | 'subsonic-artist';

/** An album the library need not hold, as Discover opens it. */
export interface OutsideAlbum {
    /** Its page on YouTube Music, or its MusicBrainz release group. */
    id: string;
    title: string;
    artist: string;
    cover_url?: string;
}

export interface ViewState {
    type: ViewType;
    id?: number;       // For local album/playlist detail views
    name?: string;     // For artist detail views
    mbid?: string;     // The artist's MusicBrainz id, when the way in knew it
    album?: OutsideAlbum;  // For Discover opened on one album
    query?: string;    // For discovery search
    subsonicId?: string;   // For subsonic album/artist detail views
    subsonicName?: string; // Display name for subsonic detail views
    itemKey?: string;      // For a book's, a podcast's or an episode's page, or a mix's
    show?: FoundShow;      // For the page of a podcast or channel the library lacks
}

export const navDirection = writable<'forward' | 'back'>('forward');
export const activeHeroKey = writable<string | null>(null);

const MAX_HISTORY = 50;
const history: ViewState[] = [];
// Internal writable to trigger updates for the derived store
const historyUpdate = writable(0);

let currentIndex = -1;
let isNavigating = false;

const LAST_VIEW_STORAGE_KEY = 'audion_last_view_cache';

const KNOWN_VIEW_TYPES: ReadonlySet<ViewType> = new Set<ViewType>([
    'home',
    'library-all',
    'tracks',
    'tracks-multiselect',
    'albums',
    'album-detail',
    'artists',
    'artist-detail',
    'playlists',
    'playlist-detail',
    ...(HEARTS ? (['liked-songs'] as const) : []),
    'plugins',
    'settings',
    'listenbrainz',
    'discover',
    'audiobooks',
    'podcasts',
    'mixes',
    'requests',
    'downloads',
    'item',
    'mix',
    'subsonic',
    'subsonic-album',
    'subsonic-artist',
]);

function isValidViewState(value: unknown): value is ViewState {
    if (!value || typeof value !== 'object') return false;
    const type = (value as { type?: unknown }).type;
    return typeof type === 'string' && KNOWN_VIEW_TYPES.has(type as ViewType);
}

/**
 * resolves the view to show on launch, synchronously, before any component mounts
 *
 * if startupPage is a fixed page use that
 * if startupPage is last-visited, read the cached last view
 * written to localStorage by the app://request-last-view handler
 * in +layout.svelte right before the app closes (see confirm_close in window.rs)
 * falls back to home if nothing usable is cached yet, or if the page is one an older version had
 */
function getInitialView(): ViewState {
    if (typeof window === 'undefined') return { type: 'home' };

    const startupPage = get(appSettings).startupPage;

    if (startupPage && startupPage !== 'last-visited' && KNOWN_VIEW_TYPES.has(startupPage)) {
        const fixed = { type: startupPage };
        if (isValidViewState(fixed)) return fixed;
    }

    if (startupPage === 'last-visited') {
        try {
            const raw = localStorage.getItem(LAST_VIEW_STORAGE_KEY);
            if (raw) {
                const parsed = JSON.parse(raw) as ViewState;
                if (isValidViewState(parsed)) return parsed;
            }
        } catch (error) {
            console.warn('[View] Failed to read cached last view:', error);
        }
    }

    return { type: 'home' };
}

export const currentView = writable<ViewState>(getInitialView());

/**
 * mirrors the given view into the synchronous localStorage cache
 * getInitialView reads on next launch
 * called from +layout.svelte's app://request-last-view handler, right before it calls
 * invoke('confirm_close') to let the app actually close
 */
export function cacheLastViewForNextLaunch(view: ViewState): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(LAST_VIEW_STORAGE_KEY, JSON.stringify(view));
    } catch (error) {
        console.warn('[View] Failed to cache last view:', error);
    }
}

export const navigationHistory = derived(historyUpdate, () => ({
    canGoBack: currentIndex > 0,
    canGoForward: currentIndex < history.length - 1
}));

// Initialize history with the same view currentView actually starts on
history.push(get(currentView));
currentIndex = 0;

function notifyHistoryUpdate() {
    historyUpdate.set(Date.now());
}

// Subscribe to update history when view changes
currentView.subscribe(view => {
    if (isNavigating) return;

    // Remove forward history if we diverge
    if (currentIndex < history.length - 1) {
        history.splice(currentIndex + 1);
    }

    // Don't push duplicate consecutive views
    const current = history[currentIndex];
    if (current &&
        current.type === view.type &&
        current.id === view.id &&
        current.name === view.name &&
        current.subsonicId === view.subsonicId &&
        current.album?.id === view.album?.id &&
        current.itemKey === view.itemKey) {
        return;
    }

    navDirection.set('forward');
    history.push(view);
    if (history.length > MAX_HISTORY) {
        history.shift();
    } else {
        currentIndex++;
    }
    notifyHistoryUpdate();
});

export function goBack(): void {
    if (currentIndex > 0) {
        navDirection.set('back');
        currentIndex--;
        isNavigating = true;
        activeHeroKey.set(null);
        currentView.set(history[currentIndex]);
        isNavigating = false;
        notifyHistoryUpdate();
    }
}

export function goForward(): void {
    if (currentIndex < history.length - 1) {
        navDirection.set('forward');
        currentIndex++;
        isNavigating = true;
        currentView.set(history[currentIndex]);
        isNavigating = false;
        notifyHistoryUpdate();
    }
}

// Navigation helpers
export function navigateTo(type: ViewType, id?: number, name?: string): void {
    currentView.set({ type, id, name });
}

export function goToHome(): void {
    currentView.set({ type: 'home' });
}

export function goToLibraryAll(): void {
    currentView.set({ type: 'library-all' });
}

/** The pages whose own header reaches the top of the phone's screen, with their back button in it. */
export const PAGES_WITH_HEADER: string[] = ['album-detail', 'artist-detail', 'playlist-detail', 'item', 'mix'];

export function goToTracks(): void {
    currentView.set({ type: 'tracks' });
}

export function goToAlbums(): void {
    currentView.set({ type: 'albums' });
}

export function goToAlbumDetail(albumId: number): void {
    currentView.set({ type: 'album-detail', id: albumId });
}

export function goToArtists(): void {
    currentView.set({ type: 'artists' });
}

export function goToArtistDetail(artistName: string, mbid?: string): void {
    currentView.set({ type: 'artist-detail', name: artistName, mbid });
}

export function goToPlaylists(): void {
    currentView.set({ type: 'playlists' });
}

export function goToPlaylistDetail(playlistId: number, name: string): void {
    currentView.set({ type: 'playlist-detail', id: playlistId, name });
}

export function goToPlugins(): void {
    currentView.set({ type: 'plugins' });
}

export function goToSettings(): void {
    currentView.set({ type: 'settings' });
}

export function goToTracksMultiSelect(playlistId: number): void {
    currentView.set({ type: 'tracks-multiselect', id: playlistId });
}

export function goToLikedSongs(): void {
    currentView.set({ type: 'liked-songs' });
}

export function goToListenBrainz(): void {
    currentView.set({ type: 'listenbrainz' });
}

export function goToDiscover(query?: string): void {
    currentView.set({ type: 'discover', query });
}

export function goToOutsideAlbum(album: OutsideAlbum): void {
    currentView.set({ type: 'discover', album });
}

export function goToAudiobooks(): void {
    currentView.set({ type: 'audiobooks' });
}

export function goToPodcasts(): void {
    currentView.set({ type: 'podcasts' });
}

export function goToMixes(): void {
    currentView.set({ type: 'mixes' });
}

export function goToMix(id: string): void {
    currentView.set({ type: 'mix', itemKey: id });
}

export function goToRequests(): void {
    currentView.set({ type: 'requests' });
}

export function goToDownloads(): void {
    currentView.set({ type: 'downloads' });
}

export function goToItem(itemKey: string): void {
    currentView.set({ type: 'item', itemKey });
}

/** Turns the page of a podcast the library lacked into its page there, in its place, so Back skips the first. */
export function becomeItem(itemKey: string): void {
    const view: ViewState = { type: 'item', itemKey };
    history[currentIndex] = view;
    currentView.set(view);
}

/** The page of a podcast or channel the library lacks. */
export function goToShow(show: FoundShow): void {
    currentView.set({ type: 'item', itemKey: JSON.stringify(show.ref.target.ids), show });
}

export function goToSubsonic(): void {
    currentView.set({ type: 'subsonic' });
}

export function goToSubsonicAlbum(id: string, name?: string): void {
    currentView.set({ type: 'subsonic-album', subsonicId: id, subsonicName: name });
}

export function goToSubsonicArtist(id: string, name?: string): void {
    currentView.set({ type: 'subsonic-artist', subsonicId: id, subsonicName: name });
}