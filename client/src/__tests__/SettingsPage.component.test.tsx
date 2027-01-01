/**
 * Tests Settings Page.Component.Test behavior for BoogieBox regressions.
 */

import React from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import SettingsPage, { advancedSectionHints } from '../components/SettingsPage';
import { DEFAULT_SETTINGS } from '../types';

const { apiMock, getStreamDirectMock, setStreamDirectMock } = vi.hoisted(() => ({
  apiMock: {
    libraries: { list: vi.fn(), add: vi.fn(), rename: vi.fn(), remove: vi.fn(), addFolder: vi.fn(), removeFolder: vi.fn(), scan: vi.fn(), setWatch: vi.fn() },
    debugTestPath: vi.fn(),
    scanJobs: { active: vi.fn(), get: vi.fn() },
    schedules: { list: vi.fn(), upsert: vi.fn(), remove: vi.fn() },
    admin: { logs: { list: vi.fn(), lines: vi.fn(), followUrl: vi.fn(), downloadUrl: vi.fn() }, queues: vi.fn(), providerUsage: vi.fn(), cancelScanJob: vi.fn(), cancelPostScanJob: vi.fn(), failPostScanJob: vi.fn(), retryPostScanJob: vi.fn(), enqueuePostScanJob: vi.fn() },
    settings: { get: vi.fn(), update: vi.fn() },
    // Plain functions: they survive the per-test mock resets.
    updates: { status: () => Promise.resolve({ enabled: true, currentVersion: '0.0.0', latest: null, updateAvailable: false, checkedAt: null }), check: () => Promise.reject(new Error('not in this test')) },
    crossfade: { config: vi.fn(), ready: vi.fn().mockResolvedValue({ percent: 54 }) },
    waveforms: { status: vi.fn(), runMap: vi.fn() },
    bpm: { status: vi.fn(), run: vi.fn() },
    integrations: {
      spotifyTest: vi.fn(),
      providerOrder: vi.fn(() => Promise.resolve({ mode: 'auto', kinds: [] })),
    },
    dlna: { status: vi.fn() },
    boogiemix: {
      deepAnalysisStatus: vi.fn(),
      queueLibraryDeepAnalysis: vi.fn(),
      queueAllDeepAnalysis: vi.fn(),
      pauseDeepAnalysisBackground: vi.fn(),
      resumeDeepAnalysisBackground: vi.fn(),
      clearDeepAnalysisCache: vi.fn(),
    },
    systemStatus: vi.fn(),
    systemSwitchDb: vi.fn(),
    radioMetadataStatus: vi.fn(),
    creditRules: vi.fn(),
    previewCreditRules: vi.fn(),
    libraryCreditSwitches: vi.fn(),
    combinedArtistReview: vi.fn(),
    subsonic: { credentials: vi.fn(), setPassword: vi.fn(), clearPassword: vi.fn() },
    scrobble: { accounts: vi.fn(), connectListenBrainz: vi.fn(), connectLibreFm: vi.fn(), disconnect: vi.fn() },
  },
  getStreamDirectMock: vi.fn(),
  setStreamDirectMock: vi.fn(),
}));

vi.mock('../api', () => ({
  api: apiMock,
  getStreamDirect: getStreamDirectMock,
  setStreamDirect: setStreamDirectMock,
}));

// Covered by PlayOnSettings.test.tsx.
vi.mock('../components/PlayOnSettings', () => ({ default: () => <div data-testid="play-on-settings" /> }));
// Covered by LoudnessSettings.test.tsx.
vi.mock('../components/LoudnessSettings', () => ({
  VolumeLevellingCard: () => <div data-testid="volume-levelling" />,
  ServerLevellingCard: () => <div data-testid="server-levelling" />,
}));

function okJson(data: unknown, contentType = 'application/json') {
  return Promise.resolve({
    ok: true,
    headers: { get: (key: string) => (key.toLowerCase() === 'content-type' ? contentType : null) },
    json: () => Promise.resolve(data),
  } as unknown as Response);
}

/** Opens Advanced (drilling the section list in, when it is not already) and one of its sections. */
function openAdvanced(section: string) {
  const settingsTabs = screen.queryByRole('tablist', { name: 'Settings sections' });
  if (settingsTabs) fireEvent.click(within(settingsTabs).getByRole('tab', { name: 'Advanced' }));
  fireEvent.click(within(screen.getByRole('tablist', { name: 'Advanced sections' })).getByRole('tab', { name: section }));
}

describe('SettingsPage component flows', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.stubGlobal('fetch', vi.fn());
    // Settings remembers where it was left for the session; every test starts fresh.
    window.sessionStorage.clear();

    getStreamDirectMock.mockReturnValue(false);
    // Subsonic panels are covered by ConnectedAppsPanel.test.tsx / SubsonicSettings.test.tsx.
    apiMock.subsonic.credentials.mockResolvedValue({ enabled: false, hasPassword: false, updatedAt: null, lastUsedAt: null, lastClient: null, serverUrls: [] });
    apiMock.radioMetadataStatus.mockResolvedValue({ mode: 'full', keylessEnabled: true, tracksChecked: 0, tracksTotal: 0, artistsTagged: 0, artistsTotal: 0 });
    apiMock.creditRules.mockResolvedValue({ separators: ['feat.'], titleFeat: true, exceptions: [], available: ['feat.', '&'] });
    apiMock.previewCreditRules.mockResolvedValue([]);
    apiMock.libraryCreditSwitches.mockResolvedValue({ exact: true, matched: false, discogs: false });
    apiMock.combinedArtistReview.mockResolvedValue([]);
    apiMock.systemStatus.mockResolvedValue({ setupRequired: false, ffmpegAvailable: true, dbFolder: 'D:\\BoogieData' });
    apiMock.systemSwitchDb.mockResolvedValue({ ok: true });
    apiMock.admin.logs.list.mockResolvedValue({ folder: 'C:\\ProgramData\\BoogieBox\\logs', sources: [] });
    apiMock.admin.logs.lines.mockResolvedValue({ lines: [], start: 0, end: 0, size: 0, more: false, truncated: false });
    apiMock.libraries.list.mockResolvedValue([{ id: '1', name: 'Main Library', path: 'D:\\Music', primary_path: 'D:\\Music', folder_count: 2, folders: [{ id: 'f1', library_id: '1', path: 'D:\\Music', position: 0 }, { id: 'f2', library_id: '1', path: 'D:\\More Music', position: 1 }], library_type: 'music', added_at: '2026-01-01', last_scan: null, track_count: 12 }]);
    apiMock.libraries.add.mockResolvedValue({ ok: true });
    apiMock.libraries.rename.mockResolvedValue({ id: '1', name: 'Renamed Library', path: 'D:\\Music', primary_path: 'D:\\Music', folder_count: 2, folders: [{ id: 'f1', library_id: '1', path: 'D:\\Music', position: 0 }, { id: 'f2', library_id: '1', path: 'D:\\More Music', position: 1 }], library_type: 'music', added_at: '2026-01-01', last_scan: null, track_count: 12 });
    apiMock.libraries.remove.mockResolvedValue({ ok: true });
    apiMock.libraries.addFolder.mockResolvedValue({ ok: true });
    apiMock.libraries.removeFolder.mockResolvedValue({ ok: true });
    apiMock.libraries.scan.mockResolvedValue({ jobId: 55 });
    apiMock.debugTestPath.mockResolvedValue({ exists: true, isDirectory: true, displayName: 'More' });
    apiMock.scanJobs.active.mockResolvedValue([]);
    apiMock.scanJobs.get.mockResolvedValue({
      id: '55',
      library_id: '1',
      status: 'done',
      files_found: 12,
      files_scanned: 12,
      errors: 0,
      started_at: '2026-03-14T10:10:00.000Z',
      finished_at: '2026-03-14T10:15:00.000Z',
    });
    apiMock.schedules.list.mockResolvedValue([
      {
        id: '1',
        library_id: '1',
        enabled: 1,
        frequency_hours: 24,
        last_run: null,
        next_run: null,
      },
    ]);
    apiMock.schedules.upsert.mockResolvedValue({ ok: true });
    apiMock.schedules.remove.mockResolvedValue({ ok: true });
    apiMock.admin.queues.mockResolvedValue({
      fetched_at: '2026-03-14T10:15:00.000Z',
      queues: {
        scan: [
          {
            id: '11',
            status: 'running',
            library_id: '1',
            library_name: 'Main Library',
            job_type: null,
            files_scanned: 42,
            files_found: 100,
            errors: 0,
            started_at: '2026-03-14T10:10:00.000Z',
            finished_at: null,
            current_step: null,
            playlist_name: null,
            track_title: null,
            error_message: null,
          },
        ],
        postScan: [
          {
            id: '21',
            status: 'pending',
            library_id: '1',
            library_name: 'Main Library',
            job_type: 'sync_artist_styles',
            files_scanned: null,
            files_found: null,
            errors: null,
            started_at: null,
            finished_at: null,
            current_step: null,
            playlist_name: null,
            track_title: null,
            error_message: null,
          },
        ],
        mix: [],
        deepAnalysis: [],
      },
    });
    apiMock.admin.cancelScanJob.mockResolvedValue({ ok: true, id: '11', status: 'cancelled' });
    apiMock.admin.cancelPostScanJob.mockResolvedValue({ ok: true, id: '21', status: 'cancelled' });
    apiMock.admin.failPostScanJob.mockResolvedValue({ ok: true, id: '21', status: 'failed' });
    apiMock.admin.retryPostScanJob.mockResolvedValue({ ok: true, id: '21', status: 'pending' });
    apiMock.admin.enqueuePostScanJob.mockResolvedValue({ ok: true, id: '31', status: 'pending', job_type: 'warm_track_lyrics', library_id: '1' });
    apiMock.admin.providerUsage.mockResolvedValue({
      fetched_at: '2026-03-14T10:15:00.000Z',
      providers: [
        {
          provider: 'lastfm',
          total_count: 130,
          last_used_at: '2026-03-14T10:14:00.000Z',
          usage_breakdown: {
            cache_write: 100,
            cache_hit_served: 30,
          },
        },
        {
          provider: 'spotify',
          total_count: 34,
          last_used_at: '2026-03-14T09:00:00.000Z',
          usage_breakdown: {
            cache_write: 34,
          },
        },
      ],
      rows: [
        {
          provider: 'lastfm',
          entity_type: 'artist_info',
          usage_type: 'cache_write',
          count: 100,
          last_used_at: '2026-03-14T10:14:00.000Z',
        },
        {
          provider: 'spotify',
          entity_type: 'artist_artwork',
          usage_type: 'cache_write',
          count: 34,
          last_used_at: '2026-03-14T09:00:00.000Z',
        },
      ],
    });
    apiMock.settings.get.mockResolvedValue({
      discogsToken: 'old-token',
      spotifyClientId: 'client-id',
      spotifyClientSecret: 'client-secret',
      dlnaEnabled: 'true',
      dlnaFriendlyName: 'BoogieBox',
      dlnaPort: '8200',
      dlnaMediaMode: 'audio',
      dlnaForceVideoTranscode: 'false',
      transcodeQuality: 'low',
      waveformGenerateOnMissing: 'true',
      waveformBackgroundEnabled: 'false',
      waveformBackgroundFrequencyHours: '24',
      waveformBackgroundBatchSize: '100',
      scanDebugLoggingEnabled: 'false',
      boogiemixOutputFolder: 'D:\\Mixes',
    });
    apiMock.settings.update.mockResolvedValue({ ok: true });
    apiMock.waveforms.status.mockResolvedValue({
      enabled: false,
      generateOnMissing: true,
      frequencyHours: 24,
      batchSize: 100,
      lastRun: null,
      nextRun: null,
      inProgress: false,
      totalTracks: 10,
      mappedTracks: 6,
      missingTracks: 4,
      activeRun: null,
    });
    apiMock.waveforms.runMap.mockResolvedValue({
      started: true,
      inProgress: false,
      reason: 'manual',
      startedAt: '2026-02-28T00:00:00.000Z',
      finishedAt: '2026-02-28T00:00:01.000Z',
      batchSize: 100,
      totalMissing: 4,
      processed: 4,
      generated: 2,
      skipped: 2,
      errors: 0,
    });
    apiMock.integrations.spotifyTest.mockResolvedValue({ ok: true });
    apiMock.dlna.status.mockResolvedValue({ running: true, port: 8200, friendlyName: 'BoogieBox' });
    apiMock.boogiemix.deepAnalysisStatus.mockResolvedValue({
      enabled: false,
      runtime: {
        pythonAvailable: true,
        ffmpegAvailable: true,
        demucsCallable: false,
        torchAvailable: false,
        gpuAvailable: false,
        enabled: false,
        details: [],
        missingCapabilities: ['torch'],
        summary: 'Missing: torch.',
        python: { available: true, version: 'Python 3.12', detail: 'app-local Python runtime' },
        ffmpeg: { available: true, version: null, detail: null },
        demucs: { available: false, version: null, detail: null },
        torch: { available: false, version: null, detail: null },
        gpu: { available: false, version: null, detail: 'No CUDA GPU reported' },
      },
      queue: { pending: 2, running: 1, failed: 3, skipped: 4, done: 5 },
      cache: {
        analyzedTracks: 12,
        estimatedBytes: 2048,
        oldestCreatedAt: '2026-02-01T00:00:00.000Z',
        newestCreatedAt: '2026-02-02T00:00:00.000Z',
      },
      controls: {
        backgroundMode: 'off',
        pauseBackground: false,
      },
    });
    apiMock.boogiemix.queueLibraryDeepAnalysis.mockResolvedValue({ queued: 12 });
    apiMock.boogiemix.pauseDeepAnalysisBackground.mockResolvedValue({ ok: true });
    apiMock.boogiemix.resumeDeepAnalysisBackground.mockResolvedValue({ ok: true });
    apiMock.boogiemix.clearDeepAnalysisCache.mockResolvedValue({ ok: true, deletedCacheRows: 12, deletedJobRows: 5 });
  });

  it('pins the command bar (watermark, search, account) above a grouped section list', () => {
    const { container } = render(
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: false, canEditMetadata: false }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    const bar = container.querySelector('[data-command-bar="settings"]') as HTMLElement;
    const header = bar.parentElement as HTMLElement;
    expect(header).toHaveStyle({ position: 'sticky', top: '0px' });
    expect(within(bar).getByTestId('command-bar-watermark')).toHaveTextContent('Settings');
    expect(within(bar).getByRole('button', { name: 'Log out' })).toBeInTheDocument();
    expect(within(bar).getByRole('combobox', { name: 'Search settings' })).toBeInTheDocument();
    expect(within(bar).queryByRole('tab')).not.toBeInTheDocument();

    const tablist = screen.getByRole('tablist', { name: 'Settings sections' });
    expect(tablist).toHaveAttribute('aria-orientation', 'vertical');
    expect(header.contains(tablist)).toBe(false);
    // A standard user gets only the Personal group; Server and System are for admins and library managers.
    expect(within(tablist).getByText('Personal')).toBeInTheDocument();
    expect(within(tablist).queryByText('Server')).not.toBeInTheDocument();
    expect(within(tablist).queryByText('System')).not.toBeInTheDocument();
    const tabs = within(tablist).getAllByRole('tab');
    expect(tabs).toHaveLength(5);
    for (const tab of tabs) expect(tab.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    expect(screen.queryByText('Personalize BoogieBox and manage this server.')).not.toBeInTheDocument();
  });

  it('splits personal settings into Appearance, Playback and Connected apps', async () => {
    render(
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: false, canEditMetadata: false }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    expect(screen.getByRole('tab', { name: 'Appearance' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('region', { name: 'Theme mode' })).toBeInTheDocument();
    expect(screen.queryByText('Vinyl Mode')).not.toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Scrobbling' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: 'Playback' }));
    expect(await screen.findByText('Vinyl Mode')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Theme mode' })).not.toBeInTheDocument();

    // Subsonic is off in this fixture, so Connected apps shows just the scrobbling accounts.
    fireEvent.click(screen.getByRole('tab', { name: 'Connected apps' }));
    expect(await screen.findByRole('region', { name: 'Scrobbling' })).toBeInTheDocument();
    expect(screen.queryByText('Vinyl Mode')).not.toBeInTheDocument();
  });

  it('opens a section from the settings search', async () => {
    const scrollIntoView = vi.fn();
    Element.prototype.scrollIntoView = scrollIntoView;
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    const search = screen.getByRole('combobox', { name: 'Search settings' });
    fireEvent.change(search, { target: { value: 'crossfade' } });
    const option = within(screen.getByRole('listbox', { name: 'Matching settings' })).getByRole('option', { name: /Track transitions/ });
    fireEvent.mouseDown(option);

    // An Advanced result drills the list into Advanced and opens that one section.
    const advancedTabs = screen.getByRole('tablist', { name: 'Advanced sections' });
    expect(within(advancedTabs).getByRole('tab', { name: 'Transitions' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('heading', { name: 'Transitions' })).toBeInTheDocument();
    expect(screen.queryByText('Vinyl Mode')).not.toBeInTheDocument();
    expect(search).toHaveValue('');
    await waitFor(() => expect(scrollIntoView).toHaveBeenCalled());

    fireEvent.change(search, { target: { value: 'vinyl' } });
    fireEvent.keyDown(search, { key: 'Enter' });
    expect(screen.getByRole('tab', { name: 'Playback' })).toHaveAttribute('aria-selected', 'true');
  });

  it('opens the requested tab and scrolls to the requested section', async () => {
    const scrollIntoView = vi.fn();
    Element.prototype.scrollIntoView = scrollIntoView;
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
        sectionRequest={{ tab: 'advanced', anchor: 'advanced-play-on', token: 1 }}
      />
    );
    expect(within(screen.getByRole('tablist', { name: 'Advanced sections' })).getByRole('tab', { name: 'Play On' }))
      .toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('play-on-settings')).toBeInTheDocument();
    expect(screen.queryByTestId('server-levelling')).not.toBeInTheDocument();
    await waitFor(() => expect(scrollIntoView).toHaveBeenCalled());
  });

  it('drills the section list into Advanced and back, showing one Advanced section at a time', () => {
    const onExitSettings = vi.fn();
    const slot = document.createElement('div');
    document.body.appendChild(slot);
    const { container } = render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
        sidebarSlot={slot}
        onExitSettings={onExitSettings}
      />
    );

    // The list goes into the app's left bar, so the page has no column of its own.
    const settingsTabs = within(slot).getByRole('tablist', { name: 'Settings sections' });
    expect(container.querySelector('nav[aria-label="Settings"]')).toBeNull();

    fireEvent.click(within(settingsTabs).getByRole('tab', { name: 'Advanced' }));
    expect(within(slot).queryByRole('tablist', { name: 'Settings sections' })).not.toBeInTheDocument();
    const advancedTabs = within(slot).getByRole('tablist', { name: 'Advanced sections' });
    const sectionNames = [
      'Playback', 'Server levelling', 'Transitions',
      'BoogieMix', 'Waveforms', 'BPM analysis', 'Artist Radio',
      'DLNA server', 'Play On', 'Subsonic apps',
      'Diagnostics', 'Database', 'Backup',
    ];
    // Rows are named by their label alone; a status hint is their description.
    const rows = within(advancedTabs).getAllByRole('tab');
    expect(rows).toHaveLength(sectionNames.length);
    sectionNames.forEach((name, i) => expect(rows[i]).toBe(within(advancedTabs).getByRole('tab', { name })));
    expect(within(slot).getByRole('button', { name: 'Back to Settings' })).toHaveFocus();
    expect(screen.getByRole('heading', { name: 'Playback' }).closest('[id]')).toHaveAttribute('id', 'advanced-playback');
    expect(screen.getByRole('switch', { name: 'Server-side transcoding' })).toBeInTheDocument();
    expect(screen.queryByTestId('server-levelling')).not.toBeInTheDocument();

    fireEvent.click(within(advancedTabs).getByRole('tab', { name: 'Server levelling' }));
    expect(screen.getByTestId('server-levelling')).toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: 'Server-side transcoding' })).not.toBeInTheDocument();

    // Back to Settings keeps the open section, with Advanced marked as the current one.
    fireEvent.click(within(slot).getByRole('button', { name: 'Back to Settings' }));
    expect(within(slot).getByRole('tab', { name: 'Advanced' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('server-levelling')).toBeInTheDocument();
    expect(within(slot).getByRole('button', { name: 'Home' })).toHaveFocus();

    fireEvent.click(within(slot).getByRole('button', { name: 'Home' }));
    expect(onExitSettings).toHaveBeenCalledTimes(1);
    slot.remove();
  });

  it('shows each Advanced section\'s live status next to it in the list', async () => {
    const slot = document.createElement('div');
    document.body.appendChild(slot);
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
        sidebarSlot={slot}
        sectionRequest={{ tab: 'advanced', anchor: 'advanced-playback', token: 1 }}
      />
    );
    const row = (name: string) => within(slot).getByRole('tab', { name });
    await waitFor(() => expect(row('DLNA server')).toHaveAccessibleDescription(/Running|Stopped/));
    expect(row('Playback')).toHaveAccessibleDescription(/^MP3 (192|320)$/);
    expect(row('Server levelling')).not.toHaveAttribute('aria-describedby');
    slot.remove();
  });

  it('reopens where Settings was left, without replaying a request it already followed', () => {
    const admin = { id: '1', username: 'admin', role: 'admin' as const, canManageLibraries: true, canEditMetadata: true };
    const request = { tab: 'advanced' as const, anchor: 'advanced-play-on', token: 7 };
    const first = render(
      <SettingsPage currentUser={admin} onLogout={() => {}} settings={DEFAULT_SETTINGS} onSettingsChange={() => {}} sectionRequest={request} />
    );
    expect(screen.getByTestId('play-on-settings')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Transitions' }));
    first.unmount();

    // The app still hands over its last request (token 7); Settings opens at Transitions instead.
    const second = render(
      <SettingsPage currentUser={admin} onLogout={() => {}} settings={DEFAULT_SETTINGS} onSettingsChange={() => {}} sectionRequest={request} />
    );
    expect(screen.getByRole('tab', { name: 'Transitions' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByTestId('play-on-settings')).not.toBeInTheDocument();
    second.unmount();

    // A new request wins over the remembered place.
    render(
      <SettingsPage currentUser={admin} onLogout={() => {}} settings={DEFAULT_SETTINGS} onSettingsChange={() => {}} sectionRequest={{ ...request, token: 8 }} />
    );
    expect(screen.getByTestId('play-on-settings')).toBeInTheDocument();
  });

  it('opens at Appearance when the remembered section is not one this user can see', () => {
    window.sessionStorage.setItem('boogiebox.settings.last.v1', JSON.stringify({ tab: 'advanced', advancedSection: 'backup', requestToken: null }));
    render(
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: false, canEditMetadata: false }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );
    expect(screen.getByRole('tab', { name: 'Appearance' })).toHaveAttribute('aria-selected', 'true');
  });

  it('polls deep-analysis status only while the BoogieMix section is open', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      render(
        <SettingsPage
          currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
          onLogout={() => {}}
          settings={DEFAULT_SETTINGS}
          onSettingsChange={() => {}}
        />
      );
      openAdvanced('Playback');
      await waitFor(() => expect(apiMock.boogiemix.deepAnalysisStatus).toHaveBeenCalledTimes(1));
      await act(async () => { await vi.advanceTimersByTimeAsync(25_000); });
      expect(apiMock.boogiemix.deepAnalysisStatus).toHaveBeenCalledTimes(1);

      openAdvanced('BoogieMix');
      await act(async () => { await vi.advanceTimersByTimeAsync(25_000); });
      expect(apiMock.boogiemix.deepAnalysisStatus.mock.calls.length).toBeGreaterThan(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('builds the Advanced status hints from what the page has loaded', () => {
    const base = {
      streamDirect: false, transcodeQuality: 'high' as const, cfMode: 'crossfade', cfDuration: 10,
      boogiemixDeepStatus: null, waveformStatus: null, bpmStatus: null, dlnaStatus: null, debugLogging: false,
    };
    expect(advancedSectionHints(base)).toEqual({
      playback: { text: 'MP3 320' },
      transitions: { text: 'Crossfade 10s' },
      diagnostics: { text: 'Off' },
    });
    const loaded = advancedSectionHints({
      ...base,
      streamDirect: true,
      cfMode: 'zerogap',
      debugLogging: true,
      boogiemixDeepStatus: { runtime: { enabled: false } } as never,
      waveformStatus: { mappedTracks: 4269, totalTracks: 4270 } as never,
      bpmStatus: { analyzedTracks: 0, totalTracks: 0 } as never,
      dlnaStatus: { running: true },
    });
    expect(loaded).toEqual({
      playback: { text: 'Direct' },
      transitions: { text: 'Zero-gap' },
      diagnostics: { text: 'On' },
      boogiemix: { text: 'Setup needed', attention: true },
      // Rounded down: one track short is not 100%.
      waveforms: { text: '99%' },
      dlna: { text: 'Running' },
    });
  });

  it('shows a running BPM analysis and holds back a second one', async () => {
    apiMock.bpm.status.mockResolvedValue({
      enabled: true, backgroundEnabled: true, frequencyHours: 2, lastRun: '2026-12-27 14:25:48', nextRun: '2026-12-27 16:25:48',
      spotifyFallbackEnabled: false, totalTracks: 100, analyzedTracks: 40, missingTracks: 60,
      inProgress: true, activeRun: { processed: 30, analyzed: 29, skipped: 1, errors: 0 },
    });
    render(
        <SettingsPage
          currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
          onLogout={() => {}}
          settings={DEFAULT_SETTINGS}
          onSettingsChange={() => {}}
        />
      );
    openAdvanced('BPM analysis');
    expect(await screen.findByText('Next run: Running now')).toBeInTheDocument();
    expect(screen.getByText('In progress: 30 processed, 29 analyzed')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Run BPM Analysis' })).toBeDisabled();
  });

  it('shows icon-only rows, named for screen readers, in the collapsed left bar', () => {
    const slot = document.createElement('div');
    document.body.appendChild(slot);
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
        sidebarSlot={slot}
        sidebarCollapsed
        onExitSettings={() => {}}
      />
    );

    expect(within(slot).queryByText('Personal')).not.toBeInTheDocument();
    const advanced = within(slot).getByRole('tab', { name: 'Advanced' });
    expect(advanced).toHaveTextContent('');
    expect(advanced).toHaveAttribute('title', 'Advanced');
    fireEvent.click(advanced);
    expect(within(slot).getByRole('tab', { name: 'Play On' })).toHaveAttribute('title', 'Play On');
    slot.remove();
  });

  it('shows no section list while the left bar is not ready yet', () => {
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
        sidebarSlot={null}
      />
    );
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Theme mode' })).toBeInTheDocument();
  });

  it('shows the About tab with the Ko-fi support link', () => {
    const { rerender } = render(
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: false, canEditMetadata: false }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    const tabNames = () => within(screen.getByRole('tablist', { name: 'Settings sections' }))
      .getAllByRole('tab').map((button) => button.textContent);
    expect(tabNames()).toEqual([
      'Appearance',
      'Playback',
      'Connected apps',
      'Listening history',
      'About',
    ]);

    rerender(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    expect(tabNames()).toEqual([
      'Appearance',
      'Playback',
      'Connected apps',
      'Libraries',
      'Scanning',
      'Integrations',
      'Users',
      'Advanced',
      'Logs',
      'About',
    ]);
    expect(screen.getByRole('tab', { name: 'Appearance' })).toHaveAttribute('aria-selected', 'true');

    fireEvent.click(screen.getByRole('tab', { name: 'Logs' }));
    expect(screen.getByRole('region', { name: 'Logs' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: 'About' }));

    expect(screen.getByText(/self-hosted music library/i)).toBeInTheDocument();
    const link = screen.getByRole('link', { name: 'Support BoogieBox on Ko-fi' });
    expect(link).toHaveAttribute('href', 'https://ko-fi.com/yronnen');
    expect(link).toHaveAttribute('target', '_blank');
  });

  it('grants a standard user Libraries and Scanning tabs when given the libraries-management permission, but not admin-only tabs', () => {
    render(
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: true, canEditMetadata: false }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    const tablist = screen.getByRole('tablist', { name: 'Settings sections' });
    expect(within(tablist).getAllByRole('tab').map((button) => button.textContent)).toEqual([
      'Appearance',
      'Playback',
      'Connected apps',
      'Listening history',
      'About',
      'Libraries',
      'Scanning',
    ]);
  });

  it('manages libraries from the dedicated settings tab', async () => {
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    fireEvent.click(screen.getByRole('tab', { name: /Libraries/i }));
    await waitFor(() => expect(apiMock.libraries.list).toHaveBeenCalled());
    // Listed by the library manager and again by Artist credits' per-library sources. Waits for the render: the
    // list call alone can come before it on a loaded machine (seen in a build run).
    expect((await screen.findAllByText('Main Library')).length).toBeGreaterThan(0);

    fireEvent.change(screen.getByPlaceholderText(/Folder path/i), { target: { value: 'D:\\More' } });
    expect(screen.queryByRole('option', { name: 'Movies' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Test path' }));
    await waitFor(() => expect(apiMock.debugTestPath).toHaveBeenCalledWith('D:\\More'));
    expect(await screen.findByText(/Path OK/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Queue folder/i }));
    fireEvent.change(screen.getByPlaceholderText(/Name \(optional\)/i), { target: { value: 'More' } });
    fireEvent.click(screen.getByRole('button', { name: /^Add library$/i }));
    await waitFor(() => expect(apiMock.libraries.add).toHaveBeenCalledWith(['D:\\More'], 'More'));

    fireEvent.click(screen.getByRole('button', { name: /^Rename library$/i }));
    fireEvent.change(screen.getByLabelText(/Library name for D:\\Music/i), { target: { value: 'Renamed Library' } });
    fireEvent.click(screen.getByRole('button', { name: /^Save library name$/i }));
    await waitFor(() => expect(apiMock.libraries.rename).toHaveBeenCalledWith('1', 'Renamed Library'));

    expect(screen.getByText(/Primary: D:\\Music/i)).toBeInTheDocument();
    expect(screen.getByText(/D:\\More Music/i)).toBeInTheDocument();
    fireEvent.change(screen.getByPlaceholderText(/Add another folder/i), { target: { value: 'D:\\Third' } });
    fireEvent.click(screen.getByRole('button', { name: /^Add folder$/i }));
    await waitFor(() => expect(apiMock.libraries.addFolder).toHaveBeenCalledWith('1', 'D:\\Third'));

    fireEvent.click(screen.getAllByTitle('Remove folder')[0]);
    fireEvent.click(screen.getByRole('button', { name: 'Remove Folder' }));
    await waitFor(() => expect(apiMock.libraries.removeFolder).toHaveBeenCalledWith('1', 'f1'));

    fireEvent.click(screen.getByRole('button', { name: /^Scan library$/i }));
    await waitFor(() => expect(apiMock.libraries.scan).toHaveBeenCalledWith('1'));

    fireEvent.click(screen.getByTitle('Remove library'));
    fireEvent.click(screen.getByRole('button', { name: 'Remove Library' }));
    await waitFor(() => expect(apiMock.libraries.remove).toHaveBeenCalledWith('1'));
  }, 15000);

  it('shows the unique-name error when renaming a library to an existing name', async () => {
    apiMock.libraries.rename.mockRejectedValueOnce(new Error('Library name already exists. Please choose a unique name.'));
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    fireEvent.click(screen.getByRole('tab', { name: /Libraries/i }));
    await waitFor(() => expect(apiMock.libraries.list).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: /^Rename library$/i }));
    fireEvent.change(screen.getByLabelText(/Library name for D:\\Music/i), { target: { value: 'Main Library' } });
    fireEvent.click(screen.getByRole('button', { name: /^Save library name$/i }));

    expect(await screen.findByText(/Library name already exists\. Please choose a unique name\./i)).toBeInTheDocument();
  });

  it('loads schedules and saves updated frequency', async () => {
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    fireEvent.click(screen.getByRole('tab', { name: /Scanning/i }));
    await waitFor(() => expect(apiMock.libraries.list).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(apiMock.admin.queues).toHaveBeenCalledTimes(1));
    expect(screen.getByText('Queue & Maintenance')).toBeInTheDocument();
    expect(screen.getByText('Live queue')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Show raw queue snapshot' }));
    const queueSnapshot = screen.getByLabelText('Queue Snapshot') as HTMLTextAreaElement;
    expect(queueSnapshot.value).toContain('scan #11');
    expect(queueSnapshot.value).toContain('post-scan #21');

    const combo = screen.getByDisplayValue('Daily') as HTMLSelectElement;
    fireEvent.change(combo, { target: { value: '12' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(apiMock.schedules.upsert).toHaveBeenCalledWith('1', true, 12));
    fireEvent.click(screen.getByRole('button', { name: 'Refresh queue snapshot' }));
    await waitFor(() => expect(apiMock.admin.queues).toHaveBeenCalledTimes(2));

    fireEvent.click(screen.getByRole('button', { name: 'Stop scan' }));
    await waitFor(() => expect(apiMock.admin.cancelScanJob).toHaveBeenCalledWith('11'));

    fireEvent.click(screen.getByRole('button', { name: 'Cancel task' }));
    await waitFor(() => expect(apiMock.admin.cancelPostScanJob).toHaveBeenCalledWith('21'));

    fireEvent.click(screen.getByRole('button', { name: 'Warm lyrics' }));
    await waitFor(() => expect(apiMock.admin.enqueuePostScanJob).toHaveBeenCalledWith('1', 'warm_track_lyrics'));
  }, 15000);

  it('validates and saves DLNA settings and toggles browser-local transcoding preference', async () => {
    const onStreamDirectChange = vi.fn();
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
        onStreamDirectChange={onStreamDirectChange}
      />
    );

    openAdvanced('BoogieMix');
    await waitFor(() => expect(apiMock.dlna.status).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(apiMock.settings.get).toHaveBeenCalled());
    await waitFor(() => expect(apiMock.waveforms.status).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(apiMock.boogiemix.deepAnalysisStatus).toHaveBeenCalledTimes(1));
    expect(screen.getByText('BoogieMix deep analysis')).toBeInTheDocument();
    expect(screen.getByText('Missing: torch.')).toBeInTheDocument();
    expect(screen.getByText(/Queue: 2 pending \/ 1 running \/ 3 failed \/ 4 skipped \/ 5 done/i)).toBeInTheDocument();
    expect(screen.getByText(/Cache:/i)).toHaveTextContent('12 tracks analyzed, about 2.0 KB stored in SQLite');
    expect(screen.getByDisplayValue('Off')).toBeInTheDocument();

    fireEvent.change(screen.getByDisplayValue('Off'), { target: { value: 'all_music' } });
    expect(screen.getByText(/Full-library deep analysis can take many hours/i)).toBeInTheDocument();
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({
      boogiemixDeepAnalysisBackgroundMode: 'all_music',
    }));

    fireEvent.change(screen.getByLabelText('BoogieMix deep-analysis library'), { target: { value: '1' } });
    fireEvent.click(screen.getByRole('button', { name: 'Analyze Library' }));
    await waitFor(() => expect(apiMock.boogiemix.queueLibraryDeepAnalysis).toHaveBeenCalledWith('1'));
    expect(await screen.findByText('Queued 12 tracks')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Pause Background' }));
    await waitFor(() => expect(apiMock.boogiemix.pauseDeepAnalysisBackground).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole('button', { name: 'Clear Cache' }));
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Clear Cache' }));
    await waitFor(() => expect(apiMock.boogiemix.clearDeepAnalysisCache).toHaveBeenCalledTimes(1));

    openAdvanced('Playback');
    const streamToggle = screen.getByRole('switch', { name: 'Server-side transcoding' });
    fireEvent.click(streamToggle);
    expect(setStreamDirectMock).toHaveBeenCalledWith(true);
    expect(onStreamDirectChange).toHaveBeenCalledWith(true);

    openAdvanced('Waveforms');
    const batchSelect = screen.getByDisplayValue('100 tracks') as HTMLSelectElement;
    fireEvent.change(batchSelect, { target: { value: '250' } });
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({
      waveformBackgroundBatchSize: '250',
    }));

    openAdvanced('Diagnostics');
    fireEvent.click(screen.getByRole('switch', { name: 'Scan debug logging' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({
      scanDebugLoggingEnabled: 'true',
    }));
    expect(await screen.findByText('Debug logging enabled')).toBeInTheDocument();

    openAdvanced('BoogieMix');
    const mixFolderInput = screen.getByDisplayValue('D:\\Mixes') as HTMLInputElement;
    fireEvent.change(mixFolderInput, { target: { value: 'D:\\DJ\\Sets' } });
    fireEvent.click(screen.getByRole('button', { name: /Save Folder/i }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({
      boogiemixOutputFolder: 'D:\\DJ\\Sets',
    }));

    openAdvanced('Waveforms');
    fireEvent.click(screen.getByRole('button', { name: /Run Mapping Now/i }));
    await waitFor(() => expect(apiMock.waveforms.runMap).toHaveBeenCalledTimes(1));

    openAdvanced('Playback');
    fireEvent.change(screen.getByDisplayValue('Low (192 kbps CBR)'), { target: { value: 'high' } });
    fireEvent.click(screen.getByRole('button', { name: /Save Quality/i }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({ transcodeQuality: 'high' }));

    openAdvanced('DLNA server');
    const portInput = screen.getByDisplayValue('8200') as HTMLInputElement;
    fireEvent.change(portInput, { target: { value: '80' } });
    fireEvent.click(screen.getByRole('button', { name: /Save DLNA Settings/i }));
    expect(await screen.findByText(/Port must be an integer between 1024 and 65535/i)).toBeInTheDocument();

    expect(screen.queryByLabelText('DLNA library types')).not.toBeInTheDocument();
    expect(screen.queryByTitle(/Forced DLNA video transcoding disabled/i)).not.toBeInTheDocument();
    fireEvent.change(portInput, { target: { value: '8300' } });
    fireEvent.click(screen.getByRole('button', { name: /Save DLNA Settings/i }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({
      dlnaEnabled: 'true',
      dlnaFriendlyName: 'BoogieBox',
      dlnaPort: '8300',
    }));
  });

  it('renders enabled background-service variants and resumes paused deep analysis', async () => {
    apiMock.settings.get.mockResolvedValue({
      dlnaEnabled: 'false',
      dlnaFriendlyName: '',
      dlnaPort: '65535',
      waveformGenerateOnMissing: 'false',
      waveformBackgroundEnabled: 'true',
      waveformBackgroundFrequencyHours: '1',
      waveformBackgroundBatchSize: '250',
      scanDebugLoggingEnabled: 'true',
      boogiemixOutputFolder: '',
      boogiemixDeepAnalysisBackgroundMode: 'all_music',
    });
    apiMock.dlna.status.mockResolvedValue({ running: false, port: 65535, friendlyName: null });
    apiMock.waveforms.status.mockResolvedValue({
      enabled: true,
      generateOnMissing: false,
      frequencyHours: 1,
      batchSize: 250,
      lastRun: '2026-03-14T10:00:00.000Z',
      nextRun: '2026-03-14T11:00:00.000Z',
      inProgress: true,
      totalTracks: 0,
      mappedTracks: 0,
      missingTracks: 0,
      activeRun: { processed: 5, totalMissing: 10, generated: 3, skipped: 1, errors: 1 },
    });
    apiMock.waveforms.runMap.mockResolvedValue({
      started: false,
      inProgress: true,
      reason: 'already_running',
      startedAt: null,
      finishedAt: null,
      batchSize: 250,
      totalMissing: 0,
      processed: 0,
      generated: 0,
      skipped: 0,
      errors: 0,
    });
    apiMock.boogiemix.deepAnalysisStatus.mockResolvedValue({
      enabled: true,
      runtime: {
        pythonAvailable: true,
        ffmpegAvailable: true,
        demucsCallable: true,
        torchAvailable: true,
        gpuAvailable: true,
        enabled: true,
        details: ['ready'],
        missingCapabilities: [],
        summary: 'Ready',
        python: { available: true, version: null, detail: null },
        ffmpeg: { available: true, version: '7', detail: 'bundled' },
        demucs: { available: true, version: '4', detail: null },
        torch: { available: true, version: '2', detail: null },
        gpu: { available: true, version: 'CUDA', detail: null },
      },
      queue: { pending: 0, running: 0, failed: 0, skipped: 0, done: 0 },
      cache: { analyzedTracks: 0, estimatedBytes: 0, oldestCreatedAt: null, newestCreatedAt: null },
      controls: { backgroundMode: 'all_music', pauseBackground: true },
    });

    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    openAdvanced('BoogieMix');
    // "Ready" shows twice: as the BoogieMix row's status in the list and in the section itself.
    await waitFor(() => expect(screen.getByRole('tab', { name: 'BoogieMix' })).toHaveAccessibleDescription('Ready'));
    expect(screen.getAllByText('Ready')).toHaveLength(2);
    expect(screen.getByText(/Cache:/i)).toHaveTextContent('0 tracks analyzed, about 0 B stored in SQLite');
    fireEvent.click(screen.getByRole('button', { name: 'Resume Background' }));
    await waitFor(() => expect(apiMock.boogiemix.resumeDeepAnalysisBackground).toHaveBeenCalled());
    openAdvanced('Waveforms');
    expect(screen.getByText(/In progress: 5\/10 processed/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Run Mapping Now/i }));
    await waitFor(() => expect(apiMock.waveforms.runMap).toHaveBeenCalled());
    openAdvanced('DLNA server');
    expect(screen.getByDisplayValue('65535')).toBeInTheDocument();
  });

  it('executes integrations test/save actions for Discogs and Spotify, with no Last.fm', async () => {
    const fetchMock = vi.mocked(fetch);
    fetchMock.mockImplementation((input) => {
      const url = String(input);
      if (url.includes('api.discogs.com')) return okJson({});
      return okJson({});
    });

    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );

    fireEvent.click(screen.getByRole('tab', { name: /Integrations/i }));
    await waitFor(() => expect(apiMock.settings.get).toHaveBeenCalled());
    await waitFor(() => expect(apiMock.admin.providerUsage).toHaveBeenCalledTimes(1));

    const discogsInput = screen.getByPlaceholderText(/Discogs personal access token/i);
    fireEvent.change(discogsInput, { target: { value: 'new-discogs-token' } });
    fireEvent.click(screen.getByRole('button', { name: 'Test Discogs connection' }));
    expect(await screen.findByText('Connected')).toBeInTheDocument();
    await waitFor(() => expect(fetchMock).toHaveBeenCalledWith(
      expect.stringContaining('api.discogs.com/database/search'),
      expect.objectContaining({
        headers: expect.objectContaining({ 'User-Agent': 'BoogieBox/1.0' }),
      })
    ));
    fireEvent.click(screen.getAllByRole('button', { name: 'Setup instructions' })[0]);
    expect(screen.getByText(/Covers come from the album's folder \(folder, cover or front image\)/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Save Discogs credentials' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({ discogsToken: 'new-discogs-token' }));

    expect(screen.queryByPlaceholderText(/Last\.fm API key/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/Each user connects their own Last\.fm account/)).not.toBeInTheDocument();

    fireEvent.change(screen.getByPlaceholderText(/Spotify Client ID/i), { target: { value: 'id-2' } });
    fireEvent.change(screen.getByPlaceholderText(/Spotify Client Secret/i), { target: { value: 'secret-2' } });
    fireEvent.click(screen.getByRole('button', { name: 'Test Spotify connection' }));
    await waitFor(() => expect(apiMock.integrations.spotifyTest).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole('button', { name: 'Save Spotify credentials' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({
      spotifyClientId: 'id-2',
      spotifyClientSecret: 'secret-2',
    }));

    expect(screen.queryByPlaceholderText(/TMDb API key/i)).not.toBeInTheDocument();

    // Metadata comes first, then Listening history; both optional key cards say the key is free.
    const metadata = screen.getByRole('heading', { name: /Metadata/ });
    const listening = screen.getByRole('heading', { name: /Listening history/ });
    expect(metadata.compareDocumentPosition(listening) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getAllByText('Free key')).toHaveLength(2);
    expect(screen.getByText('Free account')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Get a free token/ })).toHaveAttribute('href', 'https://www.discogs.com/settings/developers');
    expect(screen.queryByText(/Artist Images/)).not.toBeInTheDocument();

    // Provider usage stays folded until opened.
    const usageToggle = screen.getByRole('button', { name: /Provider usage/ });
    expect(usageToggle).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText(/cache write: 100/i)).not.toBeInTheDocument();
    fireEvent.click(usageToggle);
    expect(usageToggle).toHaveAttribute('aria-expanded', 'true');
    // Usage recorded before the removal still shows under its name.
    expect(screen.getAllByText('Last.fm').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Spotify').length).toBeGreaterThan(0);
    expect(screen.getByText(/cache write: 100/i)).toBeInTheDocument();
    expect(screen.getByText(/cache hit served: 30/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Show usage rows' }));
    expect(screen.getByText('artist_info')).toBeInTheDocument();
    expect(screen.getByText('artist_artwork')).toBeInTheDocument();
  });

  it('reports integration test and save failures with an empty provider-usage snapshot', async () => {
    apiMock.admin.providerUsage.mockResolvedValue({ fetched_at: null, providers: [], rows: [] });
    apiMock.integrations.spotifyTest.mockRejectedValue(new Error('spotify offline'));
    apiMock.settings.update.mockRejectedValue(new Error('save denied'));
    vi.mocked(fetch).mockImplementation(async (input) => ({
      ok: false,
      status: 401,
      headers: { get: () => 'application/json' },
      json: async () => ({ message: 'bad token' }),
    } as unknown as Response));

    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole('tab', { name: /Integrations/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Provider usage/ }));
    expect(await screen.findByText(/No provider usage has been recorded/i)).toBeInTheDocument();

    fireEvent.change(screen.getByPlaceholderText(/Discogs personal access token/i), { target: { value: 'bad' } });
    fireEvent.change(screen.getByPlaceholderText(/Spotify Client ID/i), { target: { value: 'id' } });
    fireEvent.change(screen.getByPlaceholderText(/Spotify Client Secret/i), { target: { value: 'secret' } });
    for (const button of screen.getAllByRole('button', { name: /^Test .* connection$/ })) fireEvent.click(button);
    expect(await screen.findByText(/Discogs returned 401: bad token/i)).toBeInTheDocument();
    expect(await screen.findByText(/spotify offline/i)).toBeInTheDocument();
    for (const button of screen.getAllByRole('button', { name: /^Save .* credentials$/ })) fireEvent.click(button);
    expect(await screen.findAllByText(/save denied/i)).not.toHaveLength(0);
  });

  it('offers Vintage mode with a style picker and disables adaptive accent there', () => {
    const onHybridThemeModeChange = vi.fn();
    const onVintageStyleChange = vi.fn();
    const onAdaptiveAccentEnabledChange = vi.fn();
    const props = {
      currentUser: { id: '2', username: 'listener', role: 'user' as const, canManageLibraries: false, canEditMetadata: false },
      onLogout: vi.fn(),
      settings: { ...DEFAULT_SETTINGS },
      onSettingsChange: vi.fn(),
      adaptiveAccentEnabled: true,
      onAdaptiveAccentEnabledChange,
      onHybridThemeModeChange,
      onVintageStyleChange,
    };
    const { rerender } = render(<SettingsPage {...props} hybridThemeMode="dark" />);

    const modes = within(screen.getByRole('group', { name: 'New design theme mode' })).getAllByRole('button');
    expect(modes.map((b) => b.getAttribute('aria-label'))).toEqual([
      'Use light theme', 'Use dark theme', 'Use dark (classic) theme', 'Use custom theme', 'Use vintage theme',
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Use dark (classic) theme' }));
    expect(onHybridThemeModeChange).toHaveBeenCalledWith('dark-classic');
    // Icon-first segments.
    for (const mode of modes) expect(mode.querySelector('svg')).not.toBeNull();
    expect(screen.queryByRole('region', { name: 'Vintage style' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Use vintage theme' }));
    expect(onHybridThemeModeChange).toHaveBeenCalledWith('vintage');

    rerender(<SettingsPage {...props} hybridThemeMode="vintage" vintageStyle="recordshop" />);
    expect(screen.queryByRole('region', { name: 'Custom palette' })).toBeNull();
    const picker = screen.getByRole('group', { name: 'Vintage style' });
    const card = within(picker).getByRole('button', { name: /Record Shop/ });
    expect(card).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(card);
    expect(onVintageStyleChange).toHaveBeenCalledWith('recordshop');
    expect(screen.queryByRole('region', { name: 'Typeface & preview' })).toBeNull();

    const adaptiveSwitch = screen.getByRole('switch', { name: 'Adaptive accent' });
    expect(adaptiveSwitch).toBeDisabled();
    expect(screen.getByText('Not used by Vintage themes')).toBeInTheDocument();
    fireEvent.click(adaptiveSwitch);
    expect(onAdaptiveAccentEnabledChange).not.toHaveBeenCalled();
  });

  it('applies Hybrid modes, Custom presets, adaptive accent, reset, color edits, and logout', () => {
    const onSettingsChange = vi.fn();
    const onAdaptiveAccentEnabledChange = vi.fn();
    const onHybridThemeModeChange = vi.fn();
    const onLogout = vi.fn();
    const page = (mode: 'dark' | 'custom') => (
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: false, canEditMetadata: false }}
        onLogout={onLogout}
        settings={{ ...DEFAULT_SETTINGS, fontFamily: 'Inter' }}
        onSettingsChange={onSettingsChange}
        adaptiveAccentEnabled
        onAdaptiveAccentEnabledChange={onAdaptiveAccentEnabledChange}
        hybridThemeMode={mode}
        onHybridThemeModeChange={onHybridThemeModeChange}
      />
    );
    const { rerender } = render(page('dark'));

    expect(screen.getByRole('region', { name: 'Theme mode' })).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Typeface & preview' })).toBeNull();
    // The palette editor only appears once Custom is the selected mode.
    expect(screen.queryByRole('region', { name: 'Custom palette' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Use light theme' }));
    expect(onHybridThemeModeChange).toHaveBeenCalledWith('light');

    rerender(page('custom'));
    expect(screen.getByRole('region', { name: 'Custom palette' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Typeface & preview' })).toBeInTheDocument();
    expect(screen.getByText('Satoshi')).toBeInTheDocument();

    expect(screen.queryByRole('button', { name: 'Vintage Radio' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Solarized' }));
    expect(onSettingsChange).toHaveBeenCalledWith(expect.objectContaining({
      colorBg: '#002b36',
      bgTexture: 'none',
      fontFamily: 'Inter',
    }));
    expect(onHybridThemeModeChange).toHaveBeenCalledWith('custom');
    expect(screen.queryByRole('button', { name: 'Inter' })).not.toBeInTheDocument();
    const adaptiveSwitch = screen.getByRole('switch', { name: 'Adaptive accent' });
    expect(adaptiveSwitch).toHaveAttribute('aria-checked', 'true');
    fireEvent.click(adaptiveSwitch);
    expect(onAdaptiveAccentEnabledChange).toHaveBeenCalledWith(false);

    const backgroundInputs = screen.getAllByDisplayValue('#002b36');
    fireEvent.change(backgroundInputs[backgroundInputs.length - 1], { target: { value: '#123456' } });
    expect(onSettingsChange).toHaveBeenCalledWith(expect.objectContaining({ colorBg: '#123456' }));
    fireEvent.click(screen.getByRole('button', { name: 'Reset to Default' }));
    expect(onSettingsChange).toHaveBeenCalledWith(expect.objectContaining({
      colorBg: DEFAULT_SETTINGS.colorBg,
      fontFamily: 'Inter',
    }));
    fireEvent.click(screen.getByRole('button', { name: 'Log out' }));
    expect(onLogout).toHaveBeenCalled();
  });

  it('forwards every vinyl preference control and clamps needle intensity for a standard (non-admin) user', async () => {
    const callbacks = {
      onVinylHardcoreChange: vi.fn(),
      onVinylNeedleDropChange: vi.fn(),
      onVinylAnalogFxDisabledChange: vi.fn(),
      onVinylNeedleDropIntensityChange: vi.fn(),
    };
    render(
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: false, canEditMetadata: false }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
        vinylNeedleDropIntensity={0.65}
        {...callbacks}
      />,
    );
    // Vinyl Mode lives in the personal Playback section, not the admin-only Advanced tab.
    expect(screen.queryByRole('tab', { name: /Advanced/i })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Playback' }));
    await screen.findByText('Vinyl Mode');
    expect(screen.queryByLabelText('Enable Vinyl Mode')).not.toBeInTheDocument();
    fireEvent.click(screen.getByLabelText(/Hardcore Vinyl/i));
    fireEvent.click(screen.getByLabelText(/Needle-drop sound/i));
    fireEvent.click(screen.getByLabelText(/Disable analog noise/i));
    fireEvent.change(screen.getAllByRole('slider')[0], { target: { value: '100' } });
    expect(callbacks.onVinylHardcoreChange).toHaveBeenCalledWith(true);
    expect(callbacks.onVinylNeedleDropChange).toHaveBeenCalledWith(true);
    expect(callbacks.onVinylAnalogFxDisabledChange).toHaveBeenCalledWith(true);
    expect(callbacks.onVinylNeedleDropIntensityChange).toHaveBeenCalledWith(1);
  });

  it('switches scanning when files change per library and stays put when saving fails', async () => {
    apiMock.libraries.setWatch.mockResolvedValueOnce({ ok: true });
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole('tab', { name: /Scanning/i }));
    const watch = await screen.findByRole('switch', { name: 'Scan Main Library when files change' });
    expect(watch).toBeChecked();

    fireEvent.click(watch);
    await waitFor(() => expect(watch).not.toBeChecked());
    expect(apiMock.libraries.setWatch).toHaveBeenCalledWith('1', false);
    await waitFor(() => expect(watch).toBeEnabled());

    apiMock.libraries.setWatch.mockRejectedValueOnce(new Error('Server unreachable'));
    fireEvent.click(watch);
    expect(await screen.findByText('Error: Server unreachable')).toBeInTheDocument();
    expect(apiMock.libraries.setWatch).toHaveBeenLastCalledWith('1', true);
    expect(watch).not.toBeChecked();
  });

  it('disables and removes schedules and exercises post-scan failure/retry actions', async () => {
    const snapshot = await apiMock.admin.queues();
    snapshot.queues.postScan[0].status = 'running';
    apiMock.admin.queues.mockResolvedValue(snapshot);
    apiMock.admin.queues.mockClear();
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole('tab', { name: /Scanning/i }));
    await screen.findByText('Queue & Maintenance');
    fireEvent.click(screen.getByTitle('Remove schedule'));
    await waitFor(() => expect(apiMock.schedules.remove).toHaveBeenCalledWith('1'));
    fireEvent.click(screen.getByRole('button', { name: 'Stop task' }));
    await waitFor(() => expect(apiMock.admin.failPostScanJob).toHaveBeenCalledWith('21'));
  });

  it('shows the saved crossfade setting on every visit and tells the player when it changes', async () => {
    // The app's settings copy still says "off": the page reads the server's value.
    apiMock.crossfade.config.mockResolvedValue({ mode: 'crossfade', duration: 7, source: 'global' });
    apiMock.settings.update.mockResolvedValue({});
    const saved = vi.fn();
    window.addEventListener('boogiebox:crossfade-saved', saved);
    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    openAdvanced('Transitions');
    expect(await screen.findByText('7s')).toBeInTheDocument();
    expect(await screen.findByText('Ready for 54 % of your library')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('switch', { name: 'Match the beat' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({ crossfadeBeatMatch: 'true' }));
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole('button', { name: 'Zero-gap' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({ crossfadeMode: 'zerogap' }));
    await waitFor(() => expect(saved).toHaveBeenCalledTimes(2));
    window.removeEventListener('boogiebox:crossfade-saved', saved);
    apiMock.crossfade.config.mockReset();
  });

  it('reports advanced settings, waveform, and deep-analysis action failures', async () => {
    apiMock.settings.update.mockRejectedValue(new Error('settings denied'));
    apiMock.waveforms.runMap.mockRejectedValue(new Error('mapping denied'));
    apiMock.boogiemix.queueLibraryDeepAnalysis.mockRejectedValue(new Error('queue denied'));
    apiMock.boogiemix.queueAllDeepAnalysis.mockRejectedValue(new Error('queue all denied'));
    apiMock.boogiemix.pauseDeepAnalysisBackground.mockRejectedValue(new Error('pause denied'));
    apiMock.boogiemix.clearDeepAnalysisCache.mockRejectedValue(new Error('clear denied'));

    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    openAdvanced('Waveforms');
    await screen.findByRole('button', { name: 'Run Mapping Now' });

    openAdvanced('Transitions');
    fireEvent.click(screen.getByRole('button', { name: 'Crossfade' }));
    expect(await screen.findByText('Error')).toBeInTheDocument();
    const crossfadeSlider = screen.getAllByRole('slider').find((slider) => slider.getAttribute('max') === '10');
    if (!crossfadeSlider) throw new Error('Crossfade slider not found');
    fireEvent.change(crossfadeSlider, { target: { value: '7' } });
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledWith({ crossfadeDuration: '7' }));

    openAdvanced('Waveforms');
    fireEvent.click(screen.getByRole('switch', { name: 'Generate waveform when missing' }));
    expect(await screen.findByText(/Error: settings denied/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Run Mapping Now' }));
    expect(await screen.findByText(/Error: mapping denied/i)).toBeInTheDocument();

    openAdvanced('BoogieMix');
    fireEvent.change(screen.getByLabelText('BoogieMix deep-analysis library'), { target: { value: '1' } });
    fireEvent.click(screen.getByRole('button', { name: 'Analyze Library' }));
    expect(await screen.findByText(/Error: queue denied/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Pause Background' }));
    expect(await screen.findByText(/Error: pause denied/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Force Re-analyze Entire Collection' }));
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Force Re-analyze Entire Collection' }));
    expect(await screen.findByText(/Error: queue all denied/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Clear Cache' }));
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Cancel' }));
    expect(apiMock.boogiemix.clearDeepAnalysisCache).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Clear Cache' }));
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Clear Cache' }));
    expect(await screen.findByText(/Error: clear denied/i)).toBeInTheDocument();
  });

  it('shows how many tracks the background mode has left, asking the server to count them', async () => {
    const base = await apiMock.boogiemix.deepAnalysisStatus();
    apiMock.boogiemix.deepAnalysisStatus.mockReset();
    apiMock.boogiemix.deepAnalysisStatus.mockResolvedValue({
      ...base,
      controls: { backgroundMode: 'all_music', pauseBackground: false },
      backgroundRemaining: 35487,
    });

    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    openAdvanced('BoogieMix');

    expect(await screen.findByText('12 tracks in your collection · 12 already analyzed · 35,487 left to analyze'))
      .toBeInTheDocument();
    expect(apiMock.boogiemix.deepAnalysisStatus).toHaveBeenCalledWith({ remaining: true });
  });

  it('force re-analyzes the entire collection through a themed confirm dialog, gated by cancel', async () => {
    apiMock.boogiemix.queueAllDeepAnalysis.mockResolvedValue({ queued: 12 });

    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );
    openAdvanced('BoogieMix');
    await screen.findByRole('button', { name: 'Force Re-analyze Entire Collection' });

    // Real counts (12 tracks total from the one fixture library, 12 already
    // analyzed) are shown before the button is ever clicked.
    expect(screen.getByText('12 tracks in your collection · 12 already analyzed')).toBeInTheDocument();

    const trigger = () => screen.getByRole('button', { name: 'Force Re-analyze Entire Collection' });
    fireEvent.click(trigger());
    expect(screen.getByText('Re-analyze your entire collection?')).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Cancel' }));
    expect(apiMock.boogiemix.queueAllDeepAnalysis).not.toHaveBeenCalled();

    fireEvent.click(trigger());
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Force Re-analyze Entire Collection' }));
    await waitFor(() => expect(apiMock.boogiemix.queueAllDeepAnalysis).toHaveBeenCalledWith(true));
    expect(await screen.findByText('Queued 12 tracks')).toBeInTheDocument();
  });

  it('renders queue, provider-usage, and advanced status load failures', async () => {
    apiMock.admin.queues.mockRejectedValue(new Error('queues offline'));
    apiMock.admin.providerUsage.mockRejectedValue(new Error('usage offline'));
    apiMock.dlna.status.mockRejectedValue(new Error('dlna offline'));
    apiMock.waveforms.status.mockRejectedValue(new Error('waveforms offline'));
    apiMock.boogiemix.deepAnalysisStatus.mockRejectedValue(new Error('analysis offline'));
    apiMock.systemStatus.mockRejectedValue(new Error('status offline'));

    render(
      <SettingsPage
        currentUser={{ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }}
        onLogout={vi.fn()}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('tab', { name: /Scanning/i }));
    expect(await screen.findByText('queues offline')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: /Integrations/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Provider usage/ }));
    expect(await screen.findByText('usage offline')).toBeInTheDocument();
    openAdvanced('BoogieMix');
    expect(await screen.findByText(/Deep analysis status unavailable/i)).toBeInTheDocument();
    openAdvanced('Waveforms');
    expect(screen.getByText('Waveform mapping status unavailable.')).toBeInTheDocument();
  });

  it('lets a standard user connect, test and disconnect their own ListenBrainz account under Integrations', async () => {
    const lbToken = '0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0';
    const lbAccount = {
      service: 'listenbrainz' as const,
      accountName: 'lb_alice',
      needsReconnect: false,
      connectedAt: '2026-10-19 08:00:00',
      lastScrobbleAt: null,
      pending: 2,
    };
    // One load when Integrations opens; the reload after connecting sees the account.
    apiMock.scrobble.accounts
      .mockResolvedValueOnce({ accounts: [] })
      .mockResolvedValue({ accounts: [lbAccount] });
    apiMock.scrobble.connectListenBrainz.mockResolvedValue({ ok: true, accountName: 'lb_alice' });
    apiMock.scrobble.disconnect.mockResolvedValue({ ok: true });
    vi.mocked(fetch).mockImplementation(async () => okJson({ valid: true, user_name: 'lb_alice' }));
    render(
      <SettingsPage
        currentUser={{ id: '2', username: 'listener', role: 'user', canManageLibraries: false, canEditMetadata: false }}
        onLogout={() => {}}
        settings={DEFAULT_SETTINGS}
        onSettingsChange={() => {}}
      />
    );
    // A standard user's Integrations section is their own ListenBrainz account, under Personal.
    fireEvent.click(screen.getByRole('tab', { name: 'Listening history' }));

    expect(screen.queryByPlaceholderText(/Discogs personal access token/i)).not.toBeInTheDocument();
    expect(apiMock.settings.get).not.toHaveBeenCalled();
    const input = await screen.findByLabelText('ListenBrainz user token');
    expect(screen.getByText('Not set up')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /Listening history/ })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: /Metadata/ })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Save ListenBrainz credentials' }));
    expect(await screen.findByText('Enter a token first')).toBeInTheDocument();
    fireEvent.change(input, { target: { value: 'bad token' } });
    fireEvent.click(screen.getByRole('button', { name: 'Test ListenBrainz connection' }));
    expect(await screen.findByText(/does not look like a ListenBrainz user token/)).toBeInTheDocument();
    expect(fetch).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: lbToken } });
    fireEvent.click(screen.getByRole('button', { name: 'Test ListenBrainz connection' }));
    expect(await screen.findByText('Token is valid for lb_alice. Save to connect.')).toBeInTheDocument();
    expect(fetch).toHaveBeenCalledWith('https://api.listenbrainz.org/1/validate-token', { headers: { Authorization: `Token ${lbToken}` } });

    fireEvent.click(screen.getByRole('button', { name: 'Save ListenBrainz credentials' }));
    await waitFor(() => expect(apiMock.scrobble.connectListenBrainz).toHaveBeenCalledWith(lbToken));
    expect(await screen.findByText('lb_alice')).toBeInTheDocument();
    expect(screen.getByText('Connected')).toBeInTheDocument();
    expect(screen.getByLabelText('ListenBrainz user token')).toHaveValue('');

    fireEvent.click(screen.getByRole('button', { name: 'Disconnect ListenBrainz' }));
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Disconnect' }));
    await waitFor(() => expect(apiMock.scrobble.disconnect).toHaveBeenCalledWith('listenbrainz'));
  });
});
