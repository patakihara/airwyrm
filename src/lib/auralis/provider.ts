/**
 * Auralis among Audion's providers while signed in: what Discover finds songs and albums with, and what streams
 * them. As a stream provider it also plays what others only name, such as a chart's or a MusicBrainz album's songs.
 */
import type { Track } from '$lib/api/tauri';
import {
    globalProviders, type MetadataAlbumItem, type MetadataProvider, type MetadataSearchResult, type MetadataTrackItem, type StreamProvider,
} from '$lib/plugins/providers';
import { artUrl, outsideAlbum, refKey, search, session, type FoundSong } from './api';
import { artPath, AURALIS, streamUrl, trackPath } from './paths';

const NAME = 'Auralis';

/** A number below zero is a track that is in no library; it stays the same for the same song. */
function songId(key: string): number {
    let h = 5381;
    for (let i = 0; i < key.length; i++) h = ((h << 5) + h + key.charCodeAt(i)) >>> 0;
    return -(h % 899_999_999) - 100_000_000;
}

export function songTrack(song: FoundSong): Track {
    const key = refKey(song.ref);
    return {
        id: songId(key),
        path: trackPath(key),
        title: song.title,
        artist: song.artists.join(', ') || null,
        artists: [...new Set(song.artists)],
        album: song.album,
        track_number: null,
        duration: song.duration,
        album_id: null,
        format: null,
        bitrate: null,
        cover_url: artPath(song.art),
        source_type: AURALIS,
        external_id: key,
    } as Track;
}

const trackItem = (s: FoundSong): MetadataTrackItem => ({
    id: refKey(s.ref), external_id: refKey(s.ref), title: s.title, artist: s.artists.join(', '), duration: s.duration,
    album: s.album ?? undefined, cover_url: artPath(s.art) ?? undefined, source_type: AURALIS, provider_id: AURALIS,
});

/** An album from outside the library as Discover shows one, and what asks for it, unless the library holds it. */
export async function albumPage(id: string, title?: string, artist?: string) {
    const { album, songs } = await outsideAlbum(id, title, artist);
    const page: MetadataAlbumItem = {
        id, title: album?.title ?? title ?? '', artist: album?.artist ?? artist ?? '', year: album?.year ?? undefined,
        release_type: album?.type ?? undefined, cover_url: artUrl(album?.art ?? null) ?? undefined,
        source_type: AURALIS, provider_id: AURALIS,
        tracks: songs.map((song, i) => ({ ...trackItem(song), track_number: i + 1 })),
    };
    return { page, ref: album?.ref ?? null };
}

const metadata: MetadataProvider = {
    id: AURALIS,
    name: NAME,
    async search(query, type = 'all'): Promise<MetadataSearchResult> {
        const all = type === 'all';
        const got = await search(query, { quiet: true, from: all ? ['songs', 'albums'] : [type === 'album' ? 'albums' : 'songs'] });
        return {
            tracks: all || type === 'track'
                ? got.songs.map(trackItem)
                : [],
            albums: all || type === 'album'
                ? got.albums.map((a) => ({
                    id: a.ref.target.ids.youtubeAlbumId ?? a.ref.target.ids.mbid ?? a.title, title: a.title, artist: a.artist ?? '', year: a.year ?? undefined,
                    release_type: a.type ?? undefined, cover_url: artUrl(a.art) ?? undefined, source_type: AURALIS, provider_id: AURALIS,
                }))
                : [],
            artists: [],
        };
    },
    getAlbum: async (id) => (await albumPage(id)).page,
};

const plain = (s: string) => s.toLowerCase().normalize('NFKD').replace(/\p{M}/gu, '').replace(/\(.*?\)|\[.*?\]/g, ' ')
    .replace(/[^\p{L}\p{N}]+/gu, ' ').trim();

/** Whether a song found is the one looked for: its title, and one of its artists. */
function same(wanted: { title: string; artist?: string }, title: string, artists: string[]): boolean {
    if (plain(title) !== plain(wanted.title)) return false;
    const by = plain(wanted.artist ?? '');
    return !by || artists.some((a) => plain(a) && (by.includes(plain(a)) || plain(a).includes(by)));
}

const stream: StreamProvider = {
    id: AURALIS,
    name: NAME,
    getStream: async (key) => streamUrl(trackPath(key)),
    async resolveByQuery(track) {
        if (typeof track === 'string') return null;
        const got = await search([track.title, track.artist].filter(Boolean).join(' '), { quiet: true, songs: true });
        const own = got.results.find((r) => r.kind === 'track' && same(track, r.title, r.creators));
        const song = own ?? got.songs.find((s) => same(track, s.title, s.artists));
        return song ? streamUrl(trackPath(refKey(song.ref))) : null;
    },
};

export function initAuralisProvider(): void {
    let on = false;
    session.subscribe(({ signed_in }) => {
        if (signed_in === on) return;
        on = signed_in;
        if (on) {
            globalProviders.registerMetadataProvider(metadata, AURALIS);
            globalProviders.registerStreamProvider(stream, AURALIS);
        } else {
            globalProviders.unregisterMetadataProvider(AURALIS, AURALIS);
            globalProviders.unregisterStreamProvider(AURALIS, AURALIS);
        }
    });
}
