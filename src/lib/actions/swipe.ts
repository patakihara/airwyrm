/** Tells of a swipe to a side with one finger, unless something under it scrolls or is dragged that way itself. */

/** What Android takes for its own way back begins this near the screen's edge. */
const EDGE = 24;
const FAR = 60;
const LONG = 600;

const TAKES = 'input, textarea, [draggable="true"], [data-no-swipe], .drag-handle';

export interface Swipe {
    /** -1 is to what lies on the left, for a finger that goes right. */
    onSwipe: (to: 1 | -1) => void;
    /** Whether what the finger began on has that way for itself. */
    taken?: (from: Element, to: 1 | -1) => boolean;
}

function scrolls(from: Element, within: Element): boolean {
    for (let one: Element | null = from; one && one !== within; one = one.parentElement) {
        if (one.scrollWidth > one.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(one).overflowX)) return true;
    }
    return false;
}

export function swipe(node: HTMLElement, does: Swipe) {
    let began: { x: number; y: number; at: number; on: Element } | null = null;

    function start(e: TouchEvent) {
        began = null;
        const [touch] = e.touches;
        const on = e.target as Element;
        if (e.touches.length !== 1 || touch.clientX < EDGE || touch.clientX > window.innerWidth - EDGE) return;
        if (on.closest(TAKES) || scrolls(on, node)) return;
        began = { x: touch.clientX, y: touch.clientY, at: e.timeStamp, on };
    }

    function end(e: TouchEvent) {
        const from = began;
        began = null;
        const [touch] = e.changedTouches;
        if (!from || !touch || e.touches.length || e.timeStamp - from.at > LONG) return;
        const x = touch.clientX - from.x;
        if (Math.abs(x) < FAR || Math.abs(x) < 2 * Math.abs(touch.clientY - from.y)) return;
        const to = x < 0 ? 1 : -1;
        if (!does.taken?.(from.on, to)) does.onSwipe(to);
    }

    const stop = () => (began = null);
    node.addEventListener('touchstart', start, { passive: true });
    node.addEventListener('touchend', end, { passive: true });
    node.addEventListener('touchcancel', stop, { passive: true });
    return {
        update: (next: Swipe) => (does = next),
        destroy() {
            node.removeEventListener('touchstart', start);
            node.removeEventListener('touchend', end);
            node.removeEventListener('touchcancel', stop);
        },
    };
}
