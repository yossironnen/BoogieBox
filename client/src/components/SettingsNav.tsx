// Settings navigation: the drill-down section list shown in the app's left bar while Settings
// is open (Settings, then Advanced one level deeper) and the "Search settings" box in its
// command bar. Which sections and search results a user sees follows their role (admin) and
// the libraries-management permission.
import React, { useEffect, useId, useMemo, useRef, useState } from 'react';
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

// ─── Advanced sections ───────────────────────────────────────────────────────
// Advanced opens one section at a time. Each keeps the element id it had as an in-page anchor,
// so search results and links from elsewhere (Play On, backups, Logs) still name it.

export type AdvancedSectionKey =
  | 'playback' | 'levelling' | 'transitions'
  | 'boogiemix' | 'waveforms' | 'bpm' | 'radio'
  | 'dlna' | 'play-on' | 'subsonic'
  | 'diagnostics' | 'database' | 'backup';

export interface AdvancedSectionDef { key: AdvancedSectionKey; label: string; anchor: string; description: string; adminOnly?: boolean }

const ADVANCED_GROUPS: { label: string; sections: AdvancedSectionDef[] }[] = [
  {
    label: 'Audio',
    sections: [
      { key: 'playback', label: 'Playback', anchor: 'advanced-playback', description: 'Server-side transcoding and its MP3 quality.' },
      { key: 'levelling', label: 'Server levelling', anchor: 'advanced-levelling', description: 'Volume levelling for Play On speakers and Subsonic apps.' },
      { key: 'transitions', label: 'Transitions', anchor: 'advanced-transitions', description: 'How one track hands over to the next.' },
    ],
  },
  {
    label: 'Background analysis',
    sections: [
      { key: 'boogiemix', label: 'BoogieMix', anchor: 'advanced-boogiemix', description: 'Mix output and the deep-analysis engine.' },
      { key: 'waveforms', label: 'Waveforms', anchor: 'advanced-waveforms', description: 'Waveform seekbars, made when needed or in the background.' },
      { key: 'bpm', label: 'BPM analysis', anchor: 'advanced-bpm', description: 'Tempo detection for tracks that have no BPM yet.' },
      { key: 'radio', label: 'Artist Radio', anchor: 'advanced-radio', description: 'The tags Artist Radio uses to pick similar music.' },
    ],
  },
  {
    label: 'Network & apps',
    sections: [
      { key: 'dlna', label: 'DLNA server', anchor: 'advanced-dlna', description: 'Share your music with DLNA players and TVs on your network.' },
      { key: 'play-on', label: 'Play On', anchor: 'advanced-play-on', description: 'Play to speakers and streamers on your network.', adminOnly: true },
      { key: 'subsonic', label: 'Subsonic apps', anchor: 'advanced-subsonic', description: 'The Subsonic API that third-party apps connect to.', adminOnly: true },
    ],
  },
  {
    label: 'Maintenance',
    sections: [
      { key: 'diagnostics', label: 'Diagnostics', anchor: 'advanced-debug', description: 'Extra logging for scans and deep analysis.' },
      { key: 'database', label: 'Database', anchor: 'advanced-database', description: 'The folder that holds the BoogieBox database.', adminOnly: true },
      { key: 'backup', label: 'Backup', anchor: 'advanced-backup', description: 'Scheduled backups and restoring from one.', adminOnly: true },
    ],
  },
];

const ADVANCED_SECTIONS = ADVANCED_GROUPS.flatMap(group => group.sections);

export const FIRST_ADVANCED_SECTION: AdvancedSectionKey = 'playback';

export function advancedSection(key: AdvancedSectionKey): AdvancedSectionDef {
  return ADVANCED_SECTIONS.find(section => section.key === key) ?? ADVANCED_SECTIONS[0];
}

/** The Advanced section an anchor id belongs to, or null when it is not one of them. */
export function advancedSectionForAnchor(anchor: string): AdvancedSectionKey | null {
  return ADVANCED_SECTIONS.find(section => section.anchor === anchor)?.key ?? null;
}

/** A short live status shown at the end of an Advanced row; `attention` marks one that wants action. */
export interface AdvancedHint { text: string; attention?: boolean }

export interface AdvancedNavGroup { label: string; items: { key: AdvancedSectionKey; label: string }[] }

export function advancedNavGroups(isAdmin: boolean): AdvancedNavGroup[] {
  return ADVANCED_GROUPS
    .map(group => ({
      label: group.label,
      items: group.sections.filter(s => isAdmin || !s.adminOnly).map(({ key, label }) => ({ key, label })),
    }))
    .filter(group => group.items.length > 0);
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
  { label: 'Theme mode', tab: 'appearance', anchor: 'appearance-theme-mode', keywords: 'light dark classic custom vintage colours colors palette look' },
  { label: 'Accent source', tab: 'appearance', anchor: 'appearance-accent', keywords: 'adaptive artwork accent colour color' },
  { label: 'Audio output', tab: 'playback', anchor: 'user-audio-output', keywords: 'this pc hi-res device dac exclusive output speakers' },
  { label: 'Volume levelling', tab: 'playback', anchor: 'playback-levelling', keywords: 'replaygain loudness normalise normalize pre-amp volume' },
  { label: 'Vinyl Mode', tab: 'playback', anchor: 'playback-vinyl', keywords: 'needle drop crackle hardcore analog' },
  { label: 'Subsonic apps', tab: 'accounts', anchor: 'accounts-subsonic', keywords: 'connected apps password api key phone clients opensubsonic' },
  { label: 'Scrobbling', tab: 'accounts', anchor: 'settings-scrobbling', keywords: 'listenbrainz libre.fm maloja koito listening history' },
  { label: 'Libraries', tab: 'libraries', keywords: 'folders music add library scan', audience: 'libraries' },
  { label: 'Artist credits', tab: 'libraries', anchor: 'libraries-artist-credits', keywords: 'featuring feat split artists', audience: 'admin' },
  { label: 'Album editions', tab: 'libraries', anchor: 'libraries-album-editions', keywords: 'deluxe remaster duplicates copies', audience: 'admin' },
  { label: 'Auto-scan schedule', tab: 'schedules', keywords: 'scanning schedule interval background queue watch files change automatic', audience: 'libraries' },
  { label: 'Metadata sources', tab: 'integrations', anchor: 'integrations-metadata', keywords: 'musicbrainz cover art album details source order providers', audience: 'admin' },
  { label: 'Discogs', tab: 'integrations', anchor: 'integration-discogs', keywords: 'token key labels styles', audience: 'admin' },
  { label: 'Spotify', tab: 'integrations', anchor: 'integration-spotify', keywords: 'client id secret key', audience: 'admin' },
  { label: 'Listening history', tab: 'integrations', anchor: 'integrations-listening', keywords: 'listenbrainz' },
  { label: 'Users', tab: 'users', keywords: 'accounts pin permissions admin', audience: 'admin' },
  { label: 'Server-side transcoding', tab: 'advanced', anchor: 'advanced-playback', keywords: 'stream direct mp3 transcode', audience: 'admin' },
  { label: 'Server levelling', tab: 'advanced', anchor: 'advanced-levelling', keywords: 'loudness play on dlna volume', audience: 'admin' },
  { label: 'Track transitions', tab: 'advanced', anchor: 'advanced-transitions', keywords: 'crossfade gapless preload beat match tempo', audience: 'admin' },
  { label: 'BoogieMix', tab: 'advanced', anchor: 'advanced-boogiemix', keywords: 'deep analysis python mix sound profiles', audience: 'admin' },
  { label: 'Waveforms', tab: 'advanced', anchor: 'advanced-waveforms', audience: 'admin' },
  { label: 'BPM analysis', tab: 'advanced', anchor: 'advanced-bpm', keywords: 'tempo beats', audience: 'admin' },
  { label: 'Artist Radio', tab: 'advanced', anchor: 'advanced-radio', keywords: 'similar artists metadata', audience: 'admin' },
  { label: 'DLNA server', tab: 'advanced', anchor: 'advanced-dlna', keywords: 'upnp port tv', audience: 'admin' },
  { label: 'Play On', tab: 'advanced', anchor: 'advanced-play-on', keywords: 'renderers speakers upnp wiim guest jukebox party qr', audience: 'admin' },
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
  return <StrokeIcon>{paths[tab]}</StrokeIcon>;
}

export function AdvancedSectionIcon({ section, size = 16 }: { section: AdvancedSectionKey; size?: number }) {
  const paths: Record<AdvancedSectionKey, React.ReactElement> = {
    playback: <><path d="M4 7h14l-3-3M20 17H6l3 3" /></>,
    levelling: <><path d="M6 20V10M12 20V4M18 20v-7" /></>,
    transitions: <><path d="M3 6h4l10 12h4M3 18h4l3-3.6M14 9.6 17 6h4" /></>,
    boogiemix: <><path d="M11 3l1.8 4.2L17 9l-4.2 1.8L11 15l-1.8-4.2L5 9l4.2-1.8z" /><path d="M18 14l.9 2.1L21 17l-2.1.9L18 20l-.9-2.1L15 17l2.1-.9z" /></>,
    waveforms: <><path d="M3 12h1M7 9v6M11 5v14M15 8v8M19 11v2" /></>,
    bpm: <><path d="M9 3h6l3 18H6z" /><path d="M12 15l4-7M8 15h8" /></>,
    radio: <><circle cx="12" cy="12" r="2" /><path d="M16.2 7.8a6 6 0 0 1 0 8.4M7.8 16.2a6 6 0 0 1 0-8.4M19.1 4.9a10 10 0 0 1 0 14.2M4.9 19.1a10 10 0 0 1 0-14.2" /></>,
    dlna: <><rect x="3" y="4" width="18" height="13" rx="2" /><path d="M8 21h8M12 17v4" /></>,
    'play-on': <><rect x="5" y="2" width="14" height="20" rx="2" /><circle cx="12" cy="14" r="4" /><circle cx="12" cy="6" r="1" /></>,
    subsonic: <><rect x="6" y="2" width="12" height="20" rx="2" /><path d="M11 18h2" /></>,
    diagnostics: <><rect x="8" y="6" width="8" height="14" rx="4" /><path d="M12 20v-9M8 12H4M20 12h-4M8 17l-3 2M16 17l3 2M8 8 5 5M16 8l3-3" /></>,
    database: <><ellipse cx="12" cy="5" rx="8" ry="3" /><path d="M4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3" /></>,
    backup: <><path d="M7 18a5 5 0 1 1 .9-9.9A6 6 0 0 1 19 10a4 4 0 0 1-1 7.9" /><path d="M12 13v8M9 16l3-3 3 3" /></>,
  };
  return <StrokeIcon size={size}>{paths[section]}</StrokeIcon>;
}

function scrollingAncestor(element: HTMLElement): HTMLElement | null {
  for (let at = element.parentElement; at; at = at.parentElement) {
    if (at.scrollHeight > at.clientHeight && /auto|scroll/.test(getComputedStyle(at).overflowY)) return at;
  }
  return null;
}

function StrokeIcon({ children, size = 16 }: { children: React.ReactNode; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ flexShrink: 0 }}>
      {children}
    </svg>
  );
}

// ─── Section navigation (drill-down) ─────────────────────────────────────────

export type SettingsNavLevel = 'settings' | 'advanced';

/**
 * Row looks for the bar the list is shown in. The app passes its own sidebar item styles (theme
 * and collapsed state included) so the drilled list looks like the menu it replaced.
 */
export interface SidebarRowStyles {
  row: React.CSSProperties;
  rowActive: React.CSSProperties;
  groupLabel: React.CSSProperties;
}

/**
 * The Settings section list, one level at a time: Settings (with a Home row back to the app),
 * or Advanced (with a row back to Settings). Choosing Advanced drills in.
 */
export function SettingsDrillNav({
  level, groups, active, onSelect, advancedGroups, advancedActive, onSelectAdvanced, hints = {}, onHome, onBack,
  collapsed = false, rowStyles,
}: {
  level: SettingsNavLevel;
  groups: SettingsNavGroup[];
  active: SettingsTabKey;
  onSelect: (tab: SettingsTabKey) => void;
  advancedGroups: AdvancedNavGroup[];
  advancedActive: AdvancedSectionKey;
  onSelectAdvanced: (section: AdvancedSectionKey) => void;
  hints?: Partial<Record<AdvancedSectionKey, AdvancedHint>>;
  /** Leaves Settings for the app's Home; without it there is no Home row. */
  onHome?: () => void;
  onBack: () => void;
  collapsed?: boolean;
  rowStyles?: SidebarRowStyles;
}) {
  const looks = rowStyles ?? DEFAULT_ROW_STYLES;
  const topRef = useRef<HTMLButtonElement>(null);
  const hintId = useId();
  // Which way the last level change went; null until the user changes level (no animation on open).
  const [direction, setDirection] = useState<'in' | 'out' | null>(null);
  const shownLevel = useRef(level);
  useEffect(() => {
    if (shownLevel.current === level) return;
    setDirection(level === 'advanced' ? 'in' : 'out');
    shownLevel.current = level;
    // A new level reads like a new page: start the bar at its top, focus on the way back out.
    const top = topRef.current;
    if (!top) return;
    top.focus({ preventScroll: true });
    scrollingAncestor(top)?.scrollTo?.({ top: 0 });
  }, [level]);

  const rowStyle = (selected: boolean): React.CSSProperties => ({
    ...looks.row,
    ...(collapsed ? {} : S.denseRow),
    ...(selected ? looks.rowActive : {}),
  });
  const label = (text: string) => (collapsed ? null : <span style={S.rowLabel}>{text}</span>);
  const top = level === 'advanced'
    ? { name: 'Back to Settings', text: 'Settings', icon: <path d="M15 18l-6-6 6-6" />, onClick: onBack }
    : onHome ? { name: 'Home', text: 'Home', icon: <><path d="M3 10.5 12 3l9 7.5" /><path d="M5 9.5V21h14V9.5" /></>, onClick: onHome } : null;

  return (
    <div
      key={level}
      className={direction ? 'settings-drill-in' : undefined}
      style={{ ...S.drill, ...(direction === 'out' ? S.fromLeft : {}) } as React.CSSProperties}
      data-settings-nav-level={level}
    >
      {top && (
        <button ref={topRef} type="button" aria-label={top.name} title={top.name} onClick={top.onClick} style={{ ...rowStyle(false), ...S.topRow }}>
          <StrokeIcon>{top.icon}</StrokeIcon>
          {label(top.text)}
        </button>
      )}
      {!collapsed && <div style={S.heading}>{level === 'advanced' ? 'Advanced' : 'Settings'}</div>}
      {level === 'settings' ? (
        <div role="tablist" aria-label="Settings sections" aria-orientation="vertical" style={S.nav}>
          {groups.map(group => (
            <div key={group.label} role="presentation" style={S.group}>
              {!collapsed && <div role="presentation" style={looks.groupLabel}>{group.label}</div>}
              {group.items.map(item => (
                <button
                  key={item.tab}
                  type="button"
                  role="tab"
                  aria-selected={item.tab === active}
                  aria-label={collapsed ? item.label : undefined}
                  title={collapsed ? item.label : undefined}
                  onClick={() => onSelect(item.tab)}
                  style={rowStyle(item.tab === active)}
                >
                  <SettingsTabIcon tab={item.tab} />
                  {label(item.label)}
                  {item.tab === 'advanced' && !collapsed && (
                    <span style={S.drillChevron}><StrokeIcon size={14}><path d="M9 18l6-6-6-6" /></StrokeIcon></span>
                  )}
                </button>
              ))}
            </div>
          ))}
        </div>
      ) : (
        <div role="tablist" aria-label="Advanced sections" aria-orientation="vertical" style={S.nav}>
          {advancedGroups.map(group => (
            <div key={group.label} role="presentation" style={S.group}>
              {!collapsed && <div role="presentation" style={looks.groupLabel}>{group.label}</div>}
              {group.items.map(item => {
                const hint = collapsed ? undefined : hints[item.key];
                return (
                  <button
                    key={item.key}
                    type="button"
                    role="tab"
                    aria-selected={item.key === advancedActive}
                    aria-label={collapsed ? item.label : undefined}
                    // The status is read as the row's description, not as part of its name.
                    aria-describedby={hint ? `${hintId}-${item.key}` : undefined}
                    title={collapsed ? item.label : undefined}
                    onClick={() => onSelectAdvanced(item.key)}
                    style={rowStyle(item.key === advancedActive)}
                  >
                    <AdvancedSectionIcon section={item.key} />
                    {label(item.label)}
                    {hint && (
                      <span id={`${hintId}-${item.key}`} aria-hidden="true" style={{ ...S.hint, ...(hint.attention ? S.hintAttention : {}) }}>
                        {hint.attention && <span style={S.hintDot} />}
                        {hint.text}
                      </span>
                    )}
                  </button>
                );
              })}
            </div>
          ))}
        </div>
      )}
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

// Used when the list is shown on its own (no app sidebar around it), e.g. in tests.
const DEFAULT_ROW_STYLES: SidebarRowStyles = {
  row: {
    ...hybridSettingsStyles.tab,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    width: '100%',
    minHeight: 36,
    padding: '8px 12px',
    textAlign: 'left',
  },
  rowActive: {
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
  },
  groupLabel: {
    padding: '0 12px 6px',
    fontSize: 11,
    fontWeight: 750,
    letterSpacing: 1.2,
    textTransform: 'uppercase',
    color: 'var(--text-faint, var(--text-muted))',
  },
};

const S: Record<string, React.CSSProperties> = {
  drill: { display: 'flex', flexDirection: 'column', gap: 4 },
  // Going back up slides the level in from the left.
  fromLeft: { '--drill-from': '-12px' } as React.CSSProperties,
  nav: { display: 'flex', flexDirection: 'column', gap: 14 },
  group: { display: 'flex', flexDirection: 'column', gap: 2 },
  // Settings lists are longer than the app menu, so their rows are a little tighter.
  denseRow: { padding: '8px 14px', marginBottom: 0, fontSize: 15 },
  rowLabel: { flex: 1, minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  topRow: { color: 'var(--text-muted)', fontWeight: 600 },
  heading: { padding: '10px 14px 14px', fontSize: 20, fontWeight: 750, color: 'var(--text)', letterSpacing: '-0.3px' },
  hint: {
    display: 'inline-flex', alignItems: 'center', gap: 5, flexShrink: 0, marginLeft: 'auto',
    fontSize: 12, fontWeight: 600, color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums', whiteSpace: 'nowrap',
  },
  hintAttention: { color: 'var(--warning, #f0b45b)' },
  hintDot: { width: 6, height: 6, borderRadius: '50%', background: 'currentColor' },
  drillChevron: { display: 'inline-flex', marginLeft: 'auto', color: 'var(--text-muted)' },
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
