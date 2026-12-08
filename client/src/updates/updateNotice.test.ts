import { describe, expect, it } from 'vitest';
import type { UpdateStatus } from '../types';
import { describeUpdateNotice, isNewerVersion, isUpdateSkipped } from './updateNotice';

function status(overrides: Partial<UpdateStatus> = {}): UpdateStatus {
  return {
    enabled: true,
    currentVersion: '0.9.130',
    latest: { version: '0.9.140', url: 'https://github.com/yossironnen/BoogieBox/releases/tag/v0.9.140', publishedAt: null },
    updateAvailable: true,
    checkedAt: 1,
    ...overrides,
  };
}

describe('isNewerVersion', () => {
  it('compares numerically, ignoring a leading v and suffixes', () => {
    expect(isNewerVersion('0.9.10', '0.9.9')).toBe(true);
    expect(isNewerVersion('v1.0.0', '0.99.99')).toBe(true);
    expect(isNewerVersion('0.9.130', '0.9.130')).toBe(false);
    expect(isNewerVersion('0.9.129', '0.9.130-beta')).toBe(false);
    expect(isNewerVersion('nightly', '0.9.130')).toBe(false);
  });
});

describe('describeUpdateNotice', () => {
  it('names what to update', () => {
    expect(describeUpdateNotice(status(), null)?.detail).toBe("Update the server. See what's new.");
    expect(describeUpdateNotice(status(), '0.9.130')?.detail).toBe("Update the server and this app. See what's new.");
    expect(describeUpdateNotice(status({ updateAvailable: false, currentVersion: '0.9.140' }), '0.9.130')?.detail)
      .toBe("Update this app. See what's new.");
    expect(describeUpdateNotice(status(), null)?.title).toBe('BoogieBox 0.9.140 is available');
    expect(describeUpdateNotice(status(), null)?.action).toBe('Update the server.');
  });

  it('stays hidden while current, off or never checked', () => {
    expect(describeUpdateNotice(status({ updateAvailable: false }), '0.9.140')).toBeNull();
    expect(describeUpdateNotice(status({ enabled: false }), '0.9.100')).toBeNull();
    expect(describeUpdateNotice(status({ latest: null, updateAvailable: false }), '0.9.100')).toBeNull();
    expect(describeUpdateNotice(null, '0.9.100')).toBeNull();
  });
});

describe('isUpdateSkipped', () => {
  it('stays skipped until a newer release than the skipped one', () => {
    const notice = describeUpdateNotice(status(), null)!;
    expect(isUpdateSkipped(notice, null)).toBe(false);
    expect(isUpdateSkipped(notice, '0.9.140')).toBe(true);
    expect(isUpdateSkipped(notice, '0.9.139')).toBe(false);
    expect(isUpdateSkipped(notice, '0.9.141')).toBe(true);
  });
});
