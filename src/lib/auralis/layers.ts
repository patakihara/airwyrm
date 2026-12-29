/**
 * The queue page of Auralis's queue: what of the player's snapshot stands under which heading, what waits in the queue
 * that does not play, and what a drag asks for. `Layers.svelte` draws it.
 */
import type { Frame, List, Origin, QueueType, Row, Snapshot, Tap } from './player';

/** A string of the app's, and what goes in it. */
export interface Words {
    key: string;
    values?: Record<string, string | number>;
}

export interface Placed {
    row: Row;
    /** Its place in Audion's queue. */
    index: number;
    /** Set on the first of a whole thing, and on a single one behind that, for which it is null. */
    starts?: string | null;
}

export interface Layer {
    id: List | 'called' | 'goesOn' | 'picks';
    heading: Words | null;
    rows: Placed[];
    /** How many more it has than are known here. */
    more: number;
    /** Its rows can be moved, and others put among them. */
    moves: boolean;
}

/** What waits in the queue that does not play. */
export interface Waiting {
    queue: QueueType;
    /** What it was paused on. */
    row: Pick<Row, 'title' | 'sub' | 'chapter' | 'group' | 'art'> | null;
    /** At what second, unless that is its start. */
    at: number | null;
    /** How many wait behind that. */
    more: number;
}

const other = (queue: QueueType): QueueType => (queue === 'music' ? 'spoken' : 'music');

/** Something was put next in the queue that does not play, which goes on instead once the current item is over. */
const isCrossing = ({ following: [next], active }: Snapshot) => !!next && next.queue !== active && !next.called && !next.autoplay;

/** The rows of `s` that play after the current one, and after what is put before the other queue's paused item. */
export function layersOf(s: Snapshot): Layer[] {
    const first = s.heard.length + (s.currents[s.active] ? 1 : 0);
    const placed: Placed[] = s.following.map((row, i) => ({ row, index: first + i }));
    const crosses = isCrossing(s);
    const plays = crosses ? other(s.active) : s.active;
    const frame = s.frames[plays];
    const own = placed.filter(({ row }) => row.queue === plays && !row.autoplay);
    const picks = placed.filter(({ row }) => row.autoplay);
    const layers: Layer[] = crosses ? acrossOf(s, own, plays) : listsOf(s, own, plays);
    // What the other queue has besides stays in it, and has its own line on the page.
    const called = crosses ? [] : placed.filter(({ row }) => row.queue !== plays && row.called && !row.autoplay);
    if (called.length > 0) {
        const groups = s.frames[other(plays)].groups;
        layers.push({ id: 'called', heading: { key: `auralis.queue.after.${plays}` }, rows: marked(called, groups), more: 0, moves: false });
    }
    if (picks.length > 0) {
        const by = s.frames[picks[0].row.queue].going;
        const isRadio = by?.kind === 'radio';
        // In the two older styles a mix ends with anything else played, as a radio does.
        const going = (isRadio || by?.kind === 'playlist' || s.style === 'auralis') && by?.title;
        const heading = going
            ? { key: isRadio ? 'auralis.queue.radio' : 'auralis.queue.keepsGoing', values: { title: going } }
            : { key: 'auralis.playsByItself' };
        layers.push({ id: 'picks', heading, rows: picks, more: 0, moves: false });
    }
    return layers;
}

function listsOf(s: Snapshot, rows: Placed[], queue: QueueType): Layer[] {
    const frame = s.frames[queue];
    if (s.style === 'youtube') {
        const more = frame.more.user + frame.more.context + frame.more.line;
        return rows.length || more ? [{ id: 'user', heading: null, rows, more, moves: true }] : [];
    }
    return (['user', 'context', 'line'] as const).flatMap((list) => {
        const own = rows.filter(({ row }) => (row.list ?? 'user') === list);
        const more = frame.more[list];
        if (own.length === 0 && more === 0) return [];
        return [{ id: list, heading: headingOf(list, s, frame), rows: list === 'context' ? own : marked(own, frame.groups), more, moves: true }];
    });
}

function headingOf(list: List, s: Snapshot, { from }: Frame): Words {
    if (list === 'user') return { key: s.style === 'spotify' ? 'auralis.queue.added' : 'auralis.queue.next' };
    if (list === 'line') return { key: 'auralis.queue.linedUp' };
    return from?.title ? { key: 'auralis.queue.nextFrom', values: { title: from.title } } : { key: 'auralis.queue.nextFromSongs' };
}

/** What was put next in the queue that does not play comes first, and then all of that queue as it was left. */
function acrossOf(s: Snapshot, rows: Placed[], queue: QueueType): Layer[] {
    const { more, groups } = s.frames[queue];
    const paused = s.currents[queue];
    const at = paused ? rows.findIndex(({ row }) => row.itemId === paused.itemId) : -1;
    const [next, rest] = at < 0 ? [rows, []] : [rows.slice(0, at), rows.slice(at)];
    const left = more.user + more.context + more.line;
    const heading = s.style === 'youtube' ? null : { key: 'auralis.queue.next' };
    const layers: Layer[] = next.length ? [{ id: 'user', heading, rows: marked(next, groups), more: rest.length ? 0 : left, moves: true }] : [];
    if (rest.length) layers.push({ id: 'goesOn', heading: { key: `auralis.queue.then.${queue}` }, rows: marked(rest, groups), more: left, moves: true });
    return layers;
}

/** The first of each whole thing gets its title, so that two that follow each other can be told apart. */
function marked(rows: Placed[], groups: Frame['groups']): Placed[] {
    const titles = new Map(groups.map((group) => [group.id, group.from?.title ?? null]));
    const wholeOf = (at: Placed | undefined) => (at?.row.group && titles.get(at.row.group) ? at.row.group : null);
    return rows.map((placed, i) => {
        const [whole, before] = [wholeOf(placed), wholeOf(rows[i - 1])];
        if (whole === before) return placed;
        return { ...placed, starts: whole ? titles.get(whole)! : null };
    });
}

/** Whether Clear takes out something that is seen. After it nothing follows, and what waits in the other queue stays there. */
export const isClearable = (s: Snapshot) => s.following.length > 0 || s.frames[s.active].waits > 0;

/** How many of the queue that plays wait while the other goes on instead. */
export const leftBehind = (s: Snapshot): number => (isCrossing(s) ? s.frames[s.active].waits : 0);

/** What waits in the queue that does not play and is not among the layers. */
export function besides(waiting: Waiting | null, s: Snapshot): Waiting | null {
    if (!waiting || isCrossing(s)) return null;
    const called = s.following.filter((row) => row.called && row.queue === waiting.queue).length;
    const more = Math.max(0, waiting.more - called);
    return waiting.row || more > 0 ? { ...waiting, more } : null;
}

/** What waits in `queue`, by default the one not in use, for a button that brings it back. */
export function pausedOf(s: Snapshot, queue = other(s.active)): Waiting | null {
    const { place, waits } = s.frames[queue];
    const row = s.currents[queue];
    const at = queue === s.active ? s.position : place;
    return row || waits > 0 ? { queue, row, at: at && at >= 1 ? at : null, more: waits } : null;
}

/** What a queue is called where it can be brought back: a book by its title, an episode by its show's. */
export function resumeWords({ queue, row }: Waiting, frame: Frame): Words {
    if (queue === 'music') return { key: 'auralis.queue.resume.music' };
    if (!row) return { key: 'auralis.queue.resume.spoken' };
    return { key: 'auralis.queue.resume.named', values: { title: nameOf(row, frame) } };
}

/** The book of a chapter, or the show of an episode, where either is known. */
export function nameOf(row: Pick<Row, 'title' | 'sub' | 'chapter' | 'group'>, frame: Frame): string {
    const came = (row.group && frame.groups.find((group) => group.id === row.group)?.from) || frame.from;
    if (row.chapter !== undefined) return row.sub ?? came?.title ?? row.title;
    return came?.kind === 'show' && came.title ? came.title : row.title;
}

/** What a drag of `id` onto the upper or lower half of another row asks for. Null when it stays where it is. */
export function moveTo(layers: Layer[], id: string, target: { id: string; below: boolean }): Tap | null {
    const layer = layers.find(({ rows }) => rows.some(({ row }) => row.itemId === target.id));
    const moved = layers.flatMap(({ rows, moves }) => (moves ? rows : [])).find(({ row }) => row.itemId === id);
    if (!layer?.moves || !moved || id === target.id) return null;
    const at = layer.rows.findIndex(({ row }) => row.itemId === target.id);
    const [before, after] = target.below ? [layer.rows[at + 1], layer.rows[at]] : [layer.rows[at], layer.rows[at - 1]];
    if (before?.row.itemId === id || after?.row.itemId === id) return null;
    return before ? { type: 'move', id, before: before.row.itemId } : { type: 'move', id, after: after.row.itemId };
}

/** The drop one step up or down from where `id` is, into the next layer at an end. Null at the very end. */
export function stepOf(layers: Layer[], id: string, down: boolean): { id: string; below: boolean } | null {
    const rows = layers.flatMap(({ rows, moves }, layer) => (moves ? rows.map(({ row }) => ({ id: row.itemId, layer })) : []));
    const at = rows.findIndex((row) => row.id === id);
    const to = at < 0 ? undefined : rows[at + (down ? 1 : -1)];
    if (!to) return null;
    // Past a heading it is the first or the last under that one, and else it changes places.
    return { id: to.id, below: to.layer === rows[at].layer ? down : !down };
}
