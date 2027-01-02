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
   decided this on 24 December 2026; Sofia has not been asked. Built. **Everything plays from the person's queue on Auralis.** Built.
8. **Android Auto:** Books and Podcasts tabs.
9. **Auralis keeps its own podcast history,** filled from the Spotify export too, so that episodes of a show not in Audiobookshelf
   count: they come finished when the show is added, and recommendations know them. Sofia said yes on 24 December 2026. It comes after
   the matching of the imported songs.
10. **Smarter Browse** (the rest of M4): previews, which songs go together, and a score for the picks.

Steps 8 and 10 wait for a yes.

## How Auralis fits into Audion

- **The app's side is `src/lib/auralis/`,** and the Rust side `src-tauri/src/auralis.rs`, which holds the token and never
  gives it to the pages.
- **Signing in is in Settings, under Library,** next to Subsonic. An empty Home, Library or Discover offers it too.
  It opens the browser, which returns through an `airwyrm://auth/callback` link. The server knows the app by its own id,
  `airwyrm`, since Auralis 0.25.0.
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
- **SponsorBlock's parts of a YouTube episode** are skipped, have a Skip button (`SkipButton.svelte`) or play, as the person
  chose for each kind in Settings under Playback (`SkipChoices.svelte`). The server keeps that, and answers what to do.
- **Ads that a podcast's host put into its file** count as sponsors there. The server finds them, in its own file: a download
  asks once it is whole, and heeds only what is said of a file of its size.
- **A podcast or channel opens before it is followed:** `ItemPage.svelte` shows what the server says of it, with its latest episodes.
- **Auralis's playlists are Audion's playlists** (`auralis/lists.rs`), copied with the music, so every page and Android Auto
  play them. The server is the truth: an edit is made there first, and here once it succeeded. While signed in a new
  playlist is made in Auralis. One made on the phone stays there, untouched, and signing out removes only Auralis's.
- **A playlist's song that is not in the library** gets a row marked `listed_only`, which the library's lists and search leave
  out. It goes when no playlist holds it, unless it was added to the library or saved. A song that is only on
  the phone can't go on an Auralis playlist.
- **Spotify playlists** can be imported only on Auralis's website. An import is followed here every 15 seconds while the app
  is looked at, and the playlist's page says how far it is and which songs were not found.

## Playing, and the queue

- **Audio and covers load from `http://127.0.0.1:<port>/<secret>/api/media/...`,** a small server inside the app that adds
  the token. The engine, the webview and the notification can each load only a plain address.
- **Music, books and podcasts play from the person's queue on Auralis,** which is the same on every device. The app runs it
  without the page, as Android may stop that while the screen is off:

  | File in `src-tauri/src/auralis/` | What it does |
  |---|---|
  | `queue.rs`, with `queue/spoken.rs` and `queue/away.rs` | Decides what plays |
  | `shell.rs` | Runs that, speaks with the server, and says which queue has the engine |
  | `outside.rs`, `remote.rs` | Tie it to the engine and the database, and to the buttons outside the page |
  | `line.rs` | What the app's own commands make of the queue before the server has answered |
  | `log.rs` | Keeps each person's commands on the disk until the server has them |
  | `plays.rs` | Tells of each song heard |

- **Audion's own queue plays what Auralis's cannot:**
  - **A list with a song that Auralis cannot name,** such as a file only the phone has. It takes over with what plays and
    what is to come, without a stop in the sound, until a list without such a song is played. When it runs out, Autoplay
    goes on with Auralis's picks. While a book or an episode plays, such a song can't be queued, and the page says so.
  - **Everything, while Learn from What I Play is off.**
  - **What plays, when Auralis's player broke twice in a row.** One fault costs only what was asked for then. The next tap
    on Auralis's queue has its player again, begun anew.
  - **Everything, when the server is too old to have a queue.** It answers 404 for the session. Home and Settings then say
    that it needs an update, and songs are not told. It is asked again at each start and on a return after ten minutes.
- **What Audion's queue was playing when this version was installed goes to Auralis's by itself,** paused where it was, if
  Auralis can name all of it. After that each start leaves the queue with whichever had it.

### Positions and what is told

- **The queue's commands say where a song, a book or an episode is,** every 15 seconds, on a phone every 2 minutes, and at
  once on a pause, a jump or a change. Those that find no server wait on the phone, in order.
- **A song's play is told once it is over:** when it began, how long it was heard with pauses left out, and whether it was
  left before nine tenths of it. It waits in a file of the person's own, so signing out loses none. Under half a minute
  counts nothing for Home, and a song left early half. A file that only the phone has is never told.
- **Learn from What I Play,** in Settings under Library, turns this off. The server is then told nothing of the songs, not
  even where they are, and what waited is dropped. Turned on again, Audion's queue goes on until something else is played.
- **While Audion's queue plays a book or an episode,** `play.ts` opens it on the server and `auralis.rs` sends its place,
  as `/api/play` and `/api/progress` have it.

### When a stream breaks off

- **It goes on from where its sound came to.** The decoder says how far that is, as the clock runs on while a stream hangs, and
  the engine stands still, so nothing unheard is told as heard. A seek made meanwhile is where it goes on instead.
- **Auralis's queue tries a song twice more** with the engine, after 2 and 11 seconds, and then passes it over. One heard for
  15 seconds since is tried as often again.
- **Audion's queue tries it once more with the engine,** and then with the webview.

### Books and podcasts

- **They play by chapters, with times that count from the start of the whole book.** The place is asked of the server before
  one starts, and again after a pause of a minute, for two seconds at most, so a listen elsewhere counts.
- **Play waits for the server's answer,** as only that knows the place, the chapters and the files. What sounds goes on until
  then. Offline the page says so at once, and nothing changes.
- **A listen is one record in Audiobookshelf.** After a silence of 50 minutes the next one is a new record.
- **A book whose file breaks off** is tried again for under two minutes, then stops where its sound came to, and the page says
  so. An episode is skipped then. Nothing crossfades into or out of either.
- **Next and Back skip** 30 seconds back and 15 forward (Sofia, 25 December 2026), wherever they are pressed. A skip goes on into the next file, stops
  at the book's ends, and adds to one that has not landed yet. The chapter list and the arrows beside the chapter's name
  change chapter.
- **A podcast's episodes sort and filter as in Audiobookshelf** (`episodes.ts`): by date, either way, and all, incomplete, in
  progress or complete, each podcast keeping its own choice.

### Without the server

- **What is on the phone plays on:** downloads, the audio cache, and what the engine has loaded. The server counts as away
  with no network, when an error or another's page comes in the place of its answer, and when it takes over 15 seconds.
- **A song that is not on the phone is passed over and stays queued,** in its order. One that the network broke off plays
  again, from its start, right after the one that took its place. One that is tapped is tried even so.
- **Before the first answer there is no queue to play from,** as right after signing in. A song or a list that is tapped then
  plays from Audion's queue once the server turns out to be away, after 10 seconds at most, as far as it is on the phone.
  That one has the engine until the next tap, also when the server is back.
- **With nothing left, a random download plays,** or a song of the cache. With Autoplay for music off, with Repeat all on, or
  with no such song it pauses and the page says why.
- **A book or an episode plays as far as its file was loaded,** then stops with its place kept, and music does not take over.
- **What is changed acts at once** and is told later. A queue of over 100 songs is known only by its first 100 until the
  server answers.
- **An idle phone wakes for nothing,** and one that plays out of sight writes its place down once a minute. The server is asked again after 10 seconds, then down to once a minute, only while
  something plays or waits to be told, and at once on a tap or the network's return.
- **Two broken songs in a row are passed over, and the third stops the player.** Those passed over for want of a network do
  not count.

### What the page and the phone show

- **Play Next and Play Last** are in every menu (`put.ts`), and a swipe on a song is Play Last. An album or a playlist goes in
  as one whole, an artist's songs and a selection as single songs. A message says where it went (`said.ts`).
- **The queue page** (`layers.ts`, `Layers.svelte`) has a heading for each part that holds something, in the style the person
  chose. What is called over from the other queue at the end, and Autoplay's picks, come last and can't be moved.
- **Clear leaves only what plays,** in a book its chapter. Nothing follows that, Autoplay, Repeat all and the other queue
  included, and at its end the player stops without a word, until something is played or added. A seek in the book then goes
  to the one chapter, as it does in a mix, where the next title still follows. An older server's Autoplay goes on after a Clear.
- **Resume** brings back the queue not in use (`resume.ts`), from Home and from the end of the queue page, also music set
  aside in Audion's queue (`own.ts`).
- **The queue's style and Autoplay,** one for music and one for podcasts and books, are in Settings under Playback and kept by
  the server for each person (`choices.ts`).
- **While Auralis's queue has the engine, it has everything outside the page too:** the notification, the lock screen, a
  headset, a car, calls and unplugged headphones. `MediaNotificationService.kt` asks `AuralisPlayer.kt` first for each. A song
  tapped in a car plays with its album, from Audion's queue if Auralis cannot name all of it. On the desktop the page has
  the media controls.
- **A song that a car started with the app closed is Audion's queue's,** and stays that once the app is opened: the page shows
  it, and Auralis's queue waits until something of it, or a list, is tapped. With the app closed only what is on the phone plays.

### Downloads

- **A download is its song still:** the row keeps which of Auralis's songs it is, and plays from the file.
- **One that an earlier version forgot the song of is joined with it again** (`downloads.rs`) after a sync that brought
  something. That takes a file in the download folder, named as a download is, with the title, artist, album and track
  number of just one of Auralis's songs and its length within two seconds. Plays, playlists and dates of both are kept. Any other
  stays as it is.

### What is left

- Downloads of books and episodes, and with them the "Downloaded" filter of a podcast (Sofia, 24 December 2026).
- A try on a real phone of what an emulator has not: earbuds, a call, the lock screen, battery saving and a car.

## What else differs from Audion, and how to try a change

- **The server's address** comes from the repository secret `AURALIS_SERVER` at build time. The repo never names it.
- **Changes to Audion's engine:** it seeks by seconds; it keeps its place when it reopens the output after a
  pause of a minute; a file it saved on disk no longer shows a stopped clock; it tries Opus when the codec is
  refused, as an Auralis address has no extension to know it by; Repeat one starts a WebM song over, where it hung
  at the song's end; and a jump in an Opus song lands on the very place, where it could be some seconds late.
- **Changes to its Android side:** earbuds' play and pause keys work, and one press of Next is one step, not two.
  The notification may go again right after it came, which ended the app before.
- **Speed keeps the pitch** (`audio/stretch.rs`), from 0.8× to 3×. Auralis keeps one for each book, podcast and
  YouTube channel, on every device, and `queue.rs` has the engine play at it, in the car too; music's own starts at
  1× each time. The stretch sits behind the point where the engine counts what has played, so only what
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
