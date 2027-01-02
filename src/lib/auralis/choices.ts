/**
 * How the person wants the queue: its style, whether it goes on by itself, and what it passes over. Both are kept by the server, for every
 * device, so Audion's own Autoplay counts only for who has no queue there.
 */
import { get, writable } from 'svelte/store';
import { appSettings } from '$lib/stores/settings';
import { changeQueueSettings, queueSettings, session, type QueueSettings } from './api';

const LAST = 'auralis_queue_choices';

/** As the server last said, or as chosen a moment ago. Null until it has said so. */
export const choices = writable<QueueSettings | null>(null);
/** The server did not answer when it was last asked. */
export const isAway = writable(false);

/** How many times something was asked for: an answer from before the latest counts no more. */
let asks = 0;
/** What the server has, which is what stands when a change does not reach it. */
let known: QueueSettings | null = null;

function has(answer: QueueSettings): void {
    if (!answer?.autoplay || !answer.queueStyle) return;
    const { queueStyle, autoplay, skips } = answer;
    known = { queueStyle, autoplay, ...(skips && { skips }) };
    choices.set(known);
    localStorage.setItem(LAST, JSON.stringify({ username: get(session).username, music: autoplay.music }));
}

export async function loadChoices(): Promise<void> {
    const ask = ++asks;
    try {
        const answer = await queueSettings();
        if (ask !== asks) return;
        has(answer);
        isAway.set(false);
    } catch (e) {
        console.warn('[Auralis] The settings could not be read:', e);
        if (ask === asks) isAway.set(true);
    }
}

/** Each change reaches the server after the one before it. */
let last: Promise<unknown> = Promise.resolve();

/** Tells the server, and shows it as chosen meanwhile. When that fails it stays as it was, and this answers false. */
export async function choose(change: Parameters<typeof changeQueueSettings>[0]): Promise<boolean> {
    const ask = ++asks;
    choices.update((now) => now && { queueStyle: change.queueStyle ?? now.queueStyle, autoplay: { ...now.autoplay, ...change.autoplay }, ...(now.skips && { skips: { ...now.skips, ...change.skips } }) });
    try {
        const told = last.then(() => changeQueueSettings(change));
        last = told.catch(() => {});
        const answer = await told;
        if (ask === asks) {
            has(answer);
            isAway.set(false);
        }
        return true;
    } catch (e) {
        console.warn('[Auralis] The settings could not be changed:', e);
        choices.set(known);
        // What was asked for since may have reached it.
        await loadChoices();
        return false;
    }
}

/** Whether music goes on by itself once Audion's own queue ran out. */
export function autoplaysMusic(): boolean {
    const { needs_update, signed_in, username } = get(session);
    if (needs_update || !signed_in) return get(appSettings).autoplay;
    const now = get(choices);
    if (now) return now.autoplay.music;
    const before = JSON.parse(localStorage.getItem(LAST) ?? 'null') as { username: string | null; music: boolean } | null;
    // The server has it on for everyone who has not turned it off.
    return before?.username === username ? before.music : true;
}

let person: string | null = null;
session.subscribe(({ signed_in, username }) => {
    const now = signed_in ? username : null;
    if (now === person) return;
    person = now;
    known = null;
    asks++;
    choices.set(null);
});
