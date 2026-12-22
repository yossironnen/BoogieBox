/**
 * Tests App.Test behavior for BoogieBox regressions.
 */

// @vitest-environment jsdom

import React from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App, { HYBRID_THEME_MODE_STORAGE_KEY, VINTAGE_STYLE_STORAGE_KEY } from './App';
import { api } from './api';

vi.mock('./api', () => ({
  getStreamDirect: () => false,
  RemoteApiError: class RemoteApiError extends Error {},
  api: {
    remote: {
      renderers: vi.fn().mockResolvedValue({ running: true, renderers: [] }),
      session: vi.fn().mockResolvedValue(null),
      refresh: vi.fn().mockResolvedValue({ ok: true }),
      eventsUrl: () => '/api/remote/events',
    },
    backups: {
      health: () => Promise.resolve({ state: 'ok', schedule: 'weekly', lastBackupAt: null, lastFailure: null }),
    },
    updates: {
      status: () => Promise.resolve({ enabled: true, currentVersion: '0.0.0', latest: null, updateAvailable: false, checkedAt: null }),
    },
    activity: {
      snapshot: vi.fn().mockResolvedValue({
        generatedAtMs: 0,
        totals: { playing: 2, downloading: 1, mixJobs: 0, transcodes: 0, subsonicTranscodeLimit: 3, activeUsers: 2, serverJobs: 0 },
        playing: [],
        downloads: [],
        mixJobs: [],
        serverJobs: { scans: [], postScanQueued: [], deepAnalysisQueued: 0, deepAnalysisRunning: 0, background: [] },
        recent: [],
      }),
      eventsUrl: () => '/api/activity/events',
      cancelMixJob: vi.fn().mockResolvedValue({ ok: true }),
      heartbeat: vi.fn(),
    },
    auth: {
      me: vi.fn().mockResolvedValue({ id: '1', username: 'admin', role: 'admin', canManageLibraries: true, canEditMetadata: true }),
      logout: vi.fn().mockResolvedValue(undefined),
    },
    systemStatus: vi.fn().mockResolvedValue({ setupRequired: false, ffmpegAvailable: true }),
    libraries: {
      list: vi.fn().mockResolvedValue([
        {
          id: 'lib-1',
          path: 'D:/Music',
          primary_path: 'D:/Music',
          name: 'Main Library',
          library_type: 'music',
          added_at: '2026-01-01',
          last_scan: null,
          track_count: 12,
        },
      ]),
    },
    stats: vi.fn().mockResolvedValue({
      total_tracks: 12,
      total_artists: 3,
      total_albums: 4,
      total_libraries: 1,
      total_hours: 1,
      total_gb: 1,
    }),
    userSettings: {
      get: vi.fn().mockResolvedValue({}),
      update: vi.fn().mockResolvedValue(undefined),
    },
    playbackSettings: vi.fn().mockResolvedValue({}),
    markTrackPlayed: vi.fn().mockResolvedValue(undefined),
  },
}));

const shell = vi.hoisted(() => ({ mobile: false }));
vi.mock('./mobile/useMobileShell', () => ({
  useMobileShell: () => shell.mobile,
}));

vi.mock('./mobile/MobileApp', () => ({
  default: ({ hybridThemeMode, onHybridThemeModeChange }: {
    hybridThemeMode: string; onHybridThemeModeChange: (mode: 'light') => void;
  }) => (
    <div>
      mobile-view <span data-testid="mobile-theme">{hybridThemeMode}</span>
      <button type="button" onClick={() => onHybridThemeModeChange('light')}>pick light</button>
    </div>
  ),
}));

vi.mock('./components/Player', () => ({
  default: () => <div data-testid="player" />,
}));

vi.mock('./components/HomeView', () => ({
  default: () => <div>home-view</div>,
}));

vi.mock('./components/BrowseView', () => ({
  default: () => <div>browse-view</div>,
}));

vi.mock('./components/PlaylistsView', () => ({
  default: () => <div>playlists-view</div>,
}));

vi.mock('./components/SettingsPage', () => ({
  default: () => <div>settings-view</div>,
}));

describe('App sidebar', () => {
  beforeEach(() => {
    window.localStorage.clear();
    window.history.replaceState({}, '', '/');
  });

  it('collapses the left menu to icon-only navigation and persists the choice', async () => {
    render(<App />);

    await waitFor(() => expect(screen.getByRole('button', { name: 'Collapse left menu' })).toBeTruthy());
    expect(screen.getByRole('link', { name: 'Support BoogieBox on Ko-fi' })).toHaveAttribute('href', 'https://ko-fi.com/yronnen');

    fireEvent.click(screen.getByRole('button', { name: 'Collapse left menu' }));

    expect(screen.getByRole('button', { name: 'Expand left menu' })).toBeTruthy();
    expect(screen.queryByRole('link', { name: 'Support BoogieBox on Ko-fi' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Browse Music' }).getAttribute('title')).toBe('Browse Music');
    expect(screen.getByRole('button', { name: 'Main Library' }).getAttribute('title')).toBe('Main Library');
    expect(screen.getByRole('button', { name: 'Log out admin' }).getAttribute('title')).toBe('Log out admin');
    expect(screen.queryByText('BoogieBox')).toBeNull();
    expect(screen.queryByText('Browse Music')).toBeNull();
    expect(screen.queryByText('admin')).toBeNull();
    expect(window.localStorage.getItem('boogiebox.sidebar.collapsed.v1')).toBe('true');
  });

  it('shows admins the Activity page with a live count, and hides it from other users', async () => {
    const { container, unmount } = render(<App />);
    const nav = await screen.findByRole('button', { name: 'Activity' });
    await waitFor(() => expect(within(nav).getByLabelText('3 active')).toHaveTextContent('3'));
    fireEvent.click(nav);
    expect(nav).toHaveAttribute('aria-current', 'page');
    // The Activity page loads on demand.
    expect(await screen.findByRole('tab', { name: 'Playback' })).toBeInTheDocument();
    expect(container.querySelector('[data-command-bar="activity"]')).not.toBeNull();
    expect(screen.getByTestId('sidebar-status-activity')).toHaveAttribute('role', 'button');
    unmount();

    vi.mocked(api.auth.me).mockResolvedValueOnce({ id: '2', username: 'bob', role: 'user', canManageLibraries: false, canEditMetadata: false } as never);
    render(<App />);
    await screen.findByText('home-view');
    expect(screen.queryByRole('button', { name: 'Activity' })).toBeNull();
    expect(screen.queryByTestId('sidebar-status-activity')).toBeNull();
  });

  it('uses the approved production Hybrid shell without preview controls', async () => {
    const { container } = render(<App />);

    await screen.findByText('home-view');
    expect(container.querySelector('[data-ui-preview="hybrid"]')).toBeNull();
    expect(container.querySelector('[data-ui-design="hybrid"]')).toHaveAttribute('data-ui-theme', 'dark');
    expect(screen.queryByLabelText('Hybrid preview controls')).toBeNull();
  });

  it('restores the per-user production Hybrid theme mode', async () => {
    window.localStorage.setItem(`${HYBRID_THEME_MODE_STORAGE_KEY}.u1`, 'light');
    const { container } = render(<App />);

    await screen.findByText('home-view');
    await waitFor(() => {
      expect(container.querySelector('[data-ui-design="hybrid"]')).toHaveAttribute('data-ui-theme', 'light');
    });
    expect(document.documentElement.style.getPropertyValue('--bg')).toBe('#f7f5f2');
  });

  it('applies the Vintage Record Shop style: palette, root tokens, stripe band and crate tabs', async () => {
    window.localStorage.setItem(`${HYBRID_THEME_MODE_STORAGE_KEY}.u1`, 'vintage');
    window.localStorage.setItem(`${VINTAGE_STYLE_STORAGE_KEY}.u1`, 'recordshop');
    const { container, unmount } = render(<App />);

    await screen.findByText('home-view');
    await waitFor(() => {
      expect(container.querySelector('[data-ui-design="hybrid"]')).toHaveAttribute('data-ui-theme', 'vintage');
    });
    const root = document.documentElement;
    expect(root.dataset.vintageStyle).toBe('recordshop');
    expect(root.style.getPropertyValue('--bg')).toBe('#efe4cc');
    expect(root.style.getPropertyValue('--vu-face')).toBe('#f2c57a');
    expect(root.style.getPropertyValue('--on-accent')).toBe('#fff8ea');
    expect(root.style.getPropertyValue('--on-accent-base')).toBe('#fff8ea');
    expect(container.querySelector('[data-vintage-stripes]')?.children).toHaveLength(4);
    // Active nav item is the teal crate-divider tab.
    expect(screen.getByRole('button', { name: 'Home' }).style.borderRadius).toBe('0 23px 23px 0');

    unmount();
    // Nothing leaks once the Vintage shell is gone.
    expect(root.dataset.vintageStyle).toBeUndefined();
    expect(root.style.getPropertyValue('--vu-face')).toBe('');
    expect(root.style.getPropertyValue('--on-accent-base')).toBe('');
  });

  it('takes the Vintage mode and style from the server and caches them locally', async () => {
    vi.mocked(api.userSettings.get).mockResolvedValueOnce({ uiThemeMode: 'vintage', uiVintageStyle: 'recordshop' });
    const { container } = render(<App />);

    await waitFor(() => {
      expect(container.querySelector('[data-ui-design="hybrid"]')).toHaveAttribute('data-ui-theme', 'vintage');
    });
    expect(window.localStorage.getItem(`${VINTAGE_STYLE_STORAGE_KEY}.u1`)).toBe('recordshop');
    expect(window.localStorage.getItem(`${HYBRID_THEME_MODE_STORAGE_KEY}.u1`)).toBe('vintage');
  });

  describe('on the mobile shell', () => {
    beforeEach(() => { shell.mobile = true; });
    afterEach(() => { shell.mobile = false; });

    it('applies the saved theme and a new pick', async () => {
      window.localStorage.setItem(`${HYBRID_THEME_MODE_STORAGE_KEY}.u1`, 'dark-classic');
      render(<App />);

      await waitFor(() => expect(screen.getByTestId('mobile-theme')).toHaveTextContent('dark-classic'));
      const style = document.documentElement.style;
      expect(style.getPropertyValue('--bg')).toBe('#141211');
      expect(style.getPropertyValue('--surface-raised')).toBe('#231f1c');

      fireEvent.click(screen.getByRole('button', { name: 'pick light' }));
      expect(screen.getByTestId('mobile-theme')).toHaveTextContent('light');
      expect(style.getPropertyValue('--bg')).toBe('#f7f5f2');
      expect(style.getPropertyValue('--on-accent')).toBe('#ffffff');
      expect(window.localStorage.getItem(`${HYBRID_THEME_MODE_STORAGE_KEY}.u1`)).toBe('light');
    });

    it('shows Dark for a user on the desktop-only Vintage theme and keeps their choice', async () => {
      window.localStorage.setItem(`${HYBRID_THEME_MODE_STORAGE_KEY}.u1`, 'vintage');
      render(<App />);

      await waitFor(() => expect(screen.getByTestId('mobile-theme')).toHaveTextContent('dark'));
      expect(document.documentElement.style.getPropertyValue('--bg')).toBe('#0b0f17');
      expect(document.documentElement.dataset.vintageStyle).toBeUndefined();
      expect(window.localStorage.getItem(`${HYBRID_THEME_MODE_STORAGE_KEY}.u1`)).toBe('vintage');
    });
  });

  it('keeps Dark free of Vintage tokens', async () => {
    const { container } = render(<App />);

    await screen.findByText('home-view');
    expect(container.querySelector('[data-ui-design="hybrid"]')).toHaveAttribute('data-ui-theme', 'dark');
    expect(document.documentElement.dataset.vintageStyle).toBeUndefined();
    expect(document.documentElement.style.getPropertyValue('--vu-face')).toBe('');
    expect(container.querySelector('[data-vintage-stripes]')).toBeNull();
  });

  it('opens the guarded real Browse preview and switches temporary theme roles', async () => {
    window.history.replaceState({}, '', '/?ui-preview=hybrid&ui-preview-theme=dark');
    const { container } = render(<App />);

    await screen.findByText('browse-view');
    const root = container.querySelector('[data-ui-preview="hybrid"]');
    expect(root).toHaveAttribute('data-ui-preview-theme', 'dark');
    expect(screen.getByRole('button', { name: 'Dark' })).toHaveAttribute('aria-pressed', 'true');

    fireEvent.click(screen.getByRole('button', { name: 'Light' }));

    expect(root).toHaveAttribute('data-ui-preview-theme', 'light');
    expect(document.documentElement.style.getPropertyValue('--bg')).toBe('#f7f5f2');
    expect(window.location.search).toContain('ui-preview-theme=light');
    expect(screen.getByRole('link', { name: 'Exit preview' })).toHaveAttribute('href', '/');
  });
});
