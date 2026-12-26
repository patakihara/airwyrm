"""Makes e2e/queue-serve.ts, run from the server's folder: the recorded server, whose every song, episode and streamed
song has sound, so that a queue goes on by itself, and that notes what it tells Jellyfin and Audiobookshelf."""
import re
def sub(s, a, b, n=1):
    assert a in s, a
    return s.replace(a, b, n)
r = open('e2e/recorded.ts').read()
r = sub(r, "from './standInMusic.js'", "from './queue-music.js'")
r = sub(r, "import {\n  chmodSync,", "import {\n  appendFileSync,\n  chmodSync,")
r = sub(r, "const ADAPTERS =", """/** As long as each song of the library sounds and says it is. */
const SONG_SECONDS = 25;
const note = (what: object) =>
  appendFileSync(process.env.TRY_CALLS!, `${JSON.stringify({ at: Date.now(), ...what })}\\n`);

function withSongLengths(recording: Recording): Recording {
  const timed = structuredClone(recording);
  const visit = (value: unknown): void => {
    if (typeof value !== 'object' || value === null) return;
    const its = value as { Type?: string; RunTimeTicks?: number };
    if (its.Type === 'Audio' && its.RunTimeTicks) its.RunTimeTicks = SONG_SECONDS * 10_000_000;
    Object.values(value).forEach(visit);
  };
  visit(timed.response.body);
  return timed;
}

/** Any song sounds as the recorded one does, and what is told of a play is noted. */
const anySong = (replay: FetchLike, recorded: Recording[], track: string): FetchLike => async (url, init) => {
  const { pathname } = new URL(url);
  if (pathname.startsWith('/Sessions/Playing')) {
    const { ItemId, PositionTicks } = JSON.parse(String(init?.body)) as Record<string, unknown>;
    note({ to: 'jellyfin', call: pathname, id: ItemId, at_s: Number(PositionTicks) / 1e7 });
    return new Response(null, { status: 204 });
  }
  const song = /^\\/Items\\/(\\w+)$/.exec(pathname)?.[1];
  const mix = /^\\/Items\\/(\\w+)\\/InstantMix$/.exec(pathname)?.[1];
  try {
    return await replay(url.replace(/\\/Audio\\/\\w+\\/stream/, `/Audio/${track}/stream`), init);
  } catch (e) {
    const answers = recorded.map(({ response: { body } }) => (body && 'json' in body ? body.json : null));
    const lists = answers.map((json) => (json as { Items?: { Id: string; Type: string }[] } | null)?.Items ?? []);
    const found = lists.flat().find((it) => it.Id === song && it.Type === 'Audio');
    if (found) return Response.json(found);
    if (mix) return Response.json(jsonOf(call(recorded, 'jf-instant-mix')));
    console.error('NOT RECORDED', pathname);
    throw e;
  }
};

/** Any episode of the recorded show plays as the recorded one does. */
function anyEpisode(replay: FetchLike, play: Recording, file: string): FetchLike {
  const [, , , show = '', , recorded = ''] = play.request.path.split('/');
  return (url, init) => {
    const { pathname, origin } = new URL(url);
    const session = /^\\/api\\/session\\/([^/]+)\\/(sync|close)$/.exec(pathname);
    if (session) {
      note({ to: 'abs', call: session[2], id: session[1], body: init?.body ?? null });
      return Promise.resolve(new Response('OK', { status: 200 }));
    }
    if (pathname.startsWith('/api/me/progress/')) {
      return Promise.resolve(new Response('Not Found', { status: 404 }));
    }
    if (/\\/play(\\/|$)/.test(pathname)) note({ to: 'abs', call: 'play', id: pathname });
    const episode = new RegExp(`^/api/items/${show}/play/([^/]+)$`).exec(pathname)?.[1];
    if (episode !== undefined && episode !== recorded) {
      const answer = JSON.stringify(jsonOf(play)).replaceAll(recorded, episode);
      const own = { ...(JSON.parse(answer) as object), id: episode };
      return Promise.resolve(Response.json(own));
    }
    if (pathname.startsWith(`/api/items/${show}/file/`)) return replay(`${origin}${file}`, init);
    return replay(url, init);
  };
}

const ADAPTERS =""")
r = sub(r, "const absFetch = replayFetch(abs, {", "const absFetch = anyEpisode(replayFetch(abs, {")
r = sub(r, "      const file = FILE_CALL.exec(recording.call)?.[1];", """      if (recording.call === 'episode-file') {
        const { audioTracks } = jsonOf<{ audioTracks: { duration: number }[] }>(call(replayed, 'episode-play'));
        return Buffer.concat(Array<Uint8Array>(Math.round(audioTracks[0]!.duration / toneSeconds)).fill(bytes));
      }
      const file = FILE_CALL.exec(recording.call)?.[1];""")
r = sub(r, """fill(bytes));
    },
  });
  const jellyfinFetch = replayFetch(jellyfin, { readBytes: standInsBeside(ADAPTERS) });""", """fill(bytes));
    },
  }), call(replayed, 'episode-play'), call(replayed, 'episode-file').request.path);
  const jellyfinFetch = anySong(
    replayFetch(jellyfin, { readBytes: standInsBeside(ADAPTERS) }),
    jellyfin,
    call(jellyfin, 'jf-track').request.path.split('/')[2]!,
  );""")
r = sub(r, "const jellyfin = recordingsOf('jellyfin').map(person);", "const jellyfin = recordingsOf('jellyfin').map(person).map(withSongLengths);")
# The book of four files has two chapters in each, and is three times as long as recorded.
r = sub(r, 'Math.round(duration / toneSeconds) : 1', '3 * Math.round(duration / toneSeconds) : 1')
r = sub(r, '''    timed.chapters?.forEach((chapter, i) => {
      Object.assign(chapter, { start: starts[i], end: starts[i]! + lengths[i]! });
    });''', '''    if (timed.chapters?.length === lengths.length) {
      timed.chapters = timed.chapters.flatMap((chapter, i) =>
        [0, 1].map((half) => ({
          ...chapter,
          id: 2 * i + half,
          title: `${(chapter as unknown as { title: string }).title}, part ${half + 1}`,
          start: starts[i]! + (half * lengths[i]!) / 2,
          end: starts[i]! + ((half + 1) * lengths[i]!) / 2,
        })),
      );
    }''')
open('e2e/queue-recorded.ts', 'w').write(r)
m = open('e2e/standInMusic.ts').read()
m = sub(m, 'const CLIP_SECONDS = 20;', 'const CLIP_SECONDS = 25;')
m = sub(m, 'const CHUNK_BYTES = 32 * 1024;', 'const CHUNK_BYTES = 1024 * 1024; // as the live server')
open('e2e/queue-music.ts', 'w').write(m)
s = open('e2e/serve.ts').read()
s = sub(s, './recorded.js', './queue-recorded.js')
s = sub(s, "out('ready');", "out(`  database: ${server.database}`);\nout('ready');")
open('e2e/queue-serve.ts', 'w').write(s)
