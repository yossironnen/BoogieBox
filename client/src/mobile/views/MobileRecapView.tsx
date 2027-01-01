/** Listening recap on the phone, opened from Home; the desktop page is `recap/RecapView`. */
import React from 'react';
import { hybridMobileContentStyles } from '../../hybridPreview';
import { periodName, RECAP_TITLE } from '../../recap/recap';
import { RecapButtons, RecapContent, RecapMonths, RecapYears } from '../../recap/RecapParts';
import { useRecap, type RecapActions } from '../../recap/useRecap';
import { phase2 } from '../../uiPhase2';

export default function MobileRecapView({ onBack, ...actions }: RecapActions & { onBack: () => void }) {
  const state = useRecap(actions);
  return (
    <main style={{ ...phase2.mobilePage, ...S.page }}>
      <header style={hybridMobileContentStyles.pageHeader}>
        <button type="button" aria-label="Back" style={hybridMobileContentStyles.secondaryAction} onClick={onBack}>
          ← Back
        </button>
        <div style={hybridMobileContentStyles.eyebrow}>{RECAP_TITLE}</div>
        <div style={S.titleRow}>
          <h1 style={hybridMobileContentStyles.pageTitle}>{state.period ? periodName(state.period) : RECAP_TITLE}</h1>
          <div style={S.buttons}><RecapButtons state={state} phone /></div>
        </div>
      </header>
      <RecapYears state={state} style={S.scroller} chipStyle={S.chip} />
      <RecapMonths state={state} style={S.scroller} chipStyle={S.chip} />
      <RecapContent state={state} />
    </main>
  );
}

const S: Record<string, React.CSSProperties> = {
  page: { display: 'flex', flexDirection: 'column', gap: 16 },
  titleRow: { display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: 12 },
  buttons: { display: 'flex', gap: 8 },
  // One row that scrolls sideways to the edges of the screen.
  scroller: { flexWrap: 'nowrap', overflowX: 'auto', margin: '-4px -16px', padding: '4px 16px', scrollbarWidth: 'none' },
  chip: { flexShrink: 0, minHeight: 44 },
};
