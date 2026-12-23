# airwyrm: the plan

airwyrm is a fork of [Audion](https://github.com/dupitydumb/Audion): one player for music, podcasts and
audiobooks. It talks only to [Auralis](https://github.com/patakihara/curly-spoon), the backend.

## Decided: airwyrm is the only Android app, and Auralis the only backend

- **Auralis stays independent.** Search, requests, recommendations and listening positions live there, and
  nothing in it depends on airwyrm. airwyrm adds screens and player features.
- **airwyrm replaces Auralis's own Android app** (Sofia, 23 December 2026). Auralis's website stays.
- **The old app stays until airwyrm does what it does.** It is retired only after that.
- **Browse, the pages that recommend things not in the library, follows Auralis's design:** the Discovery section and milestone M4 of its `docs/plan`.
- **The Android app id is `io.github.patakihara.player`.** It never changes, as a new id means reinstalling.
  The app's name is `app_name` in `strings.xml`.

## Steps: from a plain app on the phone to one that learns what its listener likes

Steps 1 to 4 are built; Sofia approved 1 to 3 beforehand. Each later step waits for a yes.

1. **Release Auralis** with requests. This happens in the Auralis repo.
2. **A plain airwyrm on the phone,** built and signed by `.github/workflows/fork-android.yml`.
   Droid-ify offers each release from Auralis's own source, whose `fdroid-index.yml` looks for one every hour.
3. **Sign in and play** music, books and podcasts from Auralis, with chapters and positions saved back.
4. **Search and requests** for all three: progress, and the choice of a release when Auralis is not sure.
5. **First Browse** (from M4): Up next, quick picks, and shelves of things not in the library, each card with
   its reason. They start from ready-made "people also liked" lists, ranked simply.
6. **Playback speed.** The native engine has none, and it tracks the position by the clock, so both change.
7. **Android Auto:** Books and Podcasts tabs, and 30-second skips.
8. **Smarter Browse** (the rest of M4): listening history, previews, and learning from skips and finishes.

## Step 3: how signing in, playing and saving the position work

- **The app's side is `src/lib/auralis/`,** shown as the Listen tab. The Rust side is `src-tauri/src/auralis.rs`,
  which holds the token and never gives it to the pages.
- **Signing in** opens the browser, which returns through an `auralis://auth/callback` link. That is the old
  app's link too, so with both installed Android asks which one opens it.
- **Audio and covers load from `http://127.0.0.1:<port>/<secret>/api/media/...`,** a small server inside the app that adds
  the token. The engine, the webview and the notification can each load only a plain address.
- **The position comes from the engine, not from the page,** as Android may stop the page while the screen is off. It is
  sent every 15 seconds, and at once on a pause, a jump or a change of item.
- **A book or episode always starts from the server's position,** even after a restart of the app.
- **The server's address** comes from the repository secret `AURALIS_SERVER` at build time. The repo never names it.
- **Changes to Audion's engine:** it seeks by seconds; it keeps its place when it reopens the output after a
  pause of a minute; and a file it saved on disk no longer shows a stopped clock.
- **Changes to its Android side:** earbuds' play and pause keys work, and their Next moves one chapter, not two steps.

## Step 4: how searching and requesting work

- **One search field on the Listen tab,** `Search.svelte`, asks Auralis for everything at once: what the library has, songs
  that stream, and albums, books and podcasts to request. Audion's own search, which knows only the phone's
  files, is hidden there.
- **A tap** opens what the library has, and plays a song. "Add" keeps a streamed song in the library.
- **`requests.ts` holds what was asked for.** It is read again every 4 seconds while a page shows it and something moves,
  so a row in the search and the Requests tab always say the same.
- **The Requests tab** shows progress, and offers to choose a release, try again or cancel. The number on it
  counts the requests that wait for a choice.
- **Spotify playlists** can be imported only on Auralis's website.
- **Change to Audion's engine:** it knew Opus only by a file's extension, which an Auralis address lacks. Now it also
  tries Opus when the codec is refused.
- **Known fault:** a jump into the last few seconds of a streamed song ends it. The engine's WebM reader stops there
  after such a jump, though playing through to the end works.

To try a change on a Linux computer without Rust, run "Fork desktop test build", then its program next to
`npm run dev`, against `pnpm --filter @auralis/server e2e:serve` in the Auralis repo.

## Seeking and server addresses: what a trial plugin showed

Before the fork, a small Audion plugin played books, podcasts and albums from public demo servers.

- A plugin's `player.seek` takes a fraction of the track, not seconds.
- A seek in the first second of a stream can leave the native engine stuck at zero. Waiting until playback
  has passed one second avoids it.
- Seeking inside an 8-hour file streamed over HTTP works.
- Audion's own network layer refuses private addresses, so a server needs a public https name.

## Keeping up with Audion: merge its releases, not every commit

New code goes in its own files where it can, so each merge stays small.
