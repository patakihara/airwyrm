/**
 * How the lists of the library are sorted, each list its own way, kept on this device. A random order is made of a
 * seed, so that it stays as it is until the person picks Random again, and what is new gets its place in it without
 * moving anything else.
 */
import { get, writable } from 'svelte/store';
import type { ContextMenuItem } from '$lib/stores/ui';

export const RANDOM = 'random';

export interface Sort {
    /** The choice, or null for the order the list has by itself. */
    id: string | null;
    desc?: boolean;
    /** What a random order is made of. */
    seed?: number;
}

export interface Choice {
    id: string | null;
    label: string;
    /** Picked again it turns around. */
    turns?: boolean;
    /** It starts from the largest or the newest. */
    desc?: boolean;
}

export const AS_IT_IS: Sort = { id: null };

/** What picking `choice` makes of the sort there is `now`. */
export function pick(now: Sort, { id, turns, desc = false }: Choice): Sort {
    if (id === null) return AS_IT_IS;
    if (id === RANDOM) return { id, seed: Math.floor(Math.random() * 2 ** 32) };
    return { id, desc: turns && now.id === id ? !now.desc : desc };
}

/** The menu of `choices`. */
export const sortMenu = (choices: Choice[], now: Sort, picked: (sort: Sort) => void): ContextMenuItem[] =>
    choices.map((choice) => ({
        label: choice.label,
        icon: now.id !== choice.id ? undefined : choice.id === RANDOM ? 'shuffle' : !choice.turns ? 'check' : now.desc ? 'arrow-down' : 'arrow-up',
        action: () => picked(pick(now, choice)),
    }));

/** Where `key` comes in the random order of `seed`. */
function place(seed: number, key: string): number {
    let h = seed ^ 0x811c9dc5;
    for (let i = 0; i < key.length; i++) h = Math.imul(h ^ key.charCodeAt(i), 0x01000193);
    h = Math.imul(h ^ (h >>> 16), 0x85ebca6b);
    h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
    return (h ^ (h >>> 16)) >>> 0;
}

export function shuffled<T>(list: T[], seed: number, keyOf: (one: T) => string | number): T[] {
    const placed = list.map((one) => ({ one, at: place(seed, String(keyOf(one))) }));
    return placed.sort((a, b) => a.at - b.at).map(({ one }) => one);
}

/** `list` in the order of `sort`, with how each choice compares two. */
export function inOrder<T>(list: T[], sort: Sort, keyOf: (one: T) => string | number, by: Record<string, (a: T, b: T) => number>): T[] {
    if (sort.id === RANDOM) return shuffled(list, sort.seed ?? 0, keyOf);
    const compare = sort.id === null ? undefined : by[sort.id];
    if (!compare) return [...list];
    return [...list].sort((a, b) => (sort.desc ? compare(b, a) : compare(a, b)));
}

export const byText = <T>(of: (one: T) => string | null | undefined) => (a: T, b: T) => (of(a) ?? '').localeCompare(of(b) ?? '');

const KEY = 'airwyrm_library_sorts';

function read(): Record<string, Sort> {
    try {
        const kept = JSON.parse(localStorage.getItem(KEY) ?? '{}');
        return kept && typeof kept === 'object' ? kept : {};
    } catch {
        return {};
    }
}

/** Each list's sort, by the list's name. */
export const sorts = writable<Record<string, Sort>>(read());

export function setSort(list: string, sort: Sort): void {
    sorts.update((all) => ({ ...all, [list]: sort }));
    try {
        localStorage.setItem(KEY, JSON.stringify(get(sorts)));
    } catch (e) {
        console.warn('[Library] the sort was not kept:', e);
    }
}
