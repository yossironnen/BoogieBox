/**
 * Settings › Libraries › Artist credits (admin): which words split an artist text into several artists, the
 * never-split list with a live preview, the per-library online credit sources, and combined artist names
 * from older scans that carry ratings or favourites and need a decision. See
 * wip/multi-artist-credits-plan.md (frames D and E).
 */

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../api';
import type {
  CombinedArtistReview, CreditPreviewLine, CreditRules, Library, LibraryCreditSwitches, RadioMetadataStatus,
} from '../types';
import { CreditRoleIcon } from '../credits/CreditIcons';

const PREVIEW_SAMPLES = ['Calvin Harris feat. Rihanna', 'Simon & Garfunkel', 'Skrillex & Diplo', 'AC/DC'];

const card: React.CSSProperties = {
  padding: '16px 20px', borderRadius: 8, marginBottom: 12,
  backgroundColor: 'var(--surface)', border: '1px solid var(--border)', display: 'grid', gap: 12,
};
const cardTitle: React.CSSProperties = { display: 'flex', alignItems: 'center', gap: 8, fontWeight: 700, fontSize: 15, color: 'var(--text)' };
const note: React.CSSProperties = { color: 'var(--text-muted)', fontSize: 13.5, lineHeight: 1.55 };
const chip = (on: boolean): React.CSSProperties => ({
  display: 'inline-flex', alignItems: 'center', gap: 6, padding: '5px 12px', borderRadius: 999,
  border: `1px solid ${on ? 'var(--accent)' : 'var(--border)'}`,
  background: on ? 'color-mix(in srgb, var(--accent) 16%, transparent)' : 'transparent',
  color: on ? 'var(--text)' : 'var(--text-muted)', fontSize: 13.5, fontWeight: 600, cursor: 'pointer',
  fontFamily: 'var(--font), monospace',
});
const btn = (primary = false): React.CSSProperties => ({
  display: 'inline-flex', alignItems: 'center', gap: 6, padding: '7px 14px', borderRadius: 6, fontSize: 14,
  fontWeight: 600, cursor: 'pointer', fontFamily: 'inherit',
  border: primary ? 'none' : '1px solid var(--border)',
  background: primary ? 'var(--accent)' : 'var(--bg)', color: primary ? 'var(--on-accent, #fff)' : 'var(--text)',
});
const input: React.CSSProperties = {
  background: 'var(--bg)', border: '1px solid var(--border)', borderRadius: 6, padding: '8px 10px',
  color: 'var(--text)', fontSize: 14, fontFamily: 'inherit', width: '100%', boxSizing: 'border-box',
};

function Icon({ path, size = 16 }: { path: string; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ flexShrink: 0 }}>
      <path d={path} />
    </svg>
  );
}

const ICONS = {
  scissors: 'M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM20 4 8.1 15.9M14.5 14.5 20 20M8.1 8.1 12 12',
  link: 'M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7',
  shield: 'M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z',
  search: 'M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM21 21l-4.35-4.35',
  check: 'm5 12 5 5 9-10',
  info: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 16v-4M12 8h.01',
  star: 'm12 3 2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z',
  heart: 'M20.8 4.6a5.5 5.5 0 0 0-7.8 0L12 5.7l-1-1.1a5.5 5.5 0 0 0-7.8 7.8l1 1L12 21l7.8-7.6 1-1a5.5 5.5 0 0 0 0-7.8z',
  image: 'M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM8.5 10a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM21 15l-5-5L5 21',
  merge: 'M6 3v6a6 6 0 0 0 6 6h6M15 12l3 3-3 3M6 21v-6',
  arrow: 'M5 12h14M13 6l6 6-6 6',
};

function sameRules(a: CreditRules | null, b: CreditRules | null): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Percent done, or `null` with nothing to do. */
export function creditProgress(checked?: number, total?: number): number | null {
  if (!total || total <= 0) return null;
  return Math.min(100, Math.round(((checked ?? 0) / total) * 100));
}

function PreviewRow({ line }: { line: CreditPreviewLine }) {
  return (
    <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0, 1fr) auto minmax(0, 1.2fr)', gap: 10, alignItems: 'center', fontSize: 14 }}>
      <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{line.text}</span>
      <span style={{ color: 'var(--text-muted)', opacity: 0.7 }}><Icon path={ICONS.arrow} size={14} /></span>
      <span style={{ display: 'flex', flexWrap: 'wrap', gap: 6, alignItems: 'center' }}>
        {line.credits.map((c, i) => (
          <span key={i} style={{ ...chip(c.role === 'main'), cursor: 'default', padding: '2px 9px', fontSize: 12.5 }}>
            <CreditRoleIcon role={c.role} size={12} />{c.name}
          </span>
        ))}
        {line.kept && (
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4, fontSize: 12, color: 'var(--accent)' }}>
            <Icon path={ICONS.shield} size={12} />{line.kept === 'neverSplit' ? 'never split' : 'known artist'}
          </span>
        )}
        {line.off.length > 0 && (
          <span style={{ fontSize: 12, color: 'var(--text-muted)' }}>{line.off.join(' ')} {line.off.length === 1 ? 'is' : 'are'} off</span>
        )}
      </span>
    </div>
  );
}

export default function ArtistCreditSettings({ libraries }: { libraries: Library[] }) {
  const [available, setAvailable] = useState<string[]>([]);
  const [saved, setSaved] = useState<CreditRules | null>(null);
  const [rules, setRules] = useState<CreditRules | null>(null);
  const [filter, setFilter] = useState('');
  const [tryName, setTryName] = useState('');
  const [preview, setPreview] = useState<CreditPreviewLine[]>([]);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [switches, setSwitches] = useState<Record<string, LibraryCreditSwitches>>({});
  const [status, setStatus] = useState<RadioMetadataStatus | null>(null);
  const [review, setReview] = useState<CombinedArtistReview[] | null>(null);
  const [reviewBusy, setReviewBusy] = useState<string | null>(null);
  const previewToken = useRef(0);

  useEffect(() => {
    api.creditRules()
      .then((view) => {
        const { available: all, ...current } = view;
        setAvailable(all);
        setSaved(current);
        setRules(current);
      })
      .catch((e: any) => setError(e?.message || 'Could not load the artist credit settings.'));
    api.radioMetadataStatus().then(setStatus).catch(() => {});
    api.combinedArtistReview().then(setReview).catch(() => setReview([]));
  }, []);

  useEffect(() => {
    let cancelled = false;
    Promise.all(libraries.map(async (lib) => [String(lib.id), await api.libraryCreditSwitches(lib.id)] as const))
      .then((pairs) => { if (!cancelled) setSwitches(Object.fromEntries(pairs)); })
      .catch(() => {});
    return () => { cancelled = true; };
  }, [libraries]);

  // Live preview of the unsaved rules.
  useEffect(() => {
    if (!rules) return;
    const names = [...(tryName.trim() ? [tryName.trim()] : []), ...PREVIEW_SAMPLES];
    const token = ++previewToken.current;
    const timer = window.setTimeout(() => {
      api.previewCreditRules(rules, names)
        .then((lines) => { if (token === previewToken.current) setPreview(lines); })
        .catch(() => {});
    }, 250);
    return () => window.clearTimeout(timer);
  }, [rules, tryName]);

  const dirty = !sameRules(rules, saved);
  const shownExceptions = useMemo(() => {
    const q = filter.trim().toLowerCase();
    return (rules?.exceptions ?? []).filter((name) => !q || name.toLowerCase().includes(q));
  }, [rules, filter]);
  const canAdd = !!filter.trim()
    && !(rules?.exceptions ?? []).some((name) => name.toLowerCase() === filter.trim().toLowerCase());

  const toggleSeparator = (sep: string) => setRules((prev) => prev && ({
    ...prev,
    separators: prev.separators.includes(sep)
      ? prev.separators.filter((s) => s !== sep)
      : available.filter((s) => s === sep || prev.separators.includes(s)),
  }));
  const addException = () => {
    if (!canAdd) return;
    setRules((prev) => prev && ({ ...prev, exceptions: [...prev.exceptions, filter.trim()] }));
    setFilter('');
  };
  const removeException = (name: string) =>
    setRules((prev) => prev && ({ ...prev, exceptions: prev.exceptions.filter((e) => e !== name) }));

  const save = async () => {
    if (!rules) return;
    setSaving(true);
    setError(null);
    setMessage(null);
    try {
      const next = await api.saveCreditRules(rules);
      setSaved(next);
      setRules(next);
      setMessage('Saved. The next scan reads artist names with these rules.');
    } catch (e: any) {
      setError(e?.message || 'Could not save.');
    } finally {
      setSaving(false);
    }
  };

  const setSwitch = async (libraryId: string, key: keyof LibraryCreditSwitches, value: boolean) => {
    const current = switches[libraryId];
    if (!current) return;
    const next = { ...current, [key]: value };
    setSwitches((prev) => ({ ...prev, [libraryId]: next }));
    try {
      await api.saveLibraryCreditSwitches(libraryId, next);
    } catch (e: any) {
      setSwitches((prev) => ({ ...prev, [libraryId]: current }));
      setError(e?.message || 'Could not save.');
    }
  };

  const decide = useCallback(async (item: CombinedArtistReview, action: 'split' | 'keep') => {
    setReviewBusy(item.id);
    try {
      if (action === 'split') await api.splitCombinedArtist(item.id);
      else await api.keepCombinedArtist(item.id);
      setReview((prev) => (prev ?? []).filter((r) => r.id !== item.id));
      if (action === 'keep') {
        setSaved((prev) => prev && ({ ...prev, exceptions: [...prev.exceptions, item.name] }));
        setRules((prev) => prev && ({ ...prev, exceptions: [...prev.exceptions, item.name] }));
      }
    } catch (e: any) {
      setError(e?.message || 'Could not update the artist.');
    } finally {
      setReviewBusy(null);
    }
  }, []);

  const splitAll = async () => {
    for (const item of review ?? []) {
      await decide(item, 'split');
    }
  };

  if (!rules) {
    return <div style={card}><div style={note}>{error ?? 'Loading artist credit settings…'}</div></div>;
  }
  const recordingPct = creditProgress(status?.creditRecordingsChecked, status?.creditRecordingsTotal);
  const albumPct = creditProgress(status?.creditAlbumsChecked, status?.creditAlbumsTotal);

  return (
    <div data-testid="artist-credit-settings">
      <div style={card}>
        <div style={cardTitle}><span style={{ color: 'var(--accent)' }}><Icon path={ICONS.scissors} /></span>Split artist names on</div>
        <div style={note}>
          Used only when a file has no tag listing each artist separately; tags that do are always used as they are.
          Names after feat., ft. or featuring become featured artists.
        </div>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
          {available.map((sep) => {
            const on = rules.separators.includes(sep);
            return (
              <button key={sep} type="button" style={chip(on)} aria-pressed={on} onClick={() => toggleSeparator(sep)}>
                {on && <Icon path={ICONS.check} size={13} />}{sep}
              </button>
            );
          })}
        </div>
        <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 14, cursor: 'pointer' }}>
          <input
            type="checkbox"
            checked={rules.titleFeat}
            onChange={(e) => setRules((prev) => prev && ({ ...prev, titleFeat: e.target.checked }))}
          />
          "(feat. X)" in a title adds X as a featured artist
        </label>
      </div>

      <div style={card}>
        <div style={cardTitle}><span style={{ color: 'var(--accent)' }}><Icon path={ICONS.link} /></span>Credits from online sources</div>
        <div style={note}>
          Per library. Tags in your files always win; online credits only fill gaps. Matches never add an artist the
          tags don't name, they only split names already there. Discogs needs a Discogs token (Settings › Integrations).
        </div>
        {libraries.map((lib) => {
          const s = switches[String(lib.id)];
          return (
            <div key={String(lib.id)} style={{ display: 'grid', gap: 8 }}>
              <div style={{ fontWeight: 600, fontSize: 14 }}>{lib.name}</div>
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
                {([
                  ['exact', 'MusicBrainz, exact', 'Files that carry a MusicBrainz recording ID'],
                  ['matched', 'MusicBrainz matches', 'Recordings found by search'],
                  ['discogs', 'Discogs matches', 'The album matched on Discogs'],
                ] as const).map(([key, label, hint]) => {
                  const on = !!s?.[key];
                  return (
                    <button
                      key={key}
                      type="button"
                      title={hint}
                      disabled={!s}
                      aria-pressed={on}
                      style={chip(on)}
                      onClick={() => { void setSwitch(String(lib.id), key, !on); }}
                    >
                      {on && <Icon path={ICONS.check} size={13} />}{label}
                    </button>
                  );
                })}
              </div>
            </div>
          );
        })}
        {status && (recordingPct !== null || albumPct !== null) && (
          <div style={{ ...note, display: 'grid', gap: 4 }}>
            {recordingPct !== null && (
              <span>MusicBrainz: {(status.creditRecordingsChecked ?? 0).toLocaleString()} of {(status.creditRecordingsTotal ?? 0).toLocaleString()} recordings looked up ({recordingPct}%).</span>
            )}
            {albumPct !== null && (
              <span>Discogs: {(status.creditAlbumsChecked ?? 0).toLocaleString()} of {(status.creditAlbumsTotal ?? 0).toLocaleString()} albums looked up ({albumPct}%).</span>
            )}
          </div>
        )}
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(280px, 1fr))', gap: 12 }}>
        <div style={card}>
          <div style={cardTitle}><span style={{ color: 'var(--accent)' }}><Icon path={ICONS.shield} /></span>Never split</div>
          <div style={note}>Names that stay one artist whatever the separators say. A name with one MusicBrainz ID in its tags is kept whole anyway.</div>
          <div style={{ display: 'flex', gap: 8 }}>
            <input
              style={input}
              value={filter}
              placeholder="Filter or add a name…"
              aria-label="Filter or add a never-split name"
              onChange={(e) => setFilter(e.target.value)}
              onKeyDown={(e) => { if (e.key === 'Enter') addException(); }}
            />
            <button type="button" style={btn()} disabled={!canAdd} onClick={addException}>Add</button>
          </div>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
            {shownExceptions.map((name) => (
              <span key={name} style={{ ...chip(false), cursor: 'default', color: 'var(--text)' }}>
                {name}
                <button
                  type="button"
                  aria-label={`Remove ${name}`}
                  onClick={() => removeException(name)}
                  style={{ background: 'none', border: 'none', color: 'var(--text-muted)', cursor: 'pointer', padding: 0, fontSize: 15, lineHeight: 1 }}
                >
                  ×
                </button>
              </span>
            ))}
            {!rules.exceptions.length && <span style={note}>No names yet.</span>}
          </div>
        </div>

        <div style={card}>
          <div style={cardTitle}><span style={{ color: 'var(--accent)' }}><Icon path={ICONS.search} /></span>Preview</div>
          <div style={note}>How the rules above read these names.</div>
          <input
            style={input}
            value={tryName}
            placeholder="Try a name…"
            aria-label="Try an artist name"
            onChange={(e) => setTryName(e.target.value)}
          />
          <div style={{ display: 'grid', gap: 8 }} data-testid="credit-preview">
            {preview.map((line) => <PreviewRow key={line.text} line={line} />)}
          </div>
        </div>
      </div>

      <div style={{ display: 'flex', justifyContent: 'flex-end', alignItems: 'center', gap: 10, marginBottom: 20 }}>
        {message && <span role="status" style={note}>{message}</span>}
        {error && <span role="alert" style={{ color: '#f87171', fontSize: 13.5 }}>{error}</span>}
        {!message && !error && <span style={note}>Applies on the next scan.</span>}
        <button type="button" style={btn(true)} disabled={!dirty || saving} onClick={() => { void save(); }}>
          <Icon path={ICONS.check} size={14} />{saving ? 'Saving…' : 'Save'}
        </button>
      </div>

      {review && review.length > 0 && (
        <div style={card} data-testid="combined-artist-review">
          <div style={cardTitle}><span style={{ color: 'var(--accent)' }}><Icon path={ICONS.info} /></span>Combined artist names to review</div>
          <div style={note}>
            These names from older scans, like "A feat. B", have no tracks of their own any more but carry ratings,
            favourites, a photo or a merge. <b>Split</b> moves ratings, favourites and stars to the main artist
            (never overwriting theirs) and drops the photo; <b>Keep as one</b> adds the name to Never split.
          </div>
          {review.map((item) => (
            <div key={item.id} style={{ display: 'grid', gridTemplateColumns: 'minmax(0, 1.2fr) auto minmax(0, 1.4fr) auto auto', gap: 12, alignItems: 'center', paddingTop: 10, borderTop: '1px solid var(--border)' }}>
              <span style={{ fontSize: 14 }}>{item.name}</span>
              <span style={{ color: 'var(--text-muted)', opacity: 0.7 }}><Icon path={ICONS.arrow} size={14} /></span>
              <span style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                {item.creditedTo.map((c, i) => (
                  <span key={i} style={{ ...chip(c.role === 'main'), cursor: 'default', padding: '2px 9px', fontSize: 12.5 }}>
                    <CreditRoleIcon role={c.role} size={12} />{c.name}
                  </span>
                ))}
              </span>
              <span style={{ display: 'flex', gap: 10, fontSize: 12.5, color: 'var(--text-muted)' }}>
                {item.rating != null && <span style={{ display: 'inline-flex', gap: 4, alignItems: 'center' }}><Icon path={ICONS.star} size={12} />{item.rating}</span>}
                {item.favourite && <span style={{ display: 'inline-flex', gap: 4, alignItems: 'center' }}><Icon path={ICONS.heart} size={12} />Favourite</span>}
                {item.locked && <span style={{ display: 'inline-flex', gap: 4, alignItems: 'center' }}><Icon path={ICONS.image} size={12} />Edited</span>}
                {item.mergeMaster && <span style={{ display: 'inline-flex', gap: 4, alignItems: 'center' }}><Icon path={ICONS.merge} size={12} />Merge</span>}
              </span>
              <span style={{ display: 'flex', gap: 6 }}>
                <button type="button" style={btn(true)} disabled={reviewBusy !== null} onClick={() => { void decide(item, 'split'); }}>
                  <Icon path={ICONS.scissors} size={13} />Split
                </button>
                <button type="button" style={btn()} disabled={reviewBusy !== null} onClick={() => { void decide(item, 'keep'); }}>
                  <Icon path={ICONS.shield} size={13} />Keep as one
                </button>
              </span>
            </div>
          ))}
          {review.length > 1 && (
            <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
              <button type="button" style={btn()} disabled={reviewBusy !== null} onClick={() => { void splitAll(); }}>
                <Icon path={ICONS.scissors} size={13} />Split all {review.length}
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
