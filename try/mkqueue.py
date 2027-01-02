"""Makes e2e/queue-serve.ts, run from the server's folder: the recorded server, whose every song, episode and streamed
song has sound, so that a queue goes on by itself, and that notes what it tells Jellyfin and Audiobookshelf."""
import re
def sub(s, a, b, n=1):
    assert a in s, a
    return s.replace(a, b, n)
r = open('e2e/recorded.ts').read()
# Version 0.14.2, whose book of four files is one short tone each.
OLD = 'FILE_CALL' not in r
r = sub(r, "mkdtempSync(join(tmpdir(), 'auralis-recorded-'))", "process.env.TRY_DATA ?? mkdtempSync(join(tmpdir(), 'auralis-recorded-'))")
r = sub(r, "from './standInMusic.js'", "from './queue-music.js'")
r = sub(r, "import {\n  chmodSync,", "import {\n  appendFileSync,\n  chmodSync,\n  existsSync,")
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

/** While the test asks for it, a file comes at once as far as its second in TRY_SLOW, and from there on as fast as it plays. */
async function paced(answer: Response, seconds: number): Promise<Response> {
  if (!existsSync(process.env.TRY_SLOW!) || answer.body === null) return answer;
  const bytes = new Uint8Array(await answer.arrayBuffer());
  const [, start = 0, whole = bytes.length] =
    /(\\d+)-\\d+\\/(\\d+)$/.exec(answer.headers.get('content-range') ?? '') ?? [];
  const second = Number(whole) / seconds;
  const quick = Math.floor(Number(readFileSync(process.env.TRY_SLOW!, 'utf8')) * second) - Number(start);
  let at = 0;
  const body = new ReadableStream<Uint8Array>({
    async pull(controller) {
      const waits = at >= quick;
      if (waits) await new Promise((done) => setTimeout(done, 250));
      const to = at + Math.ceil(waits ? second / 4 : Math.min(quick - at, 1 << 20));
      controller.enqueue(bytes.slice(at, to));
      at = to;
      if (at >= bytes.length) controller.close();
    },
  });
  return new Response(body, { status: answer.status, headers: answer.headers });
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
    const answer = await replay(url.replace(/\\/Audio\\/\\w+\\/stream/, `/Audio/${track}/stream`), init);
    return pathname.endsWith('/stream') ? await paced(answer, SONG_SECONDS) : answer;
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
  const { audioTracks } = jsonOf<{ audioTracks: { duration: number }[] }>(play);
  /** What was marked there since, which it says back. */
  const told = new Map<string, object>();
  return async (url, init) => {
    const { pathname, origin } = new URL(url);
    const session = /^\\/api\\/session\\/([^/]+)\\/(sync|close)$/.exec(pathname);
    if (session) {
      note({ to: 'abs', call: session[2], id: session[1], body: init?.body ?? null });
      return Promise.resolve(new Response('OK', { status: 200 }));
    }
    if (pathname.startsWith('/api/me/progress/') && init?.method === 'PATCH') {
      note({ to: 'abs', call: 'progress', id: pathname, body: init.body ?? null });
      const [, , , , libraryItemId = '', episodeId = ''] = pathname.split('/');
      const { isFinished } = JSON.parse(String(init.body)) as { isFinished?: boolean };
      told.set(episodeId, { id: episodeId, libraryItemId, episodeId, mediaItemType: 'podcastEpisode', duration: 2791, progress: isFinished ? 1 : 0, currentTime: 0, isFinished: isFinished === true, hideFromContinueListening: false, lastUpdate: Date.now(), startedAt: Date.now(), finishedAt: isFinished ? Date.now() : null });
      return Promise.resolve(new Response('OK', { status: 200 }));
    }
    if (pathname.startsWith('/api/me/progress/')) {
      const one = told.get(pathname.split('/').at(-1)!);
      return one ? Response.json(one) : new Response('Not Found', { status: 404 });
    }
    if (pathname === '/api/me' && told.size > 0) {
      const me = (await (await replay(url, init)).json()) as { mediaProgress: { episodeId?: string | null }[] };
      return Response.json({ ...me, mediaProgress: [...me.mediaProgress.filter((one) => !told.has(one.episodeId ?? '')), ...told.values()] });
    }
    if (/\\/play(\\/|$)/.test(pathname)) note({ to: 'abs', call: 'play', id: pathname });
    const episode = new RegExp(`^/api/items/${show}/play/([^/]+)$`).exec(pathname)?.[1];
    if (episode !== undefined && episode !== recorded) {
      const answer = JSON.stringify(jsonOf(play)).replaceAll(recorded, episode);
      const own = { ...(JSON.parse(answer) as object), id: episode };
      return Promise.resolve(Response.json(own));
    }
    if (pathname.startsWith(`/api/items/${show}/file/`)) return paced(await replay(`${origin}${file}`, init), audioTracks[0]!.duration);
    return replay(url, init);
  };
}

const ADAPTERS =""")
if OLD:
    r = sub(r, "const absFetch = replayFetch(abs, { readBytes: standInsBeside(ADAPTERS) });", """const standIns = standInsBeside(ADAPTERS)!;
  const toneSeconds = mp3Seconds(standIns(call(replayed, 'multi-file-1'), 'multi-file.mp3'));
  const absFetch = anyEpisode(replayFetch(abs, {
    readBytes: (recording, name) => {
      const bytes = standIns(recording, name);
      if (recording.call !== 'episode-file') return bytes;
      const { audioTracks } = jsonOf<{ audioTracks: { duration: number }[] }>(call(replayed, 'episode-play'));
      return Buffer.concat(Array<Uint8Array>(Math.round(audioTracks[0]!.duration / toneSeconds)).fill(bytes));
    },
  }), call(replayed, 'episode-play'), call(replayed, 'episode-file').request.path);""")
else:
    r = sub(r, "const absFetch = replayFetch(abs, {", "const absFetch = anyEpisode(replayFetch(abs, {")
    r = sub(r, "      const file = FILE_CALL.exec(recording.call)?.[1];", """      if (recording.call === 'episode-file') {
        const { audioTracks } = jsonOf<{ audioTracks: { duration: number }[] }>(call(replayed, 'episode-play'));
        // While the test asks for it the file has only ten minutes, whatever is said of it.
        const seconds = existsSync(process.env.TRY_SHORT!) ? 600 : audioTracks[0]!.duration;
        return Buffer.concat(Array<Uint8Array>(Math.round(seconds / toneSeconds)).fill(bytes));
      }
      const file = FILE_CALL.exec(recording.call)?.[1];""")
    r = sub(r, """fill(bytes));
    },
  });""", """fill(bytes));
    },
  }), call(replayed, 'episode-play'), call(replayed, 'episode-file').request.path);""")
r = sub(r, """  const jellyfinFetch = replayFetch(jellyfin, { readBytes: standInsBeside(ADAPTERS) });""", """  const jellyfinFetch = anySong(
    replayFetch(jellyfin, { readBytes: standInsBeside(ADAPTERS) }),
    jellyfin,
    call(jellyfin, 'jf-track').request.path.split('/')[2]!,
  );""")
r = sub(r, "const jellyfin = recordingsOf('jellyfin').map(person);", "const jellyfin = recordingsOf('jellyfin').map(person).map(withSongLengths);")
# The book of four files has two chapters in each, and is three times as long as recorded.
if not OLD:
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
