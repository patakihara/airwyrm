/** Keeps a song that only streams in the library, from wherever it is played. */
import type { Track } from '$lib/api/tauri';
import { request } from './found';
import { keep } from './requests';
import { AURALIS } from './paths';

const STREAMED = 'ytmusic:';

export const streamsOnly = (track: Track | null) =>
    track?.source_type === AURALIS && !!track.external_id?.startsWith(STREAMED);

export async function keepStreamed(track: Track): Promise<void> {
    const key = track.external_id!;
    await request(key, () => keep({ source: 'ytmusic', id: key.slice(STREAMED.length) }));
}
