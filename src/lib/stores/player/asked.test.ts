import { describe, expect, it } from 'vitest';
import { askToPlay, goOn } from './asked';

describe('what the person asked to play last', () => {
    it('is no longer a tap that waits once something else is asked for', () => {
        const tap = askToPlay();
        expect(tap()).toBe(true);
        const other = askToPlay();
        expect([tap(), other()]).toEqual([false, true]);
    });

    it('is still the later tap when an earlier one goes on to play', () => {
        const tap = askToPlay();
        const goesOn = goOn(() => askToPlay());
        expect([tap(), goesOn()]).toEqual([true, true]);
        askToPlay();
        expect(tap()).toBe(false);
    });
});
