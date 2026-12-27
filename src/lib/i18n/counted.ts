/** How many a list has, in words: "1 Album", "2 Albums". */
import { derived } from 'svelte/store';
import { _, locale } from 'svelte-i18n';

/** `key` names them as the list's tab does. What one of them is called is only known in English. */
export const counted = derived([_, locale], ([$_, $locale]) => (n: number, key: string) => {
    const isOne = n === 1 && !!$locale?.startsWith('en');
    return `${n} ${$_(isOne ? `one.${key.split('.').pop()}` : key)}`;
});
