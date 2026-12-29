/** A tap whose place to go the server has to say first. */
import { get } from 'svelte/store';
import { _ } from 'svelte-i18n';
import { addToast } from '$lib/stores/toast';
import { currentView } from '$lib/stores/view';

/** How long a tap waits for the server before it says so. */
const PATIENCE = 400;
/** How long it waits at all, as a slow server's answer may take a minute. */
const LIMIT = 5000;
let asked = 0;

/** Ends any wait, as another tap goes somewhere at once. */
export const tapped = () => ++asked;
// Going anywhere ends it too, also when Back leads to where the wait began.
currentView.subscribe(tapped);

/** Has `go` take what `answer` says, or undefined when it says nothing in time, unless the person went elsewhere meanwhile. */
export async function onceKnown<T>(answer: Promise<T | undefined>, go: (said: T | undefined) => void): Promise<void> {
    const mine = tapped();
    const tooLate = new Promise<undefined>((done) => setTimeout(done, LIMIT));
    const slow = setTimeout(() => mine === asked && addToast(get(_)('recs.loading', { default: 'Loading…' }), 'info'), PATIENCE);
    const said = await Promise.race([answer.catch(() => undefined), tooLate]);
    clearTimeout(slow);
    if (mine === asked) go(said);
}
