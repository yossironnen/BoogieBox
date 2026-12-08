/**
 * Settings › About (admins): versions, the daily update check switch, its last result and "Check now".
 */

import React, { useEffect, useState } from 'react';
import { api } from '../api';
import { hybridControlStyles } from '../hybridPreview';
import { useDesktopAppVersion } from '../hooks/useUpdateStatus';
import type { UpdateStatus } from '../types';
import { describeUpdateNotice, isUpdateSkipped } from '../updates/updateNotice';
import { InlineStatus, ToggleRow } from './settingsControls';

type IconProps = { size?: number };

function ServerIcon({ size = 16 }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={S.statIcon}>
      <rect x="3" y="4" width="18" height="7" rx="1.5" /><rect x="3" y="13" width="18" height="7" rx="1.5" />
      <path d="M7 7.5h.01M7 16.5h.01" />
    </svg>
  );
}

function DesktopIcon({ size = 16 }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={S.statIcon}>
      <rect x="3" y="4" width="18" height="12" rx="2" /><path d="M8 20h8M12 16v4" />
    </svg>
  );
}

function UpToDateIcon({ size = 16 }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ flexShrink: 0 }}>
      <circle cx="12" cy="12" r="9" /><path d="m8 12 3 3 5-6" />
    </svg>
  );
}

function UpdateArrowIcon({ size = 16 }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ flexShrink: 0 }}>
      <circle cx="12" cy="12" r="9" /><path d="M12 16V8" /><path d="m8 12 4-4 4 4" />
    </svg>
  );
}

function BellOffIcon({ size = 16 }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ flexShrink: 0 }}>
      <path d="M8.7 3A6 6 0 0 1 18 8a21 21 0 0 0 .6 5" /><path d="M17 17H3s3-2 3-9a4.7 4.7 0 0 1 .3-1.7" />
      <path d="M10.3 21a1.9 1.9 0 0 0 3.4 0" /><path d="m2 2 20 20" />
    </svg>
  );
}

function RefreshIcon({ size = 16 }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M21 12a9 9 0 1 1-2.6-6.4" /><path d="M21 4v5h-5" />
    </svg>
  );
}

function formatCheckedAt(seconds: number | null): string | null {
  if (!seconds) return null;
  return new Date(seconds * 1000).toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

export default function UpdateCheckCard() {
  const desktopVersion = useDesktopAppVersion();
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    api.updates.status()
      .then((next) => { if (!cancelled) setStatus(next); })
      .catch((e: Error) => { if (!cancelled) setResult(`Error: ${e.message}`); });
    return () => { cancelled = true; };
  }, []);

  const enabled = status?.enabled ?? true;

  const toggle = async () => {
    if (busy || !status) return;
    const next = !enabled;
    setBusy(true);
    setResult(null);
    try {
      await api.settings.update({ updateCheckEnabled: next ? 'true' : 'false' });
      setStatus(await api.updates.status());
    } catch (e: any) {
      setResult(`Error: ${e.message}`);
    } finally {
      setBusy(false);
    }
  };

  const checkNow = async () => {
    if (busy) return;
    setBusy(true);
    setResult(null);
    try {
      setStatus(await api.updates.check());
    } catch (e: any) {
      setResult(`Error: ${e.message}`);
    } finally {
      setBusy(false);
    }
  };

  const unskip = async () => {
    if (busy) return;
    setBusy(true);
    setResult(null);
    try {
      await api.settings.update({ updateSkippedVersion: '' });
      setStatus(await api.updates.status());
    } catch (e: any) {
      setResult(`Error: ${e.message}`);
    } finally {
      setBusy(false);
    }
  };

  const notice = describeUpdateNotice(status, desktopVersion);
  const skipped = notice != null && isUpdateSkipped(notice, status?.skippedVersion);
  const checkedAt = formatCheckedAt(status?.checkedAt ?? null);

  let line: React.ReactNode;
  if (!status) {
    line = null;
  } else if (!enabled) {
    line = <span style={S.muted}>Update checks are off.</span>;
  } else if (notice) {
    line = (
      <a href={notice.url} target="_blank" rel="noopener noreferrer" style={S.noticeLink} data-testid="about-update-notice">
        <UpdateArrowIcon />
        <span>{notice.title}. {notice.detail}</span>
      </a>
    );
  } else if (status.latest) {
    line = <span style={S.upToDate}><UpToDateIcon /><span>Up to date.</span></span>;
  } else {
    line = <span style={S.muted}>{checkedAt ? "Couldn't reach GitHub yet." : 'Not checked yet.'}</span>;
  }

  return (
    <div style={S.card} data-testid="about-updates">
      <div style={S.versions}>
        <span style={S.version}><ServerIcon /><span>Server</span><strong>v{status?.currentVersion ?? '…'}</strong></span>
        {desktopVersion && (
          <span style={S.version}><DesktopIcon /><span>This app</span><strong>v{desktopVersion}</strong></span>
        )}
      </div>
      <ToggleRow
        title="Check for updates"
        checked={enabled}
        disabled={busy || !status}
        onChange={toggle}
        description="Once a day the server asks GitHub for the newest BoogieBox release. Nothing about your server or library is sent, and nothing is downloaded."
      />
      <div style={S.statusRow}>
        <div style={S.statusText}>
          {line}
          {skipped && notice && (
            <span style={S.skipped} data-testid="about-update-skipped">
              <BellOffIcon size={14} />
              <span>{notice.version} skipped. The sidebar icon comes back when a newer version is published.</span>
              <button type="button" onClick={unskip} disabled={busy} style={S.showAgain}>Show again</button>
            </span>
          )}
          {enabled && checkedAt && <span style={S.muted}>Last checked {checkedAt}.</span>}
        </div>
        <button
          type="button"
          onClick={checkNow}
          disabled={busy || !enabled || !status}
          style={{ ...hybridControlStyles.secondaryButton, ...S.checkButton, ...(busy || !enabled ? { opacity: 0.6, cursor: 'default' } : {}) }}
        >
          <RefreshIcon />
          Check now
        </button>
      </div>
      <InlineStatus busy={busy} busyText="Checking…" result={result} />
    </div>
  );
}

const S: Record<string, React.CSSProperties> = {
  card: {
    marginTop: 16,
    padding: '20px 24px',
    borderRadius: 14,
    backgroundColor: 'var(--surface)',
    border: '1px solid var(--divider-subtle)',
  },
  versions: { display: 'flex', flexWrap: 'wrap', gap: 20, marginBottom: 16, fontSize: 14, color: 'var(--text-muted)' },
  version: { display: 'inline-flex', alignItems: 'center', gap: 6 },
  statIcon: { color: 'var(--accent)', opacity: 0.85, flexShrink: 0 },
  statusRow: { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 16, flexWrap: 'wrap' },
  statusText: { display: 'flex', flexDirection: 'column', gap: 4, fontSize: 14 },
  muted: { color: 'var(--text-muted)' },
  upToDate: { display: 'inline-flex', alignItems: 'center', gap: 6, color: 'var(--success)' },
  noticeLink: { display: 'inline-flex', alignItems: 'center', gap: 6, color: 'var(--accent)', fontWeight: 600, textDecoration: 'none' },
  checkButton: { display: 'inline-flex', alignItems: 'center', gap: 7 },
  skipped: { display: 'inline-flex', alignItems: 'center', gap: 6, flexWrap: 'wrap', fontSize: 13, color: 'var(--text-muted)' },
  showAgain: {
    border: 0, background: 'transparent', padding: '2px 4px', color: 'var(--accent)', fontSize: 13, fontWeight: 600,
    fontFamily: 'inherit', cursor: 'pointer',
  },
};
