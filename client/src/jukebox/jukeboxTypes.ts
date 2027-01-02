/**
 * Guest jukebox wire types, mirroring the Rust `jukebox` module's JSON.
 */

export interface JukeboxSong {
  id: string;
  title: string;
  artist: string | null;
  album: string | null;
  albumId: string | null;
  duration: number | null;
}

export interface JukeboxGuest {
  id: string;
  name: string;
  /** Songs waiting, approved or not. */
  waiting: number;
}

/** A request the host has to decide on. */
export interface PendingRequest {
  id: number;
  guestId: string;
  name: string;
  song: JukeboxSong;
}

/** An open jukebox as its host sees it. */
export interface OpenJukebox {
  active: true;
  approve: boolean;
  codeNumber: number;
  expiresAtMs: number;
  guests: JukeboxGuest[];
  pending: PendingRequest[];
  /** This server's addresses on the network. */
  urls: string[];
}

export type JukeboxState = OpenJukebox | { active: false };

export type GuestRequestStatus = 'added' | 'waiting';

/** What a guest's page shows. */
export interface GuestState {
  name: string;
  maxWaiting: number;
  nowPlaying: JukeboxSong | null;
  paused: boolean;
  upNext: Array<JukeboxSong & { mine: boolean }>;
  requests: Array<{ requestId: string; status: GuestRequestStatus; song: JukeboxSong }>;
}
