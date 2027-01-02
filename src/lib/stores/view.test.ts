import { get } from 'svelte/store';
import { expect, it } from 'vitest';
import type { FoundShow } from '$lib/auralis/api';
import { becomeItem, currentView, goBack, goToDiscover, goToShow } from './view';

it('a podcast that arrives takes the place of its page outside, so Back goes to the search', () => {
    goToDiscover('books');
    goToShow({ ref: { target: { ids: { itunesId: '1' } } } } as unknown as FoundShow);
    becomeItem('abs:1');
    expect(get(currentView)).toEqual({ type: 'item', itemKey: 'abs:1' });
    goBack();
    expect(get(currentView)).toEqual({ type: 'discover', query: 'books' });
});
