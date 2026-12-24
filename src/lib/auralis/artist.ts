/** What an artist has outside the library: songs that stream, and releases to ask for. */
import { artistAlbums, search, type FoundAlbum, type SearchAnswer } from './api';

/** A name or a title as it is compared: without case, accents, spaces or marks. */
export const folded = (s: string) =>
    s.normalize('NFKD').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '') || s.trim().toLowerCase();

/** The songs outside the library that name this artist among theirs. */
export async function songsBy(name: string): Promise<SearchAnswer> {
    const got = await search(name, { quiet: true, from: ['library', 'songs'] });
    const who = folded(name);
    return { ...got, songs: got.songs.filter((s) => s.artists.some((a) => folded(a) === who)) };
}

/** What this artist released that the library lacks. */
export const releasesOf = async (name: string): Promise<FoundAlbum[]> =>
    (await artistAlbums(name)).map((a) => ({ ...a, artist: null }));

/** Releases as the rows that ask for them take them, without those named in `have`. */
export function toAskFor(artist: string, releases: FoundAlbum[], have: string[]): SearchAnswer {
    const owned = new Set(have.map(folded));
    const albums = releases.filter((r) => !owned.has(folded(r.title)));
    return { query: artist, best: null, results: [], books: [], albums, podcasts: [], songs: [], artists: [], playlists: [], streaming: 'ok' };
}
