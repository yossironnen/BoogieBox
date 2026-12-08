import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { UpdateStatus } from '../types';
import UpdateCheckCard from './UpdateCheckCard';

const { updatesApi, settingsApi } = vi.hoisted(() => ({
  updatesApi: { status: vi.fn(), check: vi.fn() },
  settingsApi: { update: vi.fn() },
}));

vi.mock('../api', () => ({ api: { updates: updatesApi, settings: settingsApi } }));
vi.mock('../platform', () => ({ platform: { appVersion: () => Promise.resolve(null) } }));

const releaseUrl = 'https://github.com/yossironnen/BoogieBox/releases/tag/v0.9.140';

function status(overrides: Partial<UpdateStatus> = {}): UpdateStatus {
  return { enabled: true, currentVersion: '0.9.130', latest: null, updateAvailable: false, checkedAt: null, ...overrides };
}

describe('UpdateCheckCard', () => {
  beforeEach(() => {
    Object.values(updatesApi).forEach((mock) => mock.mockReset());
    settingsApi.update.mockReset().mockResolvedValue({ ok: true });
  });

  it('shows the server version and links a newer release found by "Check now"', async () => {
    updatesApi.status.mockResolvedValue(status());
    updatesApi.check.mockResolvedValue(status({
      latest: { version: '0.9.140', url: releaseUrl, publishedAt: null },
      updateAvailable: true,
      checkedAt: 1_764_000_000,
    }));
    render(<UpdateCheckCard />);
    expect(await screen.findByText('Not checked yet.')).toBeTruthy();
    expect(screen.getByText('v0.9.130')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Check now' }));

    const link = await screen.findByTestId('about-update-notice');
    expect(link.getAttribute('href')).toBe(releaseUrl);
    expect(link.textContent).toContain('BoogieBox 0.9.140 is available');
  });

  it('turns the check off and disables "Check now"', async () => {
    updatesApi.status
      .mockResolvedValueOnce(status({ latest: { version: '0.9.130', url: releaseUrl, publishedAt: null }, checkedAt: 1 }))
      .mockResolvedValueOnce(status({ enabled: false }));
    render(<UpdateCheckCard />);
    expect(await screen.findByText('Up to date.')).toBeTruthy();

    fireEvent.click(screen.getByRole('switch', { name: 'Check for updates' }));

    expect(await screen.findByText('Update checks are off.')).toBeTruthy();
    expect(settingsApi.update).toHaveBeenCalledWith({ updateCheckEnabled: 'false' });
    await waitFor(() => expect((screen.getByRole('button', { name: 'Check now' }) as HTMLButtonElement).disabled).toBe(true));
  });

  it('shows a skipped release and "Show again" clears the skip', async () => {
    const latest = { version: '0.9.140', url: releaseUrl, publishedAt: null };
    updatesApi.status
      .mockResolvedValueOnce(status({ latest, updateAvailable: true, checkedAt: 1, skippedVersion: '0.9.140' }))
      .mockResolvedValueOnce(status({ latest, updateAvailable: true, checkedAt: 1, skippedVersion: null }));
    render(<UpdateCheckCard />);
    expect((await screen.findByTestId('about-update-skipped')).textContent).toContain('0.9.140 skipped.');

    fireEvent.click(screen.getByRole('button', { name: 'Show again' }));

    await waitFor(() => expect(screen.queryByTestId('about-update-skipped')).toBeNull());
    expect(settingsApi.update).toHaveBeenCalledWith({ updateSkippedVersion: '' });
  });

  it('reports an unreachable GitHub', async () => {
    updatesApi.status.mockResolvedValue(status());
    updatesApi.check.mockRejectedValue(new Error("Couldn't reach GitHub"));
    render(<UpdateCheckCard />);
    await screen.findByText('Not checked yet.');
    fireEvent.click(screen.getByRole('button', { name: 'Check now' }));
    expect(await screen.findByText("Error: Couldn't reach GitHub")).toBeTruthy();
  });
});
