/** What the person asked to play last, for a tap that has to wait before it plays. */
let last = 0;
let goesOn = false;

/** Says that something is asked for. Answers a check of whether it is still the last. */
export function askToPlay(): () => boolean {
    const mine = goesOn ? last : ++last;
    return () => mine === last;
}

/** Goes on with what was asked for before: what `does` plays is not newly asked for. */
export function goOn<T>(does: () => T): T {
    const before = goesOn;
    goesOn = true;
    try {
        return does();
    } finally {
        goesOn = before;
    }
}
