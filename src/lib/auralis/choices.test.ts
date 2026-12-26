import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const { kept, server } = vi.hoisted(() => {
    const kept = new Map<string, string>();
    vi.stubGlobal('localStorage', {
        getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value),
        removeItem: (key: string) => kept.delete(key),
    });
    return { kept, server: { asked: [] as unknown[], answer: null as null | ((body: unknown) => Promise<unknown>) } };
});
vi.mock('@tauri-apps/api/core', () => ({
    convertFileSrc: (path: string) => path,
    isTauri: () => true,
    invoke: vi.fn(async (command: string, { method, path, body }: Record<string, unknown>) => {
        if (command !== 'auralis_request') return null;
        server.asked.push([method, path, body]);
        return { status: 200, body: await server.answer!(body) };
    }),
}));

import { appSettings } from '$lib/stores/settings';
import { session } from './api';
import { autoplaysMusic, choices, choose, isAway, loadChoices } from './choices';

type Choices = { queueStyle: string; autoplay: { music: boolean; spoken: boolean } };
let saved: Choices;
const away = async () => Promise.reject(new Error('Auralis can’t be reached'));
const signIn = (username: string | null, server_queue = true) =>
    session.update((s) => ({ ...s, signed_in: username !== null, username, server_queue }));

beforeEach(() => {
    kept.clear();
    server.asked = [];
    saved = { queueStyle: 'youtube', autoplay: { music: true, spoken: true } };
    server.answer = async (body) => {
        const { queueStyle, autoplay } = (body ?? {}) as Partial<Choices>;
        saved = { queueStyle: queueStyle ?? saved.queueStyle, autoplay: { ...saved.autoplay, ...autoplay } };
        return { theme: 'dark', ...saved };
    };
    signIn(null);
    signIn('kara');
    isAway.set(false);
});

describe('how the queue is wanted', () => {
    it('is what the server says, and what is chosen is told to it alone', async () => {
        await loadChoices();
        expect(get(choices)).toEqual(saved);
        expect(await choose({ queueStyle: 'auralis' })).toBe(true);
        await choose({ autoplay: { spoken: false } });
        expect(server.asked.slice(1)).toEqual([
            ['PUT', '/api/settings', { queueStyle: 'auralis' }], ['PUT', '/api/settings', { autoplay: { spoken: false } }],
        ]);
        expect(get(choices)).toEqual({ queueStyle: 'auralis', autoplay: { music: true, spoken: false } });
        expect(get(appSettings).autoplay).toBe(false);
    });

    it('shows a choice at once, and takes it back when the server does not get it', async () => {
        await loadChoices();
        server.answer = away;
        const chosen = choose({ autoplay: { music: false } });
        expect(get(choices)!.autoplay).toEqual({ music: false, spoken: true });
        expect(await chosen).toBe(false);
        expect([get(choices)!.autoplay.music, get(isAway), autoplaysMusic()]).toEqual([true, true, true]);
    });

    it('is not known while the server is away, and is once it answers', async () => {
        server.answer = away;
        await loadChoices();
        expect([get(choices), get(isAway)]).toEqual([null, true]);
        server.answer = async () => saved;
        await loadChoices();
        expect([get(choices), get(isAway)]).toEqual([saved, false]);
    });

    it('stays as chosen when an answer from before comes in after', async () => {
        await loadChoices();
        let late = (_: unknown) => {};
        server.answer = (body) => (body ? Promise.resolve({ ...saved, queueStyle: 'spotify' }) : new Promise((done) => (late = done)));
        const read = loadChoices();
        await choose({ queueStyle: 'spotify' });
        late({ ...saved, queueStyle: 'youtube' });
        await read;
        expect(get(choices)!.queueStyle).toBe('spotify');
    });

    it('tells two choices one after the other', async () => {
        const waits: (() => void)[] = [];
        const answers = server.answer!;
        server.answer = (body) => new Promise((done) => waits.push(() => void answers(body).then(done)));
        const both = Promise.all([choose({ autoplay: { music: false } }), choose({ autoplay: { music: true } })]);
        await vi.waitFor(() => expect(waits).toHaveLength(1));
        waits[0]();
        await vi.waitFor(() => expect(waits).toHaveLength(2));
        waits[1]();
        await both;
        expect(get(choices)!.autoplay.music).toBe(true);
    });
});

describe('whether music goes on by itself', () => {
    it('is Audion’s own switch only without a queue on the server', async () => {
        await choose({ autoplay: { music: false } });
        expect([get(appSettings).autoplay, autoplaysMusic()]).toEqual([false, false]);
        await choose({ autoplay: { music: true } });
        expect(autoplaysMusic()).toBe(true);
        signIn('kara', false);
        expect(autoplaysMusic()).toBe(false);
    });

    it('is as last heard until the server answers, and nobody else’s', async () => {
        expect(autoplaysMusic()).toBe(true);
        await choose({ autoplay: { music: false } });
        signIn(null);
        signIn('kara');
        expect([get(choices), autoplaysMusic()]).toEqual([null, false]);
        signIn('noor');
        expect(autoplaysMusic()).toBe(true);
    });
});
