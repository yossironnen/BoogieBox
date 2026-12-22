/**
 * Covers the guarded Hybrid preview configuration and theme mapping.
 */

import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from './types';
import {
  DESKTOP_THEME_MODES,
  getClassicPreviewHref,
  getHybridSemanticTokens,
  HYBRID_THEME_MODES,
  DESKTOP_PLAYER_DOCK_HEIGHT,
  DESKTOP_PLAYER_POPUP_GAP,
  DESKTOP_VINYL_PLAYER_DOCK_HEIGHT,
  hybridAudioPanelStyles,
  hybridControlStyles,
  hybridEntryStyles,
  hybridMediaStyles,
  hybridMobileContentStyles,
  hybridMobileShellStyles,
  hybridPlayerStyles,
  hybridShellStyles,
  hybridPlaylistStyles,
  hybridSettingsStyles,
  HYBRID_ARTWORK_HOVER,
  HYBRID_FONT_FAMILY,
  HYBRID_FONT_STYLESHEET_HREF,
  HYBRID_FONT_STYLESHEET_ID,
  HYBRID_SEMANTIC_TOKEN_KEYS,
  MOBILE_CONTENT_DOCK_CLEARANCE,
  MOBILE_MINI_PLAYER_HEIGHT,
  MOBILE_TAB_BAR_DOCK_HEIGHT,
  mountHybridFont,
  parseHybridPreview,
  parseHybridThemeMode,
  resolveHybridThemeSettings,
} from './hybridPreview';
import { VINTAGE_STYLES } from './vintageThemes';

function relativeLuminance(hex: string): number {
  const channels = hex.match(/[a-f\d]{2}/gi)?.map((channel) => {
    const value = Number.parseInt(channel, 16) / 255;
    return value <= 0.04045
      ? value / 12.92
      : ((value + 0.055) / 1.055) ** 2.4;
  });
  if (!channels || channels.length !== 3) throw new Error(`Expected six-digit hex color, received ${hex}`);
  return (0.2126 * channels[0]) + (0.7152 * channels[1]) + (0.0722 * channels[2]);
}

function contrastRatio(first: string, second: string): number {
  const lighter = Math.max(relativeLuminance(first), relativeLuminance(second));
  const darker = Math.min(relativeLuminance(first), relativeLuminance(second));
  return (lighter + 0.05) / (darker + 0.05);
}

describe('Hybrid preview', () => {
  it('stays disabled without the explicit development query flag', () => {
    expect(parseHybridPreview('', true)).toEqual({ enabled: false, mode: 'dark' });
    expect(parseHybridPreview('?ui-preview=hybrid', false)).toEqual({ enabled: false, mode: 'dark' });
  });

  it('accepts only the supported temporary preview modes', () => {
    expect(parseHybridPreview('?ui-preview=hybrid&ui-preview-theme=light', true))
      .toEqual({ enabled: true, mode: 'light' });
    expect(parseHybridPreview('?ui-preview=hybrid&ui-preview-theme=custom', true))
      .toEqual({ enabled: true, mode: 'custom' });
    expect(parseHybridPreview('?ui-preview=hybrid&ui-preview-theme=neon', true))
      .toEqual({ enabled: true, mode: 'dark' });
  });

  it('validates persisted production theme modes', () => {
    expect(parseHybridThemeMode('light')).toBe('light');
    expect(parseHybridThemeMode('dark')).toBe('dark');
    expect(parseHybridThemeMode('dark-classic')).toBe('dark-classic');
    expect(parseHybridThemeMode('custom')).toBe('custom');
    expect(parseHybridThemeMode('vintage')).toBe('vintage');
    expect(parseHybridThemeMode('neon')).toBeNull();
    expect(parseHybridThemeMode(null)).toBeNull();
  });

  it('offers Vintage on desktop only', () => {
    expect(HYBRID_THEME_MODES).toEqual(['light', 'dark', 'dark-classic', 'custom']);
    expect(DESKTOP_THEME_MODES).toEqual(['light', 'dark', 'dark-classic', 'custom', 'vintage']);
  });

  it('resolves Vintage to the style palette, body font and semantic tokens', () => {
    const saved = { ...DEFAULT_SETTINGS };
    const recordShop = VINTAGE_STYLES.recordshop;
    const vintage = resolveHybridThemeSettings(DEFAULT_SETTINGS, 'vintage', 'recordshop');

    expect(vintage).toMatchObject(recordShop.palette);
    expect(vintage.fontFamily).toBe(recordShop.fontFamily);
    expect(vintage.bgTexture).toBe('none');
    // Unknown/missing style falls back to the default style.
    expect(resolveHybridThemeSettings(DEFAULT_SETTINGS, 'vintage').colorBg).toBe(recordShop.palette.colorBg);
    expect(DEFAULT_SETTINGS).toEqual(saved);

    const tokens = getHybridSemanticTokens(DEFAULT_SETTINGS, 'vintage', 'recordshop');
    expect(Object.keys(tokens).sort()).toEqual([...HYBRID_SEMANTIC_TOKEN_KEYS].sort());
    expect(tokens['--on-accent']).toBe(recordShop.semanticTokens['--on-accent']);
  });

  it('maps every Hybrid theme to Satoshi without changing the saved settings', () => {
    const saved = { ...DEFAULT_SETTINGS };
    const light = resolveHybridThemeSettings(DEFAULT_SETTINGS, 'light');
    const dark = resolveHybridThemeSettings(DEFAULT_SETTINGS, 'dark');
    const custom = resolveHybridThemeSettings(DEFAULT_SETTINGS, 'custom');

    expect(light.colorBg).toBe('#f7f5f2');
    expect(dark.colorBg).toBe('#0b0f17');
    expect(light.fontFamily).toBe(HYBRID_FONT_FAMILY);
    expect(dark.fontFamily).toBe(HYBRID_FONT_FAMILY);
    expect(custom.fontFamily).toBe(HYBRID_FONT_FAMILY);
    expect(DEFAULT_SETTINGS).toEqual(saved);
  });

  it('uses the saved scheme unchanged for Custom while deriving semantic roles', () => {
    const custom = {
      ...DEFAULT_SETTINGS,
      colorBg: '#102030',
      colorSurface: '#203040',
      colorAccent: '#abcdef',
    };

    expect(resolveHybridThemeSettings(custom, 'custom')).toEqual({
      ...custom,
      fontFamily: HYBRID_FONT_FAMILY,
    });
    const tokens = getHybridSemanticTokens(custom, 'custom');
    expect(Object.keys(tokens)).toEqual([...HYBRID_SEMANTIC_TOKEN_KEYS]);
    expect(tokens['--focus']).toBe('#abcdef');
    expect(tokens['--focus-ring']).toContain('#abcdef');
    expect(tokens['--surface-raised']).toContain('#203040');
    expect(tokens['--danger']).toBe('#d65c5c');
  });

  it('provides complete accessible semantic roles for Light and Dark', () => {
    const light = getHybridSemanticTokens(DEFAULT_SETTINGS, 'light');
    const dark = getHybridSemanticTokens(DEFAULT_SETTINGS, 'dark');

    expect(Object.keys(light)).toEqual([...HYBRID_SEMANTIC_TOKEN_KEYS]);
    expect(Object.keys(dark)).toEqual([...HYBRID_SEMANTIC_TOKEN_KEYS]);
    expect(light['--surface-raised']).toBe('#ffffff');
    expect(light['--overlay']).toContain('0.48');
    expect(dark['--text-faint']).toBe('#7486a0');
    expect(dark['--focus-ring']).toContain('0.28');
  });

  it.each(['light', 'dark', 'dark-classic'] as const)(
    'keeps supported %s theme text, muted text, accent, and focus pairs at WCAG AA contrast',
    (mode) => {
      const settings = resolveHybridThemeSettings(DEFAULT_SETTINGS, mode);
      const tokens = getHybridSemanticTokens(settings, mode);
      const pairs = [
        [settings.colorText, settings.colorBg],
        [settings.colorText, settings.colorSurface],
        [settings.colorTextMuted, settings.colorBg],
        [settings.colorTextMuted, settings.colorSurface],
        [tokens['--on-accent'], settings.colorAccent],
        [tokens['--focus'], settings.colorBg],
      ];

      for (const [foreground, background] of pairs) {
        expect(
          contrastRatio(foreground, background),
          `${foreground} on ${background}`,
        ).toBeGreaterThanOrEqual(4.5);
      }
      expect(Object.values(tokens).every((value) => value.trim().length > 0)).toBe(true);
    },
  );

  it('gives the Dark sidebar and player bar their own surface between page and cards', () => {
    const settings = resolveHybridThemeSettings(DEFAULT_SETTINGS, 'dark');
    const tokens = getHybridSemanticTokens(settings, 'dark');

    expect(hybridShellStyles.sidebar.backgroundColor).toBe('var(--surface-nav)');
    expect(hybridPlayerStyles.bar.background).toContain('var(--surface-dock)');
    // Each step up is lighter than the one below: page, sidebar, card, raised, hover.
    const steps = [
      settings.colorBg, tokens['--surface-nav'], settings.colorSurface,
      tokens['--surface-raised'], tokens['--surface-hover'],
    ].map((color) => contrastRatio(color, '#000000'));
    expect(steps).toEqual([...steps].sort((a, b) => a - b));
    expect(new Set(steps).size).toBe(steps.length);

    // Text stays readable on every surface it can sit on.
    for (const surface of ['--surface-nav', '--surface-dock', '--surface-raised', '--surface-subtle', '--surface-hover'] as const) {
      expect(contrastRatio(settings.colorTextMuted, tokens[surface]), surface).toBeGreaterThanOrEqual(4.5);
    }
    expect(contrastRatio(settings.colorAccent, tokens['--accent-soft'])).toBeGreaterThanOrEqual(4.5);
  });

  it('keeps the earlier brown and copper look as Dark (classic)', () => {
    const classic = resolveHybridThemeSettings(DEFAULT_SETTINGS, 'dark-classic');
    expect(classic).toMatchObject({ colorBg: '#141211', colorSurface: '#1d1a18', colorAccent: '#e39162' });
    const tokens = getHybridSemanticTokens(classic, 'dark-classic');
    expect(Object.keys(tokens)).toEqual([...HYBRID_SEMANTIC_TOKEN_KEYS]);
    // The sidebar shared the page color and the player bar the card color.
    expect(tokens).toMatchObject({
      '--surface-nav': classic.colorBg,
      '--surface-dock': classic.colorSurface,
      '--on-accent': '#241108',
    });
  });

  it('keeps the Light and Custom sidebar on the page color and the player bar on the card color', () => {
    const light = resolveHybridThemeSettings(DEFAULT_SETTINGS, 'light');
    expect(getHybridSemanticTokens(light, 'light')).toMatchObject({
      '--surface-nav': light.colorBg,
      '--surface-dock': light.colorSurface,
    });
    expect(getHybridSemanticTokens(DEFAULT_SETTINGS, 'custom')).toMatchObject({
      '--surface-nav': DEFAULT_SETTINGS.colorBg,
      '--surface-dock': DEFAULT_SETTINGS.colorSurface,
    });
  });

  it('defines flat reusable control and media roles for rollout screens', () => {
    expect(HYBRID_ARTWORK_HOVER).toEqual({
      outline: '2px solid color-mix(in srgb, var(--accent) 56%, transparent)',
      filter: 'brightness(1.04) saturate(1.05)',
      wash: 'color-mix(in srgb, var(--accent) 10%, transparent)',
    });
    expect(hybridControlStyles.primaryButton).toMatchObject({
      background: 'var(--accent)',
      color: 'var(--on-accent)',
      boxShadow: 'none',
    });
    expect(hybridControlStyles.dangerButton.color).toBe('var(--danger)');
    expect(hybridControlStyles.field.borderRadius).toBe(10);
    expect(hybridControlStyles.switchTrack).toMatchObject({
      width: 44,
      borderRadius: 999,
    });
    expect(hybridEntryStyles.card).toMatchObject({
      maxWidth: 600,
      background: 'var(--surface-raised)',
      boxShadow: 'var(--shadow-raised)',
    });
    expect(hybridEntryStyles.error.color).toBe('var(--danger)');
    expect(hybridEntryStyles.userButtonActive).toMatchObject({
      borderColor: 'var(--accent)',
      background: 'var(--accent-soft)',
    });
    expect(hybridMediaStyles.listRow).toMatchObject({
      border: 'none',
      boxShadow: 'none',
    });
    expect(hybridPlaylistStyles.sidebarItemActive).toMatchObject({
      background: 'var(--accent-soft)',
      transform: 'none',
    });
    expect(hybridSettingsStyles.tabActive).toMatchObject({
      background: 'var(--surface-raised)',
      color: 'var(--accent)',
    });
    expect(hybridSettingsStyles.panel).toMatchObject({
      borderRadius: 14,
      boxShadow: 'none',
    });
    expect(hybridAudioPanelStyles.popup).toMatchObject({
      borderRadius: 16,
      background: 'var(--surface-raised)',
      boxShadow: 'var(--shadow-raised)',
    });
    expect(hybridAudioPanelStyles.listRowActive).toMatchObject({
      background: 'var(--accent-soft)',
    });
  });

  it('keeps the Hybrid player tall enough for its 90px meters and docked popups', () => {
    expect(DESKTOP_PLAYER_DOCK_HEIGHT).toBe(116);
    expect(DESKTOP_VINYL_PLAYER_DOCK_HEIGHT).toBe(170);
    expect(DESKTOP_PLAYER_POPUP_GAP).toBe(8);
    expect(hybridPlayerStyles.bar).toMatchObject({
      height: DESKTOP_PLAYER_DOCK_HEIGHT,
      minHeight: DESKTOP_PLAYER_DOCK_HEIGHT,
    });
  });

  it('keeps mobile navigation and playback touch-safe with shared safe-area geometry', () => {
    expect(MOBILE_TAB_BAR_DOCK_HEIGHT).toBe(78);
    expect(MOBILE_MINI_PLAYER_HEIGHT).toBe(66);
    expect(MOBILE_CONTENT_DOCK_CLEARANCE).toBeGreaterThan(
      MOBILE_TAB_BAR_DOCK_HEIGHT + MOBILE_MINI_PLAYER_HEIGHT,
    );
    expect(hybridMobileShellStyles.tab.minHeight).toBe(56);
    expect(hybridMobileShellStyles.header.top).toBe('env(safe-area-inset-top, 0px)');
    expect(hybridMobileShellStyles.miniControl).toMatchObject({
      width: 44,
      height: 44,
    });
    expect(hybridMobileShellStyles.miniPlayer).toMatchObject({
      height: MOBILE_MINI_PLAYER_HEIGHT,
      background: 'color-mix(in srgb, var(--surface-raised) 96%, transparent)',
    });
  });

  it('defines flat touch-safe mobile content shelves, rows, and actions', () => {
    expect(hybridMobileContentStyles.secondaryAction.minHeight).toBe(44);
    expect(hybridMobileContentStyles.sectionAction.minHeight).toBe(44);
    expect(hybridMobileContentStyles.artworkCard).toMatchObject({
      flex: '0 0 136px',
      background: 'transparent',
    });
    expect(hybridMobileContentStyles.listRow).toMatchObject({
      minHeight: 66,
      background: 'var(--surface)',
    });
    expect(hybridMobileContentStyles.listRow.boxShadow).toBeUndefined();
    expect(hybridMobileContentStyles.empty.border).toBe('1px dashed var(--border)');
    expect(hybridMobileContentStyles.detailHero).toMatchObject({
      gridTemplateColumns: '88px minmax(0, 1fr)',
      background: 'var(--surface)',
    });
    expect(hybridMobileContentStyles.field.minHeight).toBe(52);
    expect(hybridMobileContentStyles.chip.minHeight).toBe(44);
    expect(hybridMobileContentStyles.feedbackError.color).toBe('var(--danger)');
  });

  it('mounts one removable official Satoshi stylesheet', () => {
    document.getElementById(HYBRID_FONT_STYLESHEET_ID)?.remove();

    const unmount = mountHybridFont();
    const link = document.getElementById(HYBRID_FONT_STYLESHEET_ID);

    expect(link).toHaveAttribute('rel', 'stylesheet');
    expect(link).toHaveAttribute('href', HYBRID_FONT_STYLESHEET_HREF);
    mountHybridFont();
    expect(document.querySelectorAll(`#${HYBRID_FONT_STYLESHEET_ID}`)).toHaveLength(1);

    unmount();
    expect(document.getElementById(HYBRID_FONT_STYLESHEET_ID)).toBeNull();
  });

  it('builds an exit URL without disturbing unrelated location state', () => {
    expect(getClassicPreviewHref('http://localhost:3000/browse?ui-preview=hybrid&foo=1&ui-preview-theme=light#top'))
      .toBe('/browse?foo=1#top');
  });
});
