/** `1:02:03`, or `2:03` under an hour. */
export function clock(seconds: number): string {
    const s = Math.max(0, Math.floor(seconds));
    const two = (n: number) => String(n).padStart(2, '0');
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
}

/** `8 h 5 min`, for a length read rather than counted. */
export function length(seconds: number | null): string {
    if (!seconds) return '';
    const minutes = Math.max(1, Math.round(seconds / 60));
    const h = Math.floor(minutes / 60);
    return [h && `${h} h`, minutes % 60 && `${minutes % 60} min`].filter(Boolean).join(' ');
}

export const day = (ms: number | null) =>
    ms ? new Date(ms).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }) : '';

/** A description's words, without the HTML that feeds put in it. */
export const words = (html: string | null | undefined) =>
    html ? (new DOMParser().parseFromString(html, 'text/html').body.textContent ?? '').trim() : '';

/** `734003200` as `700 MB`. */
export function bytes(n: number): string {
    const units = ['B', 'kB', 'MB', 'GB', 'TB'];
    let i = 0;
    while (n >= 1000 && i < units.length - 1) {
        n /= 1000;
        i++;
    }
    return `${n < 10 && i > 2 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}
