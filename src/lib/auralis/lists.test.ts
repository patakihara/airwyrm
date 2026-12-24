import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get, writable } from 'svelte/store';
import type { Playlist, Track } from '$lib/api/tauri';

const { invoke, addTrackToPlaylist, createPlaylist, loadPlaylists, adjustPlaylistTrackCount } = vi.hoisted(() => ({
    invoke: vi.fn(),
    addTrackToPlaylist: vi.fn(async () => {}),
    createPlaylist: vi.fn(async () => 3),
    loadPlaylists: vi.fn(async () => {}),
    adjustPlaylistTrackCount: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('$lib/api/tauri', () => ({ addTrackToPlaylist, createPlaylist }));
vi.mock('$lib/stores/library', () => ({
    loadPlaylists, adjustPlaylistTrackCount, playlists: writable<Partial<Playlist>[]>([]),
}));
vi.mock('./api', () => ({ session: writable({ signed_in: false }) }));

import { playlists } from '$lib/stores/library';
import { session } from './api';
import { counted, editError, firstError, follow, listsRead, look, newPlaylist, putOnPlaylist } from './lists';

const PHONE = 1;
const AURALIS = 2;
const SECOND = 1000;
const sign = (signed_in: boolean) => (session as unknown as ReturnType<typeof writable>).set({ signed_in });
const song = (external_id: string | null, id = 7) => ({ id, external_id }) as Track;
const t = (key: string) => key;
let hidden = false;

beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    invoke.mockReset();
    vi.stubGlobal('document', { get hidden() { return hidden; } });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    hidden = false;
    sign(true);
    playlists.set([{ id: PHONE, auralis_id: null }, { id: AURALIS, auralis_id: 'list-2' }] as Playlist[]);
});

afterEach(() => {
    follow(false);
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('following an import', () => {
    it('looks again every 15 seconds until the import is done', async () => {
        invoke.mockResolvedValueOnce({ changed: true, importing: true });
        invoke.mockResolvedValueOnce({ changed: true, importing: false });
        follow(true);

        await vi.advanceTimersByTimeAsync(14 * SECOND);
        expect(invoke).not.toHaveBeenCalled();
        await vi.advanceTimersByTimeAsync(SECOND);
        expect(invoke).toHaveBeenCalledTimes(1);
        await vi.advanceTimersByTimeAsync(15 * SECOND);
        expect(invoke).toHaveBeenCalledTimes(2);
        await vi.advanceTimersByTimeAsync(600 * SECOND);
        expect(invoke).toHaveBeenCalledTimes(2);
    });

    it('asks nothing when no import is under way', async () => {
        follow(false);
        await vi.advanceTimersByTimeAsync(600 * SECOND);
        expect(invoke).not.toHaveBeenCalled();
    });

    it('waits a minute after a look that failed', async () => {
        invoke.mockRejectedValueOnce('Could not reach Auralis').mockResolvedValueOnce({ changed: false, importing: false });
        follow(true);
        await vi.advanceTimersByTimeAsync(15 * SECOND);
        expect(invoke).toHaveBeenCalledTimes(1);
        await vi.advanceTimersByTimeAsync(59 * SECOND);
        expect(invoke).toHaveBeenCalledTimes(1);
        await vi.advanceTimersByTimeAsync(SECOND);
        expect(invoke).toHaveBeenCalledTimes(2);
    });

    it('asks nothing while the app is out of sight, or after signing out', async () => {
        hidden = true;
        follow(true);
        await vi.advanceTimersByTimeAsync(600 * SECOND);
        hidden = false;
        follow(true);
        sign(false);
        await vi.advanceTimersByTimeAsync(600 * SECOND);
        expect(invoke).not.toHaveBeenCalled();
    });

    it('reads the playlists again only when one changed', async () => {
        const before = get(listsRead);
        invoke.mockResolvedValueOnce({ changed: false, importing: false });
        await look();
        expect(loadPlaylists).not.toHaveBeenCalled();
        expect(get(listsRead)).toBe(before);

        invoke.mockResolvedValueOnce({ changed: true, importing: false });
        await look();
        expect(loadPlaylists).toHaveBeenCalledWith(true);
        expect(get(listsRead)).toBe(before + 1);
    });
});

describe('making a playlist', () => {
    it('is made in Auralis while signed in', async () => {
        invoke.mockResolvedValueOnce(9);
        expect(await newPlaylist('Rain')).toBe(9);
        expect(invoke).toHaveBeenCalledWith('auralis_list_create', { name: 'Rain' });
        expect(createPlaylist).not.toHaveBeenCalled();
    });

    it('is made on the device while signed out', async () => {
        sign(false);
        expect(await newPlaylist('Rain')).toBe(3);
        expect(invoke).not.toHaveBeenCalled();
    });
});

describe('putting a song on a playlist', () => {
    const persist = vi.fn(async () => 70);

    it('sends a song Auralis has by its ref, without adding it to the library', async () => {
        await putOnPlaylist(AURALIS, song('ytmusic:abc', -4), persist);
        expect(invoke).toHaveBeenCalledWith('auralis_list_add', { playlistId: AURALIS, item: 'ytmusic:abc' });
        expect(persist).not.toHaveBeenCalled();
    });

    it('refuses a song from elsewhere that is not in the library, and does not add it', async () => {
        await expect(putOnPlaylist(AURALIS, song('tidal:1', -4), persist)).rejects.toThrow('not_on_auralis');
        expect(persist).not.toHaveBeenCalled();
        expect(addTrackToPlaylist).not.toHaveBeenCalled();
    });

    it('puts any song on a playlist of the device by its row', async () => {
        await putOnPlaylist(PHONE, song('ytmusic:abc', -4), persist);
        expect(addTrackToPlaylist).toHaveBeenCalledWith(PHONE, 70);
        expect(invoke).not.toHaveBeenCalled();
    });

    it('counts an Auralis playlist again, as a song on it already is not added twice', () => {
        counted(PHONE, 2);
        expect(adjustPlaylistTrackCount).toHaveBeenCalledWith(PHONE, 2);
        counted(AURALIS, 2);
        expect(adjustPlaylistTrackCount).toHaveBeenCalledTimes(1);
        expect(loadPlaylists).toHaveBeenCalledWith(true);
    });
});

describe('what a refused edit says', () => {
    it('says in words what is known', () => {
        expect(editError('Not on Auralis: only_on_phone', t)).toBe('auralis.lists.onlyOnPhone');
        expect(editError(new Error('Changed on the server: list_changed'), t)).toBe('auralis.lists.changed');
        expect(editError('Import still running: importing', t)).toBe('auralis.lists.importing');
        expect(editError('Could not reach Auralis', t)).toBe('auralis.lists.unreachable');
    });

    it('passes on what is not', () => {
        expect(editError('database is locked', t)).toBe('database is locked');
    });

    it('gives the first reason for many songs', () => {
        const ok = { status: 'fulfilled', value: undefined } as const;
        const no = { status: 'rejected', reason: 'Not on Auralis: only_on_phone' } as const;
        expect(firstError([ok, no], t)).toBe('auralis.lists.onlyOnPhone');
        expect(firstError([ok], t)).toBeNull();
    });
});
