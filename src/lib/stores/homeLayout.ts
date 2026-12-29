import { derived, get, writable } from 'svelte/store';

/** What the person changed: v1 kept the whole list, whether or not it was ever touched. */
const STORAGE_KEY = 'audion_home_layout_v2';
const OLD_KEY = 'audion_home_layout_v1';

export interface HomeSection {
    id: string;
    visible: boolean;
}

/** The order until the server's is known, which also says where a section goes that a list lacks. */
const DEFAULT = [
    'stats', 'pinned', 'quickplay', 'continue', 'recent', 'quickPicks', 'features1', 'because', 'topTracks', 'newAlbums',
    'features2', 'topAlbums', 'upNext', 'mixes', 'added', 'features3', 'audiobooks', 'podcasts', 'moreBooks', 'morePodcasts', 'lucky', 'charts',
];
/** v1's order, its sections in the order they always had. */
const OLD_DEFAULT = [
    'stats', 'pinned', 'quickplay', 'recent', 'continue', 'upNext', 'quickPicks', 'because', 'added', 'audiobooks',
    'podcasts', 'moreBooks', 'morePodcasts', 'lucky', 'topTracks', 'topAlbums', 'charts',
];
const shownAtFirst = (id: string) => id !== 'stats';

interface Saved {
    /** The person's own order; null while they have not set one. */
    order: string[] | null;
    /** The sections they showed or hid. */
    visible: Record<string, boolean>;
    /** The server's order as last read, so that Home does not move while it is asked again. */
    rows: string[];
}

/** `list` with the sections it lacks, each after the one before it in `whole`. */
function complete(list: string[], whole: string[]): string[] {
    const all = list.filter((id, i) => DEFAULT.includes(id) && list.indexOf(id) === i);
    whole.forEach((id, i) => {
        if (!all.includes(id)) all.splice(all.indexOf(whole[i - 1]) + 1, 0, id);
    });
    return all;
}

const same = (a: string[], b: string[]) => a.length === b.length && a.every((id, i) => id === b[i]);

function fromOld(old: HomeSection[]): Saved {
    const order = old.map(({ id }) => id);
    const visible = Object.fromEntries(old.filter((s) => s.visible !== shownAtFirst(s.id)).map((s) => [s.id, s.visible]));
    return { order: same(order, OLD_DEFAULT.filter((id) => order.includes(id))) ? null : order, visible, rows: [] };
}

function load(): Saved {
    const none: Saved = { order: null, visible: {}, rows: [] };
    if (typeof window === 'undefined') return none;
    try {
        const saved = localStorage.getItem(STORAGE_KEY);
        if (saved) return { ...none, ...JSON.parse(saved) };
        const old = localStorage.getItem(OLD_KEY);
        return old ? fromOld(JSON.parse(old)) : none;
    } catch (e) {
        console.error('[homeLayout] failed to load:', e);
        return none;
    }
}

const saved = writable<Saved>(load());
saved.subscribe((v) => {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(v));
        localStorage.removeItem(OLD_KEY);
    } catch (e) {
        console.error('[homeLayout] failed to save:', e);
    }
});

const sections = derived(saved, ({ order, visible, rows }): HomeSection[] => {
    const standard = complete(rows, DEFAULT);
    return (order ? complete(order, standard) : standard).map((id) => ({ id, visible: visible[id] ?? shownAtFirst(id) }));
});

/** Home's sections as they are drawn. Setting them keeps the person's order only if they changed it. */
export const homeLayout = {
    subscribe: sections.subscribe,
    set(next: HomeSection[]) {
        const now = get(sections);
        const ids = next.map(({ id }) => id);
        const visible = Object.fromEntries(
            next.filter((s) => now.find(({ id }) => id === s.id)?.visible !== s.visible).map((s) => [s.id, s.visible]),
        );
        saved.update((s) => ({
            ...s, order: same(ids, now.map(({ id }) => id)) ? s.order : ids, visible: { ...s.visible, ...visible },
        }));
    },
};

/** Takes the server's order of Home's sections, for whoever has not set their own. */
export function setHomeRows(rows: string[]) {
    if (!same(rows, get(saved).rows)) saved.update((s) => ({ ...s, rows }));
}

export function toggleSection(id: string) {
    homeLayout.set(get(sections).map((s) => (s.id === id ? { ...s, visible: !s.visible } : s)));
}
