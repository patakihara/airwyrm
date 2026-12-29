/**
 * What a track of Auralis's in Audion's library has for a path, `auralis://<ref>`, and for a cover,
 * `auralis-cover://<ref>` or `auralis-cover://<path on the server>`. These turn them into addresses, which hold until the app closes.
 */
import { get } from 'svelte/store';
import { session } from './api';

/** What `source_type` says on a track from here. */
export const AURALIS = 'auralis';
const TRACK = 'auralis://';
const COVER = 'auralis-cover://';

/** The address an `auralis://` path plays from now. Any other path is its own answer. */
export function streamUrl(path: string): string {
    if (!path.startsWith(TRACK)) return path;
    const { signed_in, media_base } = get(session);
    if (!signed_in) throw new Error('Sign in to Auralis to play this');
    const item = path.slice(TRACK.length);
    return `${media_base}/api/media/${item}/tracks/0?item=${item}&at=0`;
}

/** Whether it is a book's or an episode's ref, and no song's. */
export const isSpokenKey = (key: string) => !/^(jellyfin|ytmusic):/.test(key);

/** Whether it is an episode of a podcast that is not followed, which plays from that one's feed. The podcast has no page. */
export const isFromFeed = (key: string) => key.startsWith('abs:feed-');

export const trackPath = (item: string) => `${TRACK}${item}`;

/** Whether `track` is an episode put in Audion's queue, which is asked for once it is reached. */
export const isQueuedEpisode = (track: { spoken?: boolean; path?: string | null; external_id?: string | null }) =>
    !!track.spoken && !!track.path?.startsWith(TRACK) && !!track.external_id?.includes('#');

/** What keeps an address the server gave for a picture, such as a streamed song's. */
export const artPath = (art: string | null) => (art ? `${COVER}${art}` : null);

/** Where on the server the picture is. */
export function coverPath(cover: string): string {
    const of = cover.slice(COVER.length);
    return of.startsWith('/') ? of : `/api/media/${of}/art`;
}

export function coverUrl(cover: string): string | null {
    const { signed_in, media_base } = get(session);
    return signed_in ? `${media_base}${coverPath(cover)}` : null;
}

export const isCover = (url: string | null | undefined): url is string => !!url?.startsWith(COVER);
