# airwyrm: the plan

airwyrm is a fork of [Audion](https://github.com/dupitydumb/Audion): one player for music, podcasts and
audiobooks. It talks only to [Auralis](https://github.com/patakihara/curly-spoon), the backend.

## Decided

- **Auralis stays independent.** Search, requests, recommendations and listening positions live there, and
  nothing in it depends on airwyrm. airwyrm adds screens and player features.
- **airwyrm replaces Auralis's own Android app** (Sofia, 23 December 2026). Auralis's website stays.
- **Browse follows Auralis's own design:** the Discovery section and milestone M4 of its `docs/plan`.
- **The Android app id is `io.github.patakihara.player`.** It never changes, as a new id means reinstalling.
  The app's name is `app_name` in `strings.xml`.

## Working rule

Auralis's Android app is left alone until airwyrm does what it does. It is retired only after that.

## Steps

Sofia has approved steps 1 and 2. Each later step waits for a yes.

1. **Release Auralis** with requests. This happens in the Auralis repo.
2. **A plain airwyrm on the phone,** built and signed by `.github/workflows/fork-android.yml`.
3. **Sign in and play** music, books and podcasts from Auralis, with chapters and positions saved back.
4. **Search and requests** for all three: progress, and the choice of a release when Auralis is not sure.
5. **First Browse** (from M4): Up next, quick picks, and shelves of things not in the library, each card with
   its reason. They start from ready-made "people also liked" lists, ranked simply.
6. **Playback speed.** The native engine has none, and it tracks the position by the clock, so both change.
7. **Android Auto:** Books and Podcasts tabs, and 30-second skips.
8. **Smarter Browse** (the rest of M4): listening history, previews, and learning from skips and finishes.

## Learned from the trial plugin

- A plugin's `player.seek` takes a fraction of the track, not seconds.
- A seek in the first second of a stream can leave the native engine stuck at zero. Waiting until playback
  has passed one second avoids it.
- Seeking inside an 8-hour file streamed over HTTP works.
- Audion's own network layer refuses private addresses, so a server needs a public https name.

## Keeping up with Audion

New code goes in its own files where it can. Audion is merged at its releases, not at every commit.
