/**
 * The host's guest jukebox panel: QR code, requests to decide and guests. Shown in the desktop queue popup and in a
 * mobile sheet.
 */

import React, { useState } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { hybridAudioPanelStyles, hybridControlStyles } from '../hybridPreview';
import { ToggleSwitch } from '../components/settingsControls';
import { guestAddresses, guestLink } from './jukeboxAddress';
import { BlockIcon, CrossIcon, GuestIcon, JukeboxIcon, NoteIcon, PlayIcon, QrIcon, StopIcon, TickIcon } from './jukeboxIcons';
import type { JukeboxControls } from './useJukebox';

export const JUKEBOX_TITLE = 'Guest jukebox';
const NETWORK_HINT = 'Guests need to be on the same network. Some guest Wi-Fi networks block this.';

/** Opens the panel; counts the requests waiting for the host. */
export function JukeboxButton({ jukebox, onClick, style, iconSize = 16 }: {
  jukebox: JukeboxControls;
  onClick: () => void;
  style?: React.CSSProperties;
  iconSize?: number;
}) {
  const waiting = jukebox.open?.pending.length ?? 0;
  return (
    <button
      type="button"
      title={JUKEBOX_TITLE}
      aria-label={waiting ? `${JUKEBOX_TITLE}, ${waiting}` : JUKEBOX_TITLE}
      onClick={onClick}
      style={{ ...hybridControlStyles.iconButton, position: 'relative', ...style, ...(jukebox.open ? { color: 'var(--accent)' } : {}) }}
    >
      <JukeboxIcon size={iconSize} />
      {waiting ? <span style={S.count}>{waiting}</span> : null}
    </button>
  );
}

/** "Requested by Sam" in a queue row. */
export function RequestedBy({ name }: { name: string }) {
  return (
    <span style={S.requestedBy}>
      <GuestIcon size={12} />
      <span style={S.ellipsis}>Requested by {name}</span>
    </span>
  );
}

function IconAction({ label, title, size, danger, disabled, onClick, children }: {
  label: string;
  title: string;
  size: number;
  danger?: boolean;
  disabled?: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      title={title}
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      style={{ ...hybridControlStyles.iconButton, width: size, minWidth: size, height: size, ...(danger ? {} : { color: 'var(--accent)' }) }}
    >
      {children}
    </button>
  );
}

export default function JukeboxPanel({ jukebox, mobile = false }: { jukebox: JukeboxControls; mobile?: boolean }) {
  const [approveFirst, setApproveFirst] = useState(false);
  const [picked, setPicked] = useState<string | null>(null);
  const { open, code, busy, error } = jukebox;
  const approve = open ? open.approve : approveFirst;
  const addresses = open ? guestAddresses(window.location, open.urls) : [];
  const address = picked && addresses.includes(picked) ? picked : addresses[0];
  const size = mobile ? 44 : 32;
  const tall = mobile ? { minHeight: 46 } : {};

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 14, fontWeight: 500 }}>
      {open ? (
        <div style={S.qrBlock}>
          {code && address ? (
            <>
              <div style={S.qr}>
                <QRCodeSVG value={guestLink(address, code)} size={mobile ? 220 : 200} marginSize={4} title={JUKEBOX_TITLE} />
              </div>
              <div style={S.scan}>Scan to ask for songs</div>
              {addresses.length > 1 ? (
                <select
                  aria-label="Address"
                  value={address}
                  onChange={(event) => setPicked(event.target.value)}
                  style={{ ...hybridControlStyles.select, maxWidth: '100%', ...tall }}
                >
                  {addresses.map((url) => <option key={url} value={url}>{url.replace(/^https?:\/\//, '')}</option>)}
                </select>
              ) : null}
            </>
          ) : (
            <button type="button" disabled={busy} onClick={() => jukebox.start()} style={{ ...hybridControlStyles.tonalButton, ...tall }}>
              <QrIcon />
              Show QR code
            </button>
          )}
        </div>
      ) : null}
      <div style={S.hint}>{NETWORK_HINT}</div>

      {open?.pending.length ? (
        <ul aria-label="Requests" style={S.list}>
          {open.pending.map((request) => (
            <li key={request.id} style={S.row}>
              <NoteIcon size={18} style={S.rowIcon} />
              <span style={S.rowText}>
                <span style={S.rowTitle}>{request.song.title}</span>
                <span style={S.rowDetail}>{[request.song.artist, request.name].filter(Boolean).join(' · ')}</span>
              </span>
              <IconAction label={`Approve ${request.song.title}`} title="Approve" size={size} disabled={busy} onClick={() => jukebox.decide(request.id, true)}>
                <TickIcon />
              </IconAction>
              <IconAction label={`Decline ${request.song.title}`} title="Decline" size={size} danger disabled={busy} onClick={() => jukebox.decide(request.id, false)}>
                <CrossIcon />
              </IconAction>
            </li>
          ))}
        </ul>
      ) : null}

      {open?.guests.length ? (
        <ul aria-label="Guests" style={S.list}>
          {open.guests.map((guest) => (
            <li key={guest.id} style={S.row}>
              <GuestIcon size={18} style={S.rowIcon} />
              <span style={{ ...S.rowText, ...S.rowTitle }}>{guest.name}</span>
              {guest.waiting ? <span style={{ ...hybridAudioPanelStyles.badge, ...S.songs }}><NoteIcon size={12} />{guest.waiting}</span> : null}
              <IconAction label={`Block guest ${guest.name}`} title="Block guest" size={size} danger disabled={busy} onClick={() => jukebox.block(guest.id)}>
                <BlockIcon />
              </IconAction>
            </li>
          ))}
        </ul>
      ) : null}

      <div style={S.option}>
        <span>Approve each request</span>
        <ToggleSwitch
          checked={approve}
          ariaLabel="Approve each request"
          disabled={busy}
          onChange={() => { if (open) jukebox.setApprove(!approve); else setApproveFirst(!approve); }}
        />
      </div>
      {error ? <div role="alert" style={S.error}>{error}</div> : null}
      {open ? (
        <button type="button" disabled={busy} onClick={jukebox.end} style={{ ...hybridControlStyles.dangerButton, ...tall }}>
          <StopIcon />
          End jukebox
        </button>
      ) : (
        <button type="button" disabled={busy} onClick={() => jukebox.start(approveFirst)} style={{ ...hybridControlStyles.primaryButton, ...tall }}>
          <PlayIcon />
          Start
        </button>
      )}
    </div>
  );
}

const S: Record<string, React.CSSProperties> = {
  ellipsis: { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  count: {
    position: 'absolute',
    top: -4,
    right: -4,
    minWidth: 16,
    height: 16,
    padding: '0 4px',
    display: 'grid',
    placeItems: 'center',
    borderRadius: 999,
    background: 'var(--accent)',
    color: 'var(--on-accent, var(--on-accent-base, #fff))',
    fontSize: 11,
    fontWeight: 750,
    lineHeight: 1,
  },
  requestedBy: { display: 'flex', alignItems: 'center', gap: 4, minWidth: 0, fontSize: 12, color: 'var(--accent)' },
  qrBlock: { display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 10 },
  // Always dark on white: many cameras can't read an inverted code.
  qr: { padding: 0, borderRadius: 12, overflow: 'hidden', background: '#fff', lineHeight: 0 },
  scan: { fontSize: 15, fontWeight: 700, color: 'var(--text)' },
  hint: { fontSize: 13, lineHeight: 1.5, color: 'var(--text-muted)' },
  list: { display: 'flex', flexDirection: 'column', gap: 6, margin: 0, padding: 0, listStyle: 'none' },
  row: {
    display: 'flex',
    alignItems: 'center',
    gap: 9,
    padding: '7px 8px 7px 10px',
    border: '1px solid var(--divider-subtle, var(--border))',
    borderRadius: 10,
    background: 'var(--surface-subtle, var(--bg))',
  },
  rowIcon: { color: 'var(--accent)', opacity: 0.85 },
  rowText: { flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 2 },
  rowTitle: { fontSize: 14, fontWeight: 650, color: 'var(--text)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  rowDetail: { fontSize: 12, color: 'var(--text-muted)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  songs: { display: 'inline-flex', alignItems: 'center', gap: 4 },
  option: { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12, fontSize: 14, fontWeight: 600, color: 'var(--text)' },
  error: { fontSize: 13, color: 'var(--danger)' },
};
