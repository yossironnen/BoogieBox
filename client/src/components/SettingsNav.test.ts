import { describe, expect, it } from 'vitest';
import { advancedNavGroups, advancedSectionForAnchor, searchSettings, settingsNavGroups } from './SettingsNav';

const listener = { isAdmin: false, canManageLibraries: false };
const manager = { isAdmin: false, canManageLibraries: true };
const admin = { isAdmin: true, canManageLibraries: true };

describe('settingsNavGroups', () => {
  it('gives a listener only a Personal group, with their ListenBrainz account as Listening history', () => {
    expect(settingsNavGroups(listener)).toEqual([
      { label: 'Personal', items: [
        { tab: 'appearance', label: 'Appearance' },
        { tab: 'playback', label: 'Playback' },
        { tab: 'accounts', label: 'Connected apps' },
        { tab: 'integrations', label: 'Listening history' },
        { tab: 'about', label: 'About' },
      ] },
    ]);
  });

  it('adds a Server group with Libraries and Scanning for library managers, but no System group', () => {
    expect(settingsNavGroups(manager).map(g => [g.label, g.items.map(i => i.tab)])).toEqual([
      ['Personal', ['appearance', 'playback', 'accounts', 'integrations', 'about']],
      ['Server', ['libraries', 'schedules']],
    ]);
  });

  it('keeps Integrations and About under Server and System for admins', () => {
    expect(settingsNavGroups(admin).map(g => [g.label, g.items.map(i => i.label)])).toEqual([
      ['Personal', ['Appearance', 'Playback', 'Connected apps']],
      ['Server', ['Libraries', 'Scanning', 'Integrations', 'Users']],
      ['System', ['Advanced', 'Logs', 'About']],
    ]);
  });
});

describe('searchSettings', () => {
  it('matches labels, section names and keywords, every word required', () => {
    expect(searchSettings('crossfade', admin).map(r => r.label)).toEqual(['Track transitions']);
    expect(searchSettings('replaygain', admin)[0]).toMatchObject({ label: 'Volume levelling', tab: 'playback', sectionLabel: 'Playback' });
    expect(searchSettings('vinyl needle', admin).map(r => r.label)).toEqual(['Vinyl Mode']);
    expect(searchSettings('vinyl spotify', admin)).toEqual([]);
    expect(searchSettings('   ', admin)).toEqual([]);
  });

  it('puts label matches before keyword matches', () => {
    const labels = searchSettings('subsonic', admin).map(r => r.label);
    expect(labels.slice(0, 2).sort()).toEqual(['Subsonic apps', 'Subsonic server']);
  });

  it('never offers a setting the user cannot open', () => {
    expect(searchSettings('discogs', listener)).toEqual([]);
    expect(searchSettings('backup', manager)).toEqual([]);
    expect(searchSettings('schedule', manager).map(r => r.tab)).toContain('schedules');
    expect(searchSettings('listenbrainz', listener).map(r => [r.label, r.sectionLabel])).toEqual([
      ['Scrobbling', 'Connected apps'],
      ['Listening history', 'Listening history'],
    ]);
  });
});

describe('Advanced sections', () => {
  it('groups the thirteen sections for an admin and leaves the admin-only ones out otherwise', () => {
    expect(advancedNavGroups(true).map(g => [g.label, g.items.map(i => i.key)])).toEqual([
      ['Audio', ['playback', 'levelling', 'transitions']],
      ['Background analysis', ['boogiemix', 'waveforms', 'bpm', 'radio']],
      ['Network & apps', ['dlna', 'play-on', 'subsonic']],
      ['Maintenance', ['diagnostics', 'database', 'backup']],
    ]);
    expect(advancedNavGroups(false).flatMap(g => g.items.map(i => i.key)))
      .not.toEqual(expect.arrayContaining(['play-on', 'subsonic', 'database', 'backup']));
  });

  it('maps every Advanced search anchor, and the old in-page anchors, to its section', () => {
    const anchors = [
      'advanced-playback', 'advanced-levelling', 'advanced-transitions', 'advanced-boogiemix', 'advanced-waveforms',
      'advanced-bpm', 'advanced-radio', 'advanced-dlna', 'advanced-play-on', 'advanced-subsonic', 'advanced-debug',
      'advanced-database', 'advanced-backup',
    ];
    expect(anchors.map(advancedSectionForAnchor)).toEqual([
      'playback', 'levelling', 'transitions', 'boogiemix', 'waveforms',
      'bpm', 'radio', 'dlna', 'play-on', 'subsonic', 'diagnostics',
      'database', 'backup',
    ]);
    for (const word of ['crossfade', 'backup', 'debug', 'renderers', 'dlna']) {
      for (const result of searchSettings(word, admin).filter(r => r.tab === 'advanced')) {
        expect(advancedSectionForAnchor(result.anchor ?? '')).not.toBeNull();
      }
    }
    expect(advancedSectionForAnchor('playback-vinyl')).toBeNull();
  });
});
