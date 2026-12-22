/**
 * Settings → Integrations → Metadata → Source order (ADR-0016): the order BoogieBox asks online sources in, per kind of
 * data. Automatic (default) follows the built-in order; Custom lets an admin reorder each list. Sources that
 * need a key can be ordered before they are set up: they show as not set up and are skipped until they are.
 * Used on desktop (drag or arrows) and in the mobile admin panel (`compact`: arrows only).
 */

import React, { useCallback, useEffect, useState } from 'react';
import { api } from '../api';
import type { ProviderOrderKindKey, ProviderOrderProvider, ProviderOrderStatus } from '../types';

const KIND_LABELS: Record<ProviderOrderKindKey, { title: string; detail: string }> = {
  albumCovers: { title: 'Album covers', detail: 'When the album folder and its files have none.' },
  albumDetails: { title: 'Album details', detail: 'Release type, label, styles, and year when tags have none.' },
  artistPhotos: { title: 'Artist photos', detail: 'When you haven’t picked or uploaded one.' },
};

const PROVIDER_COLORS: Record<string, string> = {
  musicbrainz: '#ba478f',
  coverartarchive: '#7a5c99',
  deezer: '#a238ff',
  theaudiodb: '#2f8fd8',
  discogs: '#777',
  spotify: '#1db954',
};

const svg = { width: 16, height: 16, viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 2, strokeLinecap: 'round' as const, strokeLinejoin: 'round' as const, 'aria-hidden': true };

const Icon = {
  auto: () => <svg {...svg}><path d="M12 3l1.8 4.2L18 9l-4.2 1.8L12 15l-1.8-4.2L6 9l4.2-1.8z" /><path d="M19 15l.9 2.1L22 18l-2.1.9L19 21l-.9-2.1L16 18l2.1-.9z" /></svg>,
  custom: () => <svg {...svg}><line x1="4" y1="6" x2="20" y2="6" /><line x1="4" y1="12" x2="20" y2="12" /><line x1="4" y1="18" x2="20" y2="18" /><circle cx="9" cy="6" r="2" fill="var(--surface)" /><circle cx="15" cy="12" r="2" fill="var(--surface)" /><circle cx="7" cy="18" r="2" fill="var(--surface)" /></svg>,
  albumCovers: () => <svg {...svg}><rect x="3" y="3" width="18" height="18" rx="2" /><circle cx="9" cy="9" r="2" /><path d="M21 15l-5-5L5 21" /></svg>,
  albumDetails: () => <svg {...svg}><circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="2.5" /></svg>,
  artistPhotos: () => <svg {...svg}><circle cx="12" cy="8" r="4" /><path d="M4 21c0-4 4-7 8-7s8 3 8 7" /></svg>,
  grip: () => <svg {...svg}><circle cx="9" cy="6" r="1" /><circle cx="15" cy="6" r="1" /><circle cx="9" cy="12" r="1" /><circle cx="15" cy="12" r="1" /><circle cx="9" cy="18" r="1" /><circle cx="15" cy="18" r="1" /></svg>,
  up: () => <svg {...svg}><polyline points="18 15 12 9 6 15" /></svg>,
  down: () => <svg {...svg}><polyline points="6 9 12 15 18 9" /></svg>,
  key: () => <svg {...svg} width={13} height={13}><circle cx="7.5" cy="15.5" r="4.5" /><path d="M10.7 12.3L21 2" /><path d="M16 7l3 3" /></svg>,
  off: () => <svg {...svg} width={13} height={13}><circle cx="12" cy="12" r="9" /><line x1="5.6" y1="5.6" x2="18.4" y2="18.4" /></svg>,
  reset: () => <svg {...svg}><path d="M3 12a9 9 0 1 0 3-6.7" /><polyline points="3 4 3 9 8 9" /></svg>,
};

type Lists = Record<ProviderOrderKindKey, string[]>;

function listsOf(status: ProviderOrderStatus): Lists {
  const lists = { albumCovers: [], albumDetails: [], artistPhotos: [] } as Lists;
  for (const kind of status.kinds) lists[kind.key] = kind.providers.map((p) => p.id);
  return lists;
}

function defaultsOf(status: ProviderOrderStatus): Lists {
  const lists = { albumCovers: [], albumDetails: [], artistPhotos: [] } as Lists;
  for (const kind of status.kinds) lists[kind.key] = [...kind.defaultOrder];
  return lists;
}

function moved(list: string[], from: number, to: number): string[] {
  if (to < 0 || to >= list.length || from === to) return list;
  const next = [...list];
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item);
  return next;
}

/** Shows `id`'s setup card on the same page (desktop Settings has one per keyed source). */
function showProviderSetup(id: string) {
  document.getElementById(`integration-${id}`)?.scrollIntoView({ behavior: 'smooth', block: 'center' });
}

export default function ProviderOrderSetting({ compact = false }: { compact?: boolean }) {
  const [status, setStatus] = useState<ProviderOrderStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [dragging, setDragging] = useState<{ kind: ProviderOrderKindKey; index: number } | null>(null);
  const [albumProgress, setAlbumProgress] = useState<{ checked: number; total: number } | null>(null);

  const refresh = useCallback(() => {
    api.integrations.providerOrder()
      .then((next) => { setStatus(next); setError(null); })
      .catch(() => setError('Sources unavailable.'));
    api.radioMetadataStatus()
      .then((s) => setAlbumProgress(s.albumDetailsTotal ? { checked: s.albumDetailsChecked ?? 0, total: s.albumDetailsTotal } : null))
      .catch(() => setAlbumProgress(null));
  }, []);

  useEffect(() => { refresh(); }, [refresh]);

  const save = async (mode: 'auto' | 'custom', lists?: Lists) => {
    setSaving(true);
    try {
      await api.settings.update({ metadataProviderOrder: JSON.stringify(mode === 'auto' ? { mode } : { mode, ...lists }) });
      setError(null);
      refresh();
    } catch (e) {
      setError(e instanceof Error && e.message ? e.message : 'Could not save.');
    } finally {
      setSaving(false);
    }
  };

  if (!status) {
    return <div style={styles.card}>{error ? <div role="alert" style={styles.error}>{error}</div> : <span style={styles.muted}>Loading…</span>}</div>;
  }

  const custom = status.mode === 'custom';
  const current = listsOf(status);
  const move = (kind: ProviderOrderKindKey, from: number, to: number) => {
    const next = { ...current, [kind]: moved(current[kind], from, to) };
    if (next[kind] !== current[kind]) void save('custom', next);
  };

  return (
    <div style={styles.card}>
      <div role="radiogroup" aria-label="Source order" style={styles.toggle}>
        {([['auto', 'Automatic', Icon.auto], ['custom', 'Custom order', Icon.custom]] as const).map(([mode, label, ModeIcon]) => {
          const active = status.mode === mode;
          return (
            <button
              key={mode}
              type="button"
              role="radio"
              aria-checked={active}
              disabled={saving}
              onClick={() => { if (!active) void save(mode, current); }}
              style={{ ...styles.toggleButton, ...(active ? styles.toggleActive : {}) }}
            >
              <ModeIcon />
              {label}
            </button>
          );
        })}
      </div>
      <div style={styles.muted}>
        {custom
          ? 'Sources are asked from the top. Local images and tags always come first.'
          : 'BoogieBox picks the order and may improve it in new versions. Local images and tags always come first.'}
      </div>

      <div style={{ display: 'grid', gap: 10, gridTemplateColumns: compact ? '1fr' : 'repeat(auto-fit, minmax(220px, 1fr))' }}>
        {status.kinds.map((kind) => {
          const KindIcon = Icon[kind.key];
          return (
            <div key={kind.key} style={styles.kind} aria-label={KIND_LABELS[kind.key].title}>
              <div style={styles.kindTitle}>
                <span style={{ color: 'var(--accent)', opacity: 0.85, display: 'inline-flex' }}><KindIcon /></span>
                {KIND_LABELS[kind.key].title}
              </div>
              <div style={{ ...styles.muted, fontSize: 12 }}>{KIND_LABELS[kind.key].detail}</div>
              <ol style={styles.list}>
                {kind.providers.map((provider, index) => (
                  <ProviderRow
                    key={provider.id}
                    provider={provider}
                    index={index}
                    last={index === kind.providers.length - 1}
                    custom={custom}
                    compact={compact}
                    busy={saving}
                    onMove={(to) => move(kind.key, index, to)}
                    onDragStart={() => setDragging({ kind: kind.key, index })}
                    onDrop={() => {
                      if (dragging && dragging.kind === kind.key) move(kind.key, dragging.index, index);
                      setDragging(null);
                    }}
                  />
                ))}
              </ol>
            </div>
          );
        })}
      </div>

      {albumProgress ? (
        <div style={{ ...styles.muted, display: 'flex', alignItems: 'center', gap: 6 }}>
          <span style={{ color: 'var(--accent)', opacity: 0.85, display: 'inline-flex' }}><Icon.albumDetails /></span>
          Album details: {albumProgress.checked.toLocaleString()} of {albumProgress.total.toLocaleString()} albums looked up
          ({Math.floor((100 * albumProgress.checked) / albumProgress.total)}%).
        </div>
      ) : null}

      {custom ? (
        <div>
          <button type="button" disabled={saving} onClick={() => void save('custom', defaultsOf(status))} style={styles.resetButton}>
            <Icon.reset />
            Reset to recommended order
          </button>
        </div>
      ) : null}
      {error ? <div role="alert" style={styles.error}>{error}</div> : null}
    </div>
  );
}

function ProviderRow({ provider, index, last, custom, compact, busy, onMove, onDragStart, onDrop }: {
  provider: ProviderOrderProvider;
  index: number;
  last: boolean;
  custom: boolean;
  compact: boolean;
  busy: boolean;
  onMove: (to: number) => void;
  onDragStart: () => void;
  onDrop: () => void;
}) {
  const unusable = provider.status !== 'ready';
  const draggable = custom && !compact && !busy;
  return (
    <li
      draggable={draggable}
      onDragStart={draggable ? (e) => { e.dataTransfer.effectAllowed = 'move'; onDragStart(); } : undefined}
      onDragOver={draggable ? (e) => e.preventDefault() : undefined}
      onDrop={draggable ? (e) => { e.preventDefault(); onDrop(); } : undefined}
      style={{ ...styles.row, ...(unusable ? { opacity: 0.6 } : {}), ...(draggable ? { cursor: 'grab' } : {}) }}
    >
      {custom && !compact ? <span style={styles.grip}><Icon.grip /></span> : null}
      <span style={styles.position}>{index + 1}</span>
      <span style={{ width: 8, height: 8, borderRadius: '50%', backgroundColor: PROVIDER_COLORS[provider.id] ?? 'var(--text-muted)', flexShrink: 0 }} />
      <span style={styles.name}>{provider.name}</span>
      {provider.status === 'needs_key' ? (
        compact ? (
          <span style={styles.chip}><Icon.key />Not set up</span>
        ) : (
          <button type="button" style={{ ...styles.chip, cursor: 'pointer' }} onClick={() => showProviderSetup(provider.id)} title={`Set up ${provider.name}`}>
            <Icon.key />Not set up
          </button>
        )
      ) : null}
      {provider.status === 'keyless_off' ? <span style={styles.chip}><Icon.off />Free sources off</span> : null}
      {custom ? (
        <span style={styles.arrows}>
          <button type="button" aria-label={`Move ${provider.name} up`} disabled={busy || index === 0} onClick={() => onMove(index - 1)} style={styles.arrow}><Icon.up /></button>
          <button type="button" aria-label={`Move ${provider.name} down`} disabled={busy || last} onClick={() => onMove(index + 1)} style={styles.arrow}><Icon.down /></button>
        </span>
      ) : null}
    </li>
  );
}

const styles: Record<string, React.CSSProperties> = {
  card: { padding: '16px 20px', borderRadius: 8, marginBottom: 12, backgroundColor: 'var(--surface)', border: '1px solid var(--border)', display: 'grid', gap: 12 },
  toggle: { display: 'inline-flex', gap: 4, padding: 3, borderRadius: 999, border: '1px solid var(--border)', justifySelf: 'start', flexWrap: 'wrap' },
  toggleButton: { display: 'inline-flex', alignItems: 'center', gap: 6, padding: '6px 12px', borderRadius: 999, border: 'none', background: 'transparent', color: 'var(--text-muted)', fontSize: 13, fontWeight: 600, cursor: 'pointer' },
  toggleActive: { background: 'var(--accent)', color: 'var(--on-accent, #fff)' },
  muted: { color: 'var(--text-muted)', fontSize: 13 },
  kind: { border: '1px solid var(--border)', borderRadius: 8, padding: '10px 12px', display: 'grid', gap: 6, alignContent: 'start', minWidth: 0 },
  kindTitle: { display: 'flex', alignItems: 'center', gap: 6, fontWeight: 600, color: 'var(--text)', fontSize: 14 },
  list: { listStyle: 'none', margin: 0, padding: 0, display: 'grid', gap: 4 },
  row: { display: 'flex', alignItems: 'center', gap: 8, padding: '6px 8px', borderRadius: 6, background: 'var(--bg)', minHeight: 32 },
  grip: { color: 'var(--text-muted)', display: 'inline-flex' },
  position: { color: 'var(--text-muted)', fontSize: 12, width: 14, textAlign: 'right' },
  name: { color: 'var(--text)', fontSize: 14, flex: 1, minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  chip: { display: 'inline-flex', alignItems: 'center', gap: 4, fontSize: 11, color: 'var(--text-muted)', border: '1px solid var(--border)', borderRadius: 999, padding: '2px 7px', whiteSpace: 'nowrap', background: 'transparent' },
  arrows: { display: 'inline-flex', gap: 2 },
  arrow: { display: 'inline-flex', alignItems: 'center', justifyContent: 'center', width: 28, height: 28, borderRadius: 6, border: '1px solid var(--border)', background: 'transparent', color: 'var(--text)', cursor: 'pointer', padding: 0 },
  resetButton: { display: 'inline-flex', alignItems: 'center', gap: 6, padding: '6px 12px', borderRadius: 6, border: '1px solid var(--border)', background: 'transparent', color: 'var(--text)', fontSize: 13, cursor: 'pointer' },
  error: { color: 'var(--danger, #e0554d)', fontSize: 13 },
};
