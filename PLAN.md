# Airwyrm: the plan

Airwyrm is a fork of [Audion](https://github.com/dupitydumb/Audion): one player for music, podcasts and
audiobooks. It talks only to [Auralis](https://github.com/patakihara/curly-spoon), the backend.

## Decided: Airwyrm is the only Android app, and Auralis the only backend

- **Auralis stays independent.** Search, requests, recommendations and listening positions live there, and
  nothing in it depends on Airwyrm. Airwyrm adds screens and player features.
- **Airwyrm replaces Auralis's own Android app** (Sofia, 23 December 2026). Auralis's website stays.
- **The old app stays until Airwyrm does what it does.** It is retired only after that.
- **Browse, the pages that recommend things not in the library, follows Auralis's design:**
  the Discovery section and milestone M4 of its `docs/plan`.
- **The Android app id is `io.github.patakihara.player`.** It never changes, as a new id means reinstalling.
  The app's name is `app_name` in `strings.xml`.

## Decided: Windows gets the same app, and the web gets none (Sofia, 24 December 2026)

- `fork-windows.yml` builds the installer after each Android release, or by hand. The newest is always
  `airwyrm-setup.exe` on the release tagged `desktop`, and installed apps update themselves from there.
- What differs from Audion on Windows is in `src-tauri/tauri.airwyrm.conf.json`.
- It stays light: what replaces this app later is meant to run on every platform.

## Decided: what each tab is for (Sofia, 23 December 2026)

- **Home is for browsing and recommendations.** It is Audion's Home with more shelves, and a priority, not an extra.
- **Library is music, audiobooks and podcasts,** with the requests that are on their way.
- **Discover is the search:** what the library has, and what it lacks, to play, request or follow.
- The tabs stand in that order, then Plugins. The app starts on Home. There is no Listen tab.
- **What is new follows Audion:** its cards, rows, menus, sheets and empty states, with no look of its own.

## Decided: build on Audion's own screens and data first (Sofia, 23 December 2026)

A new screen or store is only for what Audion has no place for. A merge that is harder for it is accepted.

## Decided: Auralis does the work, so that another app can take its place (Sofia, 24 December 2026)

Sofia may go back to an app of their own design later. So Auralis serves the content and works things out, behind an API
that any app can use, and Airwyrm only draws it.

- **Auralis says what Home has:** its rows and their order, the recommendations, what was played most and artist pictures.
- **The search and MusicBrainz lookups move there too,** and so does the queue while there is a connection.
- **The app keeps what belongs to the phone:** the rows a person hid or moved, what it last played and pinned, its
  downloads, and playing without a connection.

## Decided: no favourites (Sofia, 24 December 2026)

Airwyrm shows no hearts and no Liked Songs, and Auralis gets no favourites. `src/lib/hearts.ts` hides them, so Audion's
updates still merge. What was liked stays saved.

## Decided: plays from a private Spotify session stay out for good (Sofia, 24 December 2026)

The imported history leaves them out.

## Steps: from a plain app on the phone to one that learns what its listener likes

1. **Release Auralis** with requests. Built.
2. **A plain Airwyrm on the phone,** built and signed by `.github/workflows/fork-android.yml`. Built.
   Droid-ify offers each release from Auralis's own source, whose `fdroid-index.yml` looks for one every hour.
3. **Sign in and play** music, books and podcasts from Auralis, with chapters and positions saved back. Built.
4. **Search and requests** for all three: progress, and the choice of a release when Auralis is not sure. Built.
5. **First Browse,** in two releases:
   1. **Home, Library and Discover hold what Auralis has,** and the Listen tab goes. Built.
   2. **Shelves on Home that recommend** (from M4): Up next, quick picks, and things not in the library, each card
      with its reason. They start from ready-made "people also liked" lists, ranked simply. Customize lists them too. Built.
6. **Skips by time and playback speed,** which Sofia asked for on 24 December 2026. Built. An episode's next one
   follows by itself, whatever Autoplay says, in the order chosen on the podcast's page, which Auralis keeps; episodes can be
   added to the queue, and play first.
7. **Home learns from the songs played:** Auralis is told of each, with how much was heard. The coordinating Claude session
   decided this on 24 December 2026, on this thread's advice; Sofia has not been asked. Built.
8. **Android Auto:** Books and Podcasts tabs.
9. **Auralis keeps its own podcast history,** filled from the Spotify export too, so that episodes of a show not in Audiobookshelf
   count: they come finished when the show is added, and recommendations know them. Sofia said yes on 24 December 2026. It comes after
   the server's queue and the matching of the imported songs.
10. **Smarter Browse** (the rest of M4): previews, which songs go together, and a score for the picks.

Steps 8 and 10 wait for a yes.

## How Auralis fits into Audion

- **The app's side is `src/lib/auralis/`,** and the Rust side `src-tauri/src/auralis.rs`, which holds the token and never
  gives it to the pages.
- **Signing in is in Settings, under Library,** next to Subsonic. An empty Home, Library or Discover offers it too.
  It opens the browser, which returns through an `auralis://auth/callback` link. That is the old app's link too, so
  with both installed Android asks which one opens it.
- **Music is copied into Audion's own database** (`auralis/library.rs`), so it is in every list with the phone's own files. It
  is copied after sign-in, at start, on a return after ten minutes and when a request arrives. A song that left the
  server leaves here, and signing out removes them all. A song's path is `auralis://<ref>`, made an address only when it plays.
- **What Home recommends is Auralis's:** `picks.ts` reads the shelves `GET /api/feed/shelves` composes. A song plays; a
  book or a podcast is asked for from its card. Its music
  shelves start from the songs played here and elsewhere, or from the albums owned.
- **Books and podcasts are not in that database,** as they are no songs to shuffle. `spoken.ts` reads them from Auralis for
  Library, for Home's shelves, and for Continue Listening, which begins with what the server says is under way.
- **Discover asks Auralis** (`found.ts`). Under All it shows one ranking of every kind, best first, just as Auralis orders it
  (`BestRows.svelte`), once it is whole, so no row moves under a finger. The other tabs hold one kind each. MusicBrainz is asked for artists, whose
  albums can be requested and whose songs play through Auralis (`provider.ts`). Without anything to play or request
  them by, it is not asked.
- **An artist has one page,** `ArtistDetail.svelte`, wherever it is opened from: what the library has first, then songs that
  stream (`artist.ts`) and MusicBrainz's releases to request. MusicBrainz takes one request a second and is often busy, so
  every request to it goes through `mb_send` in `musicbrainz.rs`, which waits its turn and asks again.
- **`requests.ts` holds what was asked for.** It is read again every 4 seconds while a page shows it and something moves,
  so Discover and Library's Requests always say the same. Podcasts on their way (`subscribing`) show on their rows alone. The number on Requests counts those that wait for a choice.
- **A YouTube channel is a podcast here.** Discover finds and follows it, Auralis makes its feed, and only the word YouTube
  beside its name tells it apart. When YouTube turns the server away, Discover and the player say so.
- **A podcast or channel opens before it is followed:** `ItemPage.svelte` shows what the server says of it, with its latest episodes.
- **Auralis's playlists are Audion's playlists** (`auralis/lists.rs`), copied with the music, so every page and Android Auto
  play them. The server is the truth: an edit is made there first, and here once it succeeded. While signed in a new
  playlist is made in Auralis. One made on the phone stays there, untouched, and signing out removes only Auralis's.
- **A playlist's song that is not in the library** gets a row marked `listed_only`, which the library's lists and search leave
  out. It goes when no playlist holds it, unless it was added to the library or saved. A song that is only on
  the phone can't go on an Auralis playlist.
- **Spotify playlists** can be imported only on Auralis's website. An import is followed here every 15 seconds while the app
  is looked at, and the playlist's page says how far it is and which songs were not found.

## Playing and saving the position

- **Audio and covers load from `http://127.0.0.1:<port>/<secret>/api/media/...`,** a small server inside the app that adds
  the token. The engine, the webview and the notification can each load only a plain address.
- **The position comes from the engine, not from the page,** as Android may stop the page while the screen is off. It is
  sent every 15 seconds, and at once on a pause, a jump or a change of item.
- **A book or episode always starts from the server's position,** even after a restart of the app.
- **A song's play is told once it is over** (`auralis/plays.rs`): when it began, how long it was heard with pauses left
  out, and whether it was left before nine tenths of it. It waits in a file of the person's own until the server has it, so
  songs heard offline, or cut off by the app's end, are told later, and signing out loses none. Under half a minute counts
  nothing for Home, and a song left early half. Auralis works out where Home starts once an hour.
- **Learn from What I Play,** in Settings under Library, turns this off. The server is then told nothing of the songs
  played, not even where they are, so Jellyfin does not count them and a streamed song is not added by itself. Books and
  podcasts still save their position. While Auralis's queue plays, turning it off has what plays go on from
  Audion's queue, and all stays there until Learn is on again and something else is played.
- **A file of the phone's own is not told,** as nothing says for certain which of the server's songs it is. A song that
  plays from Auralis's queue is told from its file too, as the queue names it.
- **The app is moving to Auralis's play queue.** Everything plays from it when `server_queue` in `auralis.json` is `true`,
  which is set by hand until the rest is built. `auralis/queue.rs` decides what plays, `auralis/shell.rs` runs it without
  the page, and `auralis/outside.rs` ties it to the engine and the database. `auralis/line.rs` says what the player's own
  commands make of the queue before the server has answered, and `auralis/log.rs` keeps each person's commands until it has.
  Its commands are all that tells the server where a song is and that it was played, so `/api/play` is not asked. `queue.rs`
  also tells `auralis/plays.rs` of each time a song is heard, marked as counted already but for the later rounds of Repeat one.
- **Books and podcasts play from it too** (`auralis/queue/spoken.rs`), by chapters. Their times count from the start of the
  whole book, and the player finds the file and the place in it. A chapter that ends inside a file goes on without a word
  to the engine. A seek reaches anywhere in the book and is not a play. The place is asked of the server before a book
  starts, and again after a pause of a minute, for two seconds at most, so a listen elsewhere counts.
  - **Play on a book, a chapter, an episode or a show waits for the server's answer,** as only that knows the place, the
    chapters and the files. What sounds goes on until then. Offline the page says so at once, and nothing changes.
  - **A listen is one record in Audiobookshelf.** `POST /api/play` opens it once all that waited has been sent, and the queue's
    `position` commands keep its place. After a silence of 50 minutes the next one is a new record.
  - **A book whose file breaks off or can't be played** is tried again for under two minutes, then stops where it was and the
    page says so. An episode is skipped then, as a song is. Nothing crossfades into or out of a book or an episode.
- **Without the server, Auralis's queue plays on with what is on the phone** (`auralis/queue/away.rs`): downloads, the audio
  cache, and what the engine has loaded. The server counts as away with no network, when an error or a page that is not
  Auralis's comes in the place of its answer, and when it takes over 15 seconds.
  - **A song that is not on the phone is passed over and stays queued,** in its order. The one that plays is moved to the front and only then
    told as started, as the server takes whatever it jumps over for skipped. A song that the network broke off plays again,
    from its start, right after the one that took its place. The page says once that songs wait. A song that is tapped is tried even so.
  - **With nothing left, a random download plays,** or a song of the cache where there is no download, told as a new song. With Autoplay for
    music off, with Repeat all on, or with no such song it pauses and the page says why. It never starts by itself after that;
    the next press plays what is first in the queue then. Whether Autoplay is on is read when the app starts, at each sign-in and on the settings page.
  - **A book or an episode plays as far as its file was loaded,** as neither can be downloaded yet. It then tries again for
    under two minutes, or as soon as the server answers, and stops with its place kept. The next episode stays queued, and music does not take over.
  - **What is changed meanwhile acts at once** and is told in order later, a shuffled order with it. A queue of over 100 songs is known here
    only by its first 100 until the server answers.
  - **The server is asked again** after 10 seconds, then more and more rarely, down to once a minute, and only while something plays or
    waits to be told, so an idle phone wakes for nothing. A tap, the network's return and any other answer from Auralis have it asked at once.
- **What the page shows of Auralis's queue** (while `server_queue` is on; off, every screen is as Audion has it):
  - **Play Next and Play Last** stand where "Add to Queue" is, and a swipe on a song is Play Last (`put.ts`). An album or a playlist
    goes in as one whole; an artist's songs and a selection go in as single songs. A message then says where it went and what
    it waits for, from the queue as the player has it after (`said.ts`), and says nothing if the player has not answered within 5 seconds.
  - **The queue page** (`layers.ts`, `Layers.svelte`) has a heading for each part that holds something: one list in YouTube Music's
    style, what was added and what it plays from in Spotify's, and in Auralis's what is next, what it plays from, what is lined
    up and what keeps going. A whole thing has a line with its title. What is called over from the other queue at the end, and
    Autoplay's picks, come last and can't be moved. With something put next in the other queue, that one's order is shown, as it is what will play.
  - **Resume** brings back the queue not in use (`resume.ts`), from Home and from the end of the queue page: what was paused at
    its second first, then what was put next there, then the rest. It brings back music set aside in Audion's queue too.
  - **The queue's style and Autoplay,** one for music and one for podcasts and books, are in Settings under Playback and kept by the
    server for each person (`choices.ts`). Audion's own Autoplay switch is not shown then and does not count. Offline they are greyed and say why.
- **Two broken songs in a row are passed over, and the third stops the player,** as in Audion's queue. Only a song heard for
  5 seconds begins the count anew. Songs passed over for want of a network do not count.
- **A song that Auralis cannot name,** a file of the phone's or another server's, has Audion's own queue take over with what
  plays and what is to come, without a stop in the sound, until a list without such a song is played. `shell.rs` alone
  decides which of the two queues has the engine, and `queueOwned` on the page follows it. The engine first lets go of the
  next song, or finishes a change to it that has begun, then Audion's queue is filled, then it has the engine. What is
  tapped meanwhile is done after. Songs in Audion's queue that Auralis can name are still told, from what the engine plays,
  and the others never are. When that queue runs out, Autoplay goes on with Auralis's picks.
- **While a book or an episode plays, a song only the phone has can't be queued,** and the page says so, as Audion's queue
  can't go on with a book. What follows a book or an episode by itself is found and shown by the page only while Audion's
  queue plays. In Auralis's queue the server says it.
- **While Auralis's queue has the engine, it has everything outside the page too,** also when Android stopped the page.
  `auralis/remote.rs` names the buttons of the notification, the lock screen, a headset and a car, a call or another app
  that takes the sound, and unplugged headphones, and says what is shown there. `MediaNotificationService.kt` asks
  `AuralisPlayer.kt` first for each of them, and goes the old way if the queue does not take it. The page writes no
  notification then. A song tapped in a car plays with its album from Auralis's queue, unless that cannot name all of it.
  Playing on from the notification wakes the page for Audion's queue only.
  When the network returns, what waits for the server is sent at once. While the page controls another device, that has the
  buttons.
- **On the desktop the page has the media controls,** whichever queue plays.
- **Audion keeps only its own queue over a restart,** as the app keeps Auralis's. While that queue plays a book, its music
  is set aside (`own.ts`), and Resume puts it back. Signing out leaves in it only what is the phone's.
  The queue it had when Auralis's was first switched on goes to Auralis, if that can name all of it.
- **The server's address** comes from the repository secret `AURALIS_SERVER` at build time. The repo never names it.
- **Changes to Audion's engine:** it seeks by seconds; it keeps its place when it reopens the output after a
  pause of a minute; a file it saved on disk no longer shows a stopped clock; it tries Opus when the codec is
  refused, as an Auralis address has no extension to know it by; Repeat one starts a WebM song over, where it hung
  at the song's end; and a jump in an Opus song lands on the very place, where it could be some seconds late.
- **Changes to its Android side:** earbuds' play and pause keys work, and one press of Next is one step, not two.
  The notification may go again right after it came, which ended the app before.
- **A podcast's episodes sort and filter as in Audiobookshelf** (`episodes.ts`): by date, either way, and all, incomplete, in
  progress or complete, each podcast keeping its own choice. "Downloaded" waits for an offline mode (Sofia, 24 December 2026).
- **In a book or an episode, Next and Back skip** 30 seconds forward and 15 back, wherever they are pressed: on each
  screen, in the notification, on the lock screen and on a headset. `play.ts` does it for Audion's queue, and `remote.rs` and
  `queue/spoken.rs` for Auralis's. A skip goes on into the
  next file of a book, stops at the book's ends, and adds to one that has not landed yet. The chapter list and the
  arrows beside the chapter's name change chapter. Music keeps its next and previous song.
- **Speed keeps the pitch** (`audio/stretch.rs`), from 0.8× to 3×. Books and podcasts share one that is remembered; music's own
  starts at 1× each time. The stretch sits behind the point where the engine counts what has played, so only what
  reckons a position from the clock has to know the speed.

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

What only Airwyrm has stays in its own files, so that each merge shows what it touches.
