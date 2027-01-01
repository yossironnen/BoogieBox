/**
 * Listening time as columns (months, hours of the day, decades). The line in the header names one column: the pointed
 * one, or the highest.
 */
import React, { useId, useState } from 'react';
import { formatHours, formatPlays, type RecapBar } from './recap';

export default function RecapChart({ title, icon, bars, name, tick }: {
  title: string;
  icon: React.ReactNode;
  bars: RecapBar[];
  /** Full name of a column ("August", "9 PM", "1980s"). */
  name: (key: number) => string;
  /** Axis label under a column; an empty string for none. */
  tick: (key: number) => string;
}) {
  const [pointed, setPointed] = useState<number | null>(null);
  const titleId = useId();
  const max = Math.max(1, ...bars.map((bar) => bar.seconds));
  const highest = bars.findIndex((bar) => bar.seconds === max);
  const shown = bars[pointed ?? highest];

  const onKeyDown = (event: React.KeyboardEvent) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!step) return;
    event.preventDefault();
    setPointed((at) => Math.max(0, Math.min(bars.length - 1, (at ?? highest) + step)));
  };

  return (
    <>
      <div style={S.head}>
        <h2 id={titleId} style={S.title}><span style={S.icon}>{icon}</span>{title}</h2>
        {shown && (
          <span style={S.readout} data-testid="recap-readout">
            {name(shown.key)} <strong style={S.value}>{formatHours(shown.seconds)}</strong> {formatPlays(shown.plays)}
          </span>
        )}
      </div>
      <div
        role="group"
        aria-labelledby={titleId}
        tabIndex={0}
        style={S.plot}
        onKeyDown={onKeyDown}
        onBlur={() => setPointed(null)}
        onPointerLeave={() => setPointed(null)}
      >
        {bars.map((bar, index) => (
          <div key={bar.key} style={S.column} aria-hidden="true" onPointerEnter={() => setPointed(index)}>
            <div style={S.band}>
              <div
                data-testid="recap-bar"
                style={{
                  ...S.bar,
                  height: bar.seconds > 0 ? `max(3px, ${(bar.seconds / max) * 100}%)` : 0,
                  opacity: pointed == null || pointed === index ? 1 : 0.5,
                }}
              />
            </div>
            <span style={S.tick}>{tick(bar.key)}</span>
          </div>
        ))}
      </div>
      <table style={S.hidden} aria-labelledby={titleId}>
        <tbody>
          {bars.map((bar) => (
            <tr key={bar.key}>
              <th scope="row">{name(bar.key)}</th>
              <td>{formatHours(bar.seconds)}</td>
              <td>{formatPlays(bar.plays)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

const S: Record<string, React.CSSProperties> = {
  head: { display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: '6px 12px' },
  title: { margin: 0, display: 'inline-flex', alignItems: 'center', gap: 8, fontSize: 16, color: 'var(--text)' },
  icon: { display: 'inline-flex', color: 'var(--accent)', opacity: 0.85 },
  readout: { fontSize: 13, color: 'var(--text-muted)' },
  value: { color: 'var(--text)', fontWeight: 700, margin: '0 4px' },
  plot: { display: 'flex', gap: 2, borderRadius: 6 },
  column: { flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 6 },
  band: {
    height: 120, display: 'flex', alignItems: 'flex-end', justifyContent: 'center', borderBottom: '1px solid var(--border)',
  },
  bar: {
    width: '100%', maxWidth: 24, borderRadius: '4px 4px 0 0', background: 'var(--accent)', transition: 'opacity 120ms ease',
  },
  // Labels may be wider than a narrow column; the neighbours without one leave the room.
  tick: {
    height: 16, display: 'flex', justifyContent: 'center', whiteSpace: 'nowrap', fontSize: 12, color: 'var(--text-muted)',
  },
  hidden: {
    position: 'absolute', width: 1, height: 1, overflow: 'hidden', clipPath: 'inset(50%)', whiteSpace: 'nowrap',
  },
};
