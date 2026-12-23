import { writable } from 'svelte/store';

const STORAGE_KEY = 'audion_home_layout_v1';

export interface HomeSection {
    id: string;
    visible: boolean;
}

const defaultLayout: HomeSection[] = [
    { id: 'stats', visible: false },
    { id: 'pinned', visible: true },
    { id: 'quickplay', visible: true },
    { id: 'recent', visible: true },
    { id: 'continue', visible: true },
    { id: 'upNext', visible: true },
    { id: 'quickPicks', visible: true },
    { id: 'because', visible: true },
    { id: 'added', visible: true },
    { id: 'audiobooks', visible: true },
    { id: 'podcasts', visible: true },
    { id: 'moreBooks', visible: true },
    { id: 'morePodcasts', visible: true },
    { id: 'lucky', visible: true },
    { id: 'topTracks', visible: true },
    { id: 'topAlbums', visible: true },
    { id: 'charts', visible: true }
];

function loadFromStorage(): HomeSection[] {
    if (typeof window === 'undefined') return defaultLayout;
    try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return defaultLayout;
        const parsed = JSON.parse(raw);
        // A section the stored layout lacks goes where it is by default: after the one before it there
        const merged = [...parsed];
        defaultLayout.forEach((defSec, i) => {
            if (!merged.some(s => s.id === defSec.id)) {
                const before = merged.findIndex(s => s.id === defaultLayout[i - 1]?.id);
                merged.splice(before + 1, 0, defSec);
            }
        });
        return merged;
    } catch (e) {
        console.error('[homeLayout] failed to load:', e);
        return defaultLayout;
    }
}

function saveToStorage(state: HomeSection[]) {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
    } catch (e) {
        console.error('[homeLayout] failed to save:', e);
    }
}

const initial = loadFromStorage();
export const homeLayout = writable<HomeSection[]>(initial);

homeLayout.subscribe((v) => saveToStorage(v));

export function toggleSection(id: string) {
    homeLayout.update((state) => {
        return state.map(s => s.id === id ? { ...s, visible: !s.visible } : s);
    });
}

export function reorderSection(fromIndex: number, toIndex: number) {
    homeLayout.update((state) => {
        const result = [...state];
        const [removed] = result.splice(fromIndex, 1);
        result.splice(toIndex, 0, removed);
        return result;
    });
}
