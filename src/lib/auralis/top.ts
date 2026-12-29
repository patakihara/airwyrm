/** What the person played most, as the server counts it: here, in Auralis, and before in the services they left. */
import { derived, writable } from 'svelte/store';
import type { Album, Track } from '$lib/api/tauri';
import { albums, tracks } from '$lib/stores/library';
import { goToAlbumDetail, goToDiscover, goToOutsideAlbum } from '$lib/stores/view';
import { artUrl, once, refKey, search, topPlayed, type FoundAlbum, type MediaRef, type TopAlbum, type TopPeriod, type TopSong } from './api';
import { folded } from './artist';
import { kept } from './kept';
import { songTrack } from './provider';
import { onceKnown } from './tap';

const KEY = 'airwyrm_top_period';
const stored = typeof localStorage === 'undefined' ? null : localStorage.getItem(KEY);
export const period = writable<TopPeriod>(stored === 'all' ? 'all' : 'halfYear');
period.subscribe((p) => {
    if (typeof localStorage !== 'undefined') localStorage.setItem(KEY, p);
});

const lists = {
    halfYear: kept('top songs', 10 * 60_000, () => topPlayed('halfYear')),
    all: kept('top songs', 10 * 60_000, () => topPlayed('all')),
};
export const loadTop = (changed = false) => Promise.all([lists.halfYear.load(changed), lists.all.load(changed)]);

/** Whether there is no list to show as it did not load. */
export const topFailed = derived(
    [period, lists.halfYear.value, lists.halfYear.going, lists.all.value, lists.all.going],
    ([p, half, halfGoing, all, allGoing]) => (p === 'all' ? !all && allGoing === 'failed' : !half && halfGoing === 'failed'),
);

export interface PlayedSong extends TopSong {
    /** The library's track or one that streams; null when it can only be looked for. */
    track: Track | null;
    key: string;
}
export interface PlayedAlbum extends TopAlbum {
    key: string;
    open: () => void;
}

const plain = (s: string) => s.toLowerCase().replace(/\(.*?\)|\[.*?\]/g, '').trim();
export const find = (title: string, artist: string | undefined) => goToDiscover([artist, title].filter(Boolean).join(' '));

/** Of two that fit alike the lower goes first: an album may be named after a song of its own that came out alone. */
const alone = (type: string | null) => ['ep', 'single'].indexOf(type?.toLowerCase() ?? '') + 1;

/**
 * The album outside the library of that title and artist. The title as it is written goes before one that names an
 * edition, then the same artist before one whose name holds the other, then an album before an EP before a single.
 */
async function outsideAlbumOf(title: string, artist: string): Promise<FoundAlbum | undefined> {
    const who = folded(artist);
    if (!who) return undefined;
    const { albums } = await search(`${artist} ${title}`, { quiet: true, from: ['albums'] });
    const fits = albums.flatMap((album) => {
        const by = folded(album.artist ?? album.ref.target.creator ?? '');
        const exact = folded(album.title) === folded(title);
        if (!by || !(by.includes(who) || who.includes(by))) return [];
        if (!exact && folded(plain(album.title)) !== folded(plain(title))) return [];
        return [{ album, rank: (exact ? 0 : 100) + (by === who ? 0 : 10) + alone(album.type) }];
    });
    return fits.sort((a, b) => a.rank - b.rank)[0]?.album;
}

/** Opens the page of an album the library lacks, or searches for it when it is not found. */
export const openOutside = (title: string, artist: string | undefined, art: string | null) =>
    onceKnown(outsideAlbumOf(title, artist ?? ''), (found) => {
        const id = found?.ref.target.ids.youtubeAlbumId ?? found?.ref.target.ids.mbid;
        if (!found || !id) return find(title, artist);
        goToOutsideAlbum({ id, title: found.title, artist: found.ref.target.creator ?? artist ?? '', cover_url: artUrl(art ?? found.art) ?? undefined });
    });

/** The id here of an album of the server's library. */
export const ownAlbum = (ref: MediaRef, title: string, artist: string, $tracks: Track[], $albums: Album[]) =>
    $tracks.find((t) => t.album_id && t.cover_url === `auralis-cover://${refKey(ref)}`)?.album_id ??
    $albums.find((a) => plain(a.name) === plain(title) && plain(a.artist ?? '') === plain(artist))?.id;

export const top = derived(
    [period, lists.halfYear.value, lists.all.value, tracks, albums],
    ([p, half, all, $tracks, $albums]): { songs: PlayedSong[]; albums: PlayedAlbum[] } | null => {
        const got = p === 'all' ? all : half;
        if (!got) return null;
        const own = new Map($tracks.flatMap((t) => (t.external_id ? [[t.external_id, t] as const] : [])));
        return {
            songs: once(got.songs.map((song) => {
                const key = song.ref ? refKey(song.ref) : `${song.title}\n${song.artists[0]}`;
                const { ref, duration } = song;
                const track = ref && (own.get(key) ?? songTrack({ ...song, ref, duration: duration ?? 0, availability: { kind: 'streamable' } }));
                return { ...song, key, track };
            }), ({ key }) => key),
            albums: once(got.albums.map((album) => {
                const mine = album.ref && ownAlbum(album.ref, album.title, album.artist, $tracks, $albums);
                return {
                    ...album, key: `${album.title}\n${album.artist}`,
                    open: () => (mine ? goToAlbumDetail(mine) : void openOutside(album.title, album.artist, album.art)),
                };
            }), ({ key }) => key),
        };
    },
);

export const lookFor = (song: TopSong) => find(song.title, song.artists[0]);
