import { useEffect, useState } from 'react';
import { api } from '../api';

/** How many of the library's songs can be matched, under the "Match the beat" switch. */
export default function BeatMatchReady() {
  const [percent, setPercent] = useState<number | null>(null);
  useEffect(() => {
    let active = true;
    api.crossfade.ready().then((ready) => { if (active) setPercent(ready.percent); }).catch(() => {});
    return () => { active = false; };
  }, []);
  if (percent == null) return null;
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13, color: 'var(--text-muted)', marginBottom: 8 }}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ color: 'var(--accent)', opacity: 0.85, flexShrink: 0 }}>
        <path d="M8 3h8l4 18H4L8 3z" /><path d="M12 15l6-9" /><path d="M6 15h12" />
      </svg>
      Ready for {percent} % of your library
    </div>
  );
}
