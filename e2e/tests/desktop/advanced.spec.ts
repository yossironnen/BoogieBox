/**
 * Settings › Advanced: Match the beat under Transitions, and a BPM analysis run in progress (mocked: the fixture
 * library's own run is over too fast to catch).
 */

import { expect, main, openAdvancedSection, openApp, test } from '../../support/test.ts'

test.beforeEach(async ({ page }) => openApp(page))

test('Match the beat shows under Crossfade, says how much is ready, and is kept', async ({ page }) => {
  const setting = async () => (await (await page.request.get('/api/settings')).json()).crossfadeBeatMatch
  const matchTheBeat = main(page).getByRole('switch', { name: 'Match the beat' })
  const mode = (name: string) => main(page).getByRole('button', { name, exact: true })
  try {
    await openAdvancedSection(page, 'Transitions')
    await mode('Zero-gap').click()
    await expect(matchTheBeat).toHaveCount(0)
    await mode('Crossfade').click()
    await expect(matchTheBeat).not.toBeChecked()
    // The fixture library has no beat grids.
    await expect(main(page).getByText('Ready for 0 % of your library')).toBeVisible()
    await matchTheBeat.click()
    await expect(matchTheBeat).toBeChecked()
    await expect.poll(setting).toBe('true')

    await page.reload()
    await openAdvancedSection(page, 'Transitions')
    await expect(matchTheBeat).toBeChecked()
  } finally {
    await page.request.put('/api/settings', { data: { crossfadeMode: 'off', crossfadeBeatMatch: 'false' } })
  }
})

test('BPM analysis shows a run in progress and keeps a second one from starting', async ({ page }) => {
  const status = {
    enabled: true, backgroundEnabled: true, frequencyHours: 24, lastRun: null, nextRun: '2030-01-01T00:00:00Z',
    spotifyFallbackEnabled: false, totalTracks: 23, analyzedTracks: 9, missingTracks: 14,
    inProgress: true, activeRun: { processed: 5, analyzed: 4, skipped: 1, errors: 0 },
  }
  const run = main(page).getByRole('button', { name: 'Run BPM Analysis' })
  await page.route('**/api/bpm/status', (route) => route.fulfill({ json: status }))
  await openAdvancedSection(page, 'BPM analysis')
  await expect(main(page).getByText('Next run: Running now')).toBeVisible()
  await expect(main(page).getByText('In progress: 5 processed, 4 analyzed')).toBeVisible()
  await expect(run).toBeDisabled()

  // The real server, with no run going.
  await page.unrouteAll({ behavior: 'ignoreErrors' })
  await page.reload()
  await openAdvancedSection(page, 'BPM analysis')
  await expect(main(page).getByText(/^Coverage: \d+ analyzed/)).toBeVisible()
  await expect(run).toBeEnabled()
  await expect(main(page).getByText(/^In progress:/)).toHaveCount(0)
})
