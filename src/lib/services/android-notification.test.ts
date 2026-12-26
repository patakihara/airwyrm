import { beforeEach, expect, it, vi } from 'vitest';
import type { Track } from '$lib/api/tauri';

vi.hoisted(() => {
    vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} });
    vi.stubGlobal('window', { addEventListener: () => {} });
});
vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (path: string) => path, isTauri: () => true, invoke: vi.fn(async () => null) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('$lib/stores/plugin-store', () => ({ pluginStore: { getRuntime: () => null } }));
vi.mock('$lib/stores/websocket', async () => {
    const { writable } = await import('svelte/store');
    return { activeRemoteDevice: writable(null), wsStore: { send: vi.fn(), onMessage: () => () => {} } };
});
vi.mock('$lib/stores/lyrics', async () => ({ lyricsVisible: (await import('svelte/store')).writable(false) }));
vi.mock('$lib/api/tauri', async (original) => ({
    ...(await original<typeof import('$lib/api/tauri')>()), isAndroid: () => true, isTauri: () => true,
}));

import { queueOwned } from '$lib/auralis/owner';
import { activeBackend, currentTime, currentTrack } from '$lib/stores/player';
import { initAndroidNotification } from './android-notification';

const shell = { setPlayback: vi.fn(), startNotification: vi.fn(), updateNotification: vi.fn(), stopNotification: vi.fn() };

beforeEach(() => vi.clearAllMocks());

it('what plays as the page starts, which that does not know, keeps its notification', async () => {
    (window as Window).AndroidMediaNotification = shell;
    await initAndroidNotification();
    await new Promise((done) => setTimeout(done, 5));
    expect(shell.stopNotification).not.toHaveBeenCalled();
});

it('all is shown anew once Audion’s queue has the notification again, which until then had been Auralis’s', () => {
    queueOwned.set(true);
    currentTrack.set({ id: 1, title: 'One', path: '/one.mp3' } as Track);
    vi.clearAllMocks();
    queueOwned.set(false);
    expect(shell.setPlayback).toHaveBeenCalledWith(false, 1);
    expect(shell.updateNotification.mock.calls.at(-1)?.[0]).toBe('One');
});

it('the place is not told while Auralis’s queue shows it, and is once Audion’s has the notification', () => {
    currentTrack.set({ id: 1, title: 'One', path: '/one.mp3' } as Track);
    queueOwned.set(true);
    vi.clearAllMocks();
    currentTime.set(50);
    expect(shell.updateNotification).not.toHaveBeenCalled();
    activeBackend.set('remote');
    currentTime.set(51);
    expect(shell.updateNotification).toHaveBeenCalledOnce();
    activeBackend.set('native');
    currentTime.set(52);
    queueOwned.set(false);
    vi.clearAllMocks();
    currentTime.set(52.1);
    expect(shell.updateNotification).toHaveBeenCalledOnce();
});

it('is not stopped between two owners of the queue, where no song is current for an instant', async () => {
    currentTrack.set({ id: 1, title: 'One', path: '/one.mp3' } as Track);
    currentTrack.set(null);
    await Promise.resolve();
    currentTrack.set({ id: 2, title: 'Two', path: '/two.mp3' } as Track);
    await new Promise((done) => setTimeout(done, 20));
    expect(shell.stopNotification).not.toHaveBeenCalled();
    expect(shell.startNotification.mock.calls.at(-1)?.[0]).toBe('Two');
    currentTrack.set(null);
    await vi.waitFor(() => expect(shell.stopNotification).toHaveBeenCalledOnce());
});
