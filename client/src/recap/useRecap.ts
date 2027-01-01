/** The Listening recap's data and actions, shared by the desktop and the phone page. */
import { useEffect, useRef, useState } from 'react';
import { api } from '../api';
import { saveAsPlaylist, savedAsPlaylistText } from '../saveAsPlaylist';
import type { Album, Artist, Track } from '../types';
import {
  firstPeriod, topSongsPlaylistName, type Recap, type RecapEntry, type RecapPeriod, type RecapYear,
} from './recap';

export interface RecapActions {
  onOpenArtist: (artist: Artist) => void;
  onOpenAlbum: (album: Album) => void;
  onPlayTrack: (track: Track, allTracks?: Track[]) => void;
}

function errorText(error: unknown): string {
  return error instanceof Error && error.message ? error.message : String(error);
}

export function useRecap({ onOpenArtist, onOpenAlbum, onPlayTrack }: RecapActions) {
  const [years, setYears] = useState<RecapYear[] | null>(null);
  const [period, setPeriod] = useState<RecapPeriod | null>(null);
  const [recap, setRecap] = useState<Recap | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; failed: boolean } | null>(null);
  // Leaving the page or the period drops answers still on their way.
  const visit = useRef(0);

  useEffect(() => {
    let alive = true;
    api.recap.periods()
      .then((found) => {
        if (!alive) return;
        setYears(found);
        const first = firstPeriod(found);
        setPeriod(first);
        if (!first) setLoading(false);
      })
      .catch((error) => {
        if (!alive) return;
        setLoading(false);
        setMessage({ text: errorText(error), failed: true });
      });
    return () => { alive = false; };
  }, []);

  useEffect(() => {
    if (!period) return undefined;
    const mine = ++visit.current;
    setLoading(true);
    setMessage(null);
    setBusy(false);
    api.recap.get(period)
      .then((found) => { if (visit.current === mine) setRecap(found); })
      .catch((error) => {
        if (visit.current !== mine) return;
        setRecap(null);
        setMessage({ text: errorText(error), failed: true });
      })
      .finally(() => { if (visit.current === mine) setLoading(false); });
    return () => { visit.current += 1; };
  }, [period]);

  /** Runs one action of this period; its failure shows on the page unless the period changed meanwhile. */
  const act = async (action: (still: () => boolean) => Promise<void>) => {
    const mine = visit.current;
    const still = () => visit.current === mine;
    setBusy(true);
    setMessage(null);
    try {
      await action(still);
    } catch (error) {
      if (still()) setMessage({ text: errorText(error), failed: true });
    } finally {
      if (still()) setBusy(false);
    }
  };

  const songIds = (recap?.tracks ?? []).flatMap((song) => (song.id == null ? [] : [song.id]));
  const ready = Boolean(recap?.enough) && !loading;
  const canUseSongs = ready && songIds.length > 0 && !busy;

  const playTopSongs = () => act(async (still) => {
    const found = await Promise.allSettled(songIds.map((id) => api.track(id)));
    const tracks = found.flatMap((result) => (result.status === 'fulfilled' ? [result.value] : []));
    if (!tracks.length) throw (found[0] as PromiseRejectedResult).reason;
    if (still()) onPlayTrack(tracks[0], tracks);
  });

  const saveTopSongs = () => act(async (still) => {
    if (!period) return;
    const name = await saveAsPlaylist(topSongsPlaylistName(period), songIds);
    if (still()) setMessage({ text: savedAsPlaylistText(name), failed: false });
  });

  const openArtist = (id: NonNullable<RecapEntry['id']>) => act(async (still) => {
    const artist = await api.artist(id);
    if (still()) onOpenArtist(artist);
  });
  const openAlbum = (id: NonNullable<RecapEntry['id']>) => act(async (still) => {
    const album = await api.album(id);
    if (still()) onOpenAlbum(album);
  });
  const playSong = (id: NonNullable<RecapEntry['id']>) => act(async (still) => {
    const track = await api.track(id);
    if (still()) onPlayTrack(track);
  });

  const months = years?.find((year) => year.year === period?.year)?.months ?? [];
  const imageUrl = ready && period ? api.recap.imageUrl(period) : null;

  return {
    years, months, period, setPeriod, recap, loading, message, canUseSongs, imageUrl,
    playTopSongs, saveTopSongs, openArtist, openAlbum, playSong,
  };
}

export type RecapState = ReturnType<typeof useRecap>;
