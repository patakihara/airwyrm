/** The tap on a notification of a new episode, which opens the episode's page (`AuralisNews.kt`). */
import { mobileSearchOpen } from '$lib/stores/mobile';
import { clearSearch } from '$lib/stores/search';
import { closeFullScreen, contextMenu, isQueueVisible } from '$lib/stores/ui';
import { goToItem } from '$lib/stores/view';

declare global {
    interface Window {
        AndroidNews?: { take(): string | null };
        /** Called once a notification was tapped. */
        __auralisOpenNews?: () => void;
    }
}

function open(): void {
    const episode = window.AndroidNews?.take();
    if (!episode) return;
    // whatever lies over the page
    contextMenu.update((menu) => ({ ...menu, visible: false }));
    isQueueVisible.set(false);
    closeFullScreen();
    mobileSearchOpen.set(false);
    clearSearch();
    goToItem(episode);
}

/** From now on a tap opens its episode, and so does the one that started the app. */
export function initNews(): void {
    if (!window.AndroidNews) return;
    window.__auralisOpenNews = open;
    open();
}
