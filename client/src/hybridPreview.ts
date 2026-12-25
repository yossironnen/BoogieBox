/**
 * Defines the approved Hybrid design foundation and its guarded preview controls.
 */

import type React from 'react';
import type { AppSettings } from './types';
import { getVintageStyle, type VintageStyle } from './vintageThemes';

export type HybridThemeMode = 'light' | 'dark' | 'dark-classic' | 'custom' | 'vintage';

export interface HybridPreviewConfig {
  enabled: boolean;
  mode: HybridThemeMode;
}

/** Modes supported on every shell (mobile + desktop). */
export const HYBRID_THEME_MODES: HybridThemeMode[] = ['light', 'dark', 'dark-classic', 'custom'];
/** Desktop-only superset: Vintage is not available in the mobile shell. */
export const DESKTOP_THEME_MODES: HybridThemeMode[] = [...HYBRID_THEME_MODES, 'vintage'];
/** Names shown in the theme pickers. */
export const THEME_MODE_LABELS: Record<HybridThemeMode, string> = {
  light: 'Light',
  dark: 'Dark',
  'dark-classic': 'Dark (classic)',
  custom: 'Custom',
  vintage: 'Vintage',
};
const HYBRID_THEME_MODE_SET = new Set<HybridThemeMode>(DESKTOP_THEME_MODES);

export const HYBRID_FONT_FAMILY =
  "'Satoshi', Aptos, \"Segoe UI Variable\", \"Segoe UI\", Inter, system-ui, sans-serif";
export const HYBRID_FONT_STYLESHEET_ID = 'boogiebox-hybrid-preview-font';
export const HYBRID_FONT_STYLESHEET_HREF =
  'https://api.fontshare.com/v2/css?f[]=satoshi@300,400,500,600,700,900&display=swap';

// 116: room for the stacked shuffle/repeat/lyrics column (~107px) with breathing space.
export const DESKTOP_PLAYER_DOCK_HEIGHT = 116;
export const DESKTOP_VINYL_PLAYER_DOCK_HEIGHT = 170;
export const DESKTOP_PLAYER_POPUP_GAP = 8;
export const MOBILE_TAB_BAR_DOCK_HEIGHT = 78;
export const MOBILE_MINI_PLAYER_HEIGHT = 66;
export const MOBILE_CONTENT_DOCK_CLEARANCE = 176;

const HYBRID_LIGHT = {
  colorBg: '#f7f5f2',
  colorSurface: '#ffffff',
  colorBorder: '#e4ddd5',
  colorAccent: '#a94f2a',
  colorText: '#221d19',
  colorTextMuted: '#71665e',
} as const;

/** Cool Ink Blue. */
const HYBRID_DARK = {
  colorBg: '#0b0f17',
  colorSurface: '#162032',
  colorBorder: '#2b3a4e',
  colorAccent: '#38bdf8',
  colorText: '#f1f5f9',
  colorTextMuted: '#94a3b8',
} as const;

/** The warm brown and copper Dark theme used before 0.9.253. */
const HYBRID_DARK_CLASSIC = {
  colorBg: '#141211',
  colorSurface: '#1d1a18',
  colorBorder: '#332d29',
  colorAccent: '#e39162',
  colorText: '#f4eee9',
  colorTextMuted: '#b9aaa0',
} as const;

const HYBRID_PALETTES = {
  light: HYBRID_LIGHT,
  dark: HYBRID_DARK,
  'dark-classic': HYBRID_DARK_CLASSIC,
} as const;

/** Status colors and shadows both Dark themes share. */
const DARK_SHARED_TOKENS = {
  '--success': '#65c590',
  '--warning': '#e3b05f',
  '--danger': '#f07b76',
  '--info': '#a99cf5',
  '--overlay': 'rgba(0,0,0,0.66)',
  '--shadow-subtle': '0 2px 8px rgba(0,0,0,0.34)',
  '--shadow-raised': '0 20px 46px rgba(0,0,0,0.48)',
} as const;

export const HYBRID_SEMANTIC_TOKEN_KEYS = [
  '--surface-nav',
  '--surface-dock',
  '--surface-raised',
  '--surface-subtle',
  '--surface-hover',
  '--divider-subtle',
  '--border-strong',
  '--text-faint',
  '--accent-soft',
  '--accent-secondary',
  '--on-accent',
  '--focus',
  '--focus-ring',
  '--success',
  '--warning',
  '--danger',
  '--info',
  '--overlay',
  '--shadow-subtle',
  '--shadow-raised',
] as const;

export function parseHybridPreview(
  search: string,
  development = import.meta.env.DEV,
): HybridPreviewConfig {
  const params = new URLSearchParams(search.startsWith('?') ? search.slice(1) : search);
  const requestedMode = parseHybridThemeMode(params.get('ui-preview-theme'));
  return {
    enabled: development && params.get('ui-preview') === 'hybrid',
    mode: requestedMode ?? 'dark',
  };
}

export function parseHybridThemeMode(value: unknown): HybridThemeMode | null {
  return typeof value === 'string' && HYBRID_THEME_MODE_SET.has(value as HybridThemeMode)
    ? value as HybridThemeMode
    : null;
}

export function resolveHybridThemeSettings(
  settings: AppSettings,
  mode: HybridThemeMode,
  vintageStyle?: VintageStyle | null,
): AppSettings {
  if (mode === 'vintage') {
    const style = getVintageStyle(vintageStyle);
    return {
      ...settings,
      ...style.palette,
      bgTexture: 'none',
      fontFamily: style.fontFamily,
    };
  }
  if (mode === 'custom') {
    return {
      ...settings,
      fontFamily: HYBRID_FONT_FAMILY,
    };
  }
  return {
    ...settings,
    ...HYBRID_PALETTES[mode],
    bgTexture: 'none',
    fontFamily: HYBRID_FONT_FAMILY,
  };
}

export function mountHybridFont(doc: Document = document): () => void {
  const existing = doc.getElementById(HYBRID_FONT_STYLESHEET_ID);
  if (existing) return () => {};

  const link = doc.createElement('link');
  link.id = HYBRID_FONT_STYLESHEET_ID;
  link.rel = 'stylesheet';
  link.href = HYBRID_FONT_STYLESHEET_HREF;
  doc.head.appendChild(link);
  return () => link.remove();
}

export function getHybridSemanticTokens(
  settings: AppSettings,
  mode: HybridThemeMode,
  vintageStyle?: VintageStyle | null,
): Record<(typeof HYBRID_SEMANTIC_TOKEN_KEYS)[number], string> {
  if (mode === 'vintage') {
    return { ...getVintageStyle(vintageStyle).semanticTokens };
  }
  if (mode === 'light') {
    return {
      '--surface-nav': HYBRID_LIGHT.colorBg,
      '--surface-dock': HYBRID_LIGHT.colorSurface,
      '--surface-raised': '#ffffff',
      '--surface-subtle': '#efeae4',
      '--surface-hover': '#e9e3dc',
      '--divider-subtle': '#ebe5df',
      '--border-strong': '#d3c8bd',
      '--text-faint': '#9a8d83',
      '--accent-soft': '#f6e3d8',
      '--accent-secondary': '#d39a50',
      '--on-accent': '#ffffff',
      '--focus': '#a94f2a',
      '--focus-ring': '0 0 0 3px rgba(169,79,42,0.24)',
      '--success': '#2f7d57',
      '--warning': '#9a641d',
      '--danger': '#b43d3d',
      '--info': '#3f6fae',
      '--overlay': 'rgba(34,29,25,0.48)',
      '--shadow-subtle': '0 2px 8px rgba(48,35,26,0.07)',
      '--shadow-raised': '0 18px 42px rgba(48,35,26,0.14)',
    };
  }
  if (mode === 'dark') {
    return {
      '--surface-nav': '#111827',
      '--surface-dock': '#111827',
      '--surface-raised': '#1e293b',
      '--surface-subtle': '#223046',
      '--surface-hover': '#283649',
      '--divider-subtle': '#223044',
      '--border-strong': '#3d506a',
      '--text-faint': '#7486a0',
      '--accent-soft': '#12344a',
      '--accent-secondary': '#818cf8',
      '--on-accent': '#0b0f17',
      '--focus': '#38bdf8',
      '--focus-ring': '0 0 0 3px rgba(56,189,248,0.28)',
      ...DARK_SHARED_TOKENS,
    };
  }
  if (mode === 'dark-classic') {
    return {
      '--surface-nav': HYBRID_DARK_CLASSIC.colorBg,
      '--surface-dock': HYBRID_DARK_CLASSIC.colorSurface,
      '--surface-raised': '#231f1c',
      '--surface-subtle': '#27221f',
      '--surface-hover': '#302925',
      '--divider-subtle': '#2c2724',
      '--border-strong': '#463c36',
      '--text-faint': '#887a72',
      '--accent-soft': '#3a251b',
      '--accent-secondary': '#e2b266',
      '--on-accent': '#241108',
      '--focus': '#e39162',
      '--focus-ring': '0 0 0 3px rgba(227,145,98,0.28)',
      ...DARK_SHARED_TOKENS,
    };
  }
  return {
    '--surface-nav': settings.colorBg,
    '--surface-dock': settings.colorSurface,
    '--surface-raised': `color-mix(in srgb, ${settings.colorSurface} 94%, ${settings.colorText})`,
    '--surface-subtle': `color-mix(in srgb, ${settings.colorSurface} 76%, ${settings.colorBg})`,
    '--surface-hover': `color-mix(in srgb, ${settings.colorSurface} 82%, ${settings.colorText})`,
    '--divider-subtle': `color-mix(in srgb, ${settings.colorBorder} 64%, transparent)`,
    '--border-strong': `color-mix(in srgb, ${settings.colorBorder} 72%, ${settings.colorText})`,
    '--text-faint': `color-mix(in srgb, ${settings.colorTextMuted} 72%, ${settings.colorBg})`,
    '--accent-soft': `color-mix(in srgb, ${settings.colorAccent} 16%, ${settings.colorBg})`,
    '--accent-secondary': `color-mix(in srgb, ${settings.colorAccent} 72%, ${settings.colorTextMuted})`,
    '--on-accent': '#ffffff',
    '--focus': settings.colorAccent,
    '--focus-ring': `0 0 0 3px color-mix(in srgb, ${settings.colorAccent} 28%, transparent)`,
    '--success': '#4f9d73',
    '--warning': '#d49a45',
    '--danger': '#d65c5c',
    '--info': '#6d8fd6',
    '--overlay': 'rgba(0,0,0,0.56)',
    '--shadow-subtle': '0 2px 8px rgba(0,0,0,0.12)',
    '--shadow-raised': '0 18px 42px rgba(0,0,0,0.24)',
  };
}

export function getClassicPreviewHref(href: string): string {
  const url = new URL(href);
  url.searchParams.delete('ui-preview');
  url.searchParams.delete('ui-preview-theme');
  return `${url.pathname}${url.search}${url.hash}`;
}

export const hybridShellStyles: Record<string, React.CSSProperties> = {
  root: {
    backgroundImage: 'none',
  },
  sidebar: {
    backgroundColor: 'var(--surface-nav)',
    borderRight: '1px solid var(--border)',
    boxShadow: 'none',
  },
  logo: {
    borderBottom: 'none',
    paddingTop: 20,
    paddingBottom: 18,
  },
  navItem: {
    borderRadius: 10,
  },
  navItemActive: {
    backgroundColor: 'transparent',
    color: 'var(--accent)',
    boxShadow: 'inset 3px 0 0 var(--accent)',
  },
  main: {
    backgroundColor: 'var(--bg)',
  },
  previewBar: {
    position: 'fixed',
    top: 14,
    right: 18,
    zIndex: 180,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    padding: '7px 8px 7px 12px',
    border: '1px solid var(--border-strong)',
    borderRadius: 999,
    background: 'color-mix(in srgb, var(--surface) 90%, transparent)',
    backdropFilter: 'blur(16px) saturate(1.2)',
    boxShadow: 'var(--shadow-subtle)',
  },
  previewLabel: {
    color: 'var(--text-muted)',
    fontSize: 13,
    fontWeight: 700,
    letterSpacing: 0.5,
    textTransform: 'uppercase',
  },
  previewModes: {
    display: 'flex',
    alignItems: 'center',
    gap: 2,
    padding: 2,
    borderRadius: 999,
    background: 'var(--surface-subtle)',
  },
  previewMode: {
    padding: '5px 9px',
    border: 'none',
    borderRadius: 999,
    background: 'transparent',
    color: 'var(--text-muted)',
    fontFamily: 'inherit',
    fontSize: 13,
    cursor: 'pointer',
  },
  previewModeActive: {
    background: 'var(--accent)',
    color: 'var(--on-accent)',
    boxShadow: 'var(--shadow-subtle)',
  },
  classicLink: {
    padding: '4px 7px',
    color: 'var(--accent)',
    fontSize: 13,
    fontWeight: 650,
    textDecoration: 'none',
  },
};

export const HYBRID_ARTWORK_HOVER = {
  outline: '2px solid color-mix(in srgb, var(--accent) 56%, transparent)',
  filter: 'brightness(1.04) saturate(1.05)',
  wash: 'color-mix(in srgb, var(--accent) 10%, transparent)',
} as const;

export const hybridBrowseStyles: Record<string, React.CSSProperties> = {
  root: {
    background: 'var(--bg)',
  },
  // Applied to the browse CommandBar (root and drill-down).
  toolbar: {
    padding: '8px 28px',
    borderBottom: '1px solid var(--border)',
  },
  gridTile: {
    padding: 0,
    border: 'none',
    borderRadius: 14,
    background: 'transparent',
  },
  gridArt: {
    border: 'none',
    borderRadius: 14,
    boxShadow: 'var(--shadow-subtle)',
  },
  row: {
    margin: '2px 12px',
    borderBottom: 'none',
    borderRadius: 10,
  },
};

export const hybridHomeStyles: Record<string, React.CSSProperties> = {
  root: {
    padding: '24px 28px 32px',
    background: 'var(--bg)',
  },
  grid: {
    gap: 16,
  },
  card: {
    padding: '18px 20px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 16,
    background: 'var(--surface)',
    boxShadow: 'none',
  },
  cardTitle: {
    fontSize: 19,
    fontWeight: 750,
    letterSpacing: -0.3,
  },
};

export const hybridSearchStyles: Record<string, React.CSSProperties> = {
  root: {
    background: 'var(--bg)',
  },
  // Applied to the Search CommandBar.
  filterBar: {
    padding: '8px 28px',
    borderBottom: '1px solid var(--divider-subtle)',
    background: 'transparent',
  },
  searchWrap: {
    minHeight: 38,
    background: 'var(--surface)',
    border: '1px solid var(--border)',
    borderRadius: 12,
    boxShadow: 'none',
  },
  searchWrapFocused: {
    borderColor: 'var(--focus)',
    boxShadow: 'var(--focus-ring)',
  },
  select: {
    minHeight: 38,
    background: 'var(--surface-subtle)',
    border: '1px solid transparent',
    borderRadius: 12,
  },
  quickPanel: {
    padding: '14px 28px 16px',
    borderBottom: '1px solid var(--divider-subtle)',
    background: 'transparent',
  },
  quickSection: {
    padding: '5px 0',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface)',
    boxShadow: 'none',
  },
  quickRow: {
    padding: '9px 14px',
  },
  resultsMeta: {
    padding: '12px 28px 8px',
  },
  tableHeader: {
    padding: '10px 28px',
    borderBottom: '1px solid var(--divider-subtle)',
    background: 'var(--surface-subtle)',
  },
  tableRow: {
    margin: '2px 16px',
    padding: '10px 12px',
    borderBottom: 'none',
    borderRadius: 10,
  },
  sectionDivider: {
    padding: '8px 28px 2px',
  },
};

export const hybridControlStyles: Record<string, React.CSSProperties> = {
  primaryButton: {
    minHeight: 38,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    padding: '9px 16px',
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'var(--accent)',
    color: 'var(--on-accent)',
    boxShadow: 'none',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 700,
  },
  secondaryButton: {
    minHeight: 38,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    padding: '9px 13px',
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'var(--surface-subtle)',
    color: 'var(--text)',
    boxShadow: 'none',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 650,
  },
  tonalButton: {
    minHeight: 38,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    padding: '9px 13px',
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
    boxShadow: 'none',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 700,
  },
  dangerButton: {
    minHeight: 38,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    padding: '9px 13px',
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'color-mix(in srgb, var(--danger) 14%, transparent)',
    color: 'var(--danger)',
    boxShadow: 'none',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 700,
  },
  iconButton: {
    width: 38,
    minWidth: 38,
    height: 38,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: 0,
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'var(--surface-subtle)',
    color: 'var(--text-muted)',
    boxShadow: 'none',
    cursor: 'pointer',
  },
  field: {
    minHeight: 42,
    padding: '9px 12px',
    border: '1px solid var(--border)',
    borderRadius: 10,
    background: 'var(--surface)',
    color: 'var(--text)',
    outline: 'none',
    fontFamily: 'inherit',
    fontSize: 15,
  },
  select: {
    minHeight: 38,
    padding: '8px 32px 8px 11px',
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'var(--surface-subtle)',
    color: 'var(--text)',
    outline: 'none',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 650,
  },
  segmentedGroup: {
    display: 'inline-flex',
    gap: 2,
    padding: 3,
    border: '1px solid var(--divider-subtle)',
    borderRadius: 11,
    background: 'var(--surface-subtle)',
  },
  segment: {
    minHeight: 32,
    padding: '6px 12px',
    border: 'none',
    borderRadius: 8,
    background: 'transparent',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 13,
    fontWeight: 650,
  },
  segmentActive: {
    background: 'var(--surface-raised)',
    color: 'var(--accent)',
  },
  disabled: {
    cursor: 'not-allowed',
    opacity: 0.45,
  },
  switchTrack: {
    width: 44,
    minWidth: 44,
    height: 24,
    position: 'relative',
    padding: 0,
    border: '1px solid transparent',
    borderRadius: 999,
    background: 'var(--border-strong)',
    cursor: 'pointer',
    transition: 'background 0.16s ease',
  },
  switchTrackActive: {
    background: 'var(--accent)',
  },
  switchThumb: {
    width: 18,
    height: 18,
    position: 'absolute',
    top: 2,
    left: 2,
    borderRadius: '50%',
    background: 'var(--surface-raised)',
    boxShadow: 'var(--shadow-subtle)',
    transition: 'transform 0.16s ease',
  },
  switchThumbActive: {
    transform: 'translateX(20px)',
  },
};

export const hybridEntryStyles: Record<string, React.CSSProperties> = {
  viewport: {
    minHeight: '100vh',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    boxSizing: 'border-box',
    padding: 'clamp(24px, 6vh, 56px) clamp(16px, 5vw, 48px)',
    background: [
      'radial-gradient(circle at 18% 12%, color-mix(in srgb, var(--accent) 10%, transparent), transparent 34%)',
      'radial-gradient(circle at 84% 88%, color-mix(in srgb, var(--accent-secondary) 8%, transparent), transparent 30%)',
      'var(--bg)',
    ].join(', '),
    color: 'var(--text)',
    fontFamily: 'var(--font)',
    overflowY: 'auto',
  },
  card: {
    width: '100%',
    maxWidth: 600,
    boxSizing: 'border-box',
    padding: 'clamp(24px, 4vw, 40px)',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 20,
    background: 'var(--surface-raised)',
    boxShadow: 'var(--shadow-raised)',
  },
  brand: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    marginBottom: 28,
  },
  logo: {
    width: 42,
    height: 42,
    flex: '0 0 auto',
    borderRadius: 12,
    boxShadow: 'var(--shadow-subtle)',
  },
  brandName: {
    color: 'var(--text)',
    fontSize: 18,
    fontWeight: 800,
    letterSpacing: -0.3,
  },
  brandMeta: {
    marginTop: 2,
    color: 'var(--text-muted)',
    fontSize: 13,
    fontWeight: 600,
  },
  eyebrow: {
    marginBottom: 6,
    color: 'var(--accent)',
    fontSize: 12,
    fontWeight: 800,
    letterSpacing: 1.4,
    textTransform: 'uppercase',
  },
  title: {
    margin: 0,
    color: 'var(--text)',
    fontSize: 'clamp(24px, 4vw, 32px)',
    fontWeight: 800,
    letterSpacing: -0.8,
    lineHeight: 1.12,
  },
  description: {
    maxWidth: 470,
    margin: '10px 0 0',
    color: 'var(--text-muted)',
    fontSize: 15,
    lineHeight: 1.6,
  },
  content: {
    marginTop: 28,
  },
  userGrid: {
    display: 'grid',
    gridTemplateColumns: 'repeat(auto-fit, minmax(124px, 1fr))',
    gap: 10,
  },
  userButton: {
    minHeight: 136,
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 12,
    padding: 16,
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface)',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    transition: 'border-color 0.15s ease, background 0.15s ease',
  },
  userButtonActive: {
    borderColor: 'var(--accent)',
    background: 'var(--accent-soft)',
  },
  avatar: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    flexShrink: 0,
    border: '1px solid color-mix(in srgb, var(--accent) 26%, var(--divider-subtle))',
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
    fontWeight: 800,
  },
  userName: {
    maxWidth: '100%',
    overflow: 'hidden',
    color: 'var(--text)',
    fontSize: 15,
    fontWeight: 700,
    textAlign: 'center',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  profile: {
    display: 'flex',
    alignItems: 'center',
    gap: 14,
    padding: 14,
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface-subtle)',
  },
  profileMeta: {
    color: 'var(--text-muted)',
    fontSize: 13,
    fontWeight: 650,
  },
  pinRow: {
    display: 'flex',
    justifyContent: 'center',
    gap: 10,
    marginTop: 20,
  },
  pinField: {
    width: 54,
    height: 58,
    boxSizing: 'border-box',
    border: '1px solid var(--border)',
    borderRadius: 12,
    background: 'var(--surface)',
    color: 'var(--text)',
    caretColor: 'transparent',
    outline: 'none',
    fontFamily: 'inherit',
    fontSize: 24,
    fontWeight: 750,
    textAlign: 'center',
  },
  optionRow: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    flexWrap: 'wrap',
    gap: 12,
    marginTop: 20,
  },
  checkboxLabel: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 8,
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontSize: 14,
    fontWeight: 600,
  },
  checkbox: {
    width: 17,
    height: 17,
    margin: 0,
    accentColor: 'var(--accent)',
  },
  error: {
    marginTop: 14,
    padding: '10px 12px',
    border: '1px solid color-mix(in srgb, var(--danger) 36%, var(--divider-subtle))',
    borderRadius: 10,
    background: 'color-mix(in srgb, var(--danger) 10%, var(--surface))',
    color: 'var(--danger)',
    fontSize: 14,
    lineHeight: 1.45,
  },
  empty: {
    padding: '28px 20px',
    border: '1px dashed var(--border)',
    borderRadius: 14,
    background: 'var(--surface-subtle)',
    color: 'var(--text-muted)',
    fontSize: 14,
    lineHeight: 1.5,
    textAlign: 'center',
  },
  footer: {
    marginTop: 24,
    paddingTop: 18,
    borderTop: '1px solid var(--divider-subtle)',
    color: 'var(--text-faint)',
    fontSize: 12,
    fontWeight: 650,
    letterSpacing: 0.3,
    textAlign: 'center',
  },
  progress: {
    display: 'grid',
    gridTemplateColumns: 'repeat(3, minmax(0, 1fr))',
    gap: 8,
    marginTop: 24,
  },
  progressItem: {
    minWidth: 0,
    padding: '10px 8px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 10,
    background: 'var(--surface-subtle)',
    color: 'var(--text-faint)',
    fontSize: 12,
    fontWeight: 700,
    textAlign: 'center',
  },
  progressItemActive: {
    borderColor: 'color-mix(in srgb, var(--accent) 36%, var(--divider-subtle))',
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
  },
  technicalNote: {
    marginTop: 16,
    padding: '12px 14px',
    borderRadius: 10,
    background: 'var(--surface-subtle)',
    color: 'var(--text-muted)',
    fontSize: 13,
    lineHeight: 1.5,
  },
};

export const hybridMobileShellStyles: Record<string, React.CSSProperties> = {
  shell: {
    minHeight: '100dvh',
    boxSizing: 'border-box',
    paddingTop: 'env(safe-area-inset-top, 0px)',
    background: [
      'radial-gradient(circle at 12% 2%, color-mix(in srgb, var(--accent) 10%, transparent), transparent 28%)',
      'var(--bg)',
    ].join(', '),
    color: 'var(--text)',
    fontFamily: 'var(--font)',
  },
  header: {
    minHeight: 62,
    position: 'sticky',
    top: 'env(safe-area-inset-top, 0px)',
    zIndex: 20,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 12,
    boxSizing: 'border-box',
    padding: '10px 16px',
    borderBottom: '1px solid var(--divider-subtle)',
    background: 'color-mix(in srgb, var(--surface) 90%, transparent)',
    backdropFilter: 'blur(16px) saturate(1.1)',
  },
  brandLockup: {
    minWidth: 0,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
  },
  headerLogo: {
    width: 34,
    height: 34,
    flex: '0 0 auto',
    borderRadius: 10,
    boxShadow: 'var(--shadow-subtle)',
  },
  headerKicker: {
    color: 'var(--text-muted)',
    fontSize: 11,
    fontWeight: 750,
    letterSpacing: 1.1,
    lineHeight: 1,
    textTransform: 'uppercase',
  },
  headerBrand: {
    marginTop: 3,
    color: 'var(--text)',
    fontSize: 20,
    fontWeight: 800,
    letterSpacing: -0.45,
    lineHeight: 1,
  },
  userPill: {
    minWidth: 0,
    minHeight: 40,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    boxSizing: 'border-box',
    padding: '6px 10px 6px 7px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface-subtle)',
  },
  userAvatar: {
    width: 28,
    height: 28,
    flex: '0 0 auto',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: 9,
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
    fontSize: 12,
    fontWeight: 800,
  },
  userName: {
    maxWidth: 92,
    overflow: 'hidden',
    color: 'var(--text)',
    fontSize: 13,
    fontWeight: 700,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  userMeta: {
    marginTop: 1,
    color: 'var(--text-faint)',
    fontSize: 11,
    fontWeight: 600,
  },
  tabBar: {
    position: 'fixed',
    left: 0,
    right: 0,
    bottom: 0,
    zIndex: 50,
    display: 'grid',
    gridTemplateColumns: 'repeat(5, minmax(0, 1fr))',
    gap: 2,
    boxSizing: 'border-box',
    padding: '6px 8px calc(env(safe-area-inset-bottom, 0px) + 8px)',
    borderTop: '1px solid var(--divider-subtle)',
    background: 'color-mix(in srgb, var(--surface-raised) 94%, transparent)',
    boxShadow: '0 -10px 28px color-mix(in srgb, var(--overlay) 20%, transparent)',
    backdropFilter: 'blur(20px) saturate(1.15)',
  },
  tab: {
    minWidth: 0,
    minHeight: 56,
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 3,
    padding: '4px 2px',
    border: 'none',
    borderRadius: 12,
    background: 'transparent',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 13,
    fontWeight: 700,
  },
  tabActive: {
    color: 'var(--accent)',
  },
  tabIcon: {
    width: 38,
    height: 30,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: 10,
    color: 'inherit',
    fontSize: 24,
    lineHeight: 1,
  },
  tabIconActive: {
    background: 'var(--accent-soft)',
  },
  miniPlayer: {
    height: MOBILE_MINI_PLAYER_HEIGHT,
    position: 'fixed',
    left: 8,
    right: 8,
    bottom: `calc(env(safe-area-inset-bottom, 0px) + ${MOBILE_TAB_BAR_DOCK_HEIGHT}px)`,
    zIndex: 55,
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) auto',
    alignItems: 'stretch',
    overflow: 'hidden',
    border: '1px solid var(--border-strong)',
    borderRadius: 16,
    background: 'color-mix(in srgb, var(--surface-raised) 96%, transparent)',
    boxShadow: 'var(--shadow-raised)',
    backdropFilter: 'blur(18px) saturate(1.15)',
  },
  progressTrack: {
    height: 2,
    position: 'absolute',
    top: 0,
    left: 12,
    right: 12,
    overflow: 'hidden',
    borderRadius: 999,
    background: 'var(--surface-subtle)',
  },
  progressFill: {
    height: '100%',
    borderRadius: 999,
    background: 'var(--accent)',
  },
  miniSurface: {
    minWidth: 0,
    minHeight: 64,
    display: 'grid',
    gridTemplateColumns: '62px minmax(0, 1fr)',
    alignItems: 'center',
    padding: 0,
    border: 'none',
    background: 'transparent',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    textAlign: 'left',
  },
  miniArt: {
    width: 50,
    height: 50,
    marginLeft: 8,
    overflow: 'hidden',
    borderRadius: 11,
    background: 'var(--surface-subtle)',
    boxShadow: 'var(--shadow-subtle)',
  },
  miniArtImage: {
    width: '100%',
    height: '100%',
    display: 'block',
    objectFit: 'cover',
  },
  miniArtFallback: {
    width: '100%',
    height: '100%',
    display: 'block',
    background: 'linear-gradient(135deg, var(--accent-soft), var(--surface-subtle))',
  },
  miniMeta: {
    minWidth: 0,
    padding: '8px 6px 8px 4px',
  },
  miniTitle: {
    overflow: 'hidden',
    color: 'var(--text)',
    fontSize: 15,
    fontWeight: 800,
    letterSpacing: -0.1,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  miniArtist: {
    marginTop: 3,
    overflow: 'hidden',
    color: 'var(--text-muted)',
    fontSize: 12,
    fontWeight: 600,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  miniControls: {
    display: 'flex',
    alignItems: 'center',
    gap: 0,
    paddingRight: 5,
  },
  miniControl: {
    width: 44,
    minWidth: 44,
    height: 44,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: 0,
    border: 'none',
    borderRadius: 12,
    background: 'transparent',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 20,
  },
  miniRateActive: {
    color: 'var(--accent)',
  },
  miniPlay: {
    borderRadius: '50%',
    background: 'var(--accent)',
    color: 'var(--on-accent)',
    fontSize: 18,
  },
  miniControlDisabled: {
    cursor: 'not-allowed',
    opacity: 0.35,
  },
};

export const hybridMobileContentStyles: Record<string, React.CSSProperties> = {
  pageHeader: {
    display: 'grid',
    gap: 8,
    padding: '4px 0 2px',
  },
  eyebrow: {
    color: 'var(--accent)',
    fontSize: 12,
    fontWeight: 800,
    letterSpacing: 1.3,
    textTransform: 'uppercase',
  },
  pageTitle: {
    maxWidth: 320,
    margin: 0,
    color: 'var(--text)',
    fontSize: 30,
    fontWeight: 800,
    letterSpacing: -0.75,
    lineHeight: 1.08,
  },
  pageBody: {
    maxWidth: 330,
    margin: 0,
    color: 'var(--text-muted)',
    fontSize: 14,
    lineHeight: 1.55,
  },
  detailHero: {
    display: 'grid',
    gridTemplateColumns: '88px minmax(0, 1fr)',
    alignItems: 'center',
    gap: 14,
    padding: 12,
    border: '1px solid var(--divider-subtle)',
    borderRadius: 18,
    background: 'var(--surface)',
  },
  detailArtwork: {
    width: 88,
    height: 88,
    overflow: 'hidden',
    borderRadius: 16,
    background: 'var(--surface-subtle)',
    boxShadow: 'var(--shadow-subtle)',
  },
  detailTitle: {
    margin: 0,
    color: 'var(--text)',
    fontSize: 24,
    fontWeight: 800,
    letterSpacing: -0.55,
    lineHeight: 1.08,
  },
  detailMeta: {
    marginTop: 6,
    color: 'var(--text-muted)',
    fontSize: 12,
    fontWeight: 600,
    lineHeight: 1.45,
  },
  twoColumnGrid: {
    display: 'grid',
    gridTemplateColumns: 'repeat(2, minmax(0, 1fr))',
    gap: 14,
  },
  field: {
    width: '100%',
    minHeight: 52,
    boxSizing: 'border-box',
    padding: '0 15px',
    border: '1px solid var(--border)',
    borderRadius: 14,
    background: 'var(--surface)',
    color: 'var(--text)',
    fontFamily: 'inherit',
    fontSize: 17,
  },
  chipRow: {
    display: 'flex',
    gap: 7,
    margin: '0 -16px 4px',
    padding: '0 16px 6px',
    overflowX: 'auto',
  },
  chip: {
    minHeight: 44,
    flex: '0 0 auto',
    padding: '0 13px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 999,
    background: 'var(--surface)',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 13,
    fontWeight: 700,
    whiteSpace: 'nowrap',
  },
  chipActive: {
    borderColor: 'color-mix(in srgb, var(--accent) 34%, var(--divider-subtle))',
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
  },
  feedback: {
    padding: '14px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface-subtle)',
    color: 'var(--text-muted)',
    fontSize: 14,
    lineHeight: 1.5,
  },
  feedbackError: {
    borderColor: 'color-mix(in srgb, var(--danger) 36%, var(--divider-subtle))',
    background: 'color-mix(in srgb, var(--danger) 10%, var(--surface))',
    color: 'var(--danger)',
  },
  secondaryAction: {
    minHeight: 44,
    justifySelf: 'start',
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: '0 14px',
    border: '1px solid transparent',
    borderRadius: 11,
    background: 'var(--surface-subtle)',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 13,
    fontWeight: 700,
  },
  section: {
    display: 'grid',
    gap: 12,
  },
  sectionHeader: {
    minHeight: 44,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 12,
  },
  sectionTitle: {
    margin: 0,
    color: 'var(--text)',
    fontSize: 19,
    fontWeight: 800,
    letterSpacing: -0.25,
  },
  sectionAction: {
    minHeight: 44,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: '0 11px',
    border: 'none',
    borderRadius: 10,
    background: 'transparent',
    color: 'var(--accent)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 13,
    fontWeight: 750,
  },
  shelf: {
    display: 'flex',
    gap: 12,
    margin: '0 -16px',
    padding: '0 16px 5px',
    overflowX: 'auto',
    scrollSnapType: 'x proximity',
  },
  artworkCard: {
    minWidth: 0,
    flex: '0 0 136px',
    display: 'grid',
    alignContent: 'start',
    gap: 5,
    padding: 0,
    border: 'none',
    background: 'transparent',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    textAlign: 'left',
    scrollSnapAlign: 'start',
  },
  artworkFrame: {
    width: 136,
    height: 136,
    marginBottom: 3,
    overflow: 'hidden',
    borderRadius: 14,
    background: 'var(--surface-subtle)',
    boxShadow: 'var(--shadow-subtle)',
  },
  artworkImage: {
    width: '100%',
    height: '100%',
    display: 'block',
    objectFit: 'cover',
  },
  artworkFallback: {
    width: '100%',
    height: '100%',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    background: 'linear-gradient(135deg, var(--accent-soft), var(--surface-subtle))',
    color: 'var(--accent)',
    fontSize: 28,
    fontWeight: 800,
  },
  cardTitle: {
    minWidth: 0,
    overflow: 'hidden',
    color: 'var(--text)',
    fontSize: 14,
    fontWeight: 750,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  cardMeta: {
    minWidth: 0,
    overflow: 'hidden',
    color: 'var(--text-muted)',
    fontSize: 12,
    fontWeight: 600,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  list: {
    display: 'grid',
    gap: 6,
  },
  listRow: {
    width: '100%',
    minHeight: 66,
    display: 'grid',
    gridTemplateColumns: '48px minmax(0, 1fr) auto',
    alignItems: 'center',
    gap: 10,
    boxSizing: 'border-box',
    padding: '8px 8px 8px 10px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface)',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    textAlign: 'left',
  },
  listArtwork: {
    width: 48,
    height: 48,
    overflow: 'hidden',
    borderRadius: 11,
    background: 'var(--surface-subtle)',
  },
  listArtworkImage: {
    width: '100%',
    height: '100%',
    display: 'block',
    objectFit: 'cover',
  },
  listArtworkFallback: {
    width: '100%',
    height: '100%',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
    fontSize: 19,
    fontWeight: 800,
  },
  listMeta: {
    minWidth: 0,
  },
  listTitle: {
    display: 'block',
    overflow: 'hidden',
    color: 'var(--text)',
    fontSize: 15,
    fontWeight: 750,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  listSubtitle: {
    display: 'block',
    marginTop: 3,
    overflow: 'hidden',
    color: 'var(--text-muted)',
    fontSize: 12,
    fontWeight: 600,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  listBadge: {
    maxWidth: 76,
    padding: '4px 7px',
    overflow: 'hidden',
    borderRadius: 999,
    background: 'var(--surface-subtle)',
    color: 'var(--text-faint)',
    fontSize: 11,
    fontWeight: 700,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  empty: {
    display: 'grid',
    justifyItems: 'start',
    gap: 8,
    padding: '18px',
    border: '1px dashed var(--border)',
    borderRadius: 16,
    background: 'var(--surface-subtle)',
  },
  emptyTitle: {
    color: 'var(--text)',
    fontSize: 16,
    fontWeight: 750,
  },
  emptyBody: {
    margin: 0,
    color: 'var(--text-muted)',
    fontSize: 13,
    lineHeight: 1.5,
  },
  disabled: {
    cursor: 'not-allowed',
    opacity: 0.48,
  },
};

export const hybridMediaStyles: Record<string, React.CSSProperties> = {
  artworkFrame: {
    overflow: 'hidden',
    border: 'none',
    borderRadius: 16,
    background: 'var(--surface-subtle)',
    boxShadow: 'var(--shadow-subtle)',
  },
  listRow: {
    margin: '2px 12px',
    padding: '9px 12px',
    border: 'none',
    borderRadius: 10,
    background: 'transparent',
    boxShadow: 'none',
  },
  sidePanel: {
    borderLeft: '1px solid var(--divider-subtle)',
    background: 'var(--surface)',
    boxShadow: 'none',
  },
  emptyState: {
    border: '1px solid var(--divider-subtle)',
    borderRadius: 16,
    background: 'var(--surface)',
    boxShadow: 'none',
  },
  overlay: {
    background: 'var(--overlay)',
  },
  dialog: {
    border: '1px solid var(--border-strong)',
    borderRadius: 16,
    background: 'var(--surface-raised)',
    boxShadow: 'var(--shadow-raised)',
  },
};

export const hybridPlaylistStyles: Record<string, React.CSSProperties> = {
  root: {
    background: 'var(--bg)',
  },
  sidebar: {
    width: 232,
    borderRight: '1px solid var(--divider-subtle)',
    background: 'var(--bg)',
  },
  sidebarHeader: {
    padding: '20px 16px 14px',
    borderBottom: 'none',
  },
  sidebarItem: {
    width: 'calc(100% - 16px)',
    margin: '4px 8px 0',
    padding: '11px 12px',
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'transparent',
    transform: 'none',
  },
  sidebarItemActive: {
    borderColor: 'transparent',
    background: 'var(--accent-soft)',
    boxShadow: 'inset 3px 0 0 var(--accent)',
    transform: 'none',
  },
  statusPanel: {
    margin: '10px 16px',
    padding: '12px 14px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 12,
    background: 'var(--surface-subtle)',
  },
  crossfadePanel: {
    padding: '12px 28px',
    borderBottom: '1px solid var(--divider-subtle)',
    background: 'var(--surface)',
  },
};

export const hybridSettingsStyles: Record<string, React.CSSProperties> = {
  account: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: 4,
    borderRadius: 12,
    background: 'var(--surface-subtle)',
  },
  roleBadge: {
    padding: '4px 8px',
    borderRadius: 999,
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
    fontSize: 12,
    fontWeight: 750,
    textTransform: 'uppercase',
    letterSpacing: 0.5,
  },
  tabBar: {
    display: 'flex',
    gap: 3,
    marginBottom: 24,
    padding: 4,
    overflowX: 'auto',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 13,
    background: 'var(--surface-subtle)',
  },
  tab: {
    minHeight: 36,
    flex: '0 0 auto',
    padding: '8px 13px',
    border: 'none',
    borderRadius: 9,
    background: 'transparent',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 650,
    transition: 'background 0.12s ease, color 0.12s ease',
  },
  tabActive: {
    background: 'var(--surface-raised)',
    color: 'var(--accent)',
    boxShadow: 'var(--shadow-subtle)',
  },
  section: {
    paddingTop: 0,
  },
  sectionTitle: {
    marginBottom: 12,
    color: 'var(--text)',
    fontSize: 17,
    fontWeight: 750,
    letterSpacing: -0.1,
    textTransform: 'none',
  },
  panel: {
    marginBottom: 14,
    padding: '18px 20px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface)',
    boxShadow: 'none',
  },
  panelHeader: {
    display: 'flex',
    alignItems: 'flex-start',
    justifyContent: 'space-between',
    gap: 16,
    marginBottom: 16,
  },
  panelDescription: {
    maxWidth: 680,
    marginTop: 4,
    color: 'var(--text-muted)',
    fontSize: 13,
    lineHeight: 1.55,
  },
};

export const hybridAudioPanelStyles: Record<string, React.CSSProperties> = {
  popup: {
    overflow: 'hidden',
    border: '1px solid var(--border-strong)',
    borderRadius: 16,
    background: 'var(--surface-raised)',
    boxShadow: 'var(--shadow-raised)',
  },
  header: {
    minHeight: 48,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 12,
    padding: '10px 12px 10px 16px',
    borderBottom: '1px solid var(--divider-subtle)',
    background: 'var(--surface)',
  },
  title: {
    color: 'var(--text)',
    fontSize: 15,
    fontWeight: 750,
    letterSpacing: -0.1,
  },
  headerActions: {
    display: 'flex',
    alignItems: 'center',
    gap: 6,
  },
  list: {
    flex: 1,
    minHeight: 0,
    padding: 6,
    overflowY: 'auto',
  },
  listRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 9,
    marginBottom: 2,
    padding: '9px 8px 9px 10px',
    border: '1px solid transparent',
    borderRadius: 10,
    background: 'transparent',
    color: 'var(--text)',
  },
  listRowActive: {
    background: 'var(--accent-soft)',
    boxShadow: 'inset 3px 0 0 var(--accent)',
  },
  badge: {
    padding: '3px 8px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 999,
    background: 'var(--surface-subtle)',
    color: 'var(--text-muted)',
    fontSize: 12,
    fontWeight: 650,
    lineHeight: 1.2,
  },
  badgeAccent: {
    borderColor: 'transparent',
    background: 'var(--accent-soft)',
    color: 'var(--accent)',
  },
  body: {
    minHeight: 0,
    padding: 14,
    overflowY: 'auto',
  },
  empty: {
    padding: '40px 20px',
    color: 'var(--text-muted)',
    fontSize: 14,
    lineHeight: 1.5,
    textAlign: 'center',
  },
  fingerprint: {
    width: '100%',
    padding: '12px 14px 14px',
    border: '1px solid var(--divider-subtle)',
    borderRadius: 14,
    background: 'var(--surface-raised)',
    boxShadow: 'var(--shadow-raised)',
  },
  fingerprintHeader: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    paddingBottom: 8,
    borderBottom: '1px solid var(--divider-subtle)',
  },
  vinylDeck: {
    border: '1px solid var(--divider-subtle)',
    borderRadius: 18,
    background: 'var(--surface-subtle)',
    boxShadow: 'inset 0 1px 0 color-mix(in srgb, var(--text) 5%, transparent)',
  },
};

export const hybridPlayerStyles: Record<string, React.CSSProperties> = {
  bar: {
    height: DESKTOP_PLAYER_DOCK_HEIGHT,
    minHeight: DESKTOP_PLAYER_DOCK_HEIGHT,
    padding: '0 18px',
    background: 'color-mix(in srgb, var(--surface-dock) 88%, transparent)',
    backdropFilter: 'blur(16px) saturate(1.2)',
    borderTop: '1px solid var(--border)',
    boxShadow: '0 -10px 28px rgba(0,0,0,0.12)',
  },
  albumArtWrap: {
    width: 54,
    height: 54,
    borderRadius: 14,
    border: 'none',
    boxShadow: 'var(--shadow-subtle)',
  },
};
