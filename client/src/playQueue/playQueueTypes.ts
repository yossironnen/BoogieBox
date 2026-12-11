/**
 * Wire types of the saved play queue (`/api/play-queue`), the one queue per user that the web player and
 * Subsonic apps share (wip/browser-queue-persistence-plan.md).
 */
import type { QueueSource, Track } from '../types';

export type RepeatMode = 'off' | 'one' | 'all';

/** What the web player saves beside the entries. */
export interface PlayQueueWebState {
  queueSource?: QueueSource;
  shuffled?: boolean;
  repeatMode?: RepeatMode;
}

/** One saved entry that still exists. Mixes and stations come as ids; the client builds their items. */
export interface PlayQueueEntry {
  /** Track id, `boogiemix:<output id>` or `radio:<station id>`. */
  id: string;
  kind: 'track' | 'mix' | 'radio';
  /** The track row, for `kind: 'track'`. */
  track?: Track;
}

/** `GET /api/play-queue` → `queue`. */
export interface SavedPlayQueue {
  entries: PlayQueueEntry[];
  currentIndex: number | null;
  positionSec: number;
  webState: PlayQueueWebState | null;
  /** Goes up on every queue change from any client (position saves don't change it). */
  revision: number;
  /** `YYYY-MM-DD HH:MM:SS`, UTC. */
  changedAt: string;
  changedBy: string | null;
  /** The web device that saved it last; `null` after a Subsonic app saved it. */
  deviceId: string | null;
}

/** `PUT /api/play-queue`. Empty `ids` clear the queue. */
export interface PlayQueueSave {
  ids: string[];
  currentIndex: number | null;
  positionSec: number;
  webState: PlayQueueWebState | null;
  deviceId: string;
  client: string;
}

/** `POST /api/play-queue/position`. */
export interface PlayQueuePosition {
  revision: number;
  currentIndex: number;
  positionSec: number;
  deviceId: string;
  client: string;
}
