import { expect, it, vi } from 'vitest';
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

import { currentTime, currentTrack, duration, isPlaying } from '$lib/stores/player';
import { initAndroidNotification } from './android-notification';

it('Android is told of a jump, and not of each second that passes', async () => {
    const told = vi.fn();
    (window as Window).AndroidMediaNotification = { setPlayback: vi.fn(), startNotification: vi.fn(), updateNotification: told, stopNotification: vi.fn() };
    let now = 0;
    vi.spyOn(performance, 'now').mockImplementation(() => now);
    currentTrack.set({ id: 1, title: 'One', path: '/one.mp3' } as Track);
    duration.set(300);
    isPlaying.set(true);
    await initAndroidNotification();
    currentTime.set(0);
    told.mockClear();
    for (let s = 1; s <= 60; s++) { now = s * 1000; currentTime.set(s); }
    expect(told).not.toHaveBeenCalled();
    currentTime.set(200);
    expect(told).toHaveBeenCalledOnce();
    now += 1000; currentTime.set(201);
    expect(told).toHaveBeenCalledOnce();
    currentTrack.set(null);
});

it('a song that began while its cover was read is shown as playing', async () => {
    const started = vi.fn();
    (window as Window).AndroidMediaNotification = { setPlayback: vi.fn(), startNotification: started, updateNotification: vi.fn(), stopNotification: vi.fn() };
    let cover: (r: Response) => void = () => {};
    vi.stubGlobal('fetch', () => new Promise<Response>((r) => { cover = r; }));
    isPlaying.set(false);
    currentTrack.set({ id: 2, title: 'Two', path: '/two.mp3', cover_url: 'asset://two.jpg' } as Track);
    isPlaying.set(true);
    cover(new Response(null, { status: 404 }));
    await vi.waitFor(() => expect(started).toHaveBeenCalled());
    expect(started.mock.calls.at(-1)?.[3]).toBe(true);
    currentTrack.set(null);
});
