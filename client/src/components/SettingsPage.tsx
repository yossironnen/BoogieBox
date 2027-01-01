/**
 * Defines the Settings Page React component and related UI helpers.
 */

import React, { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import { createPortal } from 'react-dom';
import { api, getStreamDirect, setStreamDirect } from '../api';
import type { AppSettings, ScanSchedule, WaveformMappingStatus, BpmAnalysisStatus, BoogieMixDeepAnalysisStatus, AuthUser, AdminQueueEntry, AdminQueueSnapshot, ClientEntityId, Library, AdminPostScanJobType, ProviderUsageSnapshot, ProviderUsageProviderSummary } from '../types';
import { DEFAULT_SETTINGS } from '../types';
import {
  DESKTOP_THEME_MODES,
  THEME_MODE_LABELS,
  hybridControlStyles,
  hybridSettingsStyles,
  HYBRID_FONT_FAMILY,
  type HybridThemeMode,
} from '../hybridPreview';
import { DEFAULT_VINTAGE_STYLE, type VintageStyle } from '../vintageThemes';
import VintageStylePicker from './VintageStylePicker';
import { formatBytes, parseServerDate } from '../utils';
import LibrarySettingsTab from './LibrarySettingsTab';
import UserManagement from './UserManagement';
import LogsView from './LogsView';
import FolderPickerModal from './FolderPickerModal';
import BackupSettingsSection from './BackupSettingsSection';
import ConfirmModal from './ConfirmModal';
import BoogieMixSetupCard from './BoogieMixSetupCard';
import CommandBar from './CommandBar';
import {
  AdvancedSectionIcon,
  advancedNavGroups,
  advancedSection as advancedSectionDef,
  advancedSectionForAnchor,
  FIRST_ADVANCED_SECTION,
  SettingsDrillNav,
  SettingsSearch,
  settingsNavGroups,
  type AdvancedHint,
  type AdvancedSectionKey,
  type SettingsNavLevel,
  type SettingsSearchResult,
  type SettingsTabKey,
  type SidebarRowStyles,
} from './SettingsNav';
import RadioMetadataSettings from './RadioMetadataSettings';
import ArtistCreditSettings from './ArtistCreditSettings';
import AlbumEditionsReport from './AlbumEditionsReport';
import FreeMusicSourcesSetting from './FreeMusicSourcesSetting';
import ProviderOrderSetting from './ProviderOrderSetting';
import PlayOnSettings from './PlayOnSettings';
import SubsonicSettings from './SubsonicSettings';
import ConnectedAppsPanel from './ConnectedAppsPanel';
import ScrobblingPanel, { AccountRow, ScrobbleIcon, useScrobbleAccounts } from './ScrobblingPanel';
import { plausibleListenBrainzToken } from '../scrobbling';
import { InlineStatus, ToggleRow, ToggleSwitch } from './settingsControls';
import BeatMatchReady from './BeatMatchReady';
import UpdateCheckCard from './UpdateCheckCard';
import { ServerLevellingCard, VolumeLevellingCard } from './LoudnessSettings';
import PureModeNote from '../native/PureModeNote';
import { announceCrossfadeSaved } from '../crossfadeEvents';
import AudioOutputSettings from '../native/AudioOutputSettings';
import { DEFAULT_LOUDNESS_PREFS, type LoudnessPrefs } from '../audio/loudness';

// ─── Helpers ─────────────────────────────────────────────────────────────────

export function fmtNextRun(iso: string | null): string {
  if (!iso) return 'Not scheduled';
  const d = parseServerDate(iso);
  if (!d || Number.isNaN(d.getTime())) return 'Not scheduled';
  const now = new Date();
  const diff = d.getTime() - now.getTime();
  if (diff < 0) return 'Overdue';
  const h = Math.floor(diff / 3600000);
  const m = Math.floor((diff % 3600000) / 60000);
  if (h > 23) return `in ${Math.floor(h / 24)}d ${h % 24}h`;
  if (h > 0)  return `in ${h}h ${m}m`;
  return `in ${m}m`;
}

export function fmtLastRun(iso: string | null): string {
  if (!iso) return 'Never';
  return (parseServerDate(iso) ?? new Date(iso)).toLocaleString();
}

export { formatBytes };

function fmtQueueTime(iso: string | null): string {
  if (!iso) return 'n/a';
  return (parseServerDate(iso) ?? new Date(iso)).toLocaleString();
}

export function formatProviderLabel(provider: string): string {
  switch (provider) {
    case 'lastfm':
      return 'Last.fm';
    default:
      return provider.charAt(0).toUpperCase() + provider.slice(1);
  }
}

function formatQueueLine(queueName: string, entry: AdminQueueEntry): string {
  const bits = [`${queueName} #${entry.id}`, `status=${entry.status}`];
  if (entry.library_name) bits.push(`library=${entry.library_name}`);
  if (entry.job_type) bits.push(`type=${entry.job_type}`);
  if (entry.playlist_name) bits.push(`playlist=${entry.playlist_name}`);
  if (entry.track_title) bits.push(`track=${entry.track_title}`);
  if (entry.current_step) bits.push(`step=${entry.current_step}`);
  if (entry.files_found != null || entry.files_scanned != null) bits.push(`files=${entry.files_scanned ?? 0}/${entry.files_found ?? 0}`);
  if (entry.errors != null) bits.push(`errors=${entry.errors}`);
  if (entry.started_at) bits.push(`started=${fmtQueueTime(entry.started_at)}`);
  if (entry.error_message) bits.push(`note=${entry.error_message}`);
  return bits.join(' | ');
}

/** Format Queue Snapshot is part of this module's public API. */
export function formatQueueSnapshot(snapshot: AdminQueueSnapshot | null): string {
  if (!snapshot) return 'No queue snapshot loaded yet.';
  const sections: Array<{ label: string; key: string; items: AdminQueueEntry[] }> = [
    { label: 'Scan Queue', key: 'scan', items: snapshot.queues.scan },
    { label: 'Post-Scan Queue', key: 'post-scan', items: snapshot.queues.postScan },
    { label: 'Mix Queue', key: 'mix', items: snapshot.queues.mix },
    { label: 'Deep Analysis Queue', key: 'deep-analysis', items: snapshot.queues.deepAnalysis },
  ];
  const lines = [`Snapshot: ${fmtQueueTime(snapshot.fetched_at)}`];
  for (const section of sections) {
    lines.push('');
    lines.push(`${section.label} (${section.items.length})`);
    if (section.items.length === 0) {
      lines.push('  idle');
      continue;
    }
    for (const entry of section.items) lines.push(`  ${formatQueueLine(section.key, entry)}`);
  }
  return lines.join('\n');
}

export function formatQueueStateLabel(status: string): string {
  switch (status) {
    case 'running':
      return 'Running';
    case 'pending':
      return 'Queued';
    case 'failed':
      return 'Failed';
    case 'done':
      return 'Done';
    case 'cancelled':
      return 'Cancelled';
    default:
      return status;
  }
}

type QueueIconKey = 'refresh' | 'artistImage' | 'albumImage' | 'cloud' | 'lyrics' | 'styles' | 'stop' | 'cancel' | 'code' | 'help' | 'checkCircle' | 'save';

const QueueIcon: Record<QueueIconKey, () => React.ReactElement> = {
  refresh: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="23 4 23 10 17 10" />
      <polyline points="1 20 1 14 7 14" />
      <path d="M3.51 9a9 9 0 0114.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0020.49 15" />
    </svg>
  ),
  artistImage: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="8" r="4" />
      <path d="M4 21v-1a7 7 0 0114 0v1" />
    </svg>
  ),
  albumImage: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="9" />
      <circle cx="12" cy="12" r="2.5" />
    </svg>
  ),
  cloud: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M17.5 19H7a4.5 4.5 0 01-.5-8.97A5.5 5.5 0 0117.24 8.03 4 4 0 0117.5 19z" />
    </svg>
  ),
  lyrics: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="4" y1="7" x2="20" y2="7" />
      <line x1="4" y1="12" x2="16" y2="12" />
      <line x1="4" y1="17" x2="12" y2="17" />
    </svg>
  ),
  styles: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M20.59 13.41L11 3.83A2 2 0 009.59 3.24L3.24 9.59A2 2 0 003.83 11l9.58 9.59a2 2 0 002.83 0l4.35-4.35a2 2 0 000-2.83z" />
      <circle cx="7.5" cy="7.5" r="1" fill="currentColor" stroke="none" />
    </svg>
  ),
  stop: () => (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" stroke="none">
      <rect x="5" y="5" width="14" height="14" rx="2" />
    </svg>
  ),
  cancel: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="18" y1="6" x2="6" y2="18" />
      <line x1="6" y1="6" x2="18" y2="18" />
    </svg>
  ),
  code: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="16 18 22 12 16 6" />
      <polyline points="8 6 2 12 8 18" />
    </svg>
  ),
  help: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="9" />
      <path d="M9.5 9a2.5 2.5 0 014.9.8c0 1.7-2.4 2-2.4 3.7" />
      <circle cx="12" cy="17" r="0.6" fill="currentColor" stroke="none" />
    </svg>
  ),
  checkCircle: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="9" />
      <polyline points="8 12.5 11 15.5 16 9" />
    </svg>
  ),
  save: () => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M5 3h11l3 3v15H5z" />
      <path d="M8 3v6h8V3" />
      <path d="M8 21v-7h8v7" />
    </svg>
  ),
};

const MUSIC_POST_SCAN_ACTIONS: Array<{ jobType: AdminPostScanJobType; label: string; icon: QueueIconKey }> = [
  { jobType: 'refresh_library_mappings', label: 'Refresh mappings', icon: 'refresh' },
  { jobType: 'cache_artist_images', label: 'Cache artist images', icon: 'artistImage' },
  { jobType: 'cache_album_images', label: 'Cache album images', icon: 'albumImage' },
  { jobType: 'warm_track_lyrics', label: 'Warm lyrics', icon: 'lyrics' },
];

function getLibraryPostScanActions(library: Library): Array<{ jobType: AdminPostScanJobType; label: string; icon: QueueIconKey }> {
  return MUSIC_POST_SCAN_ACTIONS;
}

// ─── Color Swatch ─────────────────────────────────────────────────────────────

function ColorInput({ label, value, onChange }: { label: string; value: string; onChange: (v: string) => void }) {
  const inputLabel = `${label} custom color`;
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 12, minWidth: 0 }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 8, flex: 1 }}>
        <input
          aria-label={`${label} color picker`}
          type="color"
          value={value}
          onChange={e => onChange(e.target.value)}
          style={{
            width: 40, height: 36, border: '1px solid var(--border)', borderRadius: 10,
            cursor: 'pointer', backgroundColor: 'var(--surface-subtle)', padding: 3,
          }}
        />
        <div>
          <div style={{ fontSize: 14, color: 'var(--text)', fontWeight: 500 }}>{label}</div>
          <div style={{ fontSize: 12, color: 'var(--text-muted)', fontFamily: 'monospace' }}>{value}</div>
        </div>
      </div>
      <input
        aria-label={inputLabel}
        type="text"
        value={value}
        onChange={e => onChange(e.target.value)}
        style={{
          ...hybridControlStyles.field,
          width: 108, minHeight: 36, padding: '7px 9px', fontSize: 13,
          fontFamily: 'monospace',
        }}
      />
    </div>
  );
}

// ─── Integration Connector ─────────────────────────────────────────────────

const integrationIconProps = {
  viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 2,
  strokeLinecap: 'round' as const, strokeLinejoin: 'round' as const, 'aria-hidden': true,
};

/** Icons for the Integrations tab's areas and headings. */
const IntegrationsIcon = {
  image: () => (
    <svg width="20" height="20" {...integrationIconProps} style={{ color: 'var(--accent)', opacity: 0.85 }}>
      <rect x="3" y="3" width="18" height="18" rx="2" /><circle cx="9" cy="9" r="2" /><path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21" />
    </svg>
  ),
  music: () => (
    <svg width="20" height="20" {...integrationIconProps} style={{ color: 'var(--accent)', opacity: 0.85 }}>
      <path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" />
    </svg>
  ),
  key: () => (
    <svg width="16" height="16" {...integrationIconProps}>
      <circle cx="7.5" cy="15.5" r="5.5" /><path d="m21 2-9.6 9.6" /><path d="m15.5 7.5 3 3L22 7l-3-3" />
    </svg>
  ),
  order: () => (
    <svg width="16" height="16" {...integrationIconProps}>
      <path d="M3 6h13M3 12h9M3 18h5" /><path d="m17 15 3 3 3-3M20 9v9" />
    </svg>
  ),
  chart: () => (
    <svg width="16" height="16" {...integrationIconProps} style={{ color: 'var(--accent)', opacity: 0.85 }}>
      <path d="M3 3v18h18" /><path d="m7 15 4-4 3 3 5-6" />
    </svg>
  ),
  chevron: () => (
    <svg width="16" height="16" {...integrationIconProps}>
      <path d="m9 18 6-6-6-6" />
    </svg>
  ),
};

type ConnectorStatus = 'not_configured' | 'saved' | 'connected' | 'failed';

function connectorStatus(configured: boolean, connected: boolean | null): ConnectorStatus {
  if (!configured) return 'not_configured';
  if (connected === true) return 'connected';
  if (connected === false) return 'failed';
  return 'saved';
}

const CONNECTOR_STATUS_LABEL: Record<ConnectorStatus, string> = {
  not_configured: 'Not set up',
  saved: 'Saved',
  connected: 'Connected',
  failed: 'Failed',
};

const CONNECTOR_STATUS_COLOR: Record<ConnectorStatus, string> = {
  not_configured: 'var(--text-muted)',
  saved: 'var(--text)',
  connected: 'var(--success)',
  failed: 'var(--danger)',
};

function IntegrationConnector({
  dotColor,
  name,
  description,
  status,
  statusLabels,
  helpOpen,
  onToggleHelp,
  helpContent,
  onTest,
  onSave,
  busy,
  errorMessage,
  footer,
  badge,
  getKey,
  children,
}: {
  dotColor: string;
  name: string;
  description: string;
  /** A green chip by the name, e.g. "Free key". */
  badge?: string;
  /** A visible "how to get a key" line: link text, address, and the steps after it. */
  getKey?: { label: string; href: string; steps: string };
  status: ConnectorStatus;
  /** Per-card badge wording (e.g. "Key valid" where "Connected" would suggest a linked account). */
  statusLabels?: Partial<Record<ConnectorStatus, string>>;
  helpOpen: boolean;
  onToggleHelp: () => void;
  helpContent: React.ReactNode;
  onTest: () => void;
  onSave: () => void;
  busy: boolean;
  errorMessage: string | null;
  /** Shown under the inputs (account details, notes). */
  footer?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <div id={`integration-${name.toLowerCase()}`} style={{ padding: '14px 16px', borderRadius: 8, backgroundColor: 'var(--surface)', border: '1px solid var(--border)', marginBottom: 12 }}>
      <div style={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', gap: 12 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, minWidth: 0 }}>
          <span style={{ width: 9, height: 9, borderRadius: '50%', backgroundColor: dotColor, flexShrink: 0 }} />
          <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)' }}>{name}</div>
          {badge && <span style={P.freeBadge}>{badge}</span>}
          <span style={{ fontSize: 12, color: CONNECTOR_STATUS_COLOR[status], border: '1px solid var(--border)', borderRadius: 999, padding: '2px 8px', whiteSpace: 'nowrap' }}>
            {statusLabels?.[status] ?? CONNECTOR_STATUS_LABEL[status]}
          </span>
        </div>
        <div style={{ display: 'flex', gap: 6, flexShrink: 0 }}>
          <button
            type="button"
            onClick={onToggleHelp}
            style={{ ...hybridControlStyles.iconButton, ...(helpOpen ? { color: 'var(--accent)', borderColor: 'var(--accent)' } : {}) }}
            title={helpOpen ? 'Hide setup instructions' : 'Setup instructions'}
            aria-label={helpOpen ? 'Hide setup instructions' : 'Setup instructions'}
          >
            <QueueIcon.help />
          </button>
          <button
            type="button"
            onClick={onTest}
            disabled={busy}
            style={{ ...hybridControlStyles.iconButton, ...(busy ? { opacity: 0.6 } : {}) }}
            title="Test connection"
            aria-label={`Test ${name} connection`}
          >
            <QueueIcon.checkCircle />
          </button>
          <button
            type="button"
            onClick={onSave}
            disabled={busy}
            style={{ ...hybridControlStyles.iconButton, color: 'var(--accent)', ...(busy ? { opacity: 0.6 } : {}) }}
            title="Save"
            aria-label={`Save ${name} credentials`}
          >
            <QueueIcon.save />
          </button>
        </div>
      </div>
      <p style={{ color: 'var(--text-muted)', fontSize: 14, lineHeight: 1.6, margin: '8px 0 0' }}>{description}</p>
      {getKey && (
        <div style={{ marginTop: 6, fontSize: 13.5, color: 'var(--text-muted)', lineHeight: 1.6 }}>
          <a href={getKey.href} target="_blank" rel="noreferrer" style={{ color: 'var(--accent)', fontWeight: 600, textDecoration: 'none' }}>
            {getKey.label} →
          </a>{' '}
          {getKey.steps}
        </div>
      )}
      {helpOpen && (
        <div style={{ marginTop: 10, padding: '10px 12px', borderRadius: 6, backgroundColor: 'var(--bg)', border: '1px solid var(--border)', fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6 }}>
          {helpContent}
        </div>
      )}
      <div style={{ display: 'flex', gap: 8, alignItems: 'flex-start', flexWrap: 'wrap', marginTop: 12 }}>
        {children}
      </div>
      {footer}
      {errorMessage && (
        <div style={{ marginTop: 8, fontSize: 14, color: 'var(--danger)' }}>{errorMessage}</div>
      )}
    </div>
  );
}

/** Folds a legacy "✓ …" / "✗ …" / "Testing…" result string into: nothing (success
 * already shows via the status pill), a muted in-progress note, or an error line. */
function connectorMessage(result: string | null): string | null {
  if (!result) return null;
  if (result.startsWith('✓')) return null;
  if (/^Testing/.test(result)) return result;
  return result.replace(/^✗\s*/, '');
}

/** Integrations → ListenBrainz: the signed-in user's own account, so every user sees it, not just admins. */
export function ListenBrainzConnector() {
  const lb = useScrobbleAccounts();
  const [token, setToken] = useState('');
  const [helpOpen, setHelpOpen] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testError, setTestError] = useState<string | null>(null);
  const [testNote, setTestNote] = useState<string | null>(null);
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const account = lb.account('listenbrainz');

  const checkToken = (): string | null => {
    const t = token.trim();
    setTestNote(null);
    if (!t) { setTestError('Enter a token first'); return null; }
    if (!plausibleListenBrainzToken(t)) { setTestError('That does not look like a ListenBrainz user token'); return null; }
    setTestError(null);
    return t;
  };

  const test = async () => {
    const t = checkToken();
    if (!t) return;
    setTesting(true);
    setTestNote('Testing…');
    try {
      const resp = await fetch('https://api.listenbrainz.org/1/validate-token', { headers: { Authorization: `Token ${t}` } });
      const j = await resp.json().catch(() => ({})) as { valid?: boolean; user_name?: string };
      if (resp.ok && j.valid) {
        setTestNote(j.user_name ? `Token is valid for ${j.user_name}. Save to connect.` : 'Token is valid. Save to connect.');
      } else {
        setTestNote(null);
        setTestError('ListenBrainz did not accept this token');
      }
    } catch (e: unknown) {
      setTestNote(null);
      setTestError(`Network error: ${e instanceof Error ? e.message : 'request failed'}`);
    } finally {
      setTesting(false);
    }
  };

  const save = async () => {
    const t = checkToken();
    if (!t) return;
    if (await lb.connectListenBrainz(t)) setToken('');
  };

  const hookError = lb.result?.startsWith('Error: ') ? lb.result.slice('Error: '.length) : null;

  return (
    <>
      <IntegrationConnector
        dotColor="#eb743b"
        name="ListenBrainz"
        description="Sends what you play here, on Play On speakers and in Subsonic apps to your own ListenBrainz account."
        badge="Free account"
        status={connectorStatus(!!account, account ? !account.needsReconnect : null)}
        helpOpen={helpOpen}
        onToggleHelp={() => setHelpOpen((v) => !v)}
        helpContent={
          <>
            <strong style={{ color: 'var(--text)' }}>1.</strong> Sign in at{' '}
            <a href="https://listenbrainz.org/settings/" target="_blank" rel="noreferrer" style={{ color: 'var(--accent)' }}>
              listenbrainz.org/settings
            </a>{' '}
            <strong style={{ color: 'var(--text)' }}>2.</strong> Copy your <em>User token</em>{' '}
            <strong style={{ color: 'var(--text)' }}>3.</strong> Paste it below and save.
          </>
        }
        onTest={() => void test()}
        onSave={() => void save()}
        busy={lb.busy || testing}
        errorMessage={testError ?? hookError}
        footer={(account || testNote) && (
          <div style={{ display: 'grid', gap: 8, marginTop: 12 }}>
            {account?.needsReconnect && (
              <div role="alert" style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13, color: 'var(--warning, #f59e0b)' }}>
                <ScrobbleIcon.Warning size={14} /> ListenBrainz stopped accepting this token. Enter a new one.
              </div>
            )}
            {account && <AccountRow service="listenbrainz" account={account} />}
            {testNote && <div style={{ fontSize: 14, color: 'var(--text-muted)' }}>{testNote}</div>}
          </div>
        )}
      >
        <input
          type="password"
          autoComplete="off"
          aria-label="ListenBrainz user token"
          maxLength={128}
          placeholder={account ? 'Paste a new token to replace it…' : 'Paste your ListenBrainz user token…'}
          value={token}
          onChange={e => { setToken(e.target.value); setTestError(null); setTestNote(null); }}
          style={{
            flex: 1, minWidth: 240,
            backgroundColor: 'var(--bg)', border: '1px solid var(--border)',
            color: 'var(--text)', borderRadius: 6, padding: '8px 12px',
            fontSize: 15, fontFamily: 'monospace', outline: 'none',
          }}
        />
        {account && (
          <button
            type="button"
            disabled={lb.busy}
            onClick={() => setConfirmDisconnect(true)}
            style={hybridControlStyles.dangerButton}
            aria-label="Disconnect ListenBrainz"
          >
            Disconnect
          </button>
        )}
      </IntegrationConnector>
      {confirmDisconnect && (
        <ConfirmModal
          title="Disconnect ListenBrainz?"
          message="Plays waiting to be sent to it are dropped."
          confirmLabel="Disconnect"
          tone="danger"
          onConfirm={() => { setConfirmDisconnect(false); void lb.disconnect('listenbrainz'); }}
          onCancel={() => setConfirmDisconnect(false)}
        />
      )}
    </>
  );
}

const THEME_MODE_ICON_PROPS = {
  width: 15, height: 15, viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor',
  strokeWidth: 2, strokeLinecap: 'round', strokeLinejoin: 'round', 'aria-hidden': true,
} as const;

function ThemeModeIcon({ mode }: { mode: HybridThemeMode }) {
  if (mode === 'light') {
    return <svg {...THEME_MODE_ICON_PROPS}><circle cx="12" cy="12" r="4" /><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" /></svg>;
  }
  if (mode === 'dark') {
    return <svg {...THEME_MODE_ICON_PROPS}><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z" /></svg>;
  }
  if (mode === 'dark-classic') {
    // The Dark moon with a star beside it.
    return <svg {...THEME_MODE_ICON_PROPS}><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z" /><path d="M18.5 2.5v5M16 5h5" /></svg>;
  }
  if (mode === 'custom') {
    return <svg {...THEME_MODE_ICON_PROPS}><circle cx="13.5" cy="6.5" r="1.5" /><circle cx="17.5" cy="10.5" r="1.5" /><circle cx="8.5" cy="7.5" r="1.5" /><circle cx="6.5" cy="12.5" r="1.5" /><path d="M12 2a10 10 0 0 0 0 20c1 0 1.7-.8 1.7-1.7 0-.4-.2-.8-.4-1.1-.3-.3-.4-.7-.4-1.1 0-.9.8-1.7 1.7-1.7h2A5.5 5.5 0 0 0 22 11c0-5-4.5-9-10-9z" /></svg>;
  }
  // Vintage: a hi-fi radio.
  return <svg {...THEME_MODE_ICON_PROPS}><rect x="2" y="7" width="20" height="13" rx="2" /><circle cx="8" cy="13.5" r="3" /><path d="M14 12h5M14 16h5M7 7l4-4" /></svg>;
}

function SettingsPanel({
  id,
  title,
  description,
  children,
}: {
  id?: string;
  title: string;
  description?: string;
  children: React.ReactNode;
}) {
  return (
    <section id={id} aria-label={title} style={hybridSettingsStyles.panel}>
      <div style={hybridSettingsStyles.panelHeader}>
        <div>
          <div style={hybridSettingsStyles.sectionTitle}>{title}</div>
          {description && <div style={hybridSettingsStyles.panelDescription}>{description}</div>}
        </div>
      </div>
      {children}
    </section>
  );
}

// ─── Theme Presets ────────────────────────────────────────────────────────────

const ORIGINAL_THEME_KEYS: Array<keyof AppSettings> = [
  'colorBg',
  'colorSurface',
  'colorBorder',
  'colorAccent',
  'colorText',
  'colorTextMuted',
  'bgTexture',
];

const ORIGINAL_THEME = Object.fromEntries(
  ORIGINAL_THEME_KEYS.map((key) => [key, DEFAULT_SETTINGS[key]])
) as Partial<AppSettings>;

/** THEME PRESETS is part of this module's public API. */
export const THEME_PRESETS: { label: string; settings: Partial<AppSettings> }[] = [
  {
    label: 'Dark (default)',
    settings: {
      colorBg: '#09090b', colorSurface: '#111113', colorBorder: '#27272a',
      colorAccent: '#6366f1', colorText: '#e4e4e7', colorTextMuted: '#71717a',
    },
  },
  {
    label: 'Midnight Blue',
    settings: {
      colorBg: '#0a0f1e', colorSurface: '#0f172a', colorBorder: '#1e293b',
      colorAccent: '#38bdf8', colorText: '#e2e8f0', colorTextMuted: '#64748b',
    },
  },
  {
    label: 'Forest',
    settings: {
      colorBg: '#0a130a', colorSurface: '#0f1f0f', colorBorder: '#1a3a1a',
      colorAccent: '#4ade80', colorText: '#dcfce7', colorTextMuted: '#4b7a4b',
    },
  },
  {
    label: 'Warm Dark',
    settings: {
      colorBg: '#1a1208', colorSurface: '#241b0f', colorBorder: '#3d2e1a',
      colorAccent: '#f59e0b', colorText: '#fef3c7', colorTextMuted: '#78614a',
    },
  },
  {
    label: 'Light',
    settings: {
      colorBg: '#f8f8f8', colorSurface: '#ffffff', colorBorder: '#e4e4e7',
      colorAccent: '#6366f1', colorText: '#18181b', colorTextMuted: '#71717a',
    },
  },
  {
    label: 'Solarized',
    settings: {
      colorBg: '#002b36', colorSurface: '#073642', colorBorder: '#124652',
      colorAccent: '#268bd2', colorText: '#839496', colorTextMuted: '#586e75',
    },
  },
  {
    label: 'Neon Groove',
    settings: {
      colorBg: '#0A0A14', colorSurface: '#121225', colorBorder: '#2A2A4A',
      colorAccent: '#FF4FD8', colorText: '#F5F7FF', colorTextMuted: '#9CA3C7',
      fontFamily: 'Fira Code',
    },
  },
  {
    label: 'Disco Citrus',
    settings: {
      colorBg: '#151008', colorSurface: '#1F1710', colorBorder: '#3A2A1A',
      colorAccent: '#00D1B2', colorText: '#FDF3DE', colorTextMuted: '#B89C78',
      fontFamily: 'Source Code Pro',
    },
  },
  {
    label: 'Ivory Ledger',
    settings: {
      colorBg: '#F6F3EC', colorSurface: '#FFFFFF', colorBorder: '#D8D0C2',
      colorAccent: '#3A5A98', colorText: '#1F2937', colorTextMuted: '#6B7280',
      fontFamily: 'Inter',
    },
  },
  {
    label: 'Oxford Brass',
    settings: {
      colorBg: '#0F172A', colorSurface: '#111C33', colorBorder: '#24324D',
      colorAccent: '#C8A76A', colorText: '#E5E7EB', colorTextMuted: '#94A3B8',
      fontFamily: 'IBM Plex Mono',
    },
  },
  {
    label: 'Graphite Mint',
    settings: {
      colorBg: '#0B0F12', colorSurface: '#11181F', colorBorder: '#24303A',
      colorAccent: '#22C55E', colorText: '#E6EDF3', colorTextMuted: '#8B9BB0',
      fontFamily: 'JetBrains Mono',
    },
  },
];

// ─── Frequency options ────────────────────────────────────────────────────────

const FREQ_OPTIONS = [
  { label: '30 minutes',  value: 0.5 },
  { label: '1 hour',      value: 1 },
  { label: '2 hours',     value: 2 },
  { label: '4 hours',     value: 4 },
  { label: '6 hours',     value: 6 },
  { label: '12 hours',    value: 12 },
  { label: 'Daily',       value: 24 },
  { label: 'Every 2 days', value: 48 },
  { label: 'Weekly',      value: 168 },
];

const WAVEFORM_BATCH_OPTIONS = [25, 50, 100, 250, 500, 1000];

// ─── Schedule Row ─────────────────────────────────────────────────────────────

/** Folder with a refresh arrow: scanning a folder by itself when its files change. */
function FolderWatchIcon() {
  return (
    <svg width={16} height={16} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M21 11V8a2 2 0 0 0-2-2h-8L9 3H5a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h5" />
      <path d="M21 17.5a3.5 3.5 0 1 1-1-2.45" />
      <path d="M21 13v2.5h-2.5" />
    </svg>
  );
}

function ScheduleRow({
  library,
  schedule,
  onSave,
  onDelete,
  onWatchChange,
}: {
  library: Library;
  schedule: ScanSchedule | null;
  onSave: (libraryId: ClientEntityId, enabled: boolean, freq: number) => Promise<void>;
  onDelete: (libraryId: ClientEntityId) => Promise<void>;
  onWatchChange: (libraryId: ClientEntityId, enabled: boolean) => Promise<void>;
}) {
  const [enabled, setEnabled] = useState(schedule ? Boolean(schedule.enabled) : false);
  const [freq, setFreq] = useState(schedule?.frequency_hours ?? 24);
  const [saving, setSaving] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [watchSaving, setWatchSaving] = useState(false);
  const [watchError, setWatchError] = useState<string | null>(null);
  const watched = library.watch_enabled ?? true;

  const toggleWatch = async () => {
    setWatchSaving(true);
    setWatchError(null);
    try {
      await onWatchChange(library.id, !watched);
    } catch (e: any) {
      setWatchError(`Error: ${e.message}`);
    } finally {
      setWatchSaving(false);
    }
  };

  useEffect(() => {
    if (schedule) {
      setEnabled(Boolean(schedule.enabled));
      setFreq(schedule.frequency_hours);
    }
  }, [schedule]);

  const save = async () => {
    setSaving(true);
    await onSave(library.id, enabled, freq);
    setSaving(false);
    setDirty(false);
  };

  const toggle = (val: boolean) => { setEnabled(val); setDirty(true); };
  const changeFreq = (val: number) => { setFreq(val); setDirty(true); };

  return (
    <div style={Sc.row}>
      <div style={{ flex: 1, minWidth: 0 }}>
        <div style={{ fontWeight: 600, fontSize: 15, color: 'var(--text)', marginBottom: 2 }}>
          {library.name}
        </div>
        <div style={{ fontSize: 13, color: 'var(--text-muted)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
          {library.primary_path ?? library.path}
        </div>
        {schedule && (
          <div style={{ fontSize: 12, color: 'var(--text-muted)', marginTop: 4, display: 'flex', gap: 16 }}>
            <span>Last: {fmtLastRun(schedule.last_run)}</span>
            {schedule.enabled ? <span>Next: {fmtNextRun(schedule.next_run)}</span> : null}
          </div>
        )}
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginTop: 10, fontSize: 14, color: 'var(--text-muted)' }}>
          <FolderWatchIcon />
          <span>Scan when files change</span>
          <ToggleSwitch
            checked={watched}
            onChange={toggleWatch}
            ariaLabel={`Scan ${library.name} when files change`}
            disabled={watchSaving}
          />
        </div>
        <InlineStatus busy={false} busyText="" result={watchError} />
      </div>

      <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexShrink: 0 }}>
        {/* Enable toggle */}
        <div style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 14, color: 'var(--text-muted)' }}>
          <button
            type="button"
            role="switch"
            aria-label={`Auto-scan ${library.name}`}
            aria-checked={enabled}
            onClick={() => toggle(!enabled)}
            style={{ ...hybridControlStyles.switchTrack, ...(enabled ? hybridControlStyles.switchTrackActive : {}) }}
          >
            <span style={{ ...hybridControlStyles.switchThumb, ...(enabled ? hybridControlStyles.switchThumbActive : {}) }} />
          </button>
          {enabled ? 'On' : 'Off'}
        </div>

        {/* Frequency */}
        <select
          value={freq}
          onChange={e => changeFreq(Number(e.target.value))}
          disabled={!enabled}
          style={{
            ...hybridControlStyles.select, color: enabled ? 'var(--text)' : 'var(--text-muted)',
            opacity: enabled ? 1 : 0.4,
          }}
        >
          {FREQ_OPTIONS.map(o => (
            <option key={o.value} value={o.value}>{o.label}</option>
          ))}
        </select>

        {/* Save */}
        {dirty && (
          <button onClick={save} disabled={saving} style={Sc.saveBtn}>
            {saving ? '…' : 'Save'}
          </button>
        )}
        {!dirty && schedule && (
          <button onClick={() => onDelete(library.id)} style={Sc.deleteBtn} title="Remove schedule">
            ✕
          </button>
        )}
      </div>
    </div>
  );
}

const Sc = {
  row: {
    display: 'flex', alignItems: 'center', gap: 16,
    padding: '14px 16px', borderRadius: 12, marginBottom: 8,
    backgroundColor: 'var(--surface)', border: '1px solid var(--divider-subtle)',
  } as React.CSSProperties,
  saveBtn: {
    ...hybridControlStyles.primaryButton,
    minHeight: 34,
    padding: '6px 12px',
  } as React.CSSProperties,
  deleteBtn: {
    ...hybridControlStyles.iconButton,
    width: 34,
    minWidth: 34,
    height: 34,
  } as React.CSSProperties,
};

// ─── Main Settings Page ───────────────────────────────────────────────────────

interface Props {
  currentUser: AuthUser;
  onLogout: () => void;
  settings: AppSettings;
  libraries?: Library[];
  onLibrariesRefresh?: () => Promise<void>;
  onSettingsChange: (s: AppSettings) => void;
  onStreamDirectChange?: (val: boolean) => void;
  adaptiveAccentEnabled?: boolean;
  onAdaptiveAccentEnabledChange?: (enabled: boolean) => void;
  hideCompilationOnlyArtists?: boolean;
  onHideCompilationOnlyArtistsChange?: (enabled: boolean) => void;
  hybridThemeMode?: HybridThemeMode;
  onHybridThemeModeChange?: (mode: HybridThemeMode) => void;
  vintageStyle?: VintageStyle;
  onVintageStyleChange?: (style: VintageStyle) => void;
  vinylHardcore?: boolean;
  onVinylHardcoreChange?: (enabled: boolean) => void;
  vinylNeedleDrop?: boolean;
  onVinylNeedleDropChange?: (enabled: boolean) => void;
  vinylAnalogFxDisabled?: boolean;
  onVinylAnalogFxDisabledChange?: (enabled: boolean) => void;
  vinylNeedleDropIntensity?: number;
  onVinylNeedleDropIntensityChange?: (value: number) => void;
  sectionRequest?: SettingsSectionRequest | null;
  loudness?: LoudnessPrefs;
  onLoudnessChange?: (change: Partial<LoudnessPrefs>) => void;
  /**
   * Where the section list goes: the app's left bar (an element), not yet available (null), or,
   * when left out, a column of the page itself.
   */
  sidebarSlot?: HTMLElement | null;
  sidebarCollapsed?: boolean;
  sidebarRowStyles?: SidebarRowStyles;
  /** The section list's Home row: leaves Settings for the app's Home. */
  onExitSettings?: () => void;
}

const LAST_PLACE_KEY = 'boogiebox.settings.last.v1';

/** Where Settings was left this session, and the last outside request it already followed. */
interface LastPlace { tab: SettingsTabKey; advancedSection: AdvancedSectionKey; requestToken: number | null }

function readLastPlace(): Partial<LastPlace> | null {
  try {
    const parsed: unknown = JSON.parse(window.sessionStorage.getItem(LAST_PLACE_KEY) ?? 'null');
    return parsed && typeof parsed === 'object' ? parsed as Partial<LastPlace> : null;
  } catch {
    return null;
  }
}

function saveLastPlace(place: LastPlace) {
  try {
    window.sessionStorage.setItem(LAST_PLACE_KEY, JSON.stringify(place));
  } catch {
    // Storage can be unavailable (private mode, quota); Settings then opens at Appearance.
  }
}

/** The open Advanced section's title, icon and one-line description; carries its anchor id. */
function AdvancedSectionHeader({ section }: { section: AdvancedSectionKey }) {
  const def = advancedSectionDef(section);
  return (
    <div id={def.anchor} style={P.advancedHeader}>
      <span style={P.advancedHeaderIcon}><AdvancedSectionIcon section={section} size={22} /></span>
      <div style={{ minWidth: 0 }}>
        <h2 style={P.advancedHeaderTitle}>{def.label}</h2>
        <div style={P.advancedHeaderLead}>{def.description}</div>
      </div>
    </div>
  );
}

/** Percent done, rounded down so a nearly finished job never reads 100%; null without a total. */
function percentDone(done: number, total: number): string | null {
  return total > 0 ? `${Math.floor((done / total) * 100)}%` : null;
}

/**
 * The live status shown next to each Advanced section in the list, from what the page has
 * already loaded. Sections without a meaningful one-word status get none.
 */
export function advancedSectionHints(state: {
  streamDirect: boolean;
  transcodeQuality: 'low' | 'high';
  cfMode: string;
  cfDuration: number;
  boogiemixDeepStatus: BoogieMixDeepAnalysisStatus | null;
  waveformStatus: WaveformMappingStatus | null;
  bpmStatus: BpmAnalysisStatus | null;
  dlnaStatus: { running: boolean } | null;
  debugLogging: boolean;
}): Partial<Record<AdvancedSectionKey, AdvancedHint>> {
  const hints: Partial<Record<AdvancedSectionKey, AdvancedHint>> = {
    playback: { text: state.streamDirect ? 'Direct' : `MP3 ${state.transcodeQuality === 'high' ? 320 : 192}` },
    transitions: {
      text: state.cfMode === 'crossfade' ? `Crossfade ${state.cfDuration}s` : state.cfMode === 'zerogap' ? 'Zero-gap' : 'Off',
    },
    diagnostics: { text: state.debugLogging ? 'On' : 'Off' },
  };
  const runtime = state.boogiemixDeepStatus?.runtime;
  if (runtime) hints.boogiemix = runtime.enabled ? { text: 'Ready' } : { text: 'Setup needed', attention: true };
  const waveforms = state.waveformStatus && percentDone(state.waveformStatus.mappedTracks, state.waveformStatus.totalTracks);
  if (waveforms) hints.waveforms = { text: waveforms };
  const bpm = state.bpmStatus && percentDone(state.bpmStatus.analyzedTracks, state.bpmStatus.totalTracks);
  if (bpm) hints.bpm = { text: bpm };
  if (state.dlnaStatus) hints.dlna = { text: state.dlnaStatus.running ? 'Running' : 'Stopped' };
  return hints;
}

/** Has Spotify Credentials is part of this module's public API. */
export function hasSpotifyCredentials(clientId: string, clientSecret: string): boolean {
  return Boolean(clientId.trim() && clientSecret.trim());
}

/** Is Valid DLNA Port is part of this module's public API. */
export function isValidDlnaPort(rawPort: string): boolean {
  const parsed = Number(rawPort.trim());
  return Number.isInteger(parsed) && parsed >= 1024 && parsed <= 65535;
}

export type { SettingsTabKey } from './SettingsNav';

/** Ask SettingsPage to show a tab and scroll to an element id; `token` makes repeated requests distinct. */
export interface SettingsSectionRequest {
  tab: SettingsTabKey;
  anchor?: string;
  token: number;
}

/** Settings Page is part of this module's public API. */
export default function SettingsPage({
  currentUser,
  onLogout,
  settings,
  libraries: appLibraries,
  onLibrariesRefresh,
  onSettingsChange,
  onStreamDirectChange,
  adaptiveAccentEnabled = true,
  onAdaptiveAccentEnabledChange,
  hybridThemeMode = 'dark',
  onHybridThemeModeChange,
  vintageStyle = DEFAULT_VINTAGE_STYLE,
  onVintageStyleChange,
  vinylHardcore = false,
  onVinylHardcoreChange,
  vinylNeedleDrop = false,
  onVinylNeedleDropChange,
  vinylAnalogFxDisabled = false,
  onVinylAnalogFxDisabledChange,
  vinylNeedleDropIntensity = 0.65,
  onVinylNeedleDropIntensityChange,
  sectionRequest = null,
  loudness = DEFAULT_LOUDNESS_PREFS,
  onLoudnessChange,
  sidebarSlot,
  sidebarCollapsed = false,
  sidebarRowStyles,
  onExitSettings,
}: Props) {
  const isAdmin = currentUser.role === 'admin';
  const canManageLibraries = isAdmin || currentUser.canManageLibraries;
  const isVintageMode = hybridThemeMode === 'vintage';
  const isCustomMode = hybridThemeMode === 'custom';
  const [local, setLocal] = useState<AppSettings>(settings);
  const access = useMemo(() => ({ isAdmin, canManageLibraries }), [isAdmin, canManageLibraries]);
  const navGroups = useMemo(() => settingsNavGroups(access), [access]);
  const advancedGroups = useMemo(() => advancedNavGroups(isAdmin), [isAdmin]);
  const pageRef = useRef<HTMLDivElement>(null);
  // Settings reopens where it was left this session, unless something asks for a section.
  const [lastPlace] = useState(readLastPlace);
  const handledRequestToken = useRef(lastPlace?.requestToken ?? null);
  const newRequest = sectionRequest && sectionRequest.token !== handledRequestToken.current ? sectionRequest : null;
  const [activeTab, setActiveTabState] = useState<SettingsTabKey>(() => {
    if (newRequest) return newRequest.tab;
    const remembered = lastPlace?.tab;
    return remembered && navGroups.some(g => g.items.some(i => i.tab === remembered)) ? remembered : 'appearance';
  });
  const activeTabRef = useRef(activeTab);
  // Opening another section starts it at the top, like opening a new page.
  const setActiveTab = useCallback((tab: SettingsTabKey) => {
    if (tab !== activeTabRef.current) pageRef.current?.scrollTo?.({ top: 0 });
    activeTabRef.current = tab;
    setActiveTabState(tab);
  }, []);
  // The section list drills into Advanced, which shows one of its sections at a time.
  const [navLevel, setNavLevel] = useState<SettingsNavLevel>(activeTab === 'advanced' ? 'advanced' : 'settings');
  const [advancedSection, setAdvancedSectionState] = useState<AdvancedSectionKey>(() => {
    const requested = newRequest?.tab === 'advanced' && newRequest.anchor ? advancedSectionForAnchor(newRequest.anchor) : null;
    if (requested) return requested;
    const remembered = lastPlace?.advancedSection;
    return remembered && advancedGroups.some(g => g.items.some(i => i.key === remembered)) ? remembered : FIRST_ADVANCED_SECTION;
  });
  const selectTab = useCallback((tab: SettingsTabKey) => {
    if (tab === 'advanced') setNavLevel('advanced');
    setActiveTab(tab);
  }, [setActiveTab]);
  const selectAdvancedSection = useCallback((section: AdvancedSectionKey) => {
    if (section !== advancedSection || activeTabRef.current !== 'advanced') pageRef.current?.scrollTo?.({ top: 0 });
    setAdvancedSectionState(section);
    setActiveTab('advanced');
  }, [advancedSection, setActiveTab]);
  // Outside requests (props) and in-page links (`goToSection`) share one scroll-to-anchor path.
  // A request already handled (App keeps its last one) is not replayed when Settings opens again.
  const [request, setRequest] = useState<SettingsSectionRequest | null>(newRequest);
  useEffect(() => {
    if (sectionRequest && sectionRequest.token !== handledRequestToken.current) setRequest(sectionRequest);
  }, [sectionRequest]);
  const goToSection = useCallback((tab: SettingsTabKey, anchor: string) => {
    setRequest({ tab, anchor, token: Date.now() });
  }, []);
  useEffect(() => {
    if (!request) return undefined;
    handledRequestToken.current = request.token;
    setActiveTab(request.tab);
    setNavLevel(request.tab === 'advanced' ? 'advanced' : 'settings');
    const section = request.tab === 'advanced' && request.anchor ? advancedSectionForAnchor(request.anchor) : null;
    if (section) setAdvancedSectionState(section);
    if (!request.anchor) return undefined;
    // The section mounts with the tab (and may load its data first), so look for it for a moment.
    let tries = 0;
    const timer = window.setInterval(() => {
      const target = document.getElementById(request.anchor ?? '');
      tries += 1;
      if (target || tries > 20) {
        window.clearInterval(timer);
        target?.scrollIntoView({ block: 'start', behavior: 'smooth' });
      }
    }, 100);
    return () => window.clearInterval(timer);
  }, [request, setActiveTab]);
  useEffect(() => {
    saveLastPlace({ tab: activeTab, advancedSection, requestToken: handledRequestToken.current });
  }, [activeTab, advancedSection, request]);
  const openSearchResult = useCallback((result: SettingsSearchResult) => {
    if (result.anchor) goToSection(result.tab, result.anchor);
    else selectTab(result.tab);
  }, [goToSection, selectTab]);
  const [libraries, setLibraries] = useState<Library[]>([]);
  const [schedules, setSchedules] = useState<ScanSchedule[]>([]);
  const [queueSnapshot, setQueueSnapshot] = useState<AdminQueueSnapshot | null>(null);
  const [queueLoading, setQueueLoading] = useState(false);
  const [queueError, setQueueError] = useState<string | null>(null);
  const [queueActionBusy, setQueueActionBusy] = useState<string | null>(null);
  const [queueActionResult, setQueueActionResult] = useState<string | null>(null);
  const [showRawQueueSnapshot, setShowRawQueueSnapshot] = useState(false);
  const [providerUsage, setProviderUsage] = useState<ProviderUsageSnapshot | null>(null);
  const [providerUsageLoading, setProviderUsageLoading] = useState(false);
  const [providerUsageError, setProviderUsageError] = useState<string | null>(null);
  const [showProviderUsageRows, setShowProviderUsageRows] = useState(false);
  const [providerUsageOpen, setProviderUsageOpen] = useState(false);
  const [discogsToken, setDiscogsToken] = useState('');
  const [discogsTestResult, setDiscogsTestResult] = useState<string | null>(null);
  const [discogsSaving, setDiscogsSaving] = useState(false);
  const [discogsConnected, setDiscogsConnected] = useState<boolean | null>(null);
  const [discogsHelpOpen, setDiscogsHelpOpen] = useState(false);
  const [spotifyClientId, setSpotifyClientId] = useState('');
  const [spotifyClientSecret, setSpotifyClientSecret] = useState('');
  const [spotifySaving, setSpotifySaving] = useState(false);
  const [spotifyResult, setSpotifyResult] = useState<string | null>(null);
  const [spotifyConnected, setSpotifyConnected] = useState<boolean | null>(null);
  const [spotifyHelpOpen, setSpotifyHelpOpen] = useState(false);
  const [streamDirect, setStreamDirectState] = useState(() => getStreamDirect());
  const [transcodeQuality, setTranscodeQuality] = useState<'low' | 'high'>((settings.transcodeQuality ?? 'high') === 'high' ? 'high' : 'low');
  const [transcodeQualitySaving, setTranscodeQualitySaving] = useState(false);
  const [transcodeQualityResult, setTranscodeQualityResult] = useState<string | null>(null);

  // DLNA
  const [dlnaEnabled, setDlnaEnabled] = useState(settings.dlnaEnabled === 'true');
  const [dlnaFriendlyName, setDlnaFriendlyName] = useState(settings.dlnaFriendlyName || 'BoogieBox');
  const [dlnaPort, setDlnaPort] = useState(settings.dlnaPort || '8200');
  const [dlnaStatus, setDlnaStatus] = useState<{ running: boolean; port: number | null; friendlyName: string | null } | null>(null);
  const [dlnaSaving, setDlnaSaving] = useState(false);
  const [dlnaResult, setDlnaResult] = useState<string | null>(null);

  // Crossfade
  const [cfMode, setCfMode] = useState<string>(settings.crossfadeMode || 'off');
  const [cfDuration, setCfDuration] = useState(Number(settings.crossfadeDuration) || 2);
  const [cfBeatMatch, setCfBeatMatch] = useState(settings.crossfadeBeatMatch === 'true');
  const [cfSaving, setCfSaving] = useState(false);
  const [cfResult, setCfResult] = useState<string | null>(null);
  const [waveformGenerateOnMissing, setWaveformGenerateOnMissing] = useState(settings.waveformGenerateOnMissing !== 'false');
  const [waveformBackgroundEnabled, setWaveformBackgroundEnabled] = useState(settings.waveformBackgroundEnabled === 'true');
  const [waveformFrequencyHours, setWaveformFrequencyHours] = useState(Number(settings.waveformBackgroundFrequencyHours) || 24);
  const [waveformBatchSize, setWaveformBatchSize] = useState(Number(settings.waveformBackgroundBatchSize) || 100);
  const [waveformStatus, setWaveformStatus] = useState<WaveformMappingStatus | null>(null);
  const [waveformLoading, setWaveformLoading] = useState(false);
  const [waveformSaving, setWaveformSaving] = useState(false);
  const [waveformSettingsResult, setWaveformSettingsResult] = useState<string | null>(null);
  const [waveformRunResult, setWaveformRunResult] = useState<string | null>(null);
  const [bpmStatus, setBpmStatus] = useState<BpmAnalysisStatus | null>(null);
  const [bpmBackgroundEnabled, setBpmBackgroundEnabled] = useState(settings.bpmBackgroundEnabled === 'true');
  const [bpmFrequencyHours, setBpmFrequencyHours] = useState(Number(settings.bpmBackgroundFrequencyHours) || 24);
  const [bpmLoading, setBpmLoading] = useState(false);
  const [bpmSaving, setBpmSaving] = useState(false);
  const [bpmSettingsResult, setBpmSettingsResult] = useState<string | null>(null);
  const [bpmRunResult, setBpmRunResult] = useState<string | null>(null);
  const [scanDebugLoggingEnabled, setScanDebugLoggingEnabled] = useState(settings.scanDebugLoggingEnabled === 'true');
  const [scanDebugSaving, setScanDebugSaving] = useState(false);
  const [scanDebugResult, setScanDebugResult] = useState<string | null>(null);
  const [deepmixDebugLoggingEnabled, setDeepmixDebugLoggingEnabled] = useState(settings.deepmixDebugLoggingEnabled === 'true');
  const [deepmixDebugSaving, setDeepmixDebugSaving] = useState(false);
  const [deepmixDebugResult, setDeepmixDebugResult] = useState<string | null>(null);
  const [boogiemixOutputFolder, setBoogiemixOutputFolder] = useState(settings.boogiemixOutputFolder || '');
  const [boogiemixOutputFolderSaving, setBoogiemixOutputFolderSaving] = useState(false);
  const [boogiemixOutputFolderResult, setBoogiemixOutputFolderResult] = useState<string | null>(null);
  const [boogiemixDeepStatus, setBoogiemixDeepStatus] = useState<BoogieMixDeepAnalysisStatus | null>(null);
  const [boogiemixDeepLoading, setBoogiemixDeepLoading] = useState(false);
  const [boogiemixDeepBackgroundMode, setBoogiemixDeepBackgroundMode] = useState(settings.boogiemixDeepAnalysisBackgroundMode || 'off');
  const [boogiemixDeepPauseBackground, setBoogiemixDeepPauseBackground] = useState(settings.boogiemixDeepAnalysisPauseBackground === 'true');
  const [boogiemixDeepMaxDurationMins, setBoogiemixDeepMaxDurationMins] = useState(Number(settings.boogiemixDeepAnalysisMaxDurationMins) || 15);
  const [boogiemixDeepModel, setBoogiemixDeepModel] = useState(settings.boogiemixDeepAnalysisModel || 'mdx_extra_q');
  const [boogiemixHighQualityWaitMs, setBoogiemixHighQualityWaitMs] = useState(Number(settings.boogiemixHighQualityWaitMs) || 20000);
  const [boogiemixBpmWaitMs, setBoogiemixBpmWaitMs] = useState(Number(settings.boogiemixBpmWaitMs) || 15000);
  const [boogiemixWaveformWaitMs, setBoogiemixWaveformWaitMs] = useState(Number(settings.boogiemixWaveformWaitMs) || 15000);
  const [boogiemixDeepActionBusy, setBoogiemixDeepActionBusy] = useState<string | null>(null);
  const [boogiemixDeepActionResult, setBoogiemixDeepActionResult] = useState<string | null>(null);
  const [boogiemixDeepSelectedLibrary, setBoogiemixDeepSelectedLibrary] = useState<ClientEntityId | ''>('');
  // A single slot for "the confirm dialog currently open" — only one of this
  // page's several destructive actions can be mid-confirmation at a time.
  const [pendingConfirm, setPendingConfirm] = useState<{
    title: string;
    message: string;
    confirmLabel?: string;
    tone?: 'default' | 'danger';
    onConfirm: () => void;
  } | null>(null);
  const [currentDbFolder, setCurrentDbFolder] = useState<string>('');
  const [logFolder, setLogFolder] = useState<string | null>(null);
  const [switchDbFolder, setSwitchDbFolder] = useState<string>('');
  const [switchDbSaving, setSwitchDbSaving] = useState(false);
  const [switchDbResult, setSwitchDbResult] = useState<string | null>(null);
  const [showDbFolderPicker, setShowDbFolderPicker] = useState(false);

  // The app's settings copy is from sign-in and isn't updated by saves here: read the crossfade setting fresh.
  useEffect(() => {
    let cancelled = false;
    api.crossfade?.config?.()?.then((config) => {
      if (cancelled || !config) return;
      setCfMode(config.mode || 'off');
      setCfDuration(Number(config.duration) || 2);
      setCfBeatMatch(!!config.beatMatch);
    }).catch(() => {});
    return () => { cancelled = true; };
  }, []);

  useEffect(() => {
    setLocal(settings);
    setTranscodeQuality((settings.transcodeQuality ?? 'high') === 'high' ? 'high' : 'low');
    setWaveformGenerateOnMissing(settings.waveformGenerateOnMissing !== 'false');
    setWaveformBackgroundEnabled(settings.waveformBackgroundEnabled === 'true');
    setWaveformFrequencyHours(Number(settings.waveformBackgroundFrequencyHours) || 24);
    setWaveformBatchSize(Number(settings.waveformBackgroundBatchSize) || 100);
    setBpmBackgroundEnabled(settings.bpmBackgroundEnabled === 'true');
    setBpmFrequencyHours(Number(settings.bpmBackgroundFrequencyHours) || 24);
    setScanDebugLoggingEnabled(settings.scanDebugLoggingEnabled === 'true');
    setDeepmixDebugLoggingEnabled(settings.deepmixDebugLoggingEnabled === 'true');
    setBoogiemixOutputFolder(settings.boogiemixOutputFolder || '');
    setBoogiemixDeepBackgroundMode(settings.boogiemixDeepAnalysisBackgroundMode || 'off');
    setBoogiemixDeepPauseBackground(settings.boogiemixDeepAnalysisPauseBackground === 'true');
    setBoogiemixDeepMaxDurationMins(Number(settings.boogiemixDeepAnalysisMaxDurationMins) || 15);
    setBoogiemixDeepModel(settings.boogiemixDeepAnalysisModel || 'mdx_extra_q');
    setBoogiemixHighQualityWaitMs(Number(settings.boogiemixHighQualityWaitMs) || 20000);
    setBoogiemixBpmWaitMs(Number(settings.boogiemixBpmWaitMs) || 15000);
    setBoogiemixWaveformWaitMs(Number(settings.boogiemixWaveformWaitMs) || 15000);
  }, [settings]);

  const loadSchedules = useCallback(async () => {
    const [libs, scheds] = await Promise.all([
      api.libraries.list(),
      api.schedules.list(),
    ]);
    setLibraries(libs);
    setSchedules(scheds);
  }, []);

  const refreshLibraries = useCallback(async () => {
    if (onLibrariesRefresh) {
      await onLibrariesRefresh();
    }
    const libs = await api.libraries.list();
    setLibraries(libs);
  }, [onLibrariesRefresh]);

  const loadQueueSnapshot = useCallback(async () => {
    setQueueLoading(true);
    setQueueError(null);
    try {
      setQueueSnapshot(await api.admin.queues());
    } catch (e: any) {
      setQueueError(e.message ?? 'Failed to load queues');
    } finally {
      setQueueLoading(false);
    }
  }, []);

  const loadProviderUsage = useCallback(async () => {
    if (!isAdmin) return;
    setProviderUsageLoading(true);
    setProviderUsageError(null);
    try {
      setProviderUsage(await api.admin.providerUsage());
    } catch (e: any) {
      setProviderUsageError(e.message ?? 'Failed to load provider usage');
    } finally {
      setProviderUsageLoading(false);
    }
  }, [isAdmin]);

  const runQueueAction = useCallback(async (busyKey: string, successMessage: string, action: () => Promise<unknown>) => {
    setQueueActionBusy(busyKey);
    setQueueActionResult(null);
    setQueueError(null);
    try {
      await action();
      await loadQueueSnapshot();
      setQueueActionResult(successMessage);
    } catch (e: any) {
      setQueueError(e.message ?? 'Queue action failed');
    } finally {
      setQueueActionBusy(null);
    }
  }, [loadQueueSnapshot]);

  const loadDlnaStatus = useCallback(async () => {
    try {
      const status = await api.dlna.status();
      setDlnaStatus(status);
    } catch { setDlnaStatus(null); }
  }, []);

  const loadWaveformStatus = useCallback(async () => {
    setWaveformLoading(true);
    try {
      const status = await api.waveforms.status();
      setWaveformStatus(status);
      setWaveformGenerateOnMissing(status.generateOnMissing);
      setWaveformBackgroundEnabled(status.enabled);
      setWaveformFrequencyHours(status.frequencyHours);
      setWaveformBatchSize(status.batchSize);
    } catch {
      setWaveformStatus(null);
    } finally {
      setWaveformLoading(false);
    }
  }, []);

  const loadBpmStatus = useCallback(async () => {
    setBpmLoading(true);
    try {
      const status = await api.bpm.status();
      setBpmStatus(status);
      setBpmBackgroundEnabled(status.backgroundEnabled);
      setBpmFrequencyHours(status.frequencyHours);
    } catch {
      setBpmStatus(null);
    } finally {
      setBpmLoading(false);
    }
  }, []);

  const loadBoogieMixDeepStatus = useCallback(async (showSpinner = false) => {
    if (showSpinner) setBoogiemixDeepLoading(true);
    try {
      const status = await api.boogiemix.deepAnalysisStatus({ remaining: true });
      setBoogiemixDeepStatus(status);
      if (status.controls) {
        setBoogiemixDeepBackgroundMode(status.controls.backgroundMode);
        setBoogiemixDeepPauseBackground(status.controls.pauseBackground);
      }
    } catch {
      setBoogiemixDeepStatus(null);
    } finally {
      if (showSpinner) setBoogiemixDeepLoading(false);
    }
  }, []);

  useEffect(() => {
    if (appLibraries) setLibraries(appLibraries);
  }, [appLibraries]);

  useEffect(() => {
    if (activeTab === 'libraries' && canManageLibraries) refreshLibraries().catch(() => {});
    if (activeTab === 'schedules' && canManageLibraries) loadSchedules();
    if (activeTab === 'schedules' && isAdmin) loadQueueSnapshot();
    if (activeTab === 'integrations' && isAdmin) {
      api.settings.get().then(s => {
        if (s.discogsToken) setDiscogsToken(s.discogsToken);
        if (s.spotifyClientId) setSpotifyClientId(s.spotifyClientId);
        if (s.spotifyClientSecret) setSpotifyClientSecret(s.spotifyClientSecret);
      });
      loadProviderUsage();
    }
    if (activeTab === 'advanced') {
      api.settings.get().then(s => {
        setDlnaEnabled(s.dlnaEnabled === 'true');
        setDlnaFriendlyName(s.dlnaFriendlyName || 'BoogieBox');
        setDlnaPort(s.dlnaPort || '8200');
        setTranscodeQuality((s.transcodeQuality ?? 'high') === 'high' ? 'high' : 'low');
        setWaveformGenerateOnMissing((s.waveformGenerateOnMissing ?? 'true') === 'true');
        setWaveformBackgroundEnabled((s.waveformBackgroundEnabled ?? 'false') === 'true');
        setWaveformFrequencyHours(Number(s.waveformBackgroundFrequencyHours ?? '24') || 24);
        setWaveformBatchSize(Number(s.waveformBackgroundBatchSize ?? '100') || 100);
        setBpmBackgroundEnabled((s.bpmBackgroundEnabled ?? 'false') === 'true');
        setBpmFrequencyHours(Number(s.bpmBackgroundFrequencyHours ?? '24') || 24);
        setScanDebugLoggingEnabled((s.scanDebugLoggingEnabled ?? 'false') === 'true');
        setDeepmixDebugLoggingEnabled((s.deepmixDebugLoggingEnabled ?? 'false') === 'true');
        setBoogiemixOutputFolder(s.boogiemixOutputFolder ?? '');
        setBoogiemixDeepBackgroundMode(s.boogiemixDeepAnalysisBackgroundMode ?? 'off');
        setBoogiemixDeepPauseBackground((s.boogiemixDeepAnalysisPauseBackground ?? 'false') === 'true');
        setBoogiemixDeepMaxDurationMins(Number(s.boogiemixDeepAnalysisMaxDurationMins ?? '15') || 15);
        setBoogiemixDeepModel(s.boogiemixDeepAnalysisModel || 'mdx_extra_q');
        setBoogiemixHighQualityWaitMs(Number(s.boogiemixHighQualityWaitMs) || 20000);
        setBoogiemixBpmWaitMs(Number(s.boogiemixBpmWaitMs) || 15000);
        setBoogiemixWaveformWaitMs(Number(s.boogiemixWaveformWaitMs) || 15000);
      });
      refreshLibraries().catch(() => {});
      loadDlnaStatus();
      loadWaveformStatus();
      loadBpmStatus();
      loadBoogieMixDeepStatus(true);
      api.systemStatus().then(s => {
        if (s.dbFolder) setCurrentDbFolder(s.dbFolder);
      }).catch(() => {});
      if (isAdmin) api.admin.logs.list().then(l => setLogFolder(l.folder)).catch(() => {});
    }
  }, [activeTab, isAdmin, canManageLibraries, refreshLibraries, loadSchedules, loadQueueSnapshot, loadDlnaStatus, loadWaveformStatus, loadBpmStatus, loadBoogieMixDeepStatus, loadProviderUsage]);

  useEffect(() => {
    if (activeTab !== 'advanced' || advancedSection !== 'boogiemix') return;
    const isRunning = (boogiemixDeepStatus?.queue.running ?? 0) > 0 || (boogiemixDeepStatus?.queue.pending ?? 0) > 0;
    const interval = setInterval(() => { loadBoogieMixDeepStatus(); }, isRunning ? 3000 : 10000);
    return () => clearInterval(interval);
  }, [activeTab, advancedSection, boogiemixDeepStatus?.queue.running, boogiemixDeepStatus?.queue.pending, loadBoogieMixDeepStatus]);

  const set = (key: keyof AppSettings, value: string) => {
    const next = { ...local, [key]: value };
    setLocal(next);
    onSettingsChange(next); // live preview
    onHybridThemeModeChange?.('custom');
  };

  const applyPreset = (preset: Partial<AppSettings>) => {
    const hybridPreset = { ...preset };
    delete hybridPreset.fontFamily;
    const next = { ...local, bgTexture: 'none', ...hybridPreset };
    setLocal(next);
    onSettingsChange(next);
    onHybridThemeModeChange?.('custom');
  };

  const resetTheme = () => {
    const next = { ...local, ...ORIGINAL_THEME };
    setLocal(next);
    onSettingsChange(next);
    onHybridThemeModeChange?.('custom');
  };

  const saveSchedule = async (libraryId: ClientEntityId, enabled: boolean, freq: number) => {
    await api.schedules.upsert(libraryId, enabled, freq);
    await loadSchedules();
  };

  const deleteSchedule = async (libraryId: ClientEntityId) => {
    await api.schedules.remove(libraryId);
    await loadSchedules();
  };

  const setLibraryWatch = async (libraryId: ClientEntityId, enabled: boolean) => {
    await api.libraries.setWatch(libraryId, enabled);
    setLibraries(prev => prev.map(lib => (lib.id === libraryId ? { ...lib, watch_enabled: enabled } : lib)));
  };

  const getScheduleFor = (libraryId: ClientEntityId) =>
    schedules.find(s => s.library_id === libraryId) ?? null;

  const saveWaveformSettings = async (updates: Record<string, string>) => {
    setWaveformSaving(true);
    setWaveformSettingsResult(null);
    try {
      await api.settings.update(updates);
      await loadWaveformStatus();
      setWaveformSettingsResult('Saved');
    } catch (e: any) {
      setWaveformSettingsResult(`Error: ${e.message}`);
    } finally {
      setWaveformSaving(false);
      setTimeout(() => setWaveformSettingsResult(null), 2500);
    }
  };

  const runBoogieMixDeepAction = async (busyKey: string, action: () => Promise<string>) => {
    setBoogiemixDeepActionBusy(busyKey);
    setBoogiemixDeepActionResult(null);
    try {
      const message = await action();
      await loadBoogieMixDeepStatus();
      setBoogiemixDeepActionResult(message);
    } catch (e: any) {
      setBoogiemixDeepActionResult(`Error: ${e.message ?? 'BoogieMix deep-analysis action failed'}`);
    } finally {
      setBoogiemixDeepActionBusy(null);
    }
  };

  const runWaveformMappingNow = async () => {
    setWaveformRunResult('Running...');
    try {
      const run = await api.waveforms.runMap();
      setWaveformRunResult(
        `Done: processed ${run.processed}, generated ${run.generated}, skipped ${run.skipped}, errors ${run.errors}`,
      );
      await loadWaveformStatus();
    } catch (e: any) {
      setWaveformRunResult(`Error: ${e.message}`);
    }
  };

  const saveBpmSettings = async (updates: Record<string, string>) => {
    setBpmSaving(true);
    setBpmSettingsResult(null);
    try {
      await api.settings.update(updates);
      await loadBpmStatus();
      setBpmSettingsResult('Saved');
    } catch (e: any) {
      setBpmSettingsResult(`Error: ${e.message}`);
    } finally {
      setBpmSaving(false);
      setTimeout(() => setBpmSettingsResult(null), 2500);
    }
  };

  const saveScanDebugSettings = async (enabled: boolean) => {
    setScanDebugSaving(true);
    setScanDebugResult(null);
    try {
      await api.settings.update({ scanDebugLoggingEnabled: enabled ? 'true' : 'false' });
      setScanDebugLoggingEnabled(enabled);
      setScanDebugResult(enabled ? 'Debug logging enabled' : 'Debug logging disabled');
    } catch (e: any) {
      setScanDebugLoggingEnabled(!enabled);
      setScanDebugResult(`Error: ${e.message}`);
    } finally {
      setScanDebugSaving(false);
      setTimeout(() => setScanDebugResult(null), 3000);
    }
  };

  const saveDeepmixDebugSettings = async (enabled: boolean) => {
    setDeepmixDebugSaving(true);
    setDeepmixDebugResult(null);
    try {
      await api.settings.update({ deepmixDebugLoggingEnabled: enabled ? 'true' : 'false' });
      setDeepmixDebugLoggingEnabled(enabled);
      setDeepmixDebugResult(enabled ? 'Debug logging enabled' : 'Debug logging disabled');
    } catch (e: any) {
      setDeepmixDebugLoggingEnabled(!enabled);
      setDeepmixDebugResult(`Error: ${e.message}`);
    } finally {
      setDeepmixDebugSaving(false);
      setTimeout(() => setDeepmixDebugResult(null), 3000);
    }
  };

  const saveDiscogsToken = async () => {
    setDiscogsSaving(true);
    setDiscogsTestResult(null);
    setDiscogsConnected(null);
    try {
      await api.settings.update({ discogsToken: discogsToken.trim() });
      setDiscogsTestResult('✓ Token saved');
      setTimeout(() => setDiscogsTestResult(null), 3000);
    } catch (e: any) {
      setDiscogsTestResult('✗ ' + e.message);
    } finally {
      setDiscogsSaving(false);
    }
  };

  const testDiscogsToken = async () => {
    if (!discogsToken.trim()) { setDiscogsTestResult('Enter a token first'); return; }
    setDiscogsSaving(true);
    setDiscogsTestResult('Testing…');
    try {
      const resp = await fetch(
        `https://api.discogs.com/database/search?q=test&per_page=1`,
        { headers: { Authorization: `Discogs token=${discogsToken.trim()}`, 'User-Agent': 'BoogieBox/1.0' } }
      );
      if (resp.ok) {
        setDiscogsTestResult('✓ Token is valid — Discogs connection OK');
        setDiscogsConnected(true);
      } else {
        const j = await resp.json().catch(() => ({}));
        setDiscogsTestResult(`✗ Discogs returned ${resp.status}: ${(j as any).message ?? 'error'}`);
        setDiscogsConnected(false);
      }
    } catch (e: any) {
      setDiscogsTestResult('✗ Network error: ' + e.message);
      setDiscogsConnected(false);
    } finally {
      setDiscogsSaving(false);
    }
  };

  const saveSpotifyCreds = async () => {
    setSpotifySaving(true);
    setSpotifyResult(null);
    setSpotifyConnected(null);
    try {
      await api.settings.update({
        spotifyClientId: spotifyClientId.trim(),
        spotifyClientSecret: spotifyClientSecret.trim(),
      });
      setSpotifyResult('✓ Spotify credentials saved');
      setTimeout(() => setSpotifyResult(null), 3000);
    } catch (e: any) {
      setSpotifyResult('✗ ' + e.message);
    } finally {
      setSpotifySaving(false);
    }
  };

  const testSpotifyCreds = async () => {
    if (!hasSpotifyCredentials(spotifyClientId, spotifyClientSecret)) {
      setSpotifyResult('Enter client ID and client secret first');
      return;
    }
    setSpotifySaving(true);
    setSpotifyResult('Testing…');
    try {
      await api.integrations.spotifyTest();
      setSpotifyResult('✓ Spotify connection OK');
      setSpotifyConnected(true);
    } catch (e: any) {
      setSpotifyResult('✗ ' + e.message);
      setSpotifyConnected(false);
    } finally {
      setSpotifySaving(false);
    }
  };

  const advancedHints = useMemo(() => advancedSectionHints({
    streamDirect, transcodeQuality, cfMode, cfDuration, boogiemixDeepStatus, waveformStatus, bpmStatus, dlnaStatus,
    debugLogging: scanDebugLoggingEnabled || deepmixDebugLoggingEnabled,
  }), [streamDirect, transcodeQuality, cfMode, cfDuration, boogiemixDeepStatus, waveformStatus, bpmStatus, dlnaStatus, scanDebugLoggingEnabled, deepmixDebugLoggingEnabled]);
  const sectionNav = (
    <SettingsDrillNav
      level={navLevel}
      groups={navGroups}
      active={activeTab}
      onSelect={selectTab}
      advancedGroups={advancedGroups}
      advancedActive={advancedSection}
      onSelectAdvanced={selectAdvancedSection}
      hints={advancedHints}
      onHome={onExitSettings}
      onBack={() => setNavLevel('settings')}
      collapsed={sidebarCollapsed}
      rowStyles={sidebarRowStyles}
    />
  );

  return (
    <div ref={pageRef} data-ui-design="hybrid" data-ui-region="settings" style={P.page}>
      {/* Header: the shared command bar (watermark, settings search, account), pinned while the page scrolls. */}
      <div style={P.stickyHeader}>
        <CommandBar
          watermark="Settings"
          style={P.bar}
          actions={(
            <>
              <SettingsSearch access={access} onPick={openSearchResult} />
              <div style={P.account}>
                <span>{currentUser.username}</span>
                <span style={P.roleBadge}>{currentUser.role}</span>
                <button type="button" onClick={onLogout} style={P.logoutButton}>Log out</button>
              </div>
            </>
          )}
        >
          {null}
        </CommandBar>
      </div>

      {/* The section list lives in the app's left bar; on its own the page shows it as a column. */}
      {sidebarSlot && createPortal(sectionNav, sidebarSlot)}
      <div style={P.panes}>
        {sidebarSlot === undefined && <nav aria-label="Settings" style={P.navPane}>{sectionNav}</nav>}
        <div style={P.contentPane}>

      {/* ── Theme Tab ─────────────────────────────────────────────────────── */}
      {activeTab === 'libraries' && canManageLibraries && (
        <div style={P.section}>
          <LibrarySettingsTab libraries={libraries as Library[]} onRefresh={refreshLibraries} />
          {isAdmin && (
            <>
              <div id="libraries-artist-credits" style={P.advancedSectionTitle}>Artist credits</div>
              <ArtistCreditSettings libraries={libraries as Library[]} />
              <div id="libraries-album-editions" style={P.advancedSectionTitle}>Album editions</div>
              <AlbumEditionsReport />
            </>
          )}
        </div>
      )}

      {activeTab === 'appearance' && (
        <div style={P.section}>
          <SettingsPanel
            id="appearance-theme-mode"
            title="Theme mode"
            description="Light and Dark use supported New-design defaults. Dark (classic) is the earlier brown and copper look. Custom keeps your own saved palette. Vintage restyles the desktop app after classic hi-fi gear."
          >
            <div role="group" aria-label="New design theme mode" style={hybridControlStyles.segmentedGroup}>
              {DESKTOP_THEME_MODES.map(mode => {
                const active = hybridThemeMode === mode;
                return (
                  <button
                    key={mode}
                    type="button"
                    aria-label={`Use ${THEME_MODE_LABELS[mode].toLowerCase()} theme`}
                    aria-pressed={active}
                    onClick={() => onHybridThemeModeChange?.(mode)}
                    style={{
                      ...hybridControlStyles.segment,
                      ...(active ? hybridControlStyles.segmentActive : {}),
                      minWidth: 78,
                      display: 'inline-flex',
                      alignItems: 'center',
                      justifyContent: 'center',
                      gap: 7,
                    }}
                  >
                    <ThemeModeIcon mode={mode} />
                    {THEME_MODE_LABELS[mode]}
                  </button>
                );
              })}
            </div>
          </SettingsPanel>

          {isVintageMode && (
            <SettingsPanel
              title="Vintage style"
              description="Pick the era. Album artwork stays full-colour in every style. Not available in the mobile app."
            >
              <VintageStylePicker value={vintageStyle} onChange={(style) => onVintageStyleChange?.(style)} />
            </SettingsPanel>
          )}

          {isCustomMode && (
            <SettingsPanel
              title="Custom palette"
              description="Pick a preset or edit any color. Your saved font is kept."
            >
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, marginBottom: 20 }}>
                {THEME_PRESETS.map(preset => (
                  <button
                    key={preset.label}
                    type="button"
                    onClick={() => applyPreset(preset.settings)}
                    style={{
                      ...hybridControlStyles.secondaryButton,
                      minHeight: 34,
                      padding: '7px 12px',
                      background: preset.settings.colorBg ?? 'var(--surface-subtle)',
                      color: preset.settings.colorText ?? 'var(--text)',
                    }}
                  >
                    {preset.label}
                  </button>
                ))}
              </div>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(240px, 1fr))', gap: '14px 32px' }}>
                <ColorInput label="Background" value={local.colorBg} onChange={v => set('colorBg', v)} />
                <ColorInput label="Surface" value={local.colorSurface} onChange={v => set('colorSurface', v)} />
                <ColorInput label="Border" value={local.colorBorder} onChange={v => set('colorBorder', v)} />
                <ColorInput label="Accent" value={local.colorAccent} onChange={v => set('colorAccent', v)} />
                <ColorInput label="Text" value={local.colorText} onChange={v => set('colorText', v)} />
                <ColorInput label="Muted Text" value={local.colorTextMuted} onChange={v => set('colorTextMuted', v)} />
              </div>
            </SettingsPanel>
          )}

          {/* The preview renders the saved Custom palette, so it only makes sense in Custom mode. */}
          {isCustomMode && (
          <SettingsPanel
            title="Typeface & preview"
            description="Satoshi is fixed for the New design. Your previous font setting remains stored during migration."
          >
            <div style={{ display: 'grid', gridTemplateColumns: 'minmax(180px, 0.65fr) minmax(300px, 1.35fr)', gap: 14 }}>
              <div style={{ padding: '16px', borderRadius: 12, background: 'var(--surface-subtle)' }}>
                <div style={{ fontFamily: HYBRID_FONT_FAMILY, color: 'var(--text)', fontSize: 20, fontWeight: 750 }}>
                  Satoshi
                </div>
                <div style={{ color: 'var(--text-muted)', fontSize: 13, marginTop: 5 }}>New design typeface</div>
              </div>
              <div style={{
                padding: 18,
                borderRadius: 12,
                backgroundColor: local.colorSurface,
                border: `1px solid ${local.colorBorder}`,
                fontFamily: HYBRID_FONT_FAMILY,
              }}>
                <div style={{ color: local.colorText, fontWeight: 700, fontSize: 17, marginBottom: 6 }}>
                  The Quick Brown Fox
                </div>
                <div style={{ color: local.colorTextMuted, fontSize: 14, marginBottom: 10 }}>
                  Artist · Album · 2024 · Jazz
                </div>
                <div style={{ display: 'flex', gap: 8 }}>
                  <div style={{ padding: '6px 14px', borderRadius: 8, backgroundColor: local.colorAccent, color: 'var(--on-accent)', fontSize: 14, fontWeight: 650 }}>
                    ▶ Play
                  </div>
                  <div style={{ padding: '6px 14px', borderRadius: 8, border: `1px solid ${local.colorBorder}`, color: local.colorTextMuted, fontSize: 14 }}>
                    + Queue
                  </div>
                </div>
              </div>
            </div>
          </SettingsPanel>
          )}

          <SettingsPanel
            id="appearance-accent"
            title="Accent source"
            description="Adaptive follows album and artist artwork; turning it off uses the selected theme accent everywhere."
          >
            <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
              <button
                type="button"
                role="switch"
                aria-checked={adaptiveAccentEnabled}
                aria-label="Adaptive accent"
                disabled={isVintageMode}
                onClick={() => onAdaptiveAccentEnabledChange?.(!adaptiveAccentEnabled)}
                title={isVintageMode
                  ? 'Not used by Vintage themes'
                  : adaptiveAccentEnabled ? 'Adaptive accent is enabled' : 'Selected theme accent is enabled'}
                style={{
                  ...hybridControlStyles.switchTrack,
                  ...(adaptiveAccentEnabled ? hybridControlStyles.switchTrackActive : {}),
                  ...(isVintageMode ? hybridControlStyles.disabled : {}),
                }}
              >
                <span style={{ ...hybridControlStyles.switchThumb, ...(adaptiveAccentEnabled ? hybridControlStyles.switchThumbActive : {}) }} />
              </button>
              <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.5 }}>
                {isVintageMode
                  ? 'Not used by Vintage themes'
                  : adaptiveAccentEnabled
                  ? 'Adaptive from album/artist artwork (current behavior)'
                  : 'Use selected theme accent only'}
              </div>
            </div>
            <div style={{ color: 'var(--text-muted)', fontSize: 13, marginTop: 6 }}>
              Applies to album view, artist view, and playback bar. Saved for your user profile.
            </div>
          </SettingsPanel>

          <div style={{ display: 'flex', gap: 12, alignItems: 'center', justifyContent: 'space-between' }}>
            <div style={{ color: 'var(--text-muted)', fontSize: 13 }}>
              Theme, Custom palette, and accent settings auto-save for your user profile.
            </div>
            <button type="button" style={P.btnSecondary} onClick={resetTheme}>
              Reset to Default
            </button>
          </div>
        </div>
      )}

      {activeTab === 'playback' && (
        <div style={P.section}>
          <AudioOutputSettings />

          <div id="playback-levelling">
            <VolumeLevellingCard prefs={loudness} onChange={change => onLoudnessChange?.(change)} />
          </div>

          <SettingsPanel
            id="playback-vinyl"
            title="Vinyl Mode"
            description="Turn vinyl mode on/off from the player. These preferences apply whenever it's active."
          >
            <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: 8, color: 'var(--text-muted)', fontSize: 14, cursor: 'pointer' }}>
                <input
                  type="checkbox"
                  checked={vinylHardcore}
                  onChange={(e) => onVinylHardcoreChange?.(e.target.checked)}
                />
                Hardcore Vinyl (no seeking / no jumping)
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 8, color: 'var(--text-muted)', fontSize: 14, cursor: 'pointer' }}>
                <input
                  type="checkbox"
                  checked={vinylNeedleDrop}
                  onChange={(e) => onVinylNeedleDropChange?.(e.target.checked)}
                />
                Needle-drop sound
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 8, color: 'var(--text-muted)', fontSize: 14, cursor: 'pointer' }}>
                <input
                  type="checkbox"
                  checked={vinylAnalogFxDisabled}
                  onChange={(e) => onVinylAnalogFxDisabledChange?.(e.target.checked)}
                />
                Disable analog noise effects
              </label>
              <div style={{ opacity: vinylAnalogFxDisabled ? 0.5 : 1 }}>
                <div style={{ fontSize: 14, color: 'var(--text-muted)', marginBottom: 4 }}>
                  Needle-drop intensity: {Math.round(vinylNeedleDropIntensity * 100)}%
                </div>
                <input
                  type="range"
                  min={0}
                  max={100}
                  step={1}
                  value={Math.round(vinylNeedleDropIntensity * 100)}
                  disabled={vinylAnalogFxDisabled}
                  onChange={(e) => onVinylNeedleDropIntensityChange?.(Math.max(0, Math.min(1, Number(e.target.value) / 100)))}
                  style={{ width: 260 }}
                />
              </div>
            </div>
            <div style={{ color: 'var(--text-muted)', fontSize: 13, marginTop: 6 }}>
              Saved for your user profile.
            </div>
          </SettingsPanel>
        </div>
      )}

      {activeTab === 'accounts' && (
        <div style={P.section}>
          <div id="accounts-subsonic">
            <ConnectedAppsPanel username={currentUser.username} />
          </div>
          <ScrobblingPanel />
        </div>
      )}

      {/* ── Schedules Tab ─────────────────────────────────────────────────── */}
      {activeTab === 'schedules' && canManageLibraries && (
        <div style={P.section}>
          <div style={P.sectionTitle}>Auto-Scan Schedule</div>
          <p style={{ color: 'var(--text-muted)', fontSize: 14, marginBottom: 8, lineHeight: 1.6 }}>
            Set how often each library should be checked for new files. Scans run in the
            background and schedule changes take effect right away.
          </p>
          <p style={{ color: 'var(--text-muted)', fontSize: 14, marginBottom: 20, lineHeight: 1.6 }}>
            Changes on local drives are picked up within a minute, on network folders within
            about 6 minutes.
          </p>

          {libraries.length === 0 && (
            <div style={{ color: 'var(--text-muted)', fontSize: 15, padding: '20px 0' }}>
              No libraries added yet. Add a library first.
            </div>
          )}

          {libraries.map(lib => (
            <ScheduleRow
              key={lib.id}
              library={lib}
              schedule={getScheduleFor(lib.id)}
              onSave={saveSchedule}
              onDelete={deleteSchedule}
              onWatchChange={setLibraryWatch}
            />
          ))}

          <div style={{ marginTop: 16, padding: '12px 16px', borderRadius: 8, backgroundColor: 'var(--surface)', border: '1px solid var(--border)' }}>
            <div style={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', gap: 12, marginBottom: 10 }}>
              <div>
                <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)' }}>Queue &amp; Maintenance</div>
                <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 4 }}>
                  Monitor background activity, stop stuck scan work, and queue maintenance tasks when you need them.
                </div>
              </div>
              <div style={{ display: 'flex', gap: 8, flexShrink: 0 }}>
                <button
                  type="button"
                  onClick={() => void loadQueueSnapshot()}
                  disabled={queueLoading}
                  style={{ ...hybridControlStyles.iconButton, ...(queueLoading ? { opacity: 0.6 } : {}) }}
                  title={queueLoading ? 'Refreshing…' : 'Refresh'}
                  aria-label={queueLoading ? 'Refreshing' : 'Refresh queue snapshot'}
                >
                  <QueueIcon.refresh />
                </button>
                <button
                  type="button"
                  onClick={() => setShowRawQueueSnapshot((value) => !value)}
                  style={{
                    ...hybridControlStyles.iconButton,
                    ...(showRawQueueSnapshot ? { color: 'var(--accent)', borderColor: 'var(--accent)' } : {}),
                  }}
                  title={showRawQueueSnapshot ? 'Hide raw queue snapshot' : 'Show raw queue snapshot'}
                  aria-label={showRawQueueSnapshot ? 'Hide raw queue snapshot' : 'Show raw queue snapshot'}
                >
                  <QueueIcon.code />
                </button>
              </div>
            </div>
            {queueActionResult && (
              <div style={{ color: '#86efac', fontSize: 13, marginBottom: 10 }}>
                {queueActionResult}
              </div>
            )}
            {queueError && (
              <div style={{ color: '#fca5a5', fontSize: 13, marginBottom: 10 }}>
                {queueError}
              </div>
            )}
            {showRawQueueSnapshot && (
              <textarea
                aria-label="Queue Snapshot"
                readOnly
                value={formatQueueSnapshot(queueSnapshot)}
                style={{
                  width: '100%',
                  minHeight: 220,
                  resize: 'vertical',
                  boxSizing: 'border-box',
                  borderRadius: 8,
                  border: '1px solid var(--border)',
                  background: 'var(--bg)',
                  color: 'var(--text)',
                  padding: '12px 14px',
                  fontSize: 13,
                  lineHeight: 1.6,
                  fontFamily: 'Consolas, Monaco, monospace',
                  marginBottom: 12,
                }}
              />
            )}
            {queueSnapshot && (
              <div style={{ display: 'grid', gap: 14 }}>
                <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
                  {[
                    { label: 'Scans', count: queueSnapshot.queues.scan.length },
                    { label: 'Post-scan', count: queueSnapshot.queues.postScan.length },
                    { label: 'Mix', count: queueSnapshot.queues.mix.length },
                    { label: 'Deep analysis', count: queueSnapshot.queues.deepAnalysis.length },
                  ].map((item) => (
                    <div
                      key={item.label}
                      style={{
                        padding: '6px 10px',
                        borderRadius: 999,
                        border: '1px solid var(--border)',
                        color: 'var(--text-muted)',
                        fontSize: 13,
                      }}
                    >
                      <strong style={{ color: 'var(--text)', fontWeight: 600 }}>{item.count}</strong> {item.label}
                    </div>
                  ))}
                </div>
                <div>
                  <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--text)', marginBottom: 8 }}>Live queue</div>
                  {(queueSnapshot.queues.scan.length > 0 || queueSnapshot.queues.postScan.length > 0) ? (
                  <div style={{ border: '1px solid var(--border)', borderRadius: 8, overflow: 'hidden' }}>
                    {[
                      ...queueSnapshot.queues.scan.map((entry) => {
                        const busyKey = `scan:${entry.id}`;
                        const isRunning = entry.status === 'running';
                        return {
                          key: `scan-${entry.id}`,
                          title: `${entry.library_name || 'Library'} scan`,
                          status: entry.status,
                          meta: [
                            entry.files_found != null || entry.files_scanned != null
                              ? `${entry.files_scanned ?? 0} of ${entry.files_found ?? 0} files scanned`
                              : 'Preparing scan',
                            entry.started_at ? `Started ${fmtQueueTime(entry.started_at)}` : null,
                            entry.errors != null ? `Errors ${entry.errors}` : null,
                          ].filter(Boolean).join(' • '),
                          busyKey,
                          actionTitle: isRunning ? 'Stop scan' : 'Cancel scan',
                          onAction: () => void runQueueAction(busyKey, `Scan job ${entry.id} cancelled.`, () => api.admin.cancelScanJob(entry.id)),
                        };
                      }),
                      ...queueSnapshot.queues.postScan.map((entry) => {
                        const isRunning = entry.status === 'running';
                        const busyKey = `post-scan:${entry.id}`;
                        const action = isRunning
                          ? () => api.admin.failPostScanJob(entry.id)
                          : () => api.admin.cancelPostScanJob(entry.id);
                        const successMessage = isRunning
                          ? `Post-scan job ${entry.id} stopped.`
                          : `Post-scan job ${entry.id} cancelled.`;
                        return {
                          key: `post-scan-${entry.id}`,
                          title: `${entry.library_name || 'Library'} ${entry.job_type ? `• ${entry.job_type}` : 'post-scan'}`,
                          status: entry.status,
                          meta: [
                            entry.current_step || 'Waiting for worker',
                            entry.started_at ? `Started ${fmtQueueTime(entry.started_at)}` : null,
                            entry.error_message || null,
                          ].filter(Boolean).join(' • '),
                          busyKey,
                          actionTitle: isRunning ? 'Stop task' : 'Cancel task',
                          onAction: () => void runQueueAction(busyKey, successMessage, action),
                        };
                      }),
                    ].map((row, index) => (
                      <div
                        key={row.key}
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          gap: 12,
                          padding: '10px 12px',
                          borderTop: index > 0 ? '1px solid var(--border)' : undefined,
                        }}
                      >
                        <div style={{ minWidth: 0 }}>
                          <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 8 }}>
                            <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--text)' }}>{row.title}</div>
                            <span style={{ fontSize: 12, color: 'var(--accent)', border: '1px solid var(--border)', borderRadius: 999, padding: '2px 7px' }}>
                              {formatQueueStateLabel(row.status)}
                            </span>
                          </div>
                          <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 4 }}>
                            {row.meta}
                          </div>
                        </div>
                        <button
                          type="button"
                          onClick={row.onAction}
                          disabled={queueActionBusy != null}
                          style={{
                            ...hybridControlStyles.iconButton,
                            color: 'var(--danger)',
                            ...(queueActionBusy === row.busyKey ? { opacity: 0.6 } : {}),
                          }}
                          title={queueActionBusy === row.busyKey ? 'Working…' : row.actionTitle}
                          aria-label={row.actionTitle}
                        >
                          {row.actionTitle.startsWith('Stop') ? <QueueIcon.stop /> : <QueueIcon.cancel />}
                        </button>
                      </div>
                    ))}
                  </div>
                  ) : (
                    <div style={{ padding: '10px 12px', borderRadius: 8, border: '1px solid var(--border)', fontSize: 13, color: 'var(--text-muted)' }}>
                      No active scan or post-scan jobs right now.
                    </div>
                  )}
                </div>
                {libraries.length > 0 && (
                  <div>
                    <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>Run maintenance</div>
                    <div style={{ fontSize: 12, color: 'var(--text-muted)', marginBottom: 8 }}>
                      These tasks already run automatically after every library scan — use these to trigger one on demand.
                    </div>
                    <div style={{ border: '1px solid var(--border)', borderRadius: 8, overflow: 'hidden' }}>
                      {libraries.map((library, index) => (
                        <div
                          key={`manual-post-scan-${library.id}`}
                          style={{
                            display: 'flex',
                            flexWrap: 'wrap',
                            alignItems: 'center',
                            justifyContent: 'space-between',
                            gap: 10,
                            padding: '10px 12px',
                            borderTop: index > 0 ? '1px solid var(--border)' : undefined,
                          }}
                        >
                          <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--text)' }}>{library.name}</div>
                          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                            {getLibraryPostScanActions(library).map((action) => {
                              const busyKey = `enqueue:${library.id}:${action.jobType}`;
                              const ActionIcon = QueueIcon[action.icon];
                              return (
                                <button
                                  key={`${library.id}-${action.jobType}`}
                                  type="button"
                                  onClick={() => void runQueueAction(
                                    busyKey,
                                    `${action.label} queued for ${library.name}.`,
                                    () => api.admin.enqueuePostScanJob(library.id, action.jobType),
                                  )}
                                  disabled={queueActionBusy != null}
                                  style={{
                                    ...hybridControlStyles.iconButton,
                                    width: 32,
                                    minWidth: 32,
                                    height: 32,
                                    ...(queueActionBusy === busyKey ? { opacity: 0.6 } : {}),
                                  }}
                                  title={queueActionBusy === busyKey ? 'Queuing…' : action.label}
                                  aria-label={action.label}
                                >
                                  <ActionIcon />
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      )}

      {/* ── Advanced Tab ──────────────────────────────────────────────────── */}
      {activeTab === 'advanced' && (
        <div style={P.section}>
          <AdvancedSectionHeader section={advancedSection} />
          {advancedSection === 'playback' && (
            <>
              <div style={{
                padding: '16px 20px', borderRadius: 8, marginBottom: 12,
                backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
              }}>
                <ToggleRow
                  title="Server-side transcoding"
                  ariaLabel="Server-side transcoding"
                  checked={!streamDirect}
                  onChange={() => {
                    const next = !streamDirect;
                    setStreamDirect(next);
                    setStreamDirectState(next);
                    onStreamDirectChange?.(next);
                  }}
                  description={(
                    <>
                      When enabled, the server converts FLAC, M4A, AAC, WMA and other
                      formats to MP3 before streaming. Disable to stream the raw file
                      bytes directly — useful when your browser natively supports the
                      format (e.g. Safari with FLAC/AAC) or when transcoding causes issues.
                    </>
                  )}
                />
                <div style={{ fontSize: 13, color: 'var(--text-muted)', lineHeight: 1.6 }}>
                  <strong style={{ color: 'var(--text)' }}>Note:</strong> This setting is stored as a browser
                  cookie and applies only to this device/browser. Other browsers or devices accessing the
                  same server will use their own setting. The change takes effect on the next track played.
                </div>
              </div>

              <div style={{
                padding: '16px 20px', borderRadius: 8, marginBottom: 12,
                backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
              }}>
                <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>
                  Server transcoding quality
                </div>
                <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6, marginBottom: 10 }}>
                  Select MP3 output quality used when server-side transcoding is enabled.
                </div>
                <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
                  <select
                    value={transcodeQuality}
                    onChange={e => { setTranscodeQuality(e.target.value as 'low' | 'high'); setTranscodeQualityResult(null); }}
                    style={hybridControlStyles.select}
                  >
                    <option value="low">Low (192 kbps CBR)</option>
                    <option value="high">High (320 kbps CBR)</option>
                  </select>
                  <button
                    type="button"
                    disabled={transcodeQualitySaving}
                    onClick={async () => {
                      setTranscodeQualitySaving(true);
                      setTranscodeQualityResult(null);
                      try {
                        await api.settings.update({ transcodeQuality });
                        setTranscodeQualityResult('Saved');
                      } catch (e: any) {
                        setTranscodeQualityResult(`Error: ${e.message}`);
                      } finally {
                        setTranscodeQualitySaving(false);
                      }
                    }}
                    style={{ ...hybridControlStyles.primaryButton, ...(transcodeQualitySaving ? hybridControlStyles.disabled : {}) }}
                  >
                    {transcodeQualitySaving ? 'Saving...' : 'Save Quality'}
                  </button>
                  <InlineStatus busy={false} busyText="" result={transcodeQualityResult} />
                </div>
              </div>
            </>
          )}
          {advancedSection === 'levelling' && <ServerLevellingCard />}
          {advancedSection === 'transitions' && (
            <div style={{
              padding: '16px 20px', borderRadius: 8, marginBottom: 12,
              backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
            }}>
              <div style={{ fontSize: 14, color: 'var(--text-muted)', marginBottom: 12, lineHeight: 1.6 }}>
                Control how tracks transition during playback. Override per-album or per-playlist via their context menus.
              </div>
              <PureModeNote style={{ marginBottom: 12 }} />

              {/* Mode picker */}
              <div style={{ marginBottom: 16 }}>
                <label style={{ fontSize: 14, color: 'var(--text-muted)', display: 'block', marginBottom: 6 }}>
                  Transition mode
                </label>
                <div style={hybridControlStyles.segmentedGroup}>
                  {([
                    { value: 'off', label: 'Off' },
                    { value: 'zerogap', label: 'Zero-gap' },
                    { value: 'crossfade', label: 'Crossfade' },
                  ] as const).map(opt => (
                    <button
                      key={opt.value}
                      type="button"
                      onClick={async () => {
                        setCfMode(opt.value);
                        setCfSaving(true);
                        setCfResult(null);
                        try {
                          await api.settings.update({ crossfadeMode: opt.value });
                          announceCrossfadeSaved();
                          setCfResult('Saved');
                        } catch { setCfResult('Error'); }
                        setCfSaving(false);
                        setTimeout(() => setCfResult(null), 2000);
                      }}
                      style={{
                        ...hybridControlStyles.segment,
                        ...(cfMode === opt.value ? hybridControlStyles.segmentActive : {}),
                      }}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>
              </div>

              {/* Duration slider — visible only when crossfade mode */}
              {cfMode === 'crossfade' && (
                <div style={{ marginBottom: 8 }}>
                  <label style={{ fontSize: 14, color: 'var(--text-muted)', display: 'block', marginBottom: 6 }}>
                    Crossfade duration: <strong style={{ color: 'var(--text)' }}>{cfDuration}s</strong>
                  </label>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
                    <span style={{ fontSize: 13, color: 'var(--text-muted)' }}>1s</span>
                    <input
                      type="range"
                      min={1}
                      max={10}
                      step={1}
                      value={cfDuration}
                      onChange={async e => {
                        const val = Number(e.target.value);
                        setCfDuration(val);
                        setCfSaving(true);
                        setCfResult(null);
                        try {
                          await api.settings.update({ crossfadeDuration: String(val) });
                          announceCrossfadeSaved();
                          setCfResult('Saved');
                        } catch { setCfResult('Error'); }
                        setCfSaving(false);
                        setTimeout(() => setCfResult(null), 2000);
                      }}
                      style={{ flex: 1, accentColor: 'var(--accent)' }}
                    />
                    <span style={{ fontSize: 13, color: 'var(--text-muted)' }}>10s</span>
                  </div>
                  <div style={{ marginTop: 18 }}>
                    <ToggleRow
                      title="Match the beat"
                      description="When two songs have a similar tempo, the next one comes in on the beat. Other songs crossfade as usual. Needs Deep Analysis."
                      checked={cfBeatMatch}
                      onChange={async () => {
                        const enabled = !cfBeatMatch;
                        setCfBeatMatch(enabled);
                        setCfSaving(true);
                        setCfResult(null);
                        try {
                          await api.settings.update({ crossfadeBeatMatch: String(enabled) });
                          announceCrossfadeSaved();
                          setCfResult('Saved');
                        } catch {
                          setCfBeatMatch(!enabled);
                          setCfResult('Error');
                        }
                        setCfSaving(false);
                        setTimeout(() => setCfResult(null), 2000);
                      }}
                    />
                    <BeatMatchReady />
                  </div>
                </div>
              )}

              <InlineStatus busy={cfSaving} busyText="Saving…" result={cfResult} />
            </div>
          )}
          {advancedSection === 'boogiemix' && (
            <>
              {isAdmin && (
                <BoogieMixSetupCard
                  runtime={boogiemixDeepStatus?.runtime ?? null}
                  beatGrid={boogiemixDeepStatus?.beatGrid}
                  onChanged={() => { void loadBoogieMixDeepStatus(); }}
                />
              )}

              <div style={{
                padding: '16px 20px', borderRadius: 8, marginBottom: 12,
                backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
              }}>
                <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>
                  BoogieMix output folder
                </div>
                <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6, marginBottom: 10 }}>
                  Admin override for rendered mix files. Leave blank to use the default folder inside the active database directory (`mix-outputs`).
                </div>
                <div style={{ fontSize: 14, color: 'var(--warning)', lineHeight: 1.6, marginBottom: 10, fontWeight: 600 }}>
                  BoogieMix is experimental and output quality may vary between runs.
                </div>
                <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
                  <input
                    type="text"
                    value={boogiemixOutputFolder}
                    onChange={(e) => { setBoogiemixOutputFolder(e.target.value); setBoogiemixOutputFolderResult(null); }}
                    placeholder="Blank = <db-folder>\\mix-outputs"
                    style={{ ...hybridControlStyles.field, minWidth: 320, flex: 1, fontFamily: 'monospace' }}
                  />
                  <button
                    type="button"
                    disabled={boogiemixOutputFolderSaving}
                    onClick={async () => {
                      setBoogiemixOutputFolderSaving(true);
                      setBoogiemixOutputFolderResult(null);
                      try {
                        await api.settings.update({ boogiemixOutputFolder });
                        setBoogiemixOutputFolderResult('Saved');
                      } catch (e: any) {
                        setBoogiemixOutputFolderResult(`Error: ${e.message}`);
                      } finally {
                        setBoogiemixOutputFolderSaving(false);
                      }
                    }}
                    style={{ ...hybridControlStyles.primaryButton, ...(boogiemixOutputFolderSaving ? hybridControlStyles.disabled : {}) }}
                  >
                    {boogiemixOutputFolderSaving ? 'Saving...' : 'Save Folder'}
                  </button>
                  <InlineStatus busy={false} busyText="" result={boogiemixOutputFolderResult} />
                </div>
              </div>

              <div style={{
                padding: '16px 20px', borderRadius: 8, marginBottom: 12,
                backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
              }}>
                <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>
                  BoogieMix deep analysis
                </div>
                <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6, marginBottom: 10 }}>
                  Torch/Demucs analysis is separate from BPM analysis and is only used by High Quality BoogieMix jobs when the runtime is ready.
                </div>
                {boogiemixDeepLoading ? (
                  <div style={{ fontSize: 13, color: 'var(--text-muted)' }}>Loading deep analysis status...</div>
                ) : boogiemixDeepStatus ? (
                  <div style={{ display: 'grid', gap: 10, fontSize: 13, color: 'var(--text-muted)', lineHeight: 1.7 }}>
                    <div style={{ color: boogiemixDeepStatus.runtime?.enabled ? 'var(--success)' : 'var(--warning)', fontWeight: 600 }}>
                      {boogiemixDeepStatus.runtime?.summary ?? 'Deep analysis runtime status unavailable.'}
                    </div>
                    <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: 8 }}>
                      {(['python', 'torch', 'demucs', 'ffmpeg', 'gpu'] as const).map((name) => {
                        const component = boogiemixDeepStatus.runtime?.[name];
                        return (
                          <div key={name} style={{ border: '1px solid var(--border)', borderRadius: 6, padding: '8px 10px', background: 'var(--bg)' }}>
                            <div style={{ color: 'var(--text)', fontWeight: 600, textTransform: 'uppercase' }}>{name}</div>
                            <div>{component?.available ? 'Available' : 'Missing'}</div>
                            {component?.version && <div>{component.version}</div>}
                            {component?.detail && <div>{component.detail}</div>}
                          </div>
                        );
                      })}
                    </div>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      {boogiemixDeepStatus.queue.running > 0 && (
                        <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5, background: 'color-mix(in srgb, var(--success) 15%, transparent)', border: '1px solid var(--success)', borderRadius: 10, padding: '1px 8px', color: 'var(--success)', fontWeight: 700, fontSize: 13 }}>
                          <span style={{ width: 7, height: 7, borderRadius: '50%', background: 'var(--success)', display: 'inline-block', animation: 'bm-pulse 1.2s ease-in-out infinite' }} />
                          ANALYZING
                        </span>
                      )}
                      <span>Queue: {boogiemixDeepStatus.queue.pending} pending / {boogiemixDeepStatus.queue.running} running / {boogiemixDeepStatus.queue.failed} failed / {boogiemixDeepStatus.queue.skipped} skipped / {boogiemixDeepStatus.queue.done} done</span>
                    </div>
                    <div>
                      Cache: {boogiemixDeepStatus.cache.analyzedTracks} tracks analyzed, about {formatBytes(boogiemixDeepStatus.cache.estimatedBytes)} stored in SQLite
                      {boogiemixDeepStatus.cache.newestCreatedAt ? ` · newest ${fmtLastRun(boogiemixDeepStatus.cache.newestCreatedAt)}` : ''}
                    </div>
                    <div style={{ display: 'grid', gap: 8, marginTop: 2 }}>
                      <label style={{ display: 'grid', gap: 4 }}>
                        <span style={{ color: 'var(--text)', fontWeight: 600 }}>Background mode</span>
                        <select
                          value={boogiemixDeepBackgroundMode}
                          onChange={(e) => {
                            const value = e.target.value;
                            setBoogiemixDeepBackgroundMode(value);
                            runBoogieMixDeepAction('background-mode', async () => {
                              await api.settings.update({ boogiemixDeepAnalysisBackgroundMode: value });
                              return 'Background mode saved';
                            });
                          }}
                          style={{ maxWidth: 360, background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderRadius: 6, padding: '7px 10px', fontSize: 14 }}
                        >
                          <option value="off">Off</option>
                          <option value="playlists_only">Playlists only</option>
                          <option value="favorites_and_playlists">Favorites and playlists</option>
                          <option value="all_music">All music</option>
                        </select>
                      </label>
                      {boogiemixDeepBackgroundMode === 'all_music' && (
                        <div style={{ color: 'var(--warning)', fontWeight: 600 }}>
                          Full-library deep analysis can take many hours and cause sustained CPU and disk activity.
                        </div>
                      )}
                      {(() => {
                        const totalTracks = libraries.reduce((sum, lib) => sum + (lib.track_count || 0), 0);
                        const analyzedTracks = boogiemixDeepStatus?.cache.analyzedTracks ?? 0;
                        const remaining = boogiemixDeepStatus?.backgroundRemaining;
                        return (
                          <div style={{ display: 'grid', gap: 6, paddingTop: 2 }}>
                            <div style={{ fontSize: 13, color: 'var(--text-muted)' }}>
                              {totalTracks.toLocaleString()} tracks in your collection · {analyzedTracks.toLocaleString()} already analyzed
                              {typeof remaining === 'number' && ` · ${remaining.toLocaleString()} left to analyze`}
                            </div>
                            <button
                              disabled={totalTracks === 0 || boogiemixDeepActionBusy === 'reanalyze-all'}
                              onClick={() => setPendingConfirm({
                                title: 'Re-analyze your entire collection?',
                                message: `This queues all ${totalTracks.toLocaleString()} tracks, including the ${analyzedTracks.toLocaleString()} `
                                  + 'already analyzed. Nothing is deleted or lost — every one is just re-processed from the audio file.\n\n'
                                  + 'Deep analysis takes around a minute per track, so a collection this size can run for days, using '
                                  + 'sustained CPU/GPU and disk activity the whole time. It runs through the same background queue as '
                                  + 'routine analysis, so Pause Background stops and resumes it.',
                                confirmLabel: 'Force Re-analyze Entire Collection',
                                tone: 'danger',
                                onConfirm: () => runBoogieMixDeepAction('reanalyze-all', async () => {
                                  const result = await api.boogiemix.queueAllDeepAnalysis(true);
                                  return `Queued ${result.queued} tracks`;
                                }),
                              })}
                              title="Queue every track in every library, not just the ones missing an analysis"
                              style={{
                                ...hybridControlStyles.dangerButton,
                                alignSelf: 'flex-start',
                                ...(totalTracks === 0 ? hybridControlStyles.disabled : {}),
                              }}
                            >
                              Force Re-analyze Entire Collection
                            </button>
                          </div>
                        );
                      })()}
                      <label style={{ display: 'grid', gap: 4 }}>
                        <span style={{ color: 'var(--text)', fontWeight: 600 }}>Max track length</span>
                        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                          <input
                            type="number"
                            min={0}
                            max={480}
                            value={boogiemixDeepMaxDurationMins}
                            onChange={(e) => setBoogiemixDeepMaxDurationMins(Math.max(0, Number(e.target.value) || 0))}
                            onBlur={() => {
                              const value = String(boogiemixDeepMaxDurationMins);
                              runBoogieMixDeepAction('max-duration', async () => {
                                await api.settings.update({ boogiemixDeepAnalysisMaxDurationMins: value });
                                return 'Max track length saved';
                              });
                            }}
                            style={{ width: 80, background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderRadius: 6, padding: '7px 10px', fontSize: 14 }}
                          />
                          <span style={{ color: 'var(--text-muted)', fontSize: 14 }}>
                            minutes — tracks longer than this are skipped (0 = no limit). Timeout scales automatically at 5 s per track-second.
                          </span>
                        </div>
                      </label>
                      <div style={{ display: 'grid', gap: 6, paddingTop: 2 }}>
                        <span style={{ fontSize: 13, color: 'var(--text-muted)', textTransform: 'uppercase', letterSpacing: '0.05em' }}>
                          Analysis wait defaults
                        </span>
                        <span style={{ color: 'var(--text-muted)', fontSize: 14 }}>
                          Only applies if a mix's tracks weren't already deep, BPM, or waveform analyzed — BoogieBox waits
                          up to these limits for that analysis to finish before continuing anyway (0–60000 ms).
                        </span>
                        {([
                          { key: 'boogiemixHighQualityWaitMs', label: 'Deep analysis (high quality)', value: boogiemixHighQualityWaitMs, setValue: setBoogiemixHighQualityWaitMs, defaultMs: 20000 },
                          { key: 'boogiemixBpmWaitMs', label: 'BPM analysis', value: boogiemixBpmWaitMs, setValue: setBoogiemixBpmWaitMs, defaultMs: 15000 },
                          { key: 'boogiemixWaveformWaitMs', label: 'Waveform analysis', value: boogiemixWaveformWaitMs, setValue: setBoogiemixWaveformWaitMs, defaultMs: 15000 },
                        ] as const).map(({ key, label, value, setValue, defaultMs }) => (
                          <label key={key} style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                            <span style={{ color: 'var(--text)', minWidth: 200 }}>{label}</span>
                            <input
                              type="number"
                              min={0}
                              max={60000}
                              step={500}
                              value={value}
                              onChange={(e) => setValue(Math.min(60000, Math.max(0, Number(e.target.value) || 0)))}
                              onBlur={() => {
                                const saveValue = String(value);
                                runBoogieMixDeepAction(`${key}-wait`, async () => {
                                  await api.settings.update({ [key]: saveValue });
                                  return `${label} wait saved`;
                                });
                              }}
                              style={{ width: 90, background: 'var(--bg)', color: 'var(--text)', border: '1px solid var(--border)', borderRadius: 6, padding: '7px 10px', fontSize: 14 }}
                            />
                            <span style={{ color: 'var(--text-muted)', fontSize: 13 }}>ms (default {defaultMs.toLocaleString()})</span>
                          </label>
                        ))}
                      </div>
                      {/* Analysis model selector */}
                      {(() => {
                        const gpuAvailable = boogiemixDeepStatus?.runtime?.gpuAvailable ?? false;
                        const effectiveModel = gpuAvailable ? boogiemixDeepModel : 'hpss';
                        const models: { value: string; label: string; desc: string }[] = [
                          { value: 'mdx_extra_q', label: 'Full (mdx_extra_q)', desc: 'Best accuracy, GPU recommended' },
                          { value: 'htdemucs', label: 'Light (htdemucs)', desc: 'Faster, still accurate, GPU recommended' },
                          { value: 'hpss', label: 'Ultralight (HPSS)', desc: 'Seconds per track, CPU-native, less precise stems' },
                        ];
                        return (
                          <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                            <span style={{ fontSize: 13, color: 'var(--text-muted)', textTransform: 'uppercase', letterSpacing: '0.05em' }}>Analysis model</span>
                            <div style={hybridControlStyles.segmentedGroup}>
                              {models.map(({ value, label, desc }) => {
                                const forced = !gpuAvailable;
                                const active = effectiveModel === value;
                                const disabled = forced && value !== 'hpss';
                                return (
                                  <button
                                    key={value}
                                    type="button"
                                    disabled={disabled}
                                    title={desc}
                                    onClick={() => {
                                      if (disabled || forced) return;
                                      setBoogiemixDeepModel(value);
                                      runBoogieMixDeepAction('model-select', async () => {
                                        await api.settings.update({ boogiemixDeepAnalysisModel: value });
                                        return `Model set to ${label}`;
                                      });
                                    }}
                                    style={{
                                      ...hybridControlStyles.segment,
                                      ...(active ? hybridControlStyles.segmentActive : {}),
                                      ...(disabled ? hybridControlStyles.disabled : {}),
                                    }}
                                  >
                                    {label}
                                  </button>
                                );
                              })}
                            </div>
                            {!gpuAvailable && (
                              <span style={{ fontSize: 13, color: 'var(--text-muted)' }}>HPSS forced — no GPU detected on the server</span>
                            )}
                          </div>
                        );
                      })()}
                      <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', alignItems: 'center' }}>
                        <select
                          value={boogiemixDeepSelectedLibrary}
                          onChange={(e) => setBoogiemixDeepSelectedLibrary(e.target.value as ClientEntityId)}
                          aria-label="BoogieMix deep-analysis library"
                          style={{ ...hybridControlStyles.select, minWidth: 220 }}
                        >
                          <option value="">Select library</option>
                          {libraries.map((library) => (
                            <option key={String(library.id)} value={String(library.id)}>{library.name}</option>
                          ))}
                        </select>
                        <button
                          type="button"
                          disabled={!boogiemixDeepSelectedLibrary || boogiemixDeepActionBusy === 'queue-library'}
                          onClick={() => runBoogieMixDeepAction('queue-library', async () => {
                            const result = await api.boogiemix.queueLibraryDeepAnalysis(boogiemixDeepSelectedLibrary);
                            return `Queued ${result.queued} tracks`;
                          })}
                          style={{ ...hybridControlStyles.secondaryButton, ...(!boogiemixDeepSelectedLibrary ? hybridControlStyles.disabled : {}) }}
                        >
                          Analyze Library
                        </button>
                        <button
                          type="button"
                          disabled={!boogiemixDeepSelectedLibrary || boogiemixDeepActionBusy === 'reanalyze-library'}
                          onClick={() => setPendingConfirm({
                            title: 'Re-analyze every track in this library?',
                            message: 'Including ones already analyzed.\n\n'
                              + 'This discards nothing, but deep analysis takes around a minute per track, '
                              + 'so a large library can run for many hours.',
                            confirmLabel: 'Re-analyze All',
                            onConfirm: () => runBoogieMixDeepAction('reanalyze-library', async () => {
                              const result = await api.boogiemix.queueLibraryDeepAnalysis(boogiemixDeepSelectedLibrary, true);
                              return `Queued ${result.queued} tracks`;
                            }),
                          })}
                          title="Queue every track, not just the ones missing an analysis"
                          style={{ ...hybridControlStyles.secondaryButton, ...(!boogiemixDeepSelectedLibrary ? hybridControlStyles.disabled : {}) }}
                        >
                          Re-analyze All
                        </button>
                        <button
                          type="button"
                          onClick={() => runBoogieMixDeepAction('pause', async () => {
                            if (boogiemixDeepPauseBackground) {
                              await api.boogiemix.resumeDeepAnalysisBackground();
                              setBoogiemixDeepPauseBackground(false);
                              return 'Background analysis resumed';
                            }
                            await api.boogiemix.pauseDeepAnalysisBackground();
                            setBoogiemixDeepPauseBackground(true);
                            return 'Background analysis paused';
                          })}
                          disabled={boogiemixDeepActionBusy === 'pause'}
                          style={hybridControlStyles.secondaryButton}
                        >
                          {boogiemixDeepPauseBackground ? 'Resume Background' : 'Pause Background'}
                        </button>
                        <button
                          type="button"
                          onClick={() => setPendingConfirm({
                            title: 'Clear stored BoogieMix deep-analysis cache?',
                            message: 'Every track will need to be re-analyzed before its next BoogieMix.',
                            confirmLabel: 'Clear Cache',
                            tone: 'danger',
                            onConfirm: () => runBoogieMixDeepAction('clear-cache', async () => {
                              const result = await api.boogiemix.clearDeepAnalysisCache();
                              return `Cleared ${result.deletedCacheRows} cached rows`;
                            }),
                          })}
                          disabled={boogiemixDeepActionBusy === 'clear-cache'}
                          style={hybridControlStyles.dangerButton}
                        >
                          Clear Cache
                        </button>
                      </div>
                      <InlineStatus busy={false} busyText="" result={boogiemixDeepActionResult} />
                    </div>
                  </div>
                ) : (
                  <div style={{ fontSize: 13, color: 'var(--warning)' }}>
                    Deep analysis status unavailable. High Quality mixes will report fallback details when created.
                  </div>
                )}
              </div>
            </>
          )}
          {advancedSection === 'waveforms' && (
            <div style={{
              padding: '16px 20px', borderRadius: 8, marginBottom: 12,
              backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
            }}>
              <ToggleRow
                title="Generate waveform when missing"
                ariaLabel="Generate waveform when missing"
                checked={waveformGenerateOnMissing}
                onChange={async () => {
                  const next = !waveformGenerateOnMissing;
                  setWaveformGenerateOnMissing(next);
                  await saveWaveformSettings({ waveformGenerateOnMissing: next ? 'true' : 'false' });
                }}
                description="If enabled, BoogieBox starts waveform generation on playback for tracks that do not already have cached waveform data."
              />

              <ToggleRow
                title="Enable waveform background mapping"
                ariaLabel="Enable waveform background mapping"
                checked={waveformBackgroundEnabled}
                onChange={async () => {
                  const next = !waveformBackgroundEnabled;
                  setWaveformBackgroundEnabled(next);
                  await saveWaveformSettings({ waveformBackgroundEnabled: next ? 'true' : 'false' });
                }}
                description="Runs a scheduled background task that maps waveform data for tracks that are still missing it."
              />

              <div style={{ display: 'flex', gap: 12, alignItems: 'center', flexWrap: 'wrap', marginBottom: 16 }}>
                <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                  <label style={{ fontSize: 13, color: 'var(--text-muted)' }}>Mapping frequency</label>
                  <select
                    value={waveformFrequencyHours}
                    onChange={async (e) => {
                      const next = Number(e.target.value);
                      setWaveformFrequencyHours(next);
                      await saveWaveformSettings({ waveformBackgroundFrequencyHours: String(next) });
                    }}
                    disabled={!waveformBackgroundEnabled}
                    style={{ ...hybridControlStyles.select, ...(waveformBackgroundEnabled ? {} : hybridControlStyles.disabled) }}
                  >
                    {FREQ_OPTIONS.map((opt) => (
                      <option key={opt.value} value={opt.value}>{opt.label}</option>
                    ))}
                  </select>
                </div>

                <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                  <label style={{ fontSize: 13, color: 'var(--text-muted)' }}>Batch size per run</label>
                  <select
                    value={waveformBatchSize}
                    onChange={async (e) => {
                      const next = Number(e.target.value);
                      setWaveformBatchSize(next);
                      await saveWaveformSettings({ waveformBackgroundBatchSize: String(next) });
                    }}
                    style={hybridControlStyles.select}
                  >
                    {WAVEFORM_BATCH_OPTIONS.map((opt) => (
                      <option key={opt} value={opt}>{opt} tracks</option>
                    ))}
                  </select>
                </div>

                <button type="button" onClick={runWaveformMappingNow} style={{ ...hybridControlStyles.secondaryButton, marginTop: 18 }}>
                  Run Mapping Now
                </button>
              </div>

              <div style={{ fontSize: 13, color: 'var(--text-muted)', lineHeight: 1.7 }}>
                {waveformLoading ? 'Loading waveform status...' : (
                  waveformStatus
                    ? <>
                        <div>Coverage: {waveformStatus.mappedTracks} mapped / {waveformStatus.totalTracks} total ({waveformStatus.missingTracks} missing)</div>
                        <div>Last run: {fmtLastRun(waveformStatus.lastRun)}</div>
                        <div>Next run: {waveformStatus.enabled ? fmtNextRun(waveformStatus.nextRun) : 'Disabled'}</div>
                        {waveformStatus.inProgress && waveformStatus.activeRun && (
                          <div>
                            In progress: {waveformStatus.activeRun.processed}/{waveformStatus.activeRun.totalMissing} processed
                          </div>
                        )}
                      </>
                    : <div>Waveform mapping status unavailable.</div>
                )}
              </div>

              {(waveformSaving || waveformSettingsResult || waveformRunResult) && (
                <div style={{ fontSize: 13, marginTop: 10, color: 'var(--text-muted)' }}>
                  {waveformSaving ? 'Saving waveform settings...' : waveformSettingsResult}
                  {waveformRunResult ? <div style={{ marginTop: 4 }}>{waveformRunResult}</div> : null}
                </div>
              )}
            </div>
          )}
          {advancedSection === 'bpm' && (
            <div style={{
              padding: '16px 20px', borderRadius: 8, marginBottom: 12,
              backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
            }}>
              <ToggleRow
                title="Enable BPM background analysis"
                ariaLabel="Enable BPM background analysis"
                checked={bpmBackgroundEnabled}
                onChange={async () => {
                  const next = !bpmBackgroundEnabled;
                  setBpmBackgroundEnabled(next);
                  await saveBpmSettings({ bpmBackgroundEnabled: next ? 'true' : 'false' });
                }}
                description="Runs BPM analysis on a schedule for tracks that are still missing BPM data."
              />

              <div style={{ display: 'flex', gap: 12, alignItems: 'center', flexWrap: 'wrap', marginBottom: 12 }}>
                <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                  <label style={{ fontSize: 13, color: 'var(--text-muted)' }}>Analysis frequency</label>
                  <select
                    value={bpmFrequencyHours}
                    onChange={async (e) => {
                      const next = Number(e.target.value);
                      setBpmFrequencyHours(next);
                      await saveBpmSettings({ bpmBackgroundFrequencyHours: String(next) });
                    }}
                    disabled={!bpmBackgroundEnabled}
                    style={{ ...hybridControlStyles.select, ...(bpmBackgroundEnabled ? {} : hybridControlStyles.disabled) }}
                  >
                    {FREQ_OPTIONS.map((opt) => (
                      <option key={opt.value} value={opt.value}>{opt.label}</option>
                    ))}
                  </select>
                </div>
              </div>

              <div style={{ display: 'flex', alignItems: 'center', gap: 12, marginBottom: 12 }}>
                <div style={{ flex: 1 }}>
                  <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>
                    BPM Detection
                  </div>
                  <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6 }}>
                    Detect BPM for tracks using local FFmpeg audio analysis.
                    Results are used by BoogieMix for better tempo matching and transitions.
                  </div>
                </div>
                <button
                  type="button"
                  onClick={async () => {
                    setBpmRunResult('Running...');
                    try {
                      const result = await api.bpm.run();
                      setBpmRunResult(`Done: ${result.analyzed} analyzed, ${result.skipped} skipped, ${result.errors} errors`);
                      loadBpmStatus();
                    } catch (e: any) {
                      setBpmRunResult(`Error: ${e.message}`);
                    }
                  }}
                  disabled={bpmStatus?.inProgress}
                  style={{ ...hybridControlStyles.secondaryButton, whiteSpace: 'nowrap', ...(bpmStatus?.inProgress ? hybridControlStyles.disabled : {}) }}
                >
                  Run BPM Analysis
                </button>
              </div>

              <div style={{ fontSize: 13, color: 'var(--text-muted)', lineHeight: 1.7 }}>
                {bpmLoading ? 'Loading BPM status...' : (
                  bpmStatus
                    ? <>
                        <div>Coverage: {bpmStatus.analyzedTracks} analyzed / {bpmStatus.totalTracks} total ({bpmStatus.missingTracks} pending)</div>
                        <div>Spotify fallback: {bpmStatus.spotifyFallbackEnabled ? 'Enabled' : 'Disabled'}</div>
                        <div>Next run: {bpmStatus.inProgress ? 'Running now' : bpmStatus.backgroundEnabled ? fmtNextRun(bpmStatus.nextRun) : 'Disabled'}</div>
                        <div>Last run: {fmtLastRun(bpmStatus.lastRun)}</div>
                        {bpmStatus.inProgress && bpmStatus.activeRun && (
                          <div>In progress: {bpmStatus.activeRun.processed} processed, {bpmStatus.activeRun.analyzed} analyzed</div>
                        )}
                      </>
                    : <div>BPM analysis status unavailable.</div>
                )}
              </div>

              {(bpmSaving || bpmSettingsResult || bpmRunResult) && (
                <div style={{ fontSize: 13, marginTop: 10, color: 'var(--text-muted)' }}>
                  {bpmSaving ? 'Saving BPM settings...' : bpmSettingsResult}
                  {bpmRunResult ? <div style={{ marginTop: 4 }}>{bpmRunResult}</div> : null}
                </div>
              )}
            </div>
          )}
          {advancedSection === 'radio' && <RadioMetadataSettings disabled={!isAdmin} />}
          {advancedSection === 'dlna' && (
            <div style={{
              padding: '16px 20px', borderRadius: 8, marginBottom: 12,
              backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
            }}>
              <ToggleRow
                title="Enable DLNA server"
                ariaLabel="Enable DLNA server"
                checked={dlnaEnabled}
                onChange={() => setDlnaEnabled(!dlnaEnabled)}
                description="Broadcast your music libraries on the local network so DLNA-compatible devices can discover and stream audio."
              />

              {/* Friendly name */}
              <div style={{ marginBottom: 12 }}>
                <label style={{ fontSize: 14, color: 'var(--text-muted)', display: 'block', marginBottom: 4 }}>
                  Device name (shown on network)
                </label>
                <input
                  type="text"
                  value={dlnaFriendlyName}
                  onChange={e => setDlnaFriendlyName(e.target.value)}
                  placeholder="BoogieBox"
                  style={{
                    width: '100%', maxWidth: 280, background: 'var(--bg)', border: '1px solid var(--border)',
                    color: 'var(--text)', borderRadius: 6, padding: '7px 10px', fontSize: 14,
                    fontFamily: 'monospace', outline: 'none', boxSizing: 'border-box',
                  }}
                />
              </div>

              {/* Port */}
              <div style={{ marginBottom: 16 }}>
                <label style={{ fontSize: 14, color: 'var(--text-muted)', display: 'block', marginBottom: 4 }}>
                  DLNA HTTP port
                </label>
                <input
                  type="number"
                  value={dlnaPort}
                  onChange={e => setDlnaPort(e.target.value)}
                  placeholder="8200"
                  min={1024}
                  max={65535}
                  style={{
                    width: 120, background: 'var(--bg)', border: '1px solid var(--border)',
                    color: 'var(--text)', borderRadius: 6, padding: '7px 10px', fontSize: 14,
                    fontFamily: 'monospace', outline: 'none',
                  }}
                />
              </div>

              {/* Status indicator */}
              {dlnaStatus && (
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 16 }}>
                  <div style={{
                    width: 8, height: 8, borderRadius: '50%',
                    backgroundColor: dlnaStatus.running ? 'var(--success)' : 'var(--border)',
                  }} />
                  <span style={{ fontSize: 14, color: 'var(--text-muted)' }}>
                    {dlnaStatus.running
                      ? `Running on port ${dlnaStatus.port} as "${dlnaStatus.friendlyName}"`
                      : 'Stopped'}
                  </span>
                </div>
              )}

              {/* Save button */}
              <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                <button
                  type="button"
                  disabled={dlnaSaving}
                  onClick={async () => {
                    setDlnaSaving(true);
                    setDlnaResult(null);
                    try {
                      if (!isValidDlnaPort(dlnaPort)) {
                        setDlnaResult('Error: Port must be an integer between 1024 and 65535');
                        return;
                      }
                      const parsedPort = Number(dlnaPort.trim());
                      await api.settings.update({
                        dlnaEnabled: dlnaEnabled ? 'true' : 'false',
                        dlnaFriendlyName: dlnaFriendlyName.trim() || 'BoogieBox',
                        dlnaPort: String(parsedPort),
                      });
                      setDlnaResult('Saved');
                      // Refresh status after a brief delay for the worker to restart
                      setTimeout(() => loadDlnaStatus(), 1500);
                    } catch (e: any) {
                      setDlnaResult(`Error: ${e.message}`);
                    } finally {
                      setDlnaSaving(false);
                    }
                  }}
                  style={{ ...hybridControlStyles.primaryButton, ...(dlnaSaving ? hybridControlStyles.disabled : {}) }}
                >
                  {dlnaSaving ? 'Saving…' : 'Save DLNA Settings'}
                </button>
                <InlineStatus busy={false} busyText="" result={dlnaResult} />
              </div>
            </div>
          )}
          {isAdmin && advancedSection === 'play-on' && <PlayOnSettings />}
          {isAdmin && advancedSection === 'subsonic' && <SubsonicSettings />}
          {advancedSection === 'diagnostics' && (
            <div style={{
              padding: '16px 20px', borderRadius: 8, marginBottom: 12,
              backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
            }}>
              {/* Scan debug */}
              <ToggleRow
                title="Scan debug logging"
                ariaLabel="Scan debug logging"
                checked={scanDebugLoggingEnabled}
                disabled={scanDebugSaving}
                onChange={async () => {
                  if (scanDebugSaving) return;
                  const next = !scanDebugLoggingEnabled;
                  setScanDebugLoggingEnabled(next);
                  await saveScanDebugSettings(next);
                }}
                description={(
                  <>
                    Writes detailed scan and post-scan diagnostics — including metadata provider requests
                    (MusicBrainz, ListenBrainz, Wikipedia, TheAudioDB, Discogs, Deezer, Spotify, LRCLIB, lyrics.ovh) and their results — to{' '}
                    <code style={{ color: 'var(--accent)' }}>scan-debug.log</code>. Takes effect immediately, no restart
                    needed. Leave this disabled unless you are troubleshooting large-library scans or stuck post-scan work.
                  </>
                )}
              />
              <div style={{ fontSize: 13, color: 'var(--text-muted)', lineHeight: 1.7, marginBottom: 4 }}>
                Debug mode is <strong style={{ color: 'var(--text)' }}>{scanDebugLoggingEnabled ? 'enabled' : 'disabled'}</strong>.
                When enabled, scan queueing, file and batch checkpoints, follow-up job dispatch, worker progress, failures, and completion events are appended to the shared debug log.
              </div>
              <InlineStatus busy={scanDebugSaving} busyText="Saving…" result={scanDebugResult} />

              <div style={{ height: 1, backgroundColor: 'var(--border)', margin: '16px 0' }} />

              {/* Deep analysis debug */}
              <ToggleRow
                title="BoogieMix deep analysis debug logging"
                ariaLabel="BoogieMix deep analysis debug logging"
                checked={deepmixDebugLoggingEnabled}
                disabled={deepmixDebugSaving}
                onChange={async () => {
                  if (deepmixDebugSaving) return;
                  const next = !deepmixDebugLoggingEnabled;
                  setDeepmixDebugLoggingEnabled(next);
                  await saveDeepmixDebugSettings(next);
                }}
                description={(
                  <>
                    Writes verbose deep analysis diagnostics to <code style={{ color: 'var(--accent)' }}>deep-analysis-debug.log</code>.
                    Logs every tick decision, Python runtime detection step (candidates, venv paths, version checks,
                    demucs/torch/CUDA probes), job claim, worker spawn, stdin write, process exit status, stdout/stderr,
                    JSON parse result, DB upsert outcome, and completion. Takes effect immediately, no restart needed.
                    Enable when deep analysis jobs are timing out or producing no output.
                  </>
                )}
              />
              <div style={{ fontSize: 13, color: 'var(--text-muted)', lineHeight: 1.7, marginBottom: 4 }}>
                Deep analysis debug is <strong style={{ color: 'var(--text)' }}>{deepmixDebugLoggingEnabled ? 'enabled' : 'disabled'}</strong>.
                Logs appear in <code style={{ color: 'var(--accent)' }}>deep-analysis-debug.log</code> under the <code style={{ color: 'var(--accent)'}}>[boogiemix:deep]</code> prefix.
                Disable after investigation — the server's main log stays clean regardless.
              </div>
              <InlineStatus busy={deepmixDebugSaving} busyText="Saving…" result={deepmixDebugResult} />

              {logFolder && (
                <>
                  <div style={{ height: 1, backgroundColor: 'var(--border)', margin: '16px 0' }} />
                  <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--text)', marginBottom: 6 }}>
                    Log folder
                  </div>
                  <div style={{ fontSize: 13, color: 'var(--text-muted)', lineHeight: 1.9, fontFamily: 'monospace', wordBreak: 'break-all' }}>
                    {logFolder}
                  </div>
                </>
              )}
            </div>
          )}
          {isAdmin && advancedSection === 'database' && (
            <>
              <div style={{
                padding: '16px 20px', borderRadius: 8, marginBottom: 12,
                backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
              }}>
                <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>
                  Active database folder
                </div>
                {currentDbFolder && (
                  <div style={{ fontSize: 14, color: 'var(--text-muted)', marginBottom: 12, fontFamily: 'monospace', wordBreak: 'break-all' }}>
                    {currentDbFolder}
                  </div>
                )}
                <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6, marginBottom: 10 }}>
                  Switch to a different database folder. The server will reload all settings from the new database.
                  If the folder does not contain a database yet, a fresh one will be created.
                </div>
                <div style={{ fontSize: 14, color: 'var(--warning)', lineHeight: 1.6, marginBottom: 10, fontWeight: 600 }}>
                  Warning: switching databases reloads the server state. You will be logged out and the page will reload.
                </div>
                <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
                  <input
                    type="text"
                    value={switchDbFolder}
                    onChange={e => { setSwitchDbFolder(e.target.value); setSwitchDbResult(null); }}
                    placeholder="Enter folder path..."
                    style={{
                      minWidth: 320, flex: 1,
                      background: 'var(--bg)', border: '1px solid var(--border)',
                      color: 'var(--text)', borderRadius: 6, padding: '7px 10px',
                      fontSize: 14, fontFamily: 'inherit', outline: 'none',
                    }}
                  />
                  <button
                    type="button"
                    onClick={() => setShowDbFolderPicker(true)}
                    style={hybridControlStyles.secondaryButton}
                  >
                    Browse...
                  </button>
                  <button
                    type="button"
                    disabled={switchDbSaving || !switchDbFolder.trim()}
                    onClick={() => setPendingConfirm({
                      title: 'Switch to a different database?',
                      message: `${switchDbFolder.trim()}\n\nThe page will reload after switching.`,
                      confirmLabel: 'Switch Database',
                      onConfirm: async () => {
                        setSwitchDbSaving(true);
                        setSwitchDbResult(null);
                        try {
                          await api.systemSwitchDb(switchDbFolder.trim());
                          setSwitchDbResult('Switched — reloading...');
                          setTimeout(() => window.location.reload(), 800);
                        } catch (e: any) {
                          setSwitchDbResult(`Error: ${e.message}`);
                          setSwitchDbSaving(false);
                        }
                      },
                    })}
                    style={{
                      ...hybridControlStyles.dangerButton,
                      ...((switchDbSaving || !switchDbFolder.trim()) ? hybridControlStyles.disabled : {}),
                    }}
                  >
                    {switchDbSaving ? 'Switching...' : 'Switch Database'}
                  </button>
                </div>
                <InlineStatus busy={false} busyText="" result={switchDbResult} />
              </div>
              {showDbFolderPicker && (
                <FolderPickerModal
                  initialPath={switchDbFolder || currentDbFolder || undefined}
                  onSelect={path => { setSwitchDbFolder(path); setShowDbFolderPicker(false); }}
                  onClose={() => setShowDbFolderPicker(false)}
                />
              )}
            </>
          )}
          {isAdmin && advancedSection === 'backup' && <BackupSettingsSection />}
        </div>
      )}

      {/* ── Integrations Tab ──────────────────────────────────────────────── */}
      {activeTab === 'integrations' && (
        <div style={P.section}>

          {isAdmin && (
            <section style={P.integrationArea} aria-labelledby="integrations-metadata">
              <h2 id="integrations-metadata" style={P.integrationAreaTitle}>
                <IntegrationsIcon.image /> Metadata
              </h2>
              <div style={P.integrationLead}>
                Album covers, artist photos and album details come from free sources. No account or key needed.
              </div>

              {/* The main metadata switch */}
              <div style={P.integrationSubTitle}>Free music sources</div>
              <FreeMusicSourcesSetting />

              {/* Optional keys for more refined metadata */}
              <div style={P.integrationSubTitle}>
                <IntegrationsIcon.key /> More refined metadata <span style={P.optionalTag}>Optional</span>
              </div>
              <div style={P.integrationLead}>
                Add Discogs or Spotify for more accurate labels, styles and release types, and for covers and photos the
                free sources can't find. <strong style={{ color: 'var(--text)' }}>Both keys are free</strong> and take a
                couple of minutes to get.
              </div>
              <div style={P.keyGrid}>
              <IntegrationConnector
                dotColor="#333"
                name="Discogs"
                description="Adds album covers, release types, labels, styles and artist photos the free sources miss."
                badge="Free key"
                getKey={{ label: 'Get a free token', href: 'https://www.discogs.com/settings/developers', steps: 'discogs.com › Settings › Developers › Generate new token' }}
                status={connectorStatus(!!discogsToken.trim(), discogsConnected)}
                helpOpen={discogsHelpOpen}
                onToggleHelp={() => setDiscogsHelpOpen((v) => !v)}
                helpContent={
                  <>
                    <strong style={{ color: 'var(--text)' }}>1.</strong> Sign in at{' '}
                    <a href="https://www.discogs.com/settings/developers" target="_blank" rel="noreferrer" style={{ color: 'var(--accent)' }}>
                      discogs.com/settings/developers
                    </a>{' '}
                    <strong style={{ color: 'var(--text)' }}>2.</strong> Click <em>Generate new token</em>{' '}
                    <strong style={{ color: 'var(--text)' }}>3.</strong> Paste it below.
                    <div style={{ marginTop: 8 }}>
                      Covers come from the album's folder (folder, cover or front image) or its files first. When there
                      are none, BoogieBox asks the sources under Source order in order; Discogs is one of them once
                      a token is saved.
                    </div>
                  </>
                }
                onTest={testDiscogsToken}
                onSave={saveDiscogsToken}
                busy={discogsSaving}
                errorMessage={connectorMessage(discogsTestResult)}
              >
                <input
                  type="password"
                  placeholder="Paste your Discogs personal access token…"
                  value={discogsToken}
                  onChange={e => { setDiscogsToken(e.target.value); setDiscogsTestResult(null); setDiscogsConnected(null); }}
                  style={{
                    flex: 1, minWidth: 240,
                    backgroundColor: 'var(--bg)', border: '1px solid var(--border)',
                    color: 'var(--text)', borderRadius: 6, padding: '8px 12px',
                    fontSize: 15, fontFamily: 'monospace', outline: 'none',
                  }}
                />
              </IntegrationConnector>
              <IntegrationConnector
                dotColor="#1db954"
                name="Spotify"
                description="Adds release types and artist photos the free sources miss."
                badge="Free key"
                getKey={{ label: 'Get free keys', href: 'https://developer.spotify.com/dashboard', steps: 'Spotify developer dashboard › Create app › copy Client ID and Secret' }}
                status={connectorStatus(hasSpotifyCredentials(spotifyClientId, spotifyClientSecret), spotifyConnected)}
                helpOpen={spotifyHelpOpen}
                onToggleHelp={() => setSpotifyHelpOpen((v) => !v)}
                helpContent={
                  <>
                    Create an app at{' '}
                    <a href="https://developer.spotify.com/dashboard" target="_blank" rel="noreferrer" style={{ color: 'var(--accent)' }}>
                      developer.spotify.com/dashboard
                    </a>{' '}and copy the Client ID and Client Secret.
                  </>
                }
                onTest={testSpotifyCreds}
                onSave={saveSpotifyCreds}
                busy={spotifySaving}
                errorMessage={connectorMessage(spotifyResult)}
              >
                <input
                  type="text"
                  placeholder="Spotify Client ID..."
                  value={spotifyClientId}
                  onChange={e => { setSpotifyClientId(e.target.value); setSpotifyResult(null); setSpotifyConnected(null); }}
                  style={{
                    flex: 1, minWidth: 220,
                    backgroundColor: 'var(--bg)', border: '1px solid var(--border)',
                    color: 'var(--text)', borderRadius: 6, padding: '8px 12px',
                    fontSize: 15, fontFamily: 'monospace', outline: 'none',
                  }}
                />
                <input
                  type="password"
                  placeholder="Spotify Client Secret..."
                  value={spotifyClientSecret}
                  onChange={e => { setSpotifyClientSecret(e.target.value); setSpotifyResult(null); setSpotifyConnected(null); }}
                  style={{
                    flex: 1, minWidth: 220,
                    backgroundColor: 'var(--bg)', border: '1px solid var(--border)',
                    color: 'var(--text)', borderRadius: 6, padding: '8px 12px',
                    fontSize: 15, fontFamily: 'monospace', outline: 'none',
                  }}
                />
              </IntegrationConnector>
              </div>

              {/* The order online sources are asked in (ADR-0016) */}
              <div style={P.integrationSubTitle}>
                <IntegrationsIcon.order /> Source order
              </div>
              <ProviderOrderSetting />

              <div style={{ marginTop: 18, borderRadius: 8, backgroundColor: 'var(--surface)', border: '1px solid var(--border)' }}>
                <button
                  type="button"
                  onClick={() => setProviderUsageOpen((open) => !open)}
                  aria-expanded={providerUsageOpen}
                  aria-controls="provider-usage-panel"
                  style={P.usageToggle}
                >
                  <IntegrationsIcon.chart />
                  <span style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)' }}>Provider usage</span>
                  <span style={{ fontSize: 14, color: 'var(--text-muted)' }}>How often each source was used</span>
                  <span style={{ marginLeft: 'auto', display: 'inline-flex', transform: providerUsageOpen ? 'rotate(90deg)' : 'none', transition: 'transform 120ms ease' }}>
                    <IntegrationsIcon.chevron />
                  </span>
                </button>
                {providerUsageOpen && (
                  <div id="provider-usage-panel" style={{ padding: '4px 16px 16px' }}>
                    <div style={{ display: 'flex', justifyContent: 'space-between', gap: 12, alignItems: 'flex-start', flexWrap: 'wrap', marginBottom: 14 }}>
                      <div>
                        <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6 }}>
                          Counts increase only when BoogieBox actually caches provider-backed data or returns provider-backed data to the UI.
                        </div>
                        <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 6 }}>
                          Snapshot: {providerUsage ? fmtQueueTime(providerUsage.fetched_at) : 'Not loaded'}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => loadProviderUsage()}
                        disabled={providerUsageLoading}
                        style={{ ...hybridControlStyles.iconButton, ...(providerUsageLoading ? { opacity: 0.6 } : {}) }}
                        title={providerUsageLoading ? 'Refreshing…' : 'Refresh usage'}
                        aria-label={providerUsageLoading ? 'Refreshing usage' : 'Refresh provider usage'}
                      >
                        <QueueIcon.refresh />
                      </button>
                    </div>

                    {providerUsageError && (
                      <div style={{ fontSize: 14, color: '#ef4444', marginBottom: 12 }}>{providerUsageError}</div>
                    )}

                    {!providerUsageLoading && providerUsage && providerUsage.providers.length === 0 && (
                      <div style={{ fontSize: 14, color: 'var(--text-muted)' }}>No provider usage has been recorded yet.</div>
                    )}

                    {!!providerUsage?.providers.length && (
                      <div style={{ display: 'grid', gap: 10, gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))' }}>
                        {providerUsage.providers.map((provider: ProviderUsageProviderSummary) => (
                          <div key={provider.provider} style={{ border: '1px solid var(--border)', borderRadius: 8, padding: '12px 14px', backgroundColor: 'color-mix(in srgb, var(--surface) 88%, var(--bg))' }}>
                            <div style={{ display: 'flex', justifyContent: 'space-between', gap: 8, alignItems: 'baseline' }}>
                              <div style={{ fontSize: 15, fontWeight: 700, color: 'var(--text)' }}>{formatProviderLabel(provider.provider)}</div>
                              <div style={{ fontSize: 20, fontWeight: 700, color: 'var(--accent)', fontVariantNumeric: 'tabular-nums' }}>{provider.total_count}</div>
                            </div>
                            <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 8, lineHeight: 1.6 }}>
                              {Object.entries(provider.usage_breakdown)
                                .sort((a, b) => b[1] - a[1])
                                .map(([usageType, count]) => `${usageType.replace(/_/g, ' ')}: ${count}`)
                                .join(' • ')}
                            </div>
                            <div style={{ fontSize: 12, color: 'var(--text-muted)', marginTop: 8 }}>
                              Last used: {provider.last_used_at ? fmtQueueTime(provider.last_used_at) : 'Never'}
                            </div>
                          </div>
                        ))}
                      </div>
                    )}

                    {!!providerUsage?.rows.length && (
                      <div style={{ marginTop: 14 }}>
                        <button
                          type="button"
                          onClick={() => setShowProviderUsageRows((value) => !value)}
                          style={{
                            ...hybridControlStyles.iconButton,
                            ...(showProviderUsageRows ? { color: 'var(--accent)', borderColor: 'var(--accent)' } : {}),
                          }}
                          title={showProviderUsageRows ? 'Hide usage rows' : 'Show usage rows'}
                          aria-label={showProviderUsageRows ? 'Hide usage rows' : 'Show usage rows'}
                        >
                          <QueueIcon.code />
                        </button>
                        {showProviderUsageRows && (
                          <div style={{ marginTop: 12, border: '1px solid var(--border)', borderRadius: 8, overflow: 'hidden' }}>
                            {providerUsage.rows.map((row, index) => (
                              <div
                                key={`${row.provider}:${row.entity_type}:${row.usage_type}`}
                                style={{
                                  display: 'grid',
                                  gridTemplateColumns: 'minmax(92px, 110px) minmax(120px, 1fr) minmax(120px, 1fr) 72px 160px',
                                  gap: 10,
                                  padding: '10px 12px',
                                  borderTop: index === 0 ? 'none' : '1px solid var(--border)',
                                  fontSize: 13,
                                  color: 'var(--text-muted)',
                                }}
                              >
                                <div style={{ color: 'var(--text)', fontWeight: 600 }}>{formatProviderLabel(row.provider)}</div>
                                <div>{row.entity_type}</div>
                                <div>{row.usage_type}</div>
                                <div style={{ textAlign: 'right', fontVariantNumeric: 'tabular-nums', color: 'var(--text)' }}>{row.count}</div>
                                <div style={{ textAlign: 'right' }}>{fmtQueueTime(row.last_used_at)}</div>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </section>
          )}

          <section style={P.integrationArea} aria-labelledby="integrations-listening">
            <h2 id="integrations-listening" style={P.integrationAreaTitle}>
              <IntegrationsIcon.music /> Listening history <span style={P.optionalTag}>Optional</span>
            </h2>
            <div style={P.integrationLead}>
              Share what you play with your own ListenBrainz account. Each user connects their own; it doesn't change
              your metadata. It's also used to look up how popular songs are.
            </div>
            <ListenBrainzConnector />
          </section>

        </div>
      )}

      {/* ── Users Tab (admin only) ─────────────────────────────────────────── */}
      {activeTab === 'about' && (
        <div style={P.section}>
          <div style={P.sectionTitle}>About BoogieBox</div>
          <div style={P.aboutPanel}>
            <h3 style={P.aboutTitle}>BoogieBox</h3>
            <p style={P.aboutCopy}>
              BoogieBox is your self-hosted music library, with enough knobs for the careful archivist and enough groove for the couch DJ.
              It keeps your media close, your metadata tidy, and your evenings pleasantly over-engineered.
            </p>
            <a
              href="https://ko-fi.com/yronnen"
              target="_blank"
              rel="noreferrer"
              aria-label="Support BoogieBox on Ko-fi"
              style={P.aboutLink}
            >
              <img
                src="/support_me_on_kofi_dark.png"
                alt=""
                aria-hidden="true"
                style={P.aboutKofiImage}
              />
            </a>
          </div>
          {isAdmin && <div id="about-updates"><UpdateCheckCard /></div>}
        </div>
      )}

      {activeTab === 'users' && isAdmin && (
        <div style={P.section}>
          <UserManagement currentUser={currentUser} />
        </div>
      )}

      {activeTab === 'logs' && isAdmin && (
        <div style={P.section}>
          <LogsView onOpenDiagnostics={() => goToSection('advanced', 'advanced-debug')} />
        </div>
      )}
        </div>
      </div>

      {pendingConfirm && (
        <ConfirmModal
          title={pendingConfirm.title}
          message={pendingConfirm.message}
          confirmLabel={pendingConfirm.confirmLabel}
          tone={pendingConfirm.tone}
          onConfirm={() => { const { onConfirm } = pendingConfirm; setPendingConfirm(null); onConfirm(); }}
          onCancel={() => setPendingConfirm(null)}
        />
      )}
    </div>
  );
}

// ─── Styles ───────────────────────────────────────────────────────────────────

const P: Record<string, React.CSSProperties> = {
  // The page is the scroll container; the command bar sticks to its top and
  // each tab body is width-capped below it.
  page: {
    flex: 1,
    minHeight: 0,
    overflowY: 'auto',
    background: 'var(--bg)',
    // Sections scrolled into view (search results, in-page links) clear the sticky command bar.
    scrollPaddingTop: 72,
  },
  stickyHeader: {
    position: 'sticky',
    top: 0,
    zIndex: 30,
    background: 'var(--bg)',
  },
  bar: { padding: '8px 28px' },
  account: { ...hybridSettingsStyles.account, flexShrink: 0, fontSize: 14 },
  roleBadge: hybridSettingsStyles.roleBadge,
  logoutButton: { ...hybridControlStyles.secondaryButton, minHeight: 30, padding: '5px 10px' },
  panes: {
    display: 'flex',
    alignItems: 'flex-start',
    minHeight: 'calc(100% - 57px)',
  },
  // The section list stays in view while the open section scrolls.
  navPane: {
    position: 'sticky',
    top: 57,
    flex: '0 0 220px',
    boxSizing: 'border-box',
    maxHeight: 'calc(100vh - 57px)',
    overflowY: 'auto',
    padding: '24px 12px 24px 20px',
    borderRight: '1px solid var(--divider-subtle)',
    alignSelf: 'stretch',
  },
  contentPane: { flex: 1, minWidth: 0 },
  section: {
    ...hybridSettingsStyles.section,
    maxWidth: 1040,
    boxSizing: 'border-box',
    padding: '24px 36px 40px',
  },
  sectionTitle: hybridSettingsStyles.sectionTitle,
  integrationArea: {
    border: '1px solid var(--border)', borderRadius: 12, padding: '20px 22px', marginBottom: 24,
    backgroundColor: 'color-mix(in srgb, var(--surface) 45%, transparent)',
  },
  integrationAreaTitle: {
    display: 'flex', alignItems: 'center', gap: 10, margin: 0, fontSize: 20, fontWeight: 700, color: 'var(--text)',
  },
  integrationSubTitle: {
    display: 'flex', alignItems: 'center', gap: 8, margin: '22px 0 6px', fontSize: 16, fontWeight: 700, color: 'var(--text)',
  },
  integrationLead: { margin: '4px 0 12px', fontSize: 14, lineHeight: 1.6, color: 'var(--text-muted)' },
  optionalTag: {
    fontSize: 12, fontWeight: 600, color: 'var(--text-muted)', border: '1px solid var(--border)', borderRadius: 999,
    padding: '1px 8px',
  },
  freeBadge: {
    fontSize: 12, fontWeight: 600, color: 'var(--success, #4ade80)', borderRadius: 999, padding: '2px 8px', whiteSpace: 'nowrap',
    border: '1px solid color-mix(in srgb, var(--success, #4ade80) 45%, transparent)',
    backgroundColor: 'color-mix(in srgb, var(--success, #4ade80) 10%, transparent)',
  },
  keyGrid: { display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(340px, 1fr))', gap: 12, alignItems: 'start' },
  usageToggle: {
    display: 'flex', alignItems: 'center', gap: 10, width: '100%', padding: '12px 16px', background: 'none', border: 'none',
    color: 'var(--text-muted)', cursor: 'pointer', textAlign: 'left', flexWrap: 'wrap',
  },
  advancedSectionTitle: {
    ...hybridSettingsStyles.sectionTitle,
    marginTop: 28,
  },
  advancedHeader: { display: 'flex', alignItems: 'flex-start', gap: 14, marginBottom: 20 },
  advancedHeaderIcon: {
    display: 'inline-flex', alignItems: 'center', justifyContent: 'center', flexShrink: 0,
    width: 44, height: 44, borderRadius: 12,
    border: '1px solid var(--divider-subtle)', background: 'var(--surface-subtle)',
    color: 'var(--accent)', opacity: 0.85,
  },
  advancedHeaderTitle: { margin: 0, fontSize: 22, fontWeight: 750, color: 'var(--text)', letterSpacing: '-0.3px' },
  advancedHeaderLead: { marginTop: 4, fontSize: 14, lineHeight: 1.5, color: 'var(--text-muted)' },
  btnPrimary: hybridControlStyles.primaryButton,
  btnSecondary: hybridControlStyles.secondaryButton,
  aboutPanel: {
    padding: '20px 24px',
    borderRadius: 14,
    backgroundColor: 'var(--surface)',
    border: '1px solid var(--divider-subtle)',
  },
  aboutTitle: {
    margin: '0 0 10px',
    fontSize: 20,
    fontWeight: 700,
    color: 'var(--text)',
  },
  aboutCopy: {
    margin: '0 0 18px',
    maxWidth: 620,
    color: 'var(--text-muted)',
    fontSize: 15,
    lineHeight: 1.7,
  },
  aboutLink: {
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: 4,
    padding: 0,
    backgroundColor: 'transparent',
    lineHeight: 0,
    textDecoration: 'none',
  },
  aboutKofiImage: {
    display: 'block',
    width: 200,
    maxWidth: '100%',
    height: 'auto',
  },
};
