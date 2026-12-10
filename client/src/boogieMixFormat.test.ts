import { describe, expect, it } from 'vitest';
import { flacLossyHint, lossyFormats } from './boogieMixFormat';

const tracks = (...formats: Array<string | null>) => formats.map((format) => ({ format }));

describe('flacLossyHint', () => {
  it('is empty when every track is lossless or of unknown format', () => {
    expect(flacLossyHint(tracks('FLAC', 'WAV', 'ALAC', 'M4A', null))).toBe('');
    expect(flacLossyHint([])).toBe('');
  });

  it('names a single lossy format and counts its tracks', () => {
    expect(flacLossyHint(tracks('FLAC', 'mp3', 'FLAC', 'MP3'))).toBe(
      '2 of 4 tracks are MP3; those parts of the mix keep MP3 quality.',
    );
  });

  it('lists several lossy formats, most common first', () => {
    expect(lossyFormats(tracks('AAC', 'MP3', 'MP3', 'FLAC'))).toEqual([
      { format: 'MP3', count: 2 },
      { format: 'AAC', count: 1 },
    ]);
    expect(flacLossyHint(tracks('AAC', 'MP3', 'MP3', 'FLAC'))).toBe(
      '3 of 4 tracks are lossy (MP3, AAC); those parts of the mix keep their lossy quality.',
    );
  });

  it('reads well for a single track', () => {
    expect(flacLossyHint(tracks('OPUS'))).toBe('1 of 1 track is OPUS; those parts of the mix keep OPUS quality.');
  });
});
