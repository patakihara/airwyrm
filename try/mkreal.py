import re
r=open('e2e/recorded.ts').read()
r=r.replace("from './standInMusic.js'","from './real-music.js'")
r=r.replace("if (!replay) throw new Error(`no recorded upstream at ${new URL(url).origin}`);","if (!replay) return fetch(url, init as RequestInit) as never;")
i=r.index("    bookCatalogue: standInBooks("); j=r.index("    ...(options.music === undefined")
r=r[:i]+"""    bookCatalogue: bookCatalogue({ audible: new AudibleClient({ baseUrl: AUDIBLE_URL, fetch }), audnexus: null, fetchArt: fetch, now: Date.now, log } as never),
    albumCatalogue: albumCatalogue({ musicBrainz: new MusicBrainzClient({ baseUrl: 'https://musicbrainz.org', fetch, userAgent: MUSICBRAINZ_USER_AGENT }), coverArt: new CoverArtClient({ baseUrl: COVER_ART_URL, fetch }), now: Date.now, log } as never),
    showCatalogue: showCatalogue({ itunes: new ItunesClient({ baseUrl: ITUNES_URL, fetch }), feed: () => Promise.reject(new Error('none')), fetchArt: fetch, now: Date.now, channels: null, log } as never),
"""+r[j:]
r=r.replace("import { join } from 'node:path';","""import { join } from 'node:path';
import { AudibleClient, AUDIBLE_URL } from '../src/adapters/audible/client.js';
import { ItunesClient, ITUNES_URL } from '../src/adapters/itunes/client.js';
import { MusicBrainzClient, MUSICBRAINZ_USER_AGENT } from '../src/adapters/musicbrainz/client.js';
import { CoverArtClient } from '../src/adapters/coverart/client.js';
import { bookCatalogue } from '../src/requests/books/catalogue.js';
import { albumCatalogue } from '../src/requests/albums/catalogue.js';
import { showCatalogue } from '../src/search/podcasts.js';
const COVER_ART_URL = 'https://coverartarchive.org';
const log = { error: (d: unknown, m: string) => console.error('ERR', m, d), warn: (d: unknown, m: string) => console.error('WARN', m, d) };""",1)
open('e2e/real-recorded.ts','w').write(r)
m=open('e2e/standInMusic.ts').read()
m=re.sub(r"const client = new YtMusicClient\(\{.*?\n  \}\);","const client = new YtMusicClient({ baseUrl: 'https://music.youtube.com', fetch: globalThis.fetch as never, now: Date.now });",m,flags=re.S)
m=re.sub(r"const songSource = \{.*?\n  \};","const songSource = client;",m,flags=re.S)
m=re.sub(r'return \{\s*music,', 'return { music, client,', m)
m=m.replace("if (!new URL(url).hostname.endsWith('googlevideo.com')) {","if (!new URL(url).hostname.endsWith('googlevideo.com')) {\n      if (process.env.REAL_ART !== '0') return globalThis.fetch(url) as never;")
m=m.replace("void client.search('').then(","void client.search('radiohead').then(")
m=m.replace('const CHUNK_BYTES = 32 * 1024;','const CHUNK_BYTES = 1024 * 1024; // as the live server')
open('e2e/real-music.ts','w').write(m)
s=open('e2e/serve.ts').read().replace("./recorded.js","./real-recorded.js"); open('e2e/real-serve.ts','w').write(s)
