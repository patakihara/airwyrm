/**
 * The top of Home: the tiles, and Jump Back In. Auralis says what is in them, from all that was played there and
 * before. Signed out, or when it never answered, the tiles are the albums played most on this device.
 */
import { derived, get } from 'svelte/store';
import type { Album, AlbumWithCount } from '$lib/api/tauri';
import { currentAlbumId, currentTrack } from '$lib/stores/player';
import { topAlbums } from '$lib/stores/activity';
import { albums, tracks } from '$lib/stores/library';
import { homeLayout } from '$lib/stores/homeLayout';
import { goToAlbumDetail, goToItem } from '$lib/stores/view';
import { byline, home, refKey, session, type Card, type HomeCard } from './api';
import { kept } from './kept';
import { playingKey } from './play';
import { openOutside, ownAlbum } from './top';

type Home = { quick: HomeCard[]; forgotten: HomeCard[] };

export interface Tile {
    key: string;
    kind: HomeCard['kind'];
    title: string;
    sub: string | null;
    art: string | null;
    progress: number | null;
    /** The album in the library here. An album with none can only be looked for. */
    album: Album | null;
    /** The book or podcast. */
    card: Card | null;
    /** Whether it is what plays now, or is paused. */
    here: boolean;
    open: () => void;
}

const KEY = 'airwyrm_home';
/** The last answer, so that Home has its top at once and without a connection. It is only for who it was given to. */
const last = {
    who: () => `${get(session).username} ${get(session).server}`,
    read(): Home | null {
        try {
            const { who, home } = JSON.parse(localStorage.getItem(KEY) ?? 'null') ?? {};
            return who === last.who() ? home : null;
        } catch {
            return null;
        }
    },
    write(home: Home) {
        try {
            localStorage.setItem(KEY, JSON.stringify({ who: last.who(), home }));
        } catch (e) {
            console.warn('[Auralis] Home was not kept:', e);
        }
    },
};

const feed = kept('top of Home', 5 * 60_000, async () => {
    const got = await home();
    last.write(got);
    return got;
});
export const loadHome = feed.load;

let signedIn = false;
session.subscribe((s) => {
    if (signedIn && !s.signed_in) localStorage.removeItem(KEY);
    signedIn = s.signed_in;
});

const answer = derived([session, feed.value], ([s, got]) => (s.signed_in ? (got ?? last.read()) : null));

const albumTile = (album: Album): Omit<Tile, 'here'> => ({
    key: `album ${album.id}`, kind: 'album', title: album.name, sub: album.artist, art: null, progress: null,
    album, card: null, open: () => goToAlbumDetail(album.id),
});

const lists = derived([answer, tracks, albums], ([got, $tracks, $albums]) => {
    const tile = (card: HomeCard): Omit<Tile, 'here'> => {
        const { ref, kind, title, sub, art, progress } = card;
        if (kind === 'album') {
            const id = ref && ownAlbum(ref, title, sub ?? '', $tracks, $albums);
            const album = $albums.find((a) => a.id === id);
            return album ? { ...albumTile(album), art } : {
                key: `${title}\n${sub}`, kind, title, sub, art, progress, album: null, card: null, open: () => void openOutside(title, sub ?? undefined, art),
            };
        }
        const key = refKey(ref!);
        return { key, kind, title, sub, art, progress, album: null, card: { ...card, kind, ref: ref! }, open: () => goToItem(key) };
    };
    // Two of the server's albums can be one here, such as the discs of one.
    const once = (cards: HomeCard[]) => [...new Map(cards.map(tile).map((t) => [t.key, t])).values()];
    return got && { quick: once(got.quick), forgotten: once(got.forgotten) };
});

const now = derived([playingKey, currentAlbumId, currentTrack], ([key, album, track]) => (tile: Omit<Tile, 'here'>): boolean =>
    tile.album ? tile.album.id === album
        : tile.kind === 'show' ? key !== null && [tile.title, byline(tile.title, true)].includes(track?.artist ?? null)
            : tile.card !== null && tile.key === key);

/** Whether the top is made here: signed out, or the server had no answer and none is kept, as from an older one. */
export const madeHere = derived([lists, session, feed.going], ([got, s, going]) => !got && (!s.signed_in || going === 'failed'));

/** The tiles. */
export const quick = derived([lists, madeHere, topAlbums, now], ([got, here, top, isNow]): Tile[] => {
    const own = here ? top.slice(0, 6).map(({ album }: AlbumWithCount) => albumTile(album)) : [];
    return (got?.quick ?? own).map((tile) => ({ ...tile, here: isNow(tile) }));
});

/** What was much played or begun, and then left; null when Auralis has not said. */
export const forgotten = derived([lists, now], ([got, isNow]): Tile[] | null =>
    got && got.forgotten.map((tile) => ({ ...tile, here: isNow(tile) })));

/** What was begun and is shown in Jump Back In, unless that is hidden. */
export const inJumpBackIn = derived([lists, homeLayout], ([got, sections]) =>
    new Set(sections.some(({ id, visible }) => id === 'recent' && visible) ? got?.forgotten.map(({ key }) => key) : []));

/** What a tile's own button does: play, pause, or open the page of what the library lacks. */
export const tileIcon = (tile: Tile, playing: boolean) =>
    (!tile.album && !tile.card ? 'disc' : tile.here && playing ? 'pause' : 'play');
export const tileWords = (tile: Tile, playing: boolean, t: (key: string) => string) =>
    t({ disc: 'main.openAlbum', pause: 'common.pause', play: 'common.play' }[tileIcon(tile, playing)]);
