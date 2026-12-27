import { describe, expect, it } from 'vitest';
import { besides, isClearable, layersOf, moveTo, nameOf, leftBehind, pausedOf, resumeWords, stepOf, type Layer } from './layers';
import type { Frame, Row, Snapshot } from './player';
import { isIn, saidOf } from './said';

const row = (id: string, more: Partial<Row> = {}): Row => ({
    itemId: id, ref: { source: 'jellyfin', id }, title: id.toUpperCase(), sub: 'Her', duration: 200, art: null, queue: 'music',
    autoplay: false, ...more,
});
const user = (id: string, more: Partial<Row> = {}) => row(id, { list: 'user', ...more });
const from = (id: string) => row(id, { list: 'context', group: 'g1' });
const line = (id: string, group?: string) => row(id, { list: 'line', group });
const spoken = (id: string, more: Partial<Row> = {}) => user(id, { queue: 'spoken', ...more });
const pick = (id: string, more: Partial<Row> = {}) => row(id, { autoplay: true, ...more });

const album = (id: string, title: string | null) => ({ id, from: title === null ? null : { kind: 'album' as const, title } });
const frame = (more: Partial<Frame> = {}): Frame => ({
    from: null, going: null, groups: [], more: { user: 0, context: 0, line: 0 }, waits: 0, place: null, ...more,
});
const shown = ({ frames, ...more }: Partial<Omit<Snapshot, 'frames'>> & { frames?: Partial<Snapshot['frames']> } = {}): Snapshot => ({
    active: 'music', style: 'auralis', currents: { music: row('now'), spoken: null }, begun: 1, heard: [], following: [],
    shuffle: false, repeat: 'off', stopsAfterThis: false, playing: true, loading: false, position: 0, whole: null, ends: null, speed: null,
    notice: null, ...more, frames: { music: frame(), spoken: frame(), ...frames },
});
const music = (more: Partial<Frame>) => ({ music: frame({ from: { kind: 'album', title: 'Blue' }, groups: [album('g1', 'Blue')], ...more }) });

/** Each heading with its rows, a whole thing's title before its first. */
const drawn = (layers: Layer[]) => layers.map(({ heading, rows, more }) => [
    heading && [heading.key.replace('auralis.', ''), ...Object.values(heading.values ?? {})].join(' '),
    rows.flatMap(({ row, starts }) => [...(starts === undefined ? [] : [`(${starts ?? ''})`]), row.itemId]).join(' '),
    ...(more ? [more] : []),
]);

describe('the layers of the queue', () => {
    const full = [user('a'), from('b'), from('c'), line('d', 'g2'), line('e', 'g2'), line('f'), pick('p')];
    const frames = music({ groups: [album('g1', 'Blue'), album('g2', 'Hejira')], going: { kind: 'show', title: 'The show' } });

    it('are, in Auralis style, what plays next, what it plays from, what is lined up, and what keeps going', () => {
        expect(drawn(layersOf(shown({ following: full, frames })))).toEqual([
            ['queue.next', 'a'], ['queue.nextFrom Blue', 'b c'], ['queue.linedUp', '(Hejira) d e () f'], ['queue.keepsGoing The show', 'p'],
        ]);
    });

    it('are only those that hold something', () => {
        expect(layersOf(shown())).toEqual([]);
        expect(drawn(layersOf(shown({ following: [from('b')], frames })))).toEqual([['queue.nextFrom Blue', 'b']]);
        expect(drawn(layersOf(shown({ following: [from('b')] })))).toEqual([['queue.nextFromSongs', 'b']]);
        expect(drawn(layersOf(shown({ following: [pick('p')] })))).toEqual([['playsByItself', 'p']]);
    });

    it('are what was added and what it plays from in Spotify style, and one list without a word in YouTube Music’s', () => {
        const following = [user('a', { group: 'g2' }), from('b'), pick('p')];
        expect(drawn(layersOf(shown({ style: 'spotify', following, frames })))).toEqual([
            ['queue.added', '(Hejira) a'], ['queue.nextFrom Blue', 'b'], ['playsByItself', 'p'],
        ]);
        expect(drawn(layersOf(shown({ style: 'youtube', following: [user('a'), user('b', { group: 'g1' }), pick('p')], frames })))).toEqual([
            [null, 'a b'], ['playsByItself', 'p'],
        ]);
    });

    it('say how many more there are than are known here, also of a list of which none is', () => {
        const cut = music({ more: { user: 0, context: 900, line: 3 } });
        expect(drawn(layersOf(shown({ following: [from('b')], frames: cut })))).toEqual([['queue.nextFrom Blue', 'b', 900], ['queue.linedUp', '', 3]]);
        expect(drawn(layersOf(shown({ style: 'youtube', following: [user('b')], frames: cut })))).toEqual([[null, 'b', 903]]);
    });

    it('tell apart two whole things in a row, but not several songs added at once', () => {
        const groups = [album('g1', 'Blue'), album('g2', 'Hejira'), album('g3', null)];
        const following = [line('a', 'g1'), line('b', 'g2'), line('c', 'g3'), line('d', 'g3'), line('e')];
        expect(drawn(layersOf(shown({ following, frames: music({ groups }) })))).toEqual([['queue.linedUp', '(Blue) a (Hejira) b () c d e']]);
    });

    it('give each row its place in Audion’s queue', () => {
        const [{ rows }] = layersOf(shown({ heard: [row('x'), row('y')], following: [user('a'), user('b')] }));
        expect(rows.map(({ index }) => index)).toEqual([3, 4]);
        expect(layersOf(shown({ currents: { music: null, spoken: null }, following: [user('a')] }))[0].rows[0].index).toBe(0);
    });

    it('have what is called over at the end after them, and leave the rest of the other queue to its line', () => {
        const following = [user('a'), spoken('e', { called: true }), spoken('talk'), spoken('f')];
        const s = shown({ following, currents: { music: row('now'), spoken: spoken('talk', { list: undefined }) }, frames: { spoken: frame({ waits: 2, place: 750 }) } });
        expect(drawn(layersOf(s))).toEqual([['queue.next', 'a'], ['queue.after.music', 'e']]);
        expect(besides(pausedOf(s), s)).toMatchObject({ queue: 'spoken', row: { itemId: 'talk' }, at: 750, more: 1 });
    });

    it('are the other queue’s when something was put next there, and what plays now keeps its rest', () => {
        const following = [spoken('e'), spoken('talk'), spoken('f'), pick('p', { queue: 'spoken' })];
        const s = shown({
            following, currents: { music: row('now'), spoken: spoken('talk') },
            frames: { ...music({ waits: 12 }), spoken: frame({ waits: 2, more: { user: 5, context: 0, line: 0 } }) },
        });
        expect(drawn(layersOf(s))).toEqual([['queue.next', 'e'], ['queue.then.spoken', 'talk f', 5], ['playsByItself', 'p']]);
        expect([leftBehind(s), besides(pausedOf(s), s)]).toEqual([12, null]);
        expect(layersOf({ ...s, following: [...following, user('a', { called: true })] })).toEqual(layersOf(s));
        expect(drawn(layersOf({ ...s, style: 'youtube', following: [spoken('e')] }))).toEqual([[null, 'e', 5]]);
    });

    it('have what is called over alone after what plays, when nothing else follows', () => {
        const s = shown({ following: [spoken('e', { called: true })], frames: { spoken: frame({ waits: 1 }) } });
        expect(drawn(layersOf(s))).toEqual([['queue.after.music', 'e']]);
        expect([leftBehind(s), besides(pausedOf(s), s)]).toEqual([0, null]);
    });

    it('can be cleared where something of the queue that plays is seen', () => {
        const waits = { frames: music({ waits: 2 }) };
        expect(isClearable(shown({ following: [user('a')], ...waits }))).toBe(true);
        expect(isClearable(shown({ following: [spoken('e'), user('a')], ...waits }))).toBe(false);
        expect(isClearable(shown({ following: [pick('p')] }))).toBe(false);
        expect(isClearable(shown({ following: [spoken('e', { called: true })], frames: { spoken: frame({ waits: 1 }) } }))).toBe(false);
    });
});

describe('what waits in the queue not in use', () => {
    const chapter = spoken('c3', { chapter: 2, title: 'Three', sub: 'The book', list: undefined });

    it('is what it was paused on, where, and how much follows', () => {
        const s = shown({ currents: { music: row('now'), spoken: chapter }, frames: { spoken: frame({ waits: 4, place: 3700 }) } });
        expect(pausedOf(s)).toEqual({ queue: 'spoken', row: chapter, at: 3700, more: 4 });
        expect(pausedOf({ ...s, frames: { ...s.frames, spoken: frame({ place: 0.4 }) } })).toMatchObject({ at: null, more: 0 });
        expect(pausedOf(shown())).toBeNull();
        expect(pausedOf(shown({ frames: { spoken: frame({ waits: 1 }) } }))).toMatchObject({ row: null, more: 1 });
        expect(pausedOf({ ...s, active: 'spoken' })).toMatchObject({ queue: 'music', row: { itemId: 'now' } });
        // While Audion's own queue plays, what Auralis had last is not in use either.
        expect(pausedOf({ ...s, active: 'spoken', position: 90 }, 'spoken')).toMatchObject({ row: chapter, at: 90 });
    });

    it('is called music, or by the book’s or the show’s title', () => {
        const words = (waiting: Partial<Parameters<typeof resumeWords>[0]>, more: Partial<Frame> = {}) => {
            const { key, values } = resumeWords({ queue: 'spoken', row: chapter, at: null, more: 0, ...waiting }, frame(more));
            return [key.replace('auralis.queue.resume.', ''), values?.title];
        };
        expect(words({ queue: 'music' })).toEqual(['music', undefined]);
        expect(words({})).toEqual(['named', 'The book']);
        expect(words({ row: null })).toEqual(['spoken', undefined]);
        const episode = spoken('ep', { title: 'Pilot' });
        expect(words({ row: episode })).toEqual(['named', 'Pilot']);
        expect(words({ row: episode }, { from: { kind: 'show', title: 'The show' } })).toEqual(['named', 'The show']);
        // What it came with says more than what else the queue plays from.
        const groups = [{ id: 'g9', from: { kind: 'show' as const, title: 'Another' } }];
        expect(nameOf({ ...episode, group: 'g9' }, frame({ groups, from: { kind: 'show', title: 'The show' } }))).toBe('Another');
    });
});

describe('a drag', () => {
    const layers = layersOf(shown({ following: [user('a'), user('b'), from('c'), from('d'), line('e'), pick('p')], frames: music({}) }));
    const to = (id: string, target: string, below = false) => moveTo(layers, id, { id: target, below });

    it('puts a row before the one it was dropped on the upper half of, in whatever layer that is', () => {
        expect(to('d', 'a')).toEqual({ type: 'move', id: 'd', before: 'a' });
        expect(to('a', 'e')).toEqual({ type: 'move', id: 'a', before: 'e' });
        expect(to('a', 'c', true)).toEqual({ type: 'move', id: 'a', before: 'd' });
    });

    it('puts one dropped on the lower half of a layer’s last row at the end of that layer, not at the start of the next', () => {
        expect(to('e', 'b', true)).toEqual({ type: 'move', id: 'e', after: 'b' });
        expect(to('a', 'e', true)).toEqual({ type: 'move', id: 'a', after: 'e' });
    });

    it('asks for nothing where the row stands already, or where nothing can be put', () => {
        expect([to('b', 'b'), to('b', 'a', true), to('a', 'b'), to('a', 'p'), to('p', 'a')]).toEqual([null, null, null, null, null]);
        // Though the next row is under another heading.
        expect(to('b', 'c')).toEqual({ type: 'move', id: 'b', before: 'c' });
    });

    it('can be made by steps, which stop under each heading', () => {
        const step = (id: string, down: boolean) => {
            const target = stepOf(layers, id, down);
            return target && moveTo(layers, id, target);
        };
        expect(step('a', true)).toEqual({ type: 'move', id: 'a', after: 'b' });
        expect(step('b', true)).toEqual({ type: 'move', id: 'b', before: 'c' });
        expect(step('c', false)).toEqual({ type: 'move', id: 'c', after: 'b' });
        expect(step('d', false)).toEqual({ type: 'move', id: 'd', before: 'c' });
        expect([step('a', false), step('e', true), step('p', false)]).toEqual([null, null, null]);
    });
});

describe('what is said of something put in the queue', () => {
    const said = (now: Omit<Partial<Snapshot>, 'frames'> & { frames?: Partial<Snapshot['frames']> }, queue: 'music' | 'spoken' = 'music', before = shown({ following: [user('a')] })) => {
        const { key, values } = saidOf(before, shown(now), queue);
        return [key.replace('auralis.queue.said.', ''), ...Object.values(values!)].join(' ');
    };

    it('is that it plays next, or behind what', () => {
        expect(said({ following: [user('x'), user('a')] })).toBe('next');
        expect(said({ following: [user('a'), user('x')] })).toBe('behind A');
        const following = [user('a'), from('b'), line('x')];
        expect(said({ following, frames: music({}) }, 'music', shown({ following: following.slice(0, 2) }))).toBe('behind Blue');
    });

    it('is that it plays, when nothing did', () => {
        expect(said({ begun: 2, currents: { music: row('x'), spoken: null } }, 'music', shown({ currents: { music: null, spoken: null } }))).toBe('plays');
    });

    it('is, for the other queue, what it waits for', () => {
        expect(said({ following: [spoken('x')] }, 'spoken')).toBe('afterCurrent NOW');
        expect(said({ following: [user('a'), spoken('x', { called: true })] }, 'spoken')).toBe('after.music');
        expect(said({ following: [spoken('w'), spoken('x')] }, 'spoken', shown({ following: [spoken('w')] }))).toBe('behind W');
        const inBook = { active: 'spoken' as const, currents: { music: null, spoken: spoken('c1', { chapter: 0, sub: 'The book' }) } };
        expect(said({ ...inBook, following: [user('x')] }, 'music', shown({ ...inBook }))).toBe('afterChapter');
        expect(said({ ...inBook, following: [spoken('c2', { chapter: 1, sub: 'The book' }), user('x', { called: true })] }, 'music', shown({ ...inBook, following: [spoken('c2')] })))
            .toBe('after.spoken');
        expect(said({ ...inBook, following: [spoken('c2', { chapter: 1, sub: 'The book' }), spoken('x')] }, 'spoken', shown({ ...inBook, following: [spoken('c2')] })))
            .toBe('behind The book');
    });

    it('is, while music repeats, that it waits for that to end', () => {
        expect(said({ following: [user('a')], repeat: 'queue' }, 'spoken')).toBe('onceOff');
        expect(said({ following: [user('a')], repeat: 'queue' })).toBe('last');
        expect(said({ following: [user('x'), user('a')], repeat: 'one' })).toBe('nextOnceOff');
        expect(said({ following: [user('x'), user('a')], repeat: 'queue' })).toBe('next');
    });

    it('is that it plays last, where only the first of a long list are known', () => {
        expect(said({ following: [user('a')] })).toBe('last');
    });

    it('waits until it is there', () => {
        const before = shown({ following: [user('a')], frames: music({ waits: 1 }) });
        expect(isIn(before, before, 'music')).toBe(false);
        expect(isIn(before, { ...before, following: [user('a'), pick('p')] }, 'music')).toBe(false);
        expect(isIn(before, { ...before, following: [user('a'), user('x')] }, 'music')).toBe(true);
        expect(isIn(before, { ...before, begun: 2 }, 'music')).toBe(true);
        expect(isIn(before, { ...before, frames: { ...before.frames, music: frame({ waits: 2 }) } }, 'music')).toBe(true);
    });
});
