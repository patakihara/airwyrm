/** The pictures Jellyfin has of the library's artists, by name. */
import { derived } from 'svelte/store';
import { artUrl, artistPictures } from './api';
import { kept } from './kept';

const pictures = kept('artist pictures', 10 * 60_000, artistPictures);
export const loadPictures = pictures.load;

const fold = (name: string) => name.trim().normalize('NFKC').toLowerCase();

/** An artist's picture, or null where the library has none. It holds until the app closes, so nobody saves it. */
export const pictureOf = derived(pictures.value, (all) => {
    const art = new Map((all ?? []).map((a) => [fold(a.name), a.art]));
    return (name: string | null | undefined): string | null => (name ? artUrl(art.get(fold(name))) : null);
});
