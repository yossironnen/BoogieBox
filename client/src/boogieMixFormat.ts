/**
 * BoogieMix file format helpers: the hint shown when a FLAC mix is built from a playlist with lossy tracks.
 */

/** Track formats (upper-case file extensions) that are always lossy. M4A is left out: it can hold ALAC. */
const LOSSY_FORMATS = new Set(['MP3', 'AAC', 'OGG', 'OPUS', 'WMA']);

/** The lossy formats among `tracks`, with how many tracks each, most common first. */
export function lossyFormats(tracks: ReadonlyArray<{ format?: string | null }>): Array<{ format: string; count: number }> {
  const counts = new Map<string, number>();
  for (const track of tracks) {
    const format = (track.format ?? '').trim().toUpperCase();
    if (LOSSY_FORMATS.has(format)) counts.set(format, (counts.get(format) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([format, count]) => ({ format, count }))
    .sort((a, b) => b.count - a.count || a.format.localeCompare(b.format));
}

/** The FLAC hint for a playlist, or `''` when every track is lossless (or the formats are unknown). */
export function flacLossyHint(tracks: ReadonlyArray<{ format?: string | null }>): string {
  const lossy = lossyFormats(tracks);
  const count = lossy.reduce((sum, f) => sum + f.count, 0);
  if (count === 0) return '';
  const of = `${count} of ${tracks.length} ${tracks.length === 1 ? 'track is' : 'tracks are'}`;
  if (lossy.length === 1) {
    const [{ format }] = lossy;
    return `${of} ${format}; those parts of the mix keep ${format} quality.`;
  }
  return `${of} lossy (${lossy.map((f) => f.format).join(', ')}); those parts of the mix keep their lossy quality.`;
}
