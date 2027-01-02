/**
 * The page a guest sees after scanning the jukebox's QR code (`/jukebox`). It stands alone: no account, and nothing of
 * the signed-in app is loaded.
 */

import React, { useEffect, useRef, useState } from 'react';
import { getHybridSemanticTokens, hybridControlStyles, resolveHybridThemeSettings } from '../hybridPreview';
import { DEFAULT_SETTINGS } from '../types';
import { guestApi, GuestError } from './guestApi';
import { ClockIcon, CrossIcon, GuestIcon, JukeboxIcon, NextIcon, NoteIcon, PauseIcon, PlayIcon, PlusIcon, QrIcon, SearchIcon, TickIcon } from './jukeboxIcons';
import type { GuestRequestStatus, JukeboxSong } from './jukeboxTypes';
import { useGuestJukebox, type GuestJukebox } from './useGuestJukebox';

const NAME_KEY = 'boogiebox.jukeboxName';
const SEARCH_DELAY_MS = 350;
const SEARCH_RETRY_MS = 700;
const STATUS_TEXT: Record<GuestRequestStatus, string> = { added: 'Added', waiting: 'Waiting for the host' };

function savedName(): string {
  try { return localStorage.getItem(NAME_KEY) ?? ''; } catch { return ''; }
}

function useTheme() {
  useEffect(() => {
    const query = window.matchMedia?.('(prefers-color-scheme: light)');
    const apply = () => {
      const mode = query?.matches ? 'light' : 'dark';
      const s = resolveHybridThemeSettings(DEFAULT_SETTINGS, mode);
      const tokens: Record<string, string> = {
        '--bg': s.colorBg,
        '--surface': s.colorSurface,
        '--border': s.colorBorder,
        '--accent': s.colorAccent,
        '--text': s.colorText,
        '--text-muted': s.colorTextMuted,
        '--font': s.fontFamily,
        ...getHybridSemanticTokens(s, mode),
      };
      for (const [name, value] of Object.entries(tokens)) document.documentElement.style.setProperty(name, value);
      document.documentElement.style.colorScheme = mode;
    };
    apply();
    query?.addEventListener?.('change', apply);
    return () => query?.removeEventListener?.('change', apply);
  }, []);
}

function length(sec: number | null): string {
  if (!sec) return '';
  const whole = Math.round(sec);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}

function Cover({ song, size }: { song: JukeboxSong; size: number }) {
  const [broken, setBroken] = useState<string | null>(null);
  const box = { ...S.cover, width: size, height: size };
  if (!song.albumId || broken === song.albumId) return <span style={box}><NoteIcon size={size * 0.45} /></span>;
  return (
    <img
      src={guestApi.artUrl(song.albumId)}
      alt=""
      loading="lazy"
      width={size}
      height={size}
      style={{ ...box, objectFit: 'cover' }}
      onError={() => setBroken(song.albumId)}
    />
  );
}

function SongRow({ song, note, highlighted, children }: {
  song: JukeboxSong;
  note?: React.ReactNode;
  highlighted?: boolean;
  children?: React.ReactNode;
}) {
  return (
    <li style={{ ...S.row, ...(highlighted ? S.rowMine : {}) }}>
      <Cover song={song} size={46} />
      <span style={S.rowText}>
        <span style={S.title}>{song.title}</span>
        <span style={S.detail}>{[song.artist, song.album].filter(Boolean).join(' · ')}</span>
        {note}
      </span>
      {children ?? <span style={S.time}>{length(song.duration)}</span>}
    </li>
  );
}

function Note({ tone = 'accent', icon, children }: { tone?: 'accent' | 'muted' | 'danger'; icon?: React.ReactNode; children: React.ReactNode }) {
  const color = tone === 'danger' ? 'var(--danger)' : tone === 'muted' ? 'var(--text-muted)' : 'var(--accent)';
  return <span role="status" style={{ ...S.note, color }}>{icon}{children}</span>;
}

function StatusNote({ status }: { status: GuestRequestStatus }) {
  return (
    <Note tone={status === 'added' ? 'accent' : 'muted'} icon={status === 'added' ? <TickIcon size={13} /> : <ClockIcon size={13} />}>
      {STATUS_TEXT[status]}
    </Note>
  );
}

function Section({ title, icon, children }: { title: string; icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <section aria-label={title}>
      <h2 style={S.heading}><span style={S.headingIcon}>{icon}</span>{title}</h2>
      {children}
    </section>
  );
}

function Message({ icon, text }: { icon: React.ReactNode; text: string }) {
  return (
    <main style={{ ...S.page, ...S.centre }}>
      <span style={S.bigIcon}>{icon}</span>
      <p role="status" style={S.message}>{text}</p>
    </main>
  );
}

function Join({ jukebox }: { jukebox: GuestJukebox }) {
  const [name, setName] = useState(savedName);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await jukebox.join(name.trim());
      try { localStorage.setItem(NAME_KEY, name.trim()); } catch { /* private mode */ }
    } catch (e) {
      setError(jukebox.failed(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <main style={{ ...S.page, ...S.centre }}>
      <span style={S.bigIcon}><JukeboxIcon size={56} /></span>
      <h1 style={S.h1}>Guest jukebox</h1>
      <form onSubmit={(event) => void submit(event)} style={S.form}>
        <label style={S.label}>
          Your name
          <input
            value={name}
            maxLength={24}
            autoComplete="given-name"
            autoFocus
            onChange={(event) => setName(event.target.value)}
            style={S.input}
          />
        </label>
        {error ? <span role="alert" style={{ ...S.note, color: 'var(--danger)' }}>{error}</span> : null}
        <button type="submit" disabled={busy || !name.trim()} style={{ ...hybridControlStyles.primaryButton, minHeight: 48, fontSize: 16 }}>
          Join
        </button>
      </form>
    </main>
  );
}

type Outcome = { status: GuestRequestStatus } | { refused: string };

function Search({ jukebox }: { jukebox: GuestJukebox }) {
  const [query, setQuery] = useState('');
  const [songs, setSongs] = useState<JukeboxSong[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [asking, setAsking] = useState<string | null>(null);
  const [outcomes, setOutcomes] = useState<Record<string, Outcome>>({});
  const failedRef = useRef(jukebox.failed);
  failedRef.current = jukebox.failed;

  useEffect(() => {
    const q = query.trim();
    setError(null);
    if (!q) { setSongs(null); setOutcomes({}); return undefined; }
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const search = async () => {
      try {
        const found = await guestApi.search(q, abort.signal);
        if (abort.signal.aborted) return;
        setSongs(found.songs);
        setOutcomes({});
      } catch (e) {
        if (abort.signal.aborted) return;
        // Typing faster than the server allows: the last search still has to happen.
        if (e instanceof GuestError && e.status === 429) timer = setTimeout(() => void search(), SEARCH_RETRY_MS);
        else setError(failedRef.current(e));
      }
    };
    timer = setTimeout(() => void search(), SEARCH_DELAY_MS);
    return () => { clearTimeout(timer); abort.abort(); };
  }, [query]);

  const ask = async (song: JukeboxSong) => {
    setAsking(song.id);
    let outcome: Outcome;
    try {
      outcome = { status: (await guestApi.ask(song.id)).status };
    } catch (e) {
      outcome = { refused: jukebox.failed(e) };
    }
    setOutcomes((all) => ({ ...all, [song.id]: outcome }));
    setAsking(null);
  };

  return (
    <section aria-label="Search for a song">
      <div style={S.searchBox}>
        <SearchIcon size={18} style={{ color: 'var(--text-muted)' }} />
        <input
          type="search"
          value={query}
          maxLength={100}
          placeholder="Search for a song"
          aria-label="Search for a song"
          autoComplete="off"
          enterKeyHint="search"
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => { if (event.key === 'Enter') event.currentTarget.blur(); }}
          style={S.searchInput}
        />
      </div>
      {error ? <Note tone="danger">{error}</Note> : null}
      {songs && !songs.length ? <p role="status" style={S.detail}>No songs found.</p> : null}
      {songs?.length ? (
        <ul style={{ ...S.list, marginTop: 10 }}>
          {songs.map((song) => {
            const outcome = outcomes[song.id];
            return (
              <SongRow
                key={song.id}
                song={song}
                note={!outcome ? null : 'status' in outcome ? <StatusNote status={outcome.status} /> : <Note tone="danger">{outcome.refused}</Note>}
              >
                <button
                  type="button"
                  title="Add"
                  aria-label={`Add ${song.title}`}
                  disabled={asking !== null || (outcome != null && 'status' in outcome)}
                  onClick={() => void ask(song)}
                  style={{ ...hybridControlStyles.tonalButton, ...S.touch }}
                >
                  <PlusIcon size={20} />
                </button>
              </SongRow>
            );
          })}
        </ul>
      ) : null}
    </section>
  );
}

function Party({ jukebox }: { jukebox: GuestJukebox }) {
  const [error, setError] = useState<string | null>(null);
  const state = jukebox.state;
  if (!state) return null;
  const withdraw = async (requestId: string) => {
    setError(null);
    try {
      await guestApi.withdraw(requestId);
    } catch (e) {
      setError(jukebox.failed(e));
    }
    jukebox.refresh();
  };
  const playing = state.nowPlaying;
  return (
    <main style={S.page}>
      <header style={S.header}>
        <JukeboxIcon size={22} style={{ color: 'var(--accent)' }} />
        <h1 style={{ ...S.h1, flex: 1, fontSize: 19 }}>Guest jukebox</h1>
        <span style={S.guest}><GuestIcon size={14} /><span style={S.ellipsis}>{state.name}</span></span>
      </header>
      {playing ? (
        <Section title="Now playing" icon={state.paused ? <PauseIcon /> : <PlayIcon />}>
          <div style={S.now}>
            <Cover song={playing} size={84} />
            <span style={S.rowText}>
              <span style={{ ...S.title, ...S.nowTitle }}>{playing.title}</span>
              <span style={{ ...S.detail, fontSize: 14 }}>{playing.artist}</span>
              <span style={S.detail}>{playing.album}</span>
            </span>
          </div>
        </Section>
      ) : null}
      <Search jukebox={jukebox} />
      {state.requests.length ? (
        <Section title="Your requests" icon={<NoteIcon />}>
          <ul style={S.list}>
            {state.requests.map((request) => (
              <SongRow key={request.requestId} song={request.song} note={<StatusNote status={request.status} />}>
                <button
                  type="button"
                  title="Remove"
                  aria-label={`Remove ${request.song.title}`}
                  onClick={() => void withdraw(request.requestId)}
                  style={{ ...hybridControlStyles.iconButton, ...S.touch }}
                >
                  <CrossIcon size={18} />
                </button>
              </SongRow>
            ))}
          </ul>
        </Section>
      ) : null}
      {error ? <Note tone="danger">{error}</Note> : null}
      {state.upNext.length ? (
        <Section title="Up next" icon={<NextIcon />}>
          <ul style={S.list}>
            {state.upNext.map((song, i) => <SongRow key={`${i}-${song.id}`} song={song} highlighted={song.mine} />)}
          </ul>
        </Section>
      ) : null}
    </main>
  );
}

export default function GuestPage() {
  useTheme();
  const jukebox = useGuestJukebox();
  useEffect(() => { document.title = 'Guest jukebox · BoogieBox'; }, []);
  switch (jukebox.phase) {
    case 'loading': return <main style={S.page} aria-busy="true" />;
    case 'join': return <Join jukebox={jukebox} />;
    case 'scan': return <Message icon={<QrIcon size={56} />} text="Scan to ask for songs" />;
    case 'outside': return <Message icon={<JukeboxIcon size={56} />} text="Guests need to be on the same network." />;
    case 'ended': return <Message icon={<JukeboxIcon size={56} />} text="The jukebox has ended" />;
    default: return <Party jukebox={jukebox} />;
  }
}

const ellipsis: React.CSSProperties = { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' };

const S: Record<string, React.CSSProperties> = {
  page: {
    maxWidth: 560,
    minHeight: '100dvh',
    margin: '0 auto',
    padding: 'calc(env(safe-area-inset-top, 0px) + 14px) 16px calc(env(safe-area-inset-bottom, 0px) + 28px)',
    display: 'flex',
    flexDirection: 'column',
    gap: 22,
    color: 'var(--text)',
    fontFamily: 'var(--font)',
  },
  centre: { alignItems: 'center', justifyContent: 'center', gap: 16, textAlign: 'center' },
  bigIcon: { color: 'var(--accent)', lineHeight: 0 },
  message: { fontSize: 18, fontWeight: 650 },
  h1: { margin: 0, fontSize: 24, fontWeight: 800, letterSpacing: -0.3 },
  header: { display: 'flex', alignItems: 'center', gap: 10 },
  guest: { display: 'inline-flex', alignItems: 'center', gap: 6, minWidth: 0, maxWidth: '40%', fontSize: 14, color: 'var(--text-muted)' },
  ellipsis,
  form: { width: '100%', maxWidth: 320, display: 'flex', flexDirection: 'column', gap: 14, textAlign: 'left' },
  label: { display: 'flex', flexDirection: 'column', gap: 6, fontSize: 14, color: 'var(--text-muted)' },
  // 16px: smaller inputs make iPhones zoom in.
  input: { ...hybridControlStyles.field, minHeight: 48, width: '100%', fontSize: 16 },
  searchBox: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    minHeight: 50,
    padding: '0 14px',
    border: '1px solid var(--border)',
    borderRadius: 14,
    background: 'var(--surface)',
  },
  searchInput: { flex: 1, minWidth: 0, height: 48, border: 'none', outline: 'none', background: 'transparent', color: 'var(--text)', font: 'inherit', fontSize: 16 },
  heading: { display: 'flex', alignItems: 'center', gap: 8, margin: '0 0 10px', fontSize: 16, fontWeight: 750 },
  headingIcon: { display: 'inline-flex', color: 'var(--accent)', opacity: 0.85 },
  list: { display: 'flex', flexDirection: 'column', gap: 8, margin: 0, padding: 0, listStyle: 'none' },
  row: {
    display: 'flex',
    alignItems: 'center',
    gap: 11,
    minHeight: 64,
    padding: 8,
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface)',
  },
  rowMine: { background: 'var(--accent-soft)', boxShadow: 'inset 3px 0 0 var(--accent)' },
  rowText: { flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 3 },
  title: { ...ellipsis, fontSize: 15, fontWeight: 700 },
  nowTitle: { fontSize: 18, whiteSpace: 'normal' },
  detail: { ...ellipsis, fontSize: 13, color: 'var(--text-muted)' },
  time: { paddingRight: 6, fontSize: 13, color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums' },
  note: { display: 'inline-flex', alignItems: 'center', gap: 5, fontSize: 13, fontWeight: 650 },
  now: { display: 'flex', alignItems: 'center', gap: 14 },
  cover: {
    flexShrink: 0,
    display: 'grid',
    placeItems: 'center',
    borderRadius: 10,
    background: 'var(--surface-subtle)',
    color: 'var(--accent)',
  },
  touch: { width: 46, minWidth: 46, height: 46, minHeight: 46, padding: 0 },
};
