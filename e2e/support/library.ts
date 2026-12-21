/**
 * Builds the small, deterministic music library the UI release suite scans.
 * Tones are generated with FFmpeg, so no copyrighted audio is needed. Output is cached under tmp/e2e-fixtures.
 */

import { execFileSync } from 'node:child_process'
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import { MOCK } from './providers.ts'

export type FixtureTrack = {
  title: string
  frequency: number
  /** Extra tags (ReplayGain fixtures). */
  tags?: Record<string, string>
  /** Makes the tone louder or quieter than the default sine level (an untagged loud master). */
  volumeDb?: number
  /** Track artist when it differs from the album artist ("A feat. B"). */
  artist?: string
}
export type FixtureAlbum = {
  artist: string
  album: string
  year: number
  genre: string
  format: 'mp3' | 'flac' | 'm4a'
  coverColor: string
  /**
   * `folder` writes folder.jpg beside the tracks; `embedded` puts the cover inside each file; `only-image` writes one
   * image with a name that doesn't say cover; `none` has no picture at all (the mock Cover Art Archive has one).
   */
  art: 'folder' | 'embedded' | 'only-image' | 'none'
  /** MusicBrainz ids written into every track (the mock providers know them). */
  musicbrainz?: { artist?: string; releaseGroup?: string; release?: string }
  /** Folder name when it differs from the album title (a second folder of one album). */
  folder?: string
  /** Album editions fixture (Lumen Drift): checked by `editions.spec.ts`, left out of the per-album specs. */
  editions?: true
  /** The scan files these tracks under another fixture album (a second folder of it, or another spelling). */
  sameAlbumAs?: string
  tracks: FixtureTrack[]
}

export const TRACK_SECONDS = 30

export const ALBUMS: FixtureAlbum[] = [
  {
    artist: 'Aurora Static',
    album: 'Neon Tides',
    year: 2021,
    genre: 'Electronic',
    format: 'mp3',
    coverColor: '0x2a6fdb',
    art: 'folder',
    musicbrainz: { artist: MOCK.auroraMbid, releaseGroup: MOCK.neonTidesReleaseGroup },
    tracks: [
      { title: 'Harbor Lights', frequency: 220, tags: { REPLAYGAIN_TRACK_GAIN: '-6.50 dB', REPLAYGAIN_TRACK_PEAK: '0.500000' } },
      { title: 'Glass Current', frequency: 262 },
      { title: 'Low Tide Radio', frequency: 294 },
    ],
  },
  {
    artist: 'Aurora Static',
    album: 'Night Signals',
    year: 2023,
    genre: 'Electronic',
    format: 'flac',
    coverColor: '0x7b2adb',
    art: 'folder',
    musicbrainz: { artist: MOCK.auroraMbid },
    tracks: [
      { title: 'Antenna Bloom', frequency: 330, tags: { REPLAYGAIN_TRACK_GAIN: '+2.25 dB', REPLAYGAIN_ALBUM_GAIN: '-1.00 dB' } },
      { title: 'Static Lullaby', frequency: 349 },
    ],
  },
  {
    artist: 'The Velvet Owls',
    album: 'Paper Moons',
    year: 2019,
    genre: 'Rock',
    format: 'mp3',
    coverColor: '0xdb6f2a',
    art: 'embedded',
    tracks: [
      { title: 'Cardboard Comet', frequency: 392 },
      { title: 'Ink Sky', frequency: 440 },
      { title: 'Folded Orbit', frequency: 494, volumeDb: 12 },
    ],
  },
  {
    artist: 'Mira Kestrel',
    album: 'Quiet Hours',
    year: 2020,
    genre: 'Jazz',
    format: 'm4a',
    coverColor: '0x2adb8f',
    art: 'folder',
    tracks: [
      { title: 'Blue Hour Waltz', frequency: 523 },
      { title: 'Window Seat', frequency: 587 },
    ],
  },
  // Album editions: a deluxe edition of Salt Meridian, a FLAC copy of one of its tracks in a second folder,
  // one album spelled two ways ("Vol 2" / "Vol. 2") and a featured artist only credited in "A feat. B".
  {
    artist: 'Lumen Drift',
    album: 'Salt Meridian',
    year: 2017,
    genre: 'Ambient',
    format: 'mp3',
    coverColor: '0x3fa7a0',
    art: 'folder',
    editions: true,
    tracks: [
      { title: 'Brine Choir', frequency: 610 },
      { title: 'Gull Parade', frequency: 640 },
    ],
  },
  {
    artist: 'Lumen Drift',
    album: 'Salt Meridian',
    folder: 'Salt Meridian FLAC',
    sameAlbumAs: 'Salt Meridian',
    year: 2017,
    genre: 'Ambient',
    format: 'flac',
    coverColor: '0x3fa7a0',
    art: 'folder',
    editions: true,
    tracks: [{ title: 'Brine Choir', frequency: 610 }],
  },
  {
    artist: 'Lumen Drift',
    album: 'Salt Meridian (Deluxe Edition)',
    year: 2022,
    genre: 'Ambient',
    format: 'mp3',
    coverColor: '0x1f6f6a',
    art: 'folder',
    editions: true,
    tracks: [
      { title: 'Brine Choir', frequency: 610 },
      { title: 'Gull Parade', frequency: 640 },
      { title: 'Kelp Lantern', frequency: 670 },
    ],
  },
  {
    artist: 'Lumen Drift',
    album: 'Tidewater Vol 2',
    year: 2020,
    genre: 'Ambient',
    format: 'mp3',
    coverColor: '0x6a8f3f',
    art: 'folder',
    editions: true,
    tracks: [{ title: 'Driftwood Psalm', frequency: 700 }],
  },
  {
    artist: 'Lumen Drift',
    album: 'Tidewater Vol. 2',
    sameAlbumAs: 'Tidewater Vol 2',
    year: 2020,
    genre: 'Ambient',
    format: 'mp3',
    coverColor: '0x6a8f3f',
    art: 'folder',
    editions: true,
    tracks: [{ title: 'Ferry Hymn', frequency: 730, artist: 'Lumen Drift feat. Halcyon Vale' }],
  },
  // D4: one album title holding two MusicBrainz releases; the scan splits it into one album per release.
  {
    artist: 'Coral Ledger',
    album: 'Harbor Glass',
    year: 2016,
    genre: 'Folk',
    format: 'mp3',
    coverColor: '0x8f3f6a',
    art: 'none',
    editions: true,
    musicbrainz: { release: MOCK.coverRelease },
    tracks: [
      { title: 'Lamp Tide', frequency: 760 },
      { title: 'Rope Lantern', frequency: 790 },
    ],
  },
  {
    artist: 'Coral Ledger',
    album: 'Harbor Glass',
    folder: 'Harbor Glass 2019',
    year: 2019,
    genre: 'Folk',
    format: 'mp3',
    coverColor: '0x8f3f6a',
    art: 'only-image',
    editions: true,
    musicbrainz: { release: '0d4e0002-0000-4000-8000-000000002019' },
    tracks: [
      { title: 'Lamp Tide', frequency: 760 },
      { title: 'Rope Lantern', frequency: 790 },
      { title: 'Quay Bell', frequency: 820 },
    ],
  },
]

/** Albums the library holds after a scan. */
export const ALBUM_COUNT = ALBUMS.filter((album) => !album.sameAlbumAs).length

/** The albums every per-album spec checks (the editions fixtures fold into each other). */
export const CORE_ALBUMS = ALBUMS.filter((album) => !album.editions)

/** Names the album editions spec checks. */
export const EDITIONS = {
  artist: 'Lumen Drift',
  album: 'Salt Meridian',
  year: 2017,
  deluxe: 'Salt Meridian (Deluxe Edition)',
  deluxeYear: 2022,
  deluxeOnly: 'Kelp Lantern',
  copied: 'Brine Choir',
  merged: /^Tidewater Vol\.? 2$/,
  mergedTracks: ['Driftwood Psalm', 'Ferry Hymn'],
  featured: 'Halcyon Vale',
  featTag: 'Lumen Drift feat. Halcyon Vale',
  featTrack: 'Ferry Hymn',
}

/** The album the scan splits by MusicBrainz release (D4). */
export const SPLIT = {
  artist: 'Coral Ledger',
  album: 'Harbor Glass',
  first: { year: 2016, tracks: ['Lamp Tide', 'Rope Lantern'] },
  later: { year: 2019, tracks: ['Lamp Tide', 'Rope Lantern', 'Quay Bell'] },
}

/** Tracks tagged with a MusicBrainz release id. */
export const RELEASE_TAGGED = ALBUMS.filter((album) => album.musicbrainz?.release)
  .reduce((sum, album) => sum + album.tracks.length, 0)

export const ARTISTS = [...new Set(ALBUMS.map((album) => album.artist))]
export const TRACK_COUNT = ALBUMS.reduce((sum, album) => sum + album.tracks.length, 0)

const CODEC_ARGS: Record<FixtureAlbum['format'], string[]> = {
  mp3: ['-c:a', 'libmp3lame', '-b:a', '128k', '-id3v2_version', '3'],
  flac: ['-c:a', 'flac'],
  m4a: ['-c:a', 'aac', '-b:a', '128k'],
}

/** MusicBrainz id tags as each format names them (ID3 TXXX descriptions, Vorbis comments). */
function musicbrainzTags(album: FixtureAlbum): string[] {
  const ids = album.musicbrainz
  if (!ids) return []
  const names = album.format === 'flac'
    ? { artist: 'MUSICBRAINZ_ARTISTID', releaseGroup: 'MUSICBRAINZ_RELEASEGROUPID', release: 'MUSICBRAINZ_ALBUMID' }
    : { artist: 'MusicBrainz Artist Id', releaseGroup: 'MusicBrainz Release Group Id', release: 'MusicBrainz Album Id' }
  return (['artist', 'releaseGroup', 'release'] as const)
    .flatMap((key) => (ids[key] ? ['-metadata', `${names[key]}=${ids[key]}`] : []))
}

function safeName(value: string): string {
  return value.replace(/[^A-Za-z0-9 ._-]/g, '_')
}

function manifestHash(): string {
  return crypto.createHash('sha256').update(JSON.stringify({ ALBUMS, TRACK_SECONDS, v: 7 })).digest('hex')
}

function generate(ffmpeg: string, outDir: string): void {
  fs.rmSync(outDir, { recursive: true, force: true })
  for (const album of ALBUMS) {
    const albumDir = path.join(outDir, safeName(album.artist), safeName(album.folder ?? album.album))
    fs.mkdirSync(albumDir, { recursive: true })
    const cover = {
      folder: path.join(albumDir, 'folder.jpg'),
      'only-image': path.join(albumDir, 'harbor-at-dusk.jpg'),
      embedded: path.join(outDir, 'embedded-cover.jpg'),
      none: null,
    }[album.art]
    if (cover) {
      execFileSync(ffmpeg, [
        '-hide_banner', '-loglevel', 'error', '-y',
        '-f', 'lavfi', '-i', `color=c=${album.coverColor}:s=500x500:d=1`,
        '-frames:v', '1', cover,
      ])
    }
    album.tracks.forEach((track, index) => {
      const file = path.join(albumDir, `${String(index + 1).padStart(2, '0')} ${safeName(track.title)}.${album.format}`)
      const coverArgs = album.art === 'embedded' && cover
        ? ['-i', cover, '-map', '0:a', '-map', '1:v', '-c:v', 'mjpeg', '-disposition:v', 'attached_pic']
        : []
      execFileSync(ffmpeg, [
        '-hide_banner', '-loglevel', 'error', '-y',
        '-f', 'lavfi', '-i', `sine=frequency=${track.frequency}:duration=${TRACK_SECONDS}`,
        ...coverArgs,
        ...(track.volumeDb ? ['-af', `volume=${track.volumeDb}dB`] : []),
        ...Object.entries(track.tags ?? {}).flatMap(([key, value]) => ['-metadata', `${key}=${value}`]),
        ...musicbrainzTags(album),
        '-metadata', `title=${track.title}`,
        '-metadata', `artist=${track.artist ?? album.artist}`,
        '-metadata', `album_artist=${album.artist}`,
        '-metadata', `album=${album.album}`,
        '-metadata', `track=${index + 1}/${album.tracks.length}`,
        '-metadata', `date=${album.year}`,
        '-metadata', `genre=${album.genre}`,
        ...CODEC_ARGS[album.format],
        file,
      ])
    })
    if (album.art === 'embedded' && cover) fs.rmSync(cover)
  }
}

/** Generates the library into the cache once, then copies it into `targetDir` (scans may write artwork beside it). */
export function prepareLibrary(ffmpeg: string, cacheDir: string, targetDir: string): void {
  const marker = path.join(cacheDir, 'manifest.sha256')
  const hash = manifestHash()
  const cachedMusic = path.join(cacheDir, 'music')
  if (!fs.existsSync(marker) || fs.readFileSync(marker, 'utf8') !== hash) {
    try {
      generate(ffmpeg, cachedMusic)
    } catch (error) {
      throw new Error(`Generating fixture audio with ${ffmpeg} failed: ${(error as Error).message}`, { cause: error })
    }
    fs.writeFileSync(marker, hash)
  }
  fs.rmSync(targetDir, { recursive: true, force: true })
  fs.cpSync(cachedMusic, targetDir, { recursive: true })
}
