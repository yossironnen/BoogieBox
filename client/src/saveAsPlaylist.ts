/** Saves a list of tracks as a new playlist (Sound Journeys, Listening recap). */
import { api } from './api';
import type { ClientEntityId } from './types';

export const SAVE_AS_PLAYLIST_LABEL = 'Save as playlist';
const ATTEMPTS = 20;
const NAME_TAKEN = /already exists/i;

export function savedAsPlaylistText(name: string): string {
  return `Saved as playlist “${name}”.`;
}

/** Creates the playlist and returns its name. When `base` is taken: "base (2)", "base (3)", … */
export async function saveAsPlaylist(base: string, trackIds: ClientEntityId[]): Promise<string> {
  for (let n = 1; ; n += 1) {
    const name = n === 1 ? base : `${base} (${n})`;
    try {
      const playlist = await api.playlists.create(name);
      await api.playlists.addTracks(playlist.id, trackIds);
      return name;
    } catch (error) {
      if (n === ATTEMPTS || !(error instanceof Error && NAME_TAKEN.test(error.message))) throw error;
    }
  }
}
