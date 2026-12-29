/**
 * The person's mixes, which play one chapter or episode of each of their books and podcasts in turn, and the digests,
 * which do so with the new episodes of podcasts. Auralis keeps some by itself, and those are there for everyone.
 */
import { derived, get, writable } from 'svelte/store';
import { togglePlay } from '$lib/stores/player';
import { confirm, prompt } from '$lib/stores/dialogs';
import { addToast } from '$lib/stores/toast';
import type { ContextMenuItem } from '$lib/stores/ui';
import { currentView, goBack } from '$lib/stores/view';
import {
    addToList, changeList, deleteList, listOf, makeMix, putOnList, readLists, refKey, session,
    type EpisodeOrder, type MediaRef, type Mix, type MixItem, type MixPage,
} from './api';
import { editError } from './lists';
import { queueOwned, queueOwner, snapshot } from './owner';

type Translate = (key: string, options?: { default?: string; values?: Record<string, string | number> }) => string;

/** The ready-made ones first, then the person's own, oldest first. Null until they are read. */
export const mixes = writable<Mix[] | null>(null);
export const mixesError = writable('');

/** Whether Auralis keeps it, so that nobody can rename, delete or fill it. A server without In Progress names only The Digest. */
export const isReadyMade = (mix: Mix): boolean => mix.fixed ?? mix.theDigest;
/** Whether titles go on it and off it by hand. */
export const isFilled = (mix: Mix): boolean => mix.kind === 'mix' && !isReadyMade(mix);

/** What Home shows of them: no ready-made one with nothing in it. */
export const mixShelf = derived(mixes, (all) => (all ?? []).filter((mix) => mix.count > 0 || !isReadyMade(mix)));

/** The mix that keeps going what plays now, or is paused. */
export const mixOn = derived([snapshot, queueOwned], ([s, isAuralis]): string | null => {
    const going = isAuralis && s?.active === 'spoken' ? s.frames.spoken.going : null;
    return going?.kind === 'playlist' ? (going.list ?? null) : null;
});

export async function loadMixes(): Promise<void> {
    if (!get(session).signed_in) return;
    try {
        const all = (await readLists()).filter(({ kind }) => kind === 'mix' || kind === 'digest');
        if (!get(session).signed_in) return;
        mixes.set([...all.filter(isReadyMade), ...all.filter((mix) => !isReadyMade(mix))]);
        mixesError.set('');
    } catch (e) {
        mixesError.set(e instanceof Error ? e.message : String(e));
    }
}

session.subscribe((s) => {
    if (s.signed_in) void loadMixes();
    else mixes.set(null);
});

/** What is in it, in words. */
export function mixWords(mix: Mix, t: Translate): string {
    const { kind, count, counts } = mix;
    if (count === 0) return t(`auralis.mix.${!isReadyMade(mix) ? 'empty' : kind === 'digest' ? 'noneNew' : 'noneBegun'}`);
    return [
        // A server from before its digests were of podcasts has episodes in them.
        counts.episode && t('auralis.episodeCount', { values: { count: counts.episode } }),
        counts.book && t('auralis.mix.books', { values: { count: counts.book } }),
        counts.show && t('auralis.mix.podcasts', { values: { count: counts.show } }),
    ].filter(Boolean).join(', ');
}

/** Plays it from its title or episode `start`, or from the one whose turn it is. */
export async function playMix(id: string, t: Translate, start?: MediaRef): Promise<void> {
    if (queueOwner?.takesItem()) return queueOwner.playMix(id, start);
    // As for a radio, only the person's queue on the server can.
    addToast(t(get(session).needs_update ? 'auralis.mix.needsUpdate' : 'auralis.mix.needsQueue'), 'warning');
}

/** What its own button does: pauses it, or plays it on. */
export const toggleMix = (id: string, t: Translate) => void (get(mixOn) === id ? togglePlay() : playMix(id, t));

/** Makes a `change`, says when it fails, and reads the mixes again. Whether it was made. */
async function edit(change: () => Promise<unknown>, t: Translate): Promise<boolean> {
    try {
        await change();
    } catch (e) {
        addToast(editError(e, t), 'error');
        void loadMixes();
        return false;
    }
    await loadMixes();
    return true;
}

/** As long as Auralis lets a name be. */
const LONGEST = 200;

async function askName(title: string, confirmLabel: string, t: Translate, initialValue = ''): Promise<string | null> {
    const name = await prompt(t('auralis.mix.name'), { title, confirmLabel, cancelLabel: t('common.cancel'), initialValue });
    return name?.trim().slice(0, LONGEST) || null;
}

/** Asks for a name, and makes a mix of it with `first` in it. Its id, or null when none was made. */
export async function newMix(t: Translate, first?: { ref: MediaRef; title: string }): Promise<string | null> {
    const name = await askName(t('auralis.mix.new'), t('common.create'), t);
    if (!name) return null;
    let id: string | null = null;
    const made = await edit(async () => {
        ({ id } = await makeMix(name));
        if (first) await addToList(id, first.ref);
    }, t);
    if (made && first) addToast(t('auralis.mix.added', { values: { title: first.title, name } }), 'success');
    return id;
}

/** Puts a book or a podcast on one of the person's own mixes, or on a new one. */
export const addToMix = (ref: MediaRef, title: string, t: Translate): ContextMenuItem => ({
    label: t('auralis.mix.add'),
    icon: 'blend',
    submenu: [
        ...(get(mixes) ?? []).filter(isFilled).map(({ id, name }): ContextMenuItem => ({
            label: name,
            action: async () => {
                if (await edit(() => addToList(id, ref), t)) addToast(t('auralis.mix.added', { values: { title, name } }), 'success');
            },
        })),
        { label: t('auralis.mix.new'), icon: 'plus', action: () => void newMix(t, { ref, title }) },
    ],
});

/** Takes a title off, of all that is on it by then. */
export const removeFromMix = (id: string, { ref }: MixItem, t: Translate): Promise<boolean> =>
    edit(async () => {
        const { items } = await listOf(id);
        await putOnList(id, items.map((item) => item.ref).filter((other) => refKey(other) !== refKey(ref)));
    }, t);

/** What can be changed about it. `changed` is told once something was, for the page that shows it. */
export function mixEdits(mix: Mix | MixPage, t: Translate, changed: () => void = () => {}): ContextMenuItem[] {
    const { id, name } = mix;
    const order = (order: EpisodeOrder): ContextMenuItem => ({
        label: t(`auralis.episodes.${order}`),
        icon: mix.order === order ? 'check' : undefined,
        action: async () => {
            if (mix.order !== order && (await edit(() => changeList(id, { order }), t))) changed();
        },
    });
    const orders = mix.kind === 'digest' ? [order('oldest'), order('newest')] : [];
    if (isReadyMade(mix)) return orders;
    return [
        ...orders,
        ...(orders.length ? [{ type: 'separator' } as const] : []),
        {
            label: t('common.rename'),
            icon: 'edit',
            action: async () => {
                const now = await askName(t('auralis.mix.rename'), t('common.rename'), t, name);
                if (now && now !== name && (await edit(() => changeList(id, { name: now }), t))) changed();
            },
        },
        {
            label: t('common.delete'),
            icon: 'trash',
            danger: true,
            action: async () => {
                const sure = await confirm(t('auralis.mix.deleteSure', { values: { name } }), {
                    title: t('auralis.mix.delete'), confirmLabel: t('common.delete'), cancelLabel: t('common.cancel'), danger: true,
                });
                if (!sure || !(await edit(() => deleteList(id), t))) return;
                const { type, itemKey } = get(currentView);
                if (type === 'mix' && itemKey === id) goBack();
            },
        },
    ];
}

/** What a mix's card offers on a long press or a right click. */
export function mixMenu(mix: Mix, t: Translate): ContextMenuItem[] {
    const edits = mixEdits(mix, t);
    const play: ContextMenuItem = { label: t('common.play'), icon: 'play', disabled: mix.count === 0, action: () => void playMix(mix.id, t) };
    return [play, ...(edits.length ? [{ type: 'separator' } as const] : []), ...edits];
}
