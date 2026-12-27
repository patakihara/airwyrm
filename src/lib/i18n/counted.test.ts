import { get } from 'svelte/store';
import { addMessages, init } from 'svelte-i18n';
import { describe, expect, it } from 'vitest';
import en from './locales/en.json';
import { counted } from './counted';

describe('how many a list has', () => {
    it('is said of one as of one, on every tab', () => {
        addMessages('en', en);
        init({ initialLocale: 'en', fallbackLocale: 'en' });
        const keys = ['common.tracks', 'sidebar.albums', 'sidebar.artists', 'sidebar.playlists', 'auralis.podcasts', 'auralis.audiobooks', 'auralis.requests'];
        const words = (n: number) => keys.map((key) => get(counted)(n, key));
        expect(words(1)).toEqual(['1 Track', '1 Album', '1 Artist', '1 Playlist', '1 Podcast', '1 Audiobook', '1 Request']);
        expect(words(2)).toEqual(['2 Tracks', '2 Albums', '2 Artists', '2 Playlists', '2 Podcasts', '2 Audiobooks', '2 Requests']);
    });
});
