import { describe, expect, it } from 'vitest';
import en from './locales/en.json';

const sources = import.meta.glob(['/src/**/*.svelte', '/src/**/*.ts', '!/src/**/*.test.ts'], { query: '?raw', import: 'default', eager: true });

describe('labels', () => {
    it('all have words', () => {
        const words = (key: string) => key.split('.').reduce<unknown>((at, part) => (at as Record<string, unknown> | undefined)?.[part], en);
        const without = Object.entries(sources as Record<string, string>).flatMap(([file, source]) =>
            [...source.matchAll(/(?:\$_|\bt)\(\s*['"](auralis\.[\w.]+)['"]\s*[),]/g)]
                .filter(([, key]) => words(key) === undefined)
                .map(([, key]) => `${file}: ${key}`),
        );
        expect(without).toEqual([]);
    });
});
