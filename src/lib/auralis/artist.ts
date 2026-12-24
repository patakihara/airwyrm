/** What an artist has outside the library: songs that stream, and releases to ask for. */
import type { MbDiscographyItem } from '$lib/api/tauri';
import { search, type FoundAlbum, type SearchAnswer } from './api';

/** A name or a title as it is compared: without case, accents, spaces or marks. */
export const folded = (s: string) =>
    s.normalize('NFKD').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '') || s.trim().toLowerCase();

/** The songs outside the library that name this artist among theirs. */
export async function songsBy(name: string): Promise<SearchAnswer> {
    const got = await search(name, { quiet: true, songs: true });
    const who = folded(name);
    return { ...got, songs: got.songs.filter((s) => s.artists.some((a) => folded(a) === who)) };
}

/** Releases as the rows that ask for them take them, without those named in `have`. */
export function toAskFor(artist: string, releases: MbDiscographyItem[], have: string[]): SearchAnswer {
    const owned = new Set(have.map(folded));
    const albums: FoundAlbum[] = releases
        .filter((r) => !owned.has(folded(r.title)))
        .map((r) => ({
            ref: { medium: 'album', target: { title: r.title, creator: artist, ids: { mbid: r.mbid } } },
            title: r.title, artist: null, year: Number(r.year) || null, type: r.release_type.toLowerCase(),
            art: r.cover_url, status: null, progress: null, item: null,
        }));
    return { query: artist, results: [], books: [], albums, podcasts: [], songs: [], playlists: [], streaming: 'ok' };
}
