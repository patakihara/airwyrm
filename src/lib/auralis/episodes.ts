/**
 * Which of a podcast's episodes its page lists, and in what order: Audiobookshelf's own choices, but for the
 * downloaded ones, which wait for an offline mode. Each podcast remembers its own choice: the order in Auralis,
 * where the next episode follows in it too, and the filter here. The random order is Auralis's to make.
 */
import { sortEpisodes, type Episode, type EpisodeSort } from './api';

const BY_DATE = ['newest', 'oldest'] as const;
export const SORTS: readonly EpisodeSort[] = [...BY_DATE, 'random'];
export const FILTERS = ['all', 'incomplete', 'inProgress', 'complete'] as const;
type Sort = (typeof BY_DATE)[number];
export type Filter = (typeof FILTERS)[number];
/** `sort` is null for the order the episodes come in, which is the one Auralis keeps. */
export interface Choice { sort: Sort | null; filter: Filter }

const KEY = 'airwyrm_episode_lists';
const read = (): Record<string, Choice> => {
    try {
        return JSON.parse(localStorage.getItem(KEY) ?? '{}');
    } catch {
        return {};
    }
};

export function choiceOf(show: string): Choice {
    const { sort, filter } = read()[show] ?? {};
    return { sort: BY_DATE.find((s) => s === sort) ?? null, filter: FILTERS.find((f) => f === filter) ?? 'all' };
}

function keepChoice(show: string, choice: Choice): void {
    const all = read();
    if (choice.sort === null && choice.filter === 'all') delete all[show];
    else all[show] = choice;
    localStorage.setItem(KEY, JSON.stringify(all));
}

/** Has Auralis keep the order chosen. It stays here until it did, as a server without the way to does not. */
async function tellSort(show: string, sort: Sort): Promise<void> {
    try {
        await sortEpisodes(show, sort);
    } catch {
        return;
    }
    const now = choiceOf(show);
    if (now.sort === sort) keepChoice(show, { ...now, sort: null });
}

/** Keeps what the person chose for the podcast's list. */
export function choose(show: string, choice: Choice): void {
    keepChoice(show, choice);
    if (choice.sort) void tellSort(show, choice.sort);
}

/** Has Auralis put the podcast's episodes in a new random order, which its page then has to read. */
export async function shuffle(show: string): Promise<void> {
    await sortEpisodes(show, 'random');
    keepChoice(show, { ...choiceOf(show), sort: null });
}

/** Tells Auralis the orders it does not have yet. */
export function tellSorts(): void {
    for (const [show, { sort }] of Object.entries(read())) if (sort) void tellSort(show, sort);
}

/** Whether it was ever finished, as far as the server says. */
export const wasPlayed = (e: Episode) => e.played ?? e.finished;
/** How far through it is, or null when it is not under way: not begun, or finished. */
export const underWay = (e: Episode) => (!e.finished && e.progress && e.progress < 1 ? e.progress : null);

const PASSES: Record<Filter, (e: Episode) => boolean> = {
    all: () => true,
    incomplete: (e) => !wasPlayed(e),
    inProgress: (e) => underWay(e) !== null,
    complete: wasPlayed,
};

/** An episode without a date goes last, whichever way the list runs. */
const byDate = (way: 1 | -1) => (a: Episode, b: Episode) => {
    const [x, y] = [a.publishedAt, b.publishedAt];
    if (x === null || y === null) return Number(x === null) - Number(y === null);
    return (x - y) * way;
};

/** Which way the episodes come, for a server that does not say. */
export const ownSort = (episodes: Episode[]): Sort =>
    (episodes[0]?.publishedAt ?? 0) < (episodes.at(-1)?.publishedAt ?? 0) ? 'oldest' : 'newest';

const fold = (s: string) => s.normalize('NFKD').replace(/\p{M}/gu, '').replace(/[’‘]/g, "'").toLowerCase();

/** The episodes that pass the filter and whose title holds every word looked for. */
export function listed(episodes: Episode[], { sort, filter }: Choice, wanted = ''): Episode[] {
    const words = fold(wanted).split(/\s+/).filter(Boolean);
    const kept = episodes.filter((e) => PASSES[filter](e) && words.every((w) => fold(e.title).includes(w)));
    return sort === null ? kept : kept.sort(byDate(sort === 'newest' ? -1 : 1));
}
