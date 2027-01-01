/**
 * Listening recap (desktop): what the signed-in user played in a year or a month. Opened from Home's "Let's Boogie!"
 * card. The phone page is `mobile/views/MobileRecapView`. See wip/year-recap-guest-jukebox-plan.md, part A.
 */
import React from 'react';
import CommandBar from '../components/CommandBar';
import { periodName, RECAP_TITLE } from './recap';
import { RecapIcon } from './recapIcons';
import { RecapButtons, RecapContent, RecapMonths, RecapYears } from './RecapParts';
import { useRecap, type RecapActions } from './useRecap';

export default function RecapView(actions: RecapActions) {
  const state = useRecap(actions);
  return (
    <div style={S.root}>
      <CommandBar watermark="Recap" style={S.bar} actions={<RecapButtons state={state} />}>
        <RecapYears state={state} />
      </CommandBar>
      <div style={S.body}>
        <header style={S.header}>
          <h1 style={S.h1}><span style={S.icon}><RecapIcon size={22} /></span>{RECAP_TITLE}</h1>
          {state.period && <span style={S.period}>{periodName(state.period)}</span>}
        </header>
        <RecapMonths state={state} />
        <RecapContent state={state} />
      </div>
    </div>
  );
}

const S: Record<string, React.CSSProperties> = {
  root: { flex: 1, display: 'flex', flexDirection: 'column', minHeight: 0, overflow: 'hidden' },
  bar: { padding: '8px 28px' },
  body: {
    flex: 1, minHeight: 0, overflowY: 'auto', padding: '20px 28px 28px', display: 'flex', flexDirection: 'column', gap: 16,
  },
  header: { display: 'flex', flexWrap: 'wrap', alignItems: 'baseline', gap: '4px 14px' },
  h1: { margin: 0, display: 'inline-flex', alignItems: 'center', gap: 10, fontSize: 24, color: 'var(--text)' },
  period: { fontSize: 18, color: 'var(--text-muted)' },
  icon: { display: 'inline-flex', flexShrink: 0, color: 'var(--accent)', opacity: 0.85 },
};
