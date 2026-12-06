/**
 * Settings › Advanced › BoogieMix "Deep Analysis 2.0" card (wip/microsoft-store-distribution-plan.md §1,
 * copy in wip/boogiemix-setup-approved-copy.md and wip/deep-analysis-2-plan.md §8). Admins install, cancel or
 * remove the deep-analysis environment (Python, PyTorch, Demucs) from here on Windows; Linux shows the
 * install.sh hint instead. On both, the sound model row downloads the Deep Analysis 2.0 sound model into an
 * environment that predates it.
 */

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { api } from '../api';
import { hybridControlStyles } from '../hybridPreview';
import type { BeatGridWarning, BoogieMixDeepAnalysisStatus, BoogieMixSetupSnapshot, SoundProfilesStatus } from '../types';
import { formatBytes } from '../utils';
import ConfirmModal from './ConfirmModal';

type Runtime = BoogieMixDeepAnalysisStatus['runtime'];

const POLL_MS = 2000;
/** How often the profile count refreshes while the lane works. */
const PROFILES_POLL_MS = 30_000;
const OUTPUT_LINES = 50;

export const SETUP_STEP_LABELS: Record<string, string> = {
  python: 'Finding or installing Python 3.12',
  venv: 'Creating the Python environment',
  tools: 'Installing build tools',
  torch: 'Installing PyTorch (the largest download)',
  packages: 'Installing analysis packages',
  extras: 'Installing beat tracking',
  models: 'Downloading the Demucs models',
  sound_model: 'Download the sound model (327 MB)',
  check: 'Checking the installation',
};

const TITLE = 'Deep Analysis 2.0';
const FULL_SETUP_NEEDS = '6 GB';

const INTRO =
  'Deep analysis needs Python, PyTorch and the Demucs models on this server. Setup downloads 2–5 GB and takes '
  + '10–30 minutes. BoogieBox keeps working while it runs.';

/** The step's wording; an unknown key falls back to the key itself. */
export function setupStepLabel(key: string): string {
  return SETUP_STEP_LABELS[key] ?? key;
}

/** Free space the sound model download needs, in the decimal megabytes the copy uses ("327 MB"). */
function soundModelNeeds(snap: Pick<BoogieMixSetupSnapshot, 'soundModelRequiredBytes'> | null): string {
  return `${Math.round((snap?.soundModelRequiredBytes ?? 400_000_000) / 1_000_000)} MB`;
}

/** Why setup failed or couldn't start, for a reason key from the server. `needs` is the space the action asks for. */
export function setupReason(
  key: string,
  snap: Pick<BoogieMixSetupSnapshot, 'freeBytes' | 'exitCode'> | null,
  needs = FULL_SETUP_NEEDS,
): string {
  switch (key) {
    case 'jobs_running':
      return 'Deep analysis is running. Pause it and wait for the current track to finish, then try again.';
    case 'low_disk':
      return `Not enough free space: setup needs ${needs} and ${formatBytes(snap?.freeBytes ?? 0)} is free.`;
    case 'script_missing':
      return 'The setup script is missing from this install. Reinstall BoogieBox Server.';
    case 'spawn_failed':
      return "Setup couldn't start PowerShell.";
    case 'exit_code':
      return `Setup stopped with an error (code ${snap?.exitCode ?? '?'}). The output below and the server log show what went wrong.`;
    case 'wait_failed':
      return 'Setup stopped unexpectedly. The output below and the server log show what went wrong.';
    case 'verify_failed':
      return "Setup finished, but PyTorch or Demucs doesn't load. Try again, or check the output below.";
    case 'remove_failed':
      return "Couldn't remove everything. Close anything using the files and try again.";
    case 'already_running':
      return 'Setup is already running.';
    case 'not_installed':
      return "Deep analysis isn't installed.";
    default:
      return key;
  }
}

export type SetupView = 'running' | 'ready' | 'ready_legacy' | 'failed' | 'cancelled' | 'not_installed';

/** Which status the card shows. A sound model download leaves the environment's status alone. */
export function setupView(snap: BoogieMixSetupSnapshot, runtime: Runtime): SetupView {
  const state = snap.kind === 'sound_model' ? 'idle' : snap.state;
  if (state === 'running') return 'running';
  if (state === 'failed') return 'failed';
  if (runtime?.enabled) return snap.installed || !snap.supported ? 'ready' : 'ready_legacy';
  if (state === 'cancelled') return 'cancelled';
  return 'not_installed';
}

export type SoundModelView = 'hidden' | 'running' | 'failed' | 'ready' | 'missing';

/** The sound model row: shown once the environment works (a full setup downloads the model itself). */
export function soundModelView(snap: BoogieMixSetupSnapshot, runtime: Runtime): SoundModelView {
  const own = snap.kind === 'sound_model';
  if (own && snap.state === 'running') return 'running';
  if (snap.soundModel === 'ready') return 'ready';
  if (snap.state === 'running' || !runtime?.enabled) return 'hidden';
  return own && snap.state === 'failed' ? 'failed' : 'missing';
}

/** The progress line under a ready sound model. */
export function soundProfilesText(status: Pick<SoundProfilesStatus, 'profiled' | 'total'>): string {
  return `${status.profiled.toLocaleString()} of ${status.total.toLocaleString()} tracks have a sound profile`;
}

/** The sound model row's text. */
export function soundModelStatusText(view: SoundModelView): string {
  if (view === 'running') return setupStepLabel('sound_model');
  return view === 'ready' ? 'Sound model ready' : 'Sound model not downloaded';
}

/** The status row's text. */
export function setupStatusText(view: SetupView, snap: BoogieMixSetupSnapshot, runtime: Runtime): string {
  switch (view) {
    case 'running': {
      const index = snap.step?.index ?? 1;
      const total = snap.step?.total ?? 8;
      return `Installing · step ${index} of ${total}: ${setupStepLabel(snap.step?.key ?? 'python')}`;
    }
    case 'ready':
      return runtime?.gpuAvailable ? 'Ready · GPU (CUDA)' : 'Ready · CPU only';
    case 'ready_legacy':
      return 'Ready · set up by an earlier installer';
    case 'failed':
      return 'Setup failed';
    case 'cancelled':
      return 'Setup cancelled';
    default:
      return 'Not installed';
  }
}

export const BEAT_GRID_WARNING_TITLE = "Beat tracking isn't working";

/** Why beat tracking isn't working, under {@link BEAT_GRID_WARNING_TITLE} (desktop Settings and mobile admin). */
export function beatGridWarningText({ problem, tracks }: BeatGridWarning): string {
  const count = tracks.toLocaleString();
  const analysed = tracks === 1
    ? '1 track analysed without a beat grid.'
    : `${count} tracks analysed without beat grids.`;
  const fallback = 'Mixes use track BPM instead. Details are in Logs.';
  switch (problem) {
    case 'ffmpeg_missing':
      return `The analysis worker can't find FFmpeg. ${analysed} ${fallback}`;
    case 'madmom_missing':
      return `madmom isn't installed. ${analysed} ${fallback}`;
    case 'failed':
      return `It failed on the last ${count} tracks. ${fallback}`;
    case 'timeout':
      return `It timed out on the last ${count} tracks. ${fallback}`;
    default:
      return fallback;
  }
}

const ICON_PROPS = {
  viewBox: '0 0 24 24',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 2,
  strokeLinecap: 'round' as const,
  strokeLinejoin: 'round' as const,
  'aria-hidden': true,
};

/** Waveform glyph for the sound model row. */
function SoundIcon({ size = 18 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <path d="M3 12h1M7 8v8M11 4v16M15 7v10M19 10v4" />
    </svg>
  );
}

/** Chip glyph for the status row. */
function EngineIcon({ size = 18 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <rect x="6" y="6" width="12" height="12" rx="2" />
      <path d="M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4" />
    </svg>
  );
}

/** Warning triangle for the beat tracking warning. */
export function BeatGridWarningIcon({ size = 18 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z" />
      <path d="M12 9v4M12 17h.01" />
    </svg>
  );
}

function DownloadIcon() {
  return (
    <svg {...ICON_PROPS} width={16} height={16}>
      <path d="M12 3v12M7 10l5 5 5-5M5 21h14" />
    </svg>
  );
}

function RetryIcon() {
  return (
    <svg {...ICON_PROPS} width={16} height={16}>
      <path d="M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5" />
    </svg>
  );
}

function StopIcon() {
  return (
    <svg {...ICON_PROPS} width={16} height={16}>
      <path d="M18 6 6 18M6 6l12 12" />
    </svg>
  );
}

function TrashIcon() {
  return (
    <svg {...ICON_PROPS} width={16} height={16}>
      <path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14" />
    </svg>
  );
}

type Pending = 'cancel' | 'remove' | null;

interface Props {
  /** Runtime from the deep-analysis status the page already loads. */
  runtime: Runtime;
  /** Why recent tracks got no beat grid, from the same status. */
  beatGrid?: BeatGridWarning | null;
  /** Called after setup finishes or the environment is removed, so the page reloads the runtime. */
  onChanged: () => void;
}

/** Deep analysis setup card. */
export default function BoogieMixSetupCard({ runtime, beatGrid, onChanged }: Props) {
  const [snap, setSnap] = useState<BoogieMixSetupSnapshot | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [soundError, setSoundError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<Pending>(null);
  const [showOutput, setShowOutput] = useState(false);
  const [profiles, setProfiles] = useState<SoundProfilesStatus | null>(null);
  const wasRunning = useRef(false);
  const onChangedRef = useRef(onChanged);
  onChangedRef.current = onChanged;

  const load = useCallback(async () => {
    try {
      setSnap(await api.boogiemix.deepAnalysisSetup());
    } catch {
      // Keep the last snapshot; the next poll or page visit tries again.
    }
  }, []);

  useEffect(() => { void load(); }, [load]);

  const modelReady = snap?.soundModel === 'ready';
  useEffect(() => {
    if (!modelReady) return undefined;
    let alive = true;
    const loadProfiles = async () => {
      try {
        const status = await api.boogiemix.soundProfilesStatus();
        if (alive) setProfiles(status);
      } catch {
        // Keep the last count.
      }
    };
    void loadProfiles();
    const timer = setInterval(() => { void loadProfiles(); }, PROFILES_POLL_MS);
    return () => { alive = false; clearInterval(timer); };
  }, [modelReady]);

  const running = snap?.state === 'running';
  useEffect(() => {
    if (wasRunning.current && !running) onChangedRef.current();
    wasRunning.current = running;
    if (!running) return undefined;
    const timer = setInterval(() => { void load(); }, POLL_MS);
    return () => clearInterval(timer);
  }, [running, load]);

  const act = async (
    action: () => Promise<BoogieMixSetupSnapshot>,
    after?: () => void,
    setError: (error: string | null) => void = setActionError,
  ) => {
    setBusy(true);
    setActionError(null);
    setSoundError(null);
    try {
      setSnap(await action());
      after?.();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
      setPending(null);
    }
  };

  const cardStyle: React.CSSProperties = {
    padding: '16px 20px', borderRadius: 8, marginBottom: 12,
    backgroundColor: 'var(--surface)', border: '1px solid var(--border)',
  };

  if (!snap) {
    return (
      <div style={cardStyle} data-testid="boogiemix-setup-card">
        <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>{TITLE}</div>
        <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6 }}>{INTRO}</div>
      </div>
    );
  }

  const view = setupView(snap, runtime);
  const statusText = setupStatusText(view, snap, runtime);
  const ready = view === 'ready' || view === 'ready_legacy';
  const statusColor = ready ? 'var(--success)' : view === 'failed' ? 'var(--danger)' : 'var(--text)';
  const canInstall = snap.supported && (view === 'not_installed' || view === 'cancelled' || view === 'failed');
  const lines = snap.lines.slice(-OUTPUT_LINES);
  const sound = soundModelView(snap, runtime);
  const soundNeeds = soundModelNeeds(snap);
  const fullTotal = snap.step?.total ?? 8;
  const fullDone = (snap.step?.index ?? 1) - 1 + (snap.stepPercent ?? 0) / 100;

  return (
    <div style={cardStyle} data-testid="boogiemix-setup-card">
      <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--text)', marginBottom: 4 }}>{TITLE}</div>
      <div style={{ fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6, marginBottom: 10 }}>{INTRO}</div>

      <div role="status" style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 14, fontWeight: 600, color: statusColor }}>
        <span style={{ color: 'var(--accent)', opacity: 0.85, display: 'inline-flex' }}><EngineIcon /></span>
        <span>{statusText}</span>
      </div>
      {view === 'running' && (
        <progress
          aria-label="Setup progress"
          max={fullTotal}
          value={fullDone}
          style={{ width: '100%', marginTop: 8, accentColor: 'var(--accent)' }}
        />
      )}
      {view === 'failed' && snap.error && (
        <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 6, lineHeight: 1.6 }}>{setupReason(snap.error, snap)}</div>
      )}
      {canInstall && snap.freeBytes != null && (
        <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 6 }}>
          Needs 6 GB free · {formatBytes(snap.freeBytes)} free now
        </div>
      )}
      {ready && beatGrid && (
        <div role="status" data-testid="beat-grid-warning" style={{ marginTop: 10 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 14, fontWeight: 600, color: 'var(--warning)' }}>
            <span style={{ display: 'inline-flex' }}><BeatGridWarningIcon /></span>
            <span>{BEAT_GRID_WARNING_TITLE}</span>
          </div>
          <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 4, marginLeft: 26, lineHeight: 1.6 }}>
            {beatGridWarningText(beatGrid)}
          </div>
        </div>
      )}

      {!snap.supported ? (
        <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 10, lineHeight: 1.6 }}>
          On Linux, deep analysis is set up by the installer: <code>sudo ./install.sh --with-boogiemix</code>
        </div>
      ) : (
        <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 12 }}>
          {canInstall && (
            <button
              type="button"
              style={hybridControlStyles.primaryButton}
              disabled={busy}
              onClick={() => { void act(() => api.boogiemix.installDeepAnalysis()); }}
            >
              {view === 'failed' ? <RetryIcon /> : <DownloadIcon />}
              {view === 'failed' ? 'Try again' : 'Install'}
            </button>
          )}
          {view === 'running' && (
            <button type="button" style={hybridControlStyles.secondaryButton} disabled={busy} onClick={() => setPending('cancel')}>
              <StopIcon />Cancel
            </button>
          )}
          {view === 'ready' && snap.installed && !running && (
            <button type="button" style={hybridControlStyles.secondaryButton} disabled={busy} onClick={() => setPending('remove')}>
              <TrashIcon />Remove
            </button>
          )}
        </div>
      )}
      {actionError && (
        <div style={{ fontSize: 13, color: 'var(--danger)', marginTop: 8, lineHeight: 1.6 }}>{setupReason(actionError, snap)}</div>
      )}

      {sound !== 'hidden' && (
        <div data-testid="boogiemix-sound-model" style={{ marginTop: 14, paddingTop: 12, borderTop: '1px solid var(--border)' }}>
          <div
            role="status"
            style={{
              display: 'flex', alignItems: 'center', gap: 8, fontSize: 14, fontWeight: 600,
              color: sound === 'ready' ? 'var(--success)' : 'var(--text)',
            }}
          >
            <span style={{ color: 'var(--accent)', opacity: 0.85, display: 'inline-flex' }}><SoundIcon /></span>
            <span>{soundModelStatusText(sound)}</span>
          </div>
          {sound === 'ready' && profiles && profiles.total > 0 && (
            <div data-testid="sound-profiles-progress" style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 6 }}>
              {soundProfilesText(profiles)}
            </div>
          )}
          {sound === 'running' && (
            <progress
              aria-label="Sound model progress"
              max={100}
              value={snap.stepPercent ?? 0}
              style={{ width: '100%', marginTop: 8, accentColor: 'var(--accent)' }}
            />
          )}
          {sound === 'failed' && snap.error && (
            <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 6, lineHeight: 1.6 }}>
              {setupReason(snap.error, snap, soundNeeds)}
            </div>
          )}
          {(sound === 'missing' || sound === 'failed' || sound === 'running') && (
            <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 10 }}>
              {sound === 'running' ? (
                <button
                  type="button"
                  style={hybridControlStyles.secondaryButton}
                  disabled={busy}
                  onClick={() => { void act(() => api.boogiemix.cancelDeepAnalysisSetup(), undefined, setSoundError); }}
                >
                  <StopIcon />Cancel
                </button>
              ) : (
                <button
                  type="button"
                  style={hybridControlStyles.primaryButton}
                  disabled={busy}
                  onClick={() => { void act(() => api.boogiemix.downloadSoundModel(), undefined, setSoundError); }}
                >
                  <DownloadIcon />Download
                </button>
              )}
            </div>
          )}
          {soundError && (
            <div style={{ fontSize: 13, color: 'var(--danger)', marginTop: 8, lineHeight: 1.6 }}>
              {setupReason(soundError, snap, soundNeeds)}
            </div>
          )}
        </div>
      )}

      {(snap.supported || snap.kind === 'sound_model') && (snap.state !== 'idle' || lines.length > 0) && (
        <div style={{ marginTop: 12 }}>
          <button
            type="button"
            style={{ ...hybridControlStyles.secondaryButton, minHeight: 30, padding: '5px 10px', fontSize: 13 }}
            aria-expanded={showOutput}
            onClick={() => setShowOutput(v => !v)}
          >
            {showOutput ? 'Hide setup output' : 'Show setup output'}
          </button>
          {showOutput && (
            <pre
              data-testid="boogiemix-setup-output"
              style={{
                marginTop: 8, maxHeight: 260, overflow: 'auto', padding: '8px 10px', borderRadius: 6,
                background: 'var(--bg)', border: '1px solid var(--border)', fontSize: 12, lineHeight: 1.5,
                whiteSpace: 'pre-wrap', wordBreak: 'break-word', color: 'var(--text-muted)',
              }}
            >
              {lines.length > 0 ? lines.join('\n') : 'No output yet.'}
            </pre>
          )}
        </div>
      )}

      {pending === 'cancel' && (
        <ConfirmModal
          title="Cancel setup?"
          message="What was installed so far is deleted."
          confirmLabel="Cancel setup"
          cancelLabel="Keep installing"
          tone="danger"
          busy={busy}
          onConfirm={() => { void act(() => api.boogiemix.cancelDeepAnalysisSetup()); }}
          onCancel={() => setPending(null)}
        />
      )}
      {pending === 'remove' && (
        <ConfirmModal
          title="Remove deep analysis?"
          message="This deletes the Python environment and the Demucs models (2–5 GB). Analysis already stored for your tracks is kept."
          confirmLabel="Remove"
          tone="danger"
          busy={busy}
          onConfirm={() => { void act(() => api.boogiemix.removeDeepAnalysis(), () => onChangedRef.current()); }}
          onCancel={() => setPending(null)}
        />
      )}
    </div>
  );
}
