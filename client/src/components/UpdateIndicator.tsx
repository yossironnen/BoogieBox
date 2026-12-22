/**
 * Sidebar update notice (admins): a small icon on the BoogieBox logo row that opens a popup with
 * the release page link and "Skip this version" (quiet until a newer release is published).
 */

import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { UpdateNotice } from '../updates/updateNotice';

const POPUP_WIDTH = 300;
const EDGE = 8;

function UpdateArrowIcon({ size = 18 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ flexShrink: 0 }}>
      <circle cx="12" cy="12" r="9" /><path d="M12 16V8" /><path d="m8 12 4-4 4 4" />
    </svg>
  );
}

function SmallArrowIcon() {
  return (
    <svg width={11} height={11} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={3} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M12 19V5" /><path d="m5 12 7-7 7 7" />
    </svg>
  );
}

function ExternalLinkIcon() {
  return (
    <svg width={15} height={15} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M15 3h6v6" /><path d="M10 14 21 3" /><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
    </svg>
  );
}

function BellOffIcon() {
  return (
    <svg width={15} height={15} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M8.7 3A6 6 0 0 1 18 8a21 21 0 0 0 .6 5" /><path d="M17 17H3s3-2 3-9a4.7 4.7 0 0 1 .3-1.7" />
      <path d="M10.3 21a1.9 1.9 0 0 0 3.4 0" /><path d="m2 2 20 20" />
    </svg>
  );
}

function CloseIcon() {
  return (
    <svg width={16} height={16} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M18 6 6 18" /><path d="m6 6 12 12" />
    </svg>
  );
}

interface Props {
  notice: UpdateNotice;
  /** Collapsed sidebar: a badge on the logo corner, popup to the right. */
  collapsed: boolean;
  onSkip: (version: string) => void;
}

export default function UpdateIndicator({ notice, collapsed, onSkip }: Props) {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const popupRef = useRef<HTMLDivElement>(null);

  const close = useCallback(() => setOpen(false), []);

  useLayoutEffect(() => {
    if (!open || !buttonRef.current) {
      setPos(null);
      return;
    }
    const anchor = buttonRef.current.getBoundingClientRect();
    const left = collapsed ? anchor.right + 10 : anchor.left - 12;
    const top = collapsed ? anchor.top - 4 : anchor.bottom + 8;
    setPos({
      left: Math.max(EDGE, Math.min(left, window.innerWidth - POPUP_WIDTH - EDGE)),
      top: Math.max(EDGE, top),
    });
  }, [open, collapsed]);

  useEffect(() => {
    if (!open) return undefined;
    const onPointerDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (popupRef.current?.contains(target) || buttonRef.current?.contains(target)) return;
      close();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        close();
        buttonRef.current?.focus();
      }
    };
    document.addEventListener('mousedown', onPointerDown);
    document.addEventListener('keydown', onKey);
    window.addEventListener('resize', close);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      document.removeEventListener('keydown', onKey);
      window.removeEventListener('resize', close);
    };
  }, [open, close]);

  const skip = () => {
    close();
    onSkip(notice.version);
  };

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        data-testid="sidebar-update-button"
        aria-label={notice.title}
        title={notice.title}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
        style={{
          ...(collapsed ? S.badge : S.button),
          ...(open && !collapsed ? S.buttonOpen : {}),
        }}
      >
        {collapsed ? <SmallArrowIcon /> : (
          <>
            <UpdateArrowIcon />
            <span style={S.dot} aria-hidden="true" />
          </>
        )}
      </button>
      {open && createPortal(
        <div
          ref={popupRef}
          role="dialog"
          aria-label="Update available"
          data-testid="sidebar-update-popup"
          style={{ ...S.popup, left: pos?.left ?? 0, top: pos?.top ?? 0, visibility: pos ? 'visible' : 'hidden' }}
        >
          <div style={S.header}>
            <span style={S.headerIcon}><UpdateArrowIcon size={20} /></span>
            <div style={S.headerText}>
              <span style={S.title}>{notice.title}</span>
              <span style={S.detail}>{notice.action}</span>
            </div>
            <button type="button" aria-label="Close" onClick={close} style={S.close}>
              <CloseIcon />
            </button>
          </div>
          <div style={S.actions}>
            <a
              href={notice.url}
              target="_blank"
              rel="noopener noreferrer"
              data-testid="sidebar-update-link"
              onClick={close}
              style={S.primary}
            >
              <ExternalLinkIcon />
              Go to update page
            </a>
            <button type="button" data-testid="sidebar-update-skip" onClick={skip} style={S.secondary}>
              <BellOffIcon />
              Skip this version
            </button>
          </div>
          <span style={S.note}>Skipping hides this until a newer version is published.</span>
        </div>,
        document.body,
      )}
    </>
  );
}

const S: Record<string, React.CSSProperties> = {
  button: {
    position: 'absolute',
    right: 10,
    top: '50%',
    transform: 'translateY(-50%)',
    width: 30,
    height: 30,
    padding: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: 8,
    border: '1px solid color-mix(in srgb, var(--accent) 28%, transparent)',
    background: 'color-mix(in srgb, var(--accent) 9%, transparent)',
    color: 'var(--accent)',
    cursor: 'pointer',
  },
  buttonOpen: {
    borderColor: 'color-mix(in srgb, var(--accent) 60%, transparent)',
    background: 'color-mix(in srgb, var(--accent) 18%, transparent)',
  },
  dot: {
    position: 'absolute',
    top: 4,
    right: 4,
    width: 7,
    height: 7,
    borderRadius: '50%',
    background: 'var(--accent)',
    boxShadow: '0 0 0 2px var(--surface)',
  },
  badge: {
    position: 'absolute',
    top: 12,
    left: 'calc(50% + 11px)',
    width: 20,
    height: 20,
    padding: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: '50%',
    border: '2px solid var(--bg)',
    background: 'var(--surface)',
    color: 'var(--accent)',
    cursor: 'pointer',
  },
  popup: {
    position: 'fixed',
    zIndex: 9999,
    width: POPUP_WIDTH,
    boxSizing: 'border-box',
    padding: 16,
    display: 'flex',
    flexDirection: 'column',
    gap: 12,
    borderRadius: 12,
    background: 'var(--surface)',
    border: '1px solid var(--border)',
    boxShadow: '0 16px 40px rgba(0, 0, 0, 0.45)',
    color: 'var(--text)',
    fontFamily: 'inherit',
    letterSpacing: 'normal',
    textAlign: 'left',
  },
  header: { display: 'flex', gap: 10, alignItems: 'flex-start' },
  headerIcon: { color: 'var(--accent)', marginTop: 1, lineHeight: 0 },
  headerText: { display: 'flex', flexDirection: 'column', gap: 3, flex: 1, minWidth: 0 },
  title: { fontSize: 14, fontWeight: 700 },
  detail: { fontSize: 12, color: 'var(--text-muted)', lineHeight: 1.45 },
  close: {
    width: 24, height: 24, padding: 0, flexShrink: 0, display: 'flex', alignItems: 'center', justifyContent: 'center',
    border: 0, background: 'transparent', color: 'var(--text-muted)', cursor: 'pointer',
  },
  actions: { display: 'flex', flexDirection: 'column', gap: 6 },
  primary: {
    display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 8, height: 36, borderRadius: 8,
    background: 'var(--accent)', color: 'var(--on-accent, #fff)', fontSize: 13, fontWeight: 600, textDecoration: 'none',
  },
  secondary: {
    display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 8, height: 36, borderRadius: 8,
    border: '1px solid var(--border)', background: 'transparent', color: 'var(--text)', fontSize: 13, fontWeight: 500,
    fontFamily: 'inherit', cursor: 'pointer',
  },
  note: { fontSize: 11, color: 'var(--text-muted)', lineHeight: 1.4 },
};
