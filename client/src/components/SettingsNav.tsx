// Settings navigation: the grouped section list on the left of the Settings page and the
// "Search settings" box in its command bar. Which sections and search results a user sees
// follows their role (admin) and the libraries-management permission.
import React, { useId, useMemo, useState } from 'react';
import { hybridSettingsStyles } from '../hybridPreview';

export type SettingsTabKey =
  | 'appearance' | 'playback' | 'accounts'
  | 'libraries' | 'schedules' | 'integrations' | 'users'
  | 'advanced' | 'logs' | 'about';

export interface SettingsAccess {
  isAdmin: boolean;
  canManageLibraries: boolean;
}

/** Who may see a section or search result: everyone, library managers (and admins), or admins only. */
type Audience = 'all' | 'libraries' | 'admin';

interface SectionDef { tab: SettingsTabKey; label: string; audience: Audience }

const GROUPS: { label: string; sections: SectionDef[] }[] = [
  {
    label: 'Personal',
    sections: [
      { tab: 'appearance', label: 'Appearance', audience: 'all' },
      { tab: 'playback', label: 'Playback', audience: 'all' },
      { tab: 'accounts', label: 'Connected apps', audience: 'all' },
    ],
  },
  {
    label: 'Server',
    sections: [
      { tab: 'libraries', label: 'Libraries', audience: 'libraries' },
      { tab: 'schedules', label: 'Scanning', audience: 'libraries' },
      { tab: 'integrations', label: 'Integrations', audience: 'all' },
      { tab: 'users', label: 'Users', audience: 'admin' },
    ],
  },
  {
    label: 'System',
    sections: [
      { tab: 'advanced', label: 'Advanced', audience: 'admin' },
      { tab: 'logs', label: 'Logs', audience: 'admin' },
      { tab: 'about', label: 'About', audience: 'all' },
    ],
  },
];

function allowed(audience: Audience, access: SettingsAccess): boolean {
  if (audience === 'admin') return access.isAdmin;
  if (audience === 'libraries') return access.isAdmin || access.canManageLibraries;
  return true;
}

export interface SettingsNavGroup { label: string; items: { tab: SettingsTabKey; label: string }[] }

/**
 * The section groups this user can open, in display order; empty groups are left out.
 * Server and System are for running the server: a non-admin's Integrations (only their own
 * ListenBrainz account, shown as "Listening history") and About sit under Personal instead.
 */
export function settingsNavGroups(access: SettingsAccess): SettingsNavGroup[] {
  const groups = GROUPS.map(group => ({
    label: group.label,
    items: group.sections.filter(s => allowed(s.audience, access)).map(({ tab, label }) => ({ tab, label })),
  }));
  if (!access.isAdmin) {
    const personal = groups[0].items;
    for (const group of groups.slice(1)) {
      for (const tab of ['integrations', 'about'] as SettingsTabKey[]) {
        const at = group.items.findIndex(i => i.tab === tab);
        if (at < 0) continue;
        const [item] = group.items.splice(at, 1);
        personal.push(tab === 'integrations' ? { ...item, label: 'Listening history' } : item);
      }
    }
  }
  return groups.filter(group => group.items.length > 0);
}

function sectionLabels(access: SettingsAccess): Map<SettingsTabKey, string> {
  return new Map(settingsNavGroups(access).flatMap(g => g.items.map(i => [i.tab, i.label] as const)));
}

// ─── Search ──────────────────────────────────────────────────────────────────

interface SearchEntry {
  label: string;
  tab: SettingsTabKey;
  /** Element id to scroll to; without one the result opens the section at its top. */
  anchor?: string;
  keywords?: string;
  audience?: Audience;
}

const SEARCH_ENTRIES: SearchEntry[] = [
  { label: 'Theme mode', tab: 'appearance', anchor: 'appearance-theme-mode', keywords: 'light dark custom vintage colours colors palette look' },
  { label: 'Accent source', tab: 'appearance', anchor: 'appearance-accent', keywords: 'adaptive artwork accent colour color' },
  { label: 'Audio output', tab: 'playback', anchor: 'user-audio-output', keywords: 'this pc hi-res device dac exclusive output speakers' },
  { label: 'Volume levelling', tab: 'playback', anchor: 'playback-levelling', keywords: 'replaygain loudness normalise normalize pre-amp volume' },
  { label: 'Vinyl Mode', tab: 'playback', anchor: 'playback-vinyl', keywords: 'needle drop crackle hardcore analog' },
  { label: 'Subsonic apps', tab: 'accounts', anchor: 'accounts-subsonic', keywords: 'connected apps password api key phone clients opensubsonic' },
  { label: 'Scrobbling', tab: 'accounts', anchor: 'settings-scrobbling', keywords: 'listenbrainz libre.fm maloja koito listening history' },
  { label: 'Libraries', tab: 'libraries', keywords: 'folders music add library scan', audience: 'libraries' },
  { label: 'Artist credits', tab: 'libraries', anchor: 'libraries-artist-credits', keywords: 'featuring feat split artists', audience: 'admin' },
  { label: 'Album editions', tab: 'libraries', anchor: 'libraries-album-editions', keywords: 'deluxe remaster duplicates copies', audience: 'admin' },
  { label: 'Auto-scan schedule', tab: 'schedules', keywords: 'scanning schedule interval background queue', audience: 'libraries' },
  { label: 'Metadata sources', tab: 'integrations', anchor: 'integrations-metadata', keywords: 'musicbrainz cover art album details source order providers', audience: 'admin' },
  { label: 'Discogs', tab: 'integrations', anchor: 'integration-discogs', keywords: 'token key labels styles', audience: 'admin' },
  { label: 'Spotify', tab: 'integrations', anchor: 'integration-spotify', keywords: 'client id secret key', audience: 'admin' },
  { label: 'Listening history', tab: 'integrations', anchor: 'integrations-listening', keywords: 'listenbrainz' },
  { label: 'Users', tab: 'users', keywords: 'accounts pin permissions admin', audience: 'admin' },
  { label: 'Server-side transcoding', tab: 'advanced', anchor: 'advanced-playback', keywords: 'stream direct mp3 transcode', audience: 'admin' },
  { label: 'Server levelling', tab: 'advanced', anchor: 'advanced-levelling', keywords: 'loudness play on dlna volume', audience: 'admin' },
  { label: 'Track transitions', tab: 'advanced', anchor: 'advanced-transitions', keywords: 'crossfade gapless preload', audience: 'admin' },
  { label: 'BoogieMix', tab: 'advanced', anchor: 'advanced-boogiemix', keywords: 'deep analysis python mix sound profiles', audience: 'admin' },
  { label: 'Waveforms', tab: 'advanced', anchor: 'advanced-waveforms', audience: 'admin' },
  { label: 'BPM analysis', tab: 'advanced', anchor: 'advanced-bpm', keywords: 'tempo beats', audience: 'admin' },
  { label: 'Artist Radio', tab: 'advanced', anchor: 'advanced-radio', keywords: 'similar artists metadata', audience: 'admin' },
  { label: 'DLNA server', tab: 'advanced', anchor: 'advanced-dlna', keywords: 'upnp port tv', audience: 'admin' },
  { label: 'Play On', tab: 'advanced', anchor: 'advanced-play-on', keywords: 'renderers speakers upnp wiim', audience: 'admin' },
  { label: 'Subsonic server', tab: 'advanced', anchor: 'advanced-subsonic', keywords: 'opensubsonic api', audience: 'admin' },
  { label: 'Diagnostics', tab: 'advanced', anchor: 'advanced-debug', keywords: 'debug logging', audience: 'admin' },
  { label: 'Database', tab: 'advanced', anchor: 'advanced-database', keywords: 'data folder', audience: 'admin' },
  { label: 'Backup', tab: 'advanced', anchor: 'advanced-backup', keywords: 'restore schedule', audience: 'admin' },
  { label: 'Logs', tab: 'logs', keywords: 'errors warnings server log', audience: 'admin' },
  { label: 'About BoogieBox', tab: 'about', keywords: 'version ko-fi support' },
  { label: 'Updates', tab: 'about', anchor: 'about-updates', keywords: 'new version release check', audience: 'admin' },
];

export interface SettingsSearchResult {
  label: string;
  tab: SettingsTabKey;
  anchor?: string;
  sectionLabel: string;
}

/** Settings matching every word of `query` (label, section name or keywords), labels first. */
export function searchSettings(query: string, access: SettingsAccess, limit = 8): SettingsSearchResult[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const labels = sectionLabels(access);
  const scored: { result: SettingsSearchResult; score: number }[] = [];
  for (const entry of SEARCH_ENTRIES) {
    const sectionLabel = labels.get(entry.tab);
    if (!sectionLabel || !allowed(entry.audience ?? 'all', access)) continue;
    const label = entry.label.toLowerCase();
    const haystack = `${label} ${sectionLabel.toLowerCase()} ${entry.keywords ?? ''}`;
    if (!words.every(w => haystack.includes(w))) continue;
    const score = words.every(w => label.includes(w)) ? (label.startsWith(words[0]) ? 0 : 1) : 2;
    scored.push({ result: { label: entry.label, tab: entry.tab, anchor: entry.anchor, sectionLabel }, score });
  }
  return scored.sort((a, b) => a.score - b.score).slice(0, limit).map(s => s.result);
}

// ─── Icons ───────────────────────────────────────────────────────────────────
// Neutral chrome: inherit the item's text colour so active/inactive is automatic.

export function SettingsTabIcon({ tab }: { tab: SettingsTabKey }) {
  const paths: Record<SettingsTabKey, React.ReactElement> = {
    appearance: <><path d="M12 3a9 9 0 1 0 0 18c1 0 1.6-.8 1.6-1.7 0-.5-.2-.9-.5-1.2-.3-.3-.5-.7-.5-1.2 0-.9.8-1.7 1.7-1.7H16a5 5 0 0 0 5-5c0-4-4-7.2-9-7.2z" /><circle cx="7.5" cy="11" r="1" /><circle cx="10.5" cy="7.5" r="1" /><circle cx="15" cy="8" r="1" /></>,
    playback: <><path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3" /><path d="M1 14h6M9 8h6M17 16h6" /></>,
    accounts: <><path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7" /><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7" /></>,
    libraries: <><path d="M5 4v16M9 4v16" /><path d="M13 5.2l3.9-1 4.1 15.6-3.9 1z" /></>,
    schedules: <><circle cx="12" cy="13" r="8" /><path d="M12 9v4l2.5 2.5" /><path d="M9 2h6" /></>,
    integrations: <><path d="M9 7V3M15 7V3" /><path d="M6 7h12v4a6 6 0 0 1-12 0z" /><path d="M12 17v4" /></>,
    users: <><circle cx="9" cy="8" r="3.5" /><path d="M2.5 20a6.5 6.5 0 0 1 13 0" /><path d="M16 4.5a3.5 3.5 0 0 1 0 7M18 14a6.5 6.5 0 0 1 3.5 6" /></>,
    advanced: <><path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12" /><circle cx="16" cy="6" r="2" /><circle cx="10" cy="12" r="2" /><circle cx="18" cy="18" r="2" /></>,
    logs: <><path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z" /><path d="M14 3v6h6M8 13h8M8 17h5" /></>,
    about: <><circle cx="12" cy="12" r="9" /><path d="M12 11v6M12 7.5h.01" /></>,
  };
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ flexShrink: 0 }}>
      {paths[tab]}
    </svg>
  );
}

// ─── Section navigation ──────────────────────────────────────────────────────

export function SettingsNav({ groups, active, onSelect }: {
  groups: SettingsNavGroup[];
  active: SettingsTabKey;
  onSelect: (tab: SettingsTabKey) => void;
}) {
  return (
    <div role="tablist" aria-label="Settings sections" aria-orientation="vertical" style={S.nav}>
      {groups.map(group => (
        <div key={group.label} role="presentation" style={S.group}>
          <div role="presentation" style={S.groupLabel}>{group.label}</div>
          {group.items.map(item => {
            const selected = item.tab === active;
            return (
              <button
                key={item.tab}
                type="button"
                role="tab"
                aria-selected={selected}
                onClick={() => onSelect(item.tab)}
                style={{ ...S.item, ...(selected ? S.itemActive : {}) }}
              >
                <SettingsTabIcon tab={item.tab} />
                {item.label}
              </button>
            );
          })}
        </div>
      ))}
    </div>
  );
}

// ─── Search box ──────────────────────────────────────────────────────────────

export function SettingsSearch({ access, onPick }: {
  access: SettingsAccess;
  onPick: (result: SettingsSearchResult) => void;
}) {
  const [query, setQuery] = useState('');
  const [highlight, setHighlight] = useState(0);
  const [open, setOpen] = useState(false);
  const listId = useId();
  const results = useMemo(() => searchSettings(query, access), [query, access]);
  const showList = open && query.trim().length > 0;

  const pick = (result: SettingsSearchResult) => {
    onPick(result);
    setQuery('');
    setOpen(false);
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); setHighlight(h => Math.min(h + 1, Math.max(results.length - 1, 0))); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); setHighlight(h => Math.max(h - 1, 0)); }
    else if (e.key === 'Enter' && results[highlight]) { e.preventDefault(); pick(results[highlight]); }
    else if (e.key === 'Escape') { setQuery(''); setOpen(false); }
  };

  return (
    <div style={S.searchWrap}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={S.searchIcon}>
        <circle cx="11" cy="11" r="7" /><path d="M20 20l-3.5-3.5" />
      </svg>
      <input
        type="search"
        role="combobox"
        aria-label="Search settings"
        aria-expanded={showList}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={showList && results[highlight] ? `${listId}-${highlight}` : undefined}
        placeholder="Search settings…"
        value={query}
        onChange={e => { setQuery(e.target.value); setHighlight(0); setOpen(true); }}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onKeyDown={onKeyDown}
        style={S.searchInput}
      />
      {showList && (
        <div id={listId} role="listbox" aria-label="Matching settings" style={S.results}>
          {results.length === 0 && <div style={S.noResults}>No matching settings</div>}
          {results.map((result, i) => (
            <div
              key={`${result.tab}-${result.label}`}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={i === highlight}
              // mousedown, not click: the input's blur would close the list first.
              onMouseDown={e => { e.preventDefault(); pick(result); }}
              onMouseEnter={() => setHighlight(i)}
              style={{ ...S.result, ...(i === highlight ? S.resultActive : {}) }}
            >
              <SettingsTabIcon tab={result.tab} />
              <span style={S.resultLabel}>{result.label}</span>
              <span style={S.resultSection}>{result.sectionLabel}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

const S: Record<string, React.CSSProperties> = {
  nav: { display: 'flex', flexDirection: 'column', gap: 18 },
  group: { display: 'flex', flexDirection: 'column', gap: 2 },
  groupLabel: {
    padding: '0 12px 6px',
    fontSize: 11,
    fontWeight: 750,
    letterSpacing: 1.2,
    textTransform: 'uppercase',
    color: 'var(--text-faint, var(--text-muted))',
  },
  item: {
    ...hybridSettingsStyles.tab,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    width: '100%',
    minHeight: 36,
    padding: '8px 12px',
    textAlign: 'left',
  },
  itemActive: {
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
  },
  searchWrap: { position: 'relative', width: 280, maxWidth: '100%' },
  searchIcon: { position: 'absolute', left: 11, top: '50%', transform: 'translateY(-50%)', color: 'var(--text-muted)', pointerEvents: 'none' },
  searchInput: {
    width: '100%',
    height: 34,
    boxSizing: 'border-box',
    padding: '6px 12px 6px 34px',
    border: '1px solid var(--border)',
    borderRadius: 9,
    background: 'var(--surface)',
    color: 'var(--text)',
    fontFamily: 'inherit',
    fontSize: 14,
    outline: 'none',
  },
  results: {
    position: 'absolute',
    top: 'calc(100% + 6px)',
    left: 0,
    right: 0,
    minWidth: 320,
    padding: 4,
    borderRadius: 10,
    border: '1px solid var(--border)',
    background: 'var(--surface-raised, var(--surface))',
    boxShadow: 'var(--shadow-raised, 0 12px 32px rgba(0,0,0,0.4))',
    zIndex: 40,
  },
  noResults: { padding: '10px 12px', fontSize: 13, color: 'var(--text-muted)' },
  result: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    padding: '8px 10px',
    borderRadius: 7,
    cursor: 'pointer',
    color: 'var(--text-muted)',
    fontSize: 14,
  },
  resultActive: { background: 'var(--surface-hover, var(--surface-subtle))', color: 'var(--text)' },
  resultLabel: { flex: 1, minWidth: 0, color: 'var(--text)', fontWeight: 600 },
  resultSection: { fontSize: 12, color: 'var(--text-muted)' },
};
