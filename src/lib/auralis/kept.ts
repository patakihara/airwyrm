/** An answer of the server's that is kept a while, with how reading it went. */
import { get, writable, type Readable } from 'svelte/store';
import { session } from './api';

/** A request that hangs must not hold back the next one. */
const LONGEST = 30_000;

export type Going = 'loading' | 'ready' | 'failed';

export interface Kept<T> {
    value: Readable<T | null>;
    /** `failed` says the last read failed, whatever is still held from an earlier one. */
    going: Readable<Going>;
    /** Reads it, unless it was read within `keep` and is not `changed`. */
    load: (changed?: boolean) => Promise<void>;
}

export function kept<T>(name: string, keep: number, read: () => Promise<T>): Kept<T> {
    const value = writable<T | null>(null);
    const going = writable<Going>('loading');
    let readAt = 0;
    let run = 0;
    let busy = false;
    let again = false;

    async function load(changed = false): Promise<void> {
        if (!get(session).signed_in || (!changed && Date.now() - readAt < keep)) return;
        if (busy) {
            again ||= changed;
            return;
        }
        const mine = run;
        busy = true;
        going.set('loading');
        let timer: ReturnType<typeof setTimeout> | undefined;
        try {
            const late = new Promise<never>((_, no) => (timer = setTimeout(() => no(new Error('no answer in time')), LONGEST)));
            const got = await Promise.race([read(), late]);
            if (mine !== run) return;
            // Only an answer that is shown counts as read.
            value.set(got);
            readAt = Date.now();
            going.set('ready');
        } catch (e) {
            if (mine !== run) return;
            going.set('failed');
            console.warn(`[Auralis] no ${name}:`, e);
        } finally {
            clearTimeout(timer);
            if (mine === run) {
                busy = false;
                if (again) {
                    again = false;
                    void load(true);
                }
            }
        }
    }

    session.subscribe((s) => {
        if (s.signed_in) return void load();
        run += 1;
        readAt = 0;
        busy = again = false;
        value.set(null);
        going.set('loading');
    });
    return { value, going, load };
}
