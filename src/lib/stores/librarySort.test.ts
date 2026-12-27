import { describe, expect, it } from 'vitest';
import { AS_IT_IS, byText, inOrder, pick, RANDOM, shuffled, sortMenu, type Sort } from './librarySort';

const list = Array.from({ length: 200 }, (_, i) => ({ id: i, name: `n${String(i).padStart(3, '0')}` }));
const id = (one: { id: number }) => one.id;

describe('a random order', () => {
    it('stays as it is, holds everything once, and lets what is new in without moving the rest', () => {
        const order = shuffled(list, 7, id).map(id);
        expect(order).not.toEqual(list.map(id));
        expect([...order].sort((a, b) => a - b)).toEqual(list.map(id));
        expect(shuffled([...list].reverse(), 7, id).map(id)).toEqual(order);
        const fewer = shuffled(list.slice(0, 150), 7, id).map(id);
        expect(order.filter((one) => one < 150)).toEqual(fewer);
    });

    it('is another one each time Random is picked, also when it is picked already', () => {
        const random = { id: RANDOM, label: 'Random' };
        const seeds = new Set<number | undefined>();
        let sort: Sort = AS_IT_IS;
        for (let i = 0; i < 5; i++) {
            const [item] = sortMenu([random], sort, (picked) => (sort = picked));
            if (item && "action" in item) item.action?.();
            seeds.add(sort.seed);
        }
        expect(sort.id).toBe(RANDOM);
        expect(seeds.size).toBe(5);
        expect(shuffled(list, [...seeds][0]!, id)).not.toEqual(shuffled(list, [...seeds][1]!, id));
    });
});

it('a choice that turns does so when picked again, and the default undoes them all', () => {
    const name = { id: 'name', label: 'Name', turns: true };
    const once = pick(AS_IT_IS, name);
    const twice = pick(once, name);
    const by = { name: byText<{ name: string }>((one) => one.name) };
    expect(inOrder(list, once, id, by)[0].id).toBe(0);
    expect(inOrder(list, twice, id, by)[0].id).toBe(199);
    expect(pick(twice, { id: null, label: '' })).toEqual(AS_IT_IS);
    expect(pick(twice, { id: 'added', label: '', turns: true, desc: true }).desc).toBe(true);
});
