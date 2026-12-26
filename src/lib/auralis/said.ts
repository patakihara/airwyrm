/** What became of what was put in the queue: when it plays, said by the queue as it is before and after. */
import type { Words } from './layers';
import type { QueueType, Row, Snapshot } from './player';

const idsOf = (s: Snapshot) => {
    const all = [...s.following.filter((row) => !row.autoplay), ...Object.values(s.currents).filter((row) => row !== null)];
    return new Set(all.map((row) => row.itemId));
};

/** Whether what was put in `queue` is in it, now that the queue is `now`. */
export const isIn = (before: Snapshot, now: Snapshot, queue: QueueType): boolean =>
    now.begun !== before.begun || now.frames[queue].waits > before.frames[queue].waits || putIn(before, now) >= 0;

function putIn(before: Snapshot, now: Snapshot): number {
    const known = idsOf(before);
    return now.following.findIndex((row) => !row.autoplay && !known.has(row.itemId));
}

/** Something was put in `queue`. Its own `title` is left to whoever says it, with how many `n` that is. */
export function saidOf(before: Snapshot, now: Snapshot, queue: QueueType): Words {
    const say = (key: string, values: Record<string, string> = {}) => ({ key: `auralis.queue.said.${key}`, values });
    const current = now.currents[now.active];
    if (now.begun !== before.begun) return say('plays');
    const at = putIn(before, now);
    const crosses = queue !== now.active;
    const repeats = now.active === 'music' && now.repeat !== 'off';
    // A queue that repeats never has nothing left, and one of which only the first entries are known has it further down.
    if (at < 0) return say(crosses && repeats ? 'onceOff' : 'last');
    const ahead = now.following[at - 1];
    if (!ahead) {
        if (repeats && now.repeat === 'one') return say('nextOnceOff');
        if (!crosses || !current) return say('next');
        return current.chapter !== undefined ? say('afterChapter') : say('afterCurrent', { current: current.title });
    }
    if (ahead.queue !== queue) return say(`after.${ahead.queue}`);
    return say('behind', { ahead: wholeOf(now, ahead) ?? ahead.title });
}

/** The album or whatever else a row is the last of, by its title. */
function wholeOf(s: Snapshot, row: Row): string | null {
    const came = row.group && s.frames[row.queue].groups.find((group) => group.id === row.group)?.from;
    return (came && came.title) || (row.chapter !== undefined ? row.sub : null);
}
