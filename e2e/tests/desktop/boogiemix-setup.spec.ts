/**
 * Settings › Advanced › BoogieMix "Deep Analysis 2.0" card. A real setup downloads 2–5 GB, so the setup and
 * status endpoints are answered in the browser (page.route): the card's states, buttons, progress and output,
 * the sound model row, the sound profile count and the beat tracking warning.
 */

import type { Page, Route } from '@playwright/test'
import { deepStatus, type DeepRuntime } from '../../support/boogiemix.ts'
import { expect, openAdvancedSection, openApp, test } from '../../support/test.ts'

type Snapshot = {
  supported: boolean
  state: 'idle' | 'running' | 'succeeded' | 'failed' | 'cancelled'
  kind: 'full' | 'sound_model' | null
  step: { index: number; total: number; key: string } | null
  stepPercent: number | null
  startedAtMs: number | null
  finishedAtMs: number | null
  error: string | null
  exitCode: number | null
  lines: string[]
  installed: boolean
  freeBytes: number | null
  requiredBytes: number
  soundModel: 'ready' | 'missing'
  soundModelRequiredBytes: number
}

const GB = 1024 ** 3

const snapshot = (over: Partial<Snapshot> = {}): Snapshot => ({
  supported: true, state: 'idle', kind: null, step: null, stepPercent: null, startedAtMs: null, finishedAtMs: null,
  error: null, exitCode: null, lines: [], installed: false, freeBytes: 40 * GB, requiredBytes: 6 * GB,
  soundModel: 'missing', soundModelRequiredBytes: 400_000_000, ...over,
})

const RUNNING = snapshot({
  state: 'running', kind: 'full', step: { index: 4, total: 9, key: 'torch' }, stepPercent: 30, startedAtMs: Date.now(),
  lines: ['##BB-STEP 4/9 torch', 'Collecting torch'],
})

const INSTALLED = snapshot({ state: 'succeeded', kind: 'full', installed: true })

const SOUND_MODEL_RUNNING = snapshot({
  ...INSTALLED, state: 'running', kind: 'sound_model', step: { index: 1, total: 1, key: 'sound_model' }, stepPercent: 40,
  lines: ['Downloaded 131 of 327 MB'],
})

/**
 * Answers the setup endpoints from `state` (the card's actions move it on) and sets the deep-analysis runtime
 * the card reads from the status endpoint (`ready` = PyTorch and Demucs load).
 */
async function mockSetup(page: Page, initial: Snapshot, runtime: DeepRuntime) {
  let state = initial
  const answer = (route: Route, body: Snapshot) => route.fulfill({ json: body })
  await page.route('**/api/boogiemix/deep-analysis/setup', (route) => answer(route, state))
  await page.route('**/api/boogiemix/deep-analysis/setup/install', (route) => { state = RUNNING; return answer(route, state) })
  await page.route('**/api/boogiemix/deep-analysis/setup/sound-model', (route) => {
    state = SOUND_MODEL_RUNNING
    return answer(route, state)
  })
  await page.route('**/api/boogiemix/deep-analysis/setup/cancel', (route) => {
    state = state.kind === 'sound_model'
      ? snapshot({ ...INSTALLED, state: 'cancelled', kind: 'sound_model', lines: SOUND_MODEL_RUNNING.lines })
      : snapshot({ state: 'cancelled', kind: 'full', lines: RUNNING.lines })
    return answer(route, state)
  })
  await page.route('**/api/boogiemix/deep-analysis/setup/remove', (route) => {
    state = snapshot()
    runtime = { ready: false }
    return answer(route, state)
  })
  // Synthetic: the real status probes Python (slow), which isn't what these tests are about. `*`: Settings asks
  // with `?remaining=true`.
  await page.route('**/api/boogiemix/deep-analysis/status*', (route) => route.fulfill({ json: deepStatus(runtime) }))
}

const card = (page: Page) => page.getByTestId('boogiemix-setup-card')
const status = (page: Page) => card(page).getByRole('status').first()
const soundRow = (page: Page) => card(page).getByTestId('boogiemix-sound-model')

async function openCard(page: Page) {
  await openAdvancedSection(page, 'BoogieMix')
  await card(page).scrollIntoViewIfNeeded()
  await expect(card(page).getByText('Deep Analysis 2.0', { exact: true })).toBeVisible()
}

test.beforeEach(async ({ page }) => openApp(page))
test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

test('not installed: Install shows step progress and output; Cancel stops it', async ({ page }) => {
  await mockSetup(page, snapshot(), { ready: false })
  await openCard(page)
  await expect(status(page)).toHaveText('Not installed')
  // Background mode off: no remaining count.
  await expect(page.getByText(/tracks in your collection · 0 already analyzed$/)).toBeVisible()
  await expect(card(page).getByText(/Needs 6 GB free · .* free now/)).toBeVisible()
  // The sound model row waits until deep analysis works.
  await expect(soundRow(page)).toHaveCount(0)

  await card(page).getByRole('button', { name: 'Install' }).click()
  await expect(status(page)).toHaveText('Installing · step 4 of 9: Installing PyTorch (the largest download)')
  await expect(card(page).getByRole('progressbar', { name: 'Setup progress' })).toBeVisible()
  await card(page).getByRole('button', { name: 'Show setup output' }).click()
  await expect(card(page).getByTestId('boogiemix-setup-output')).toContainText('Collecting torch')

  await card(page).getByRole('button', { name: 'Cancel', exact: true }).click()
  const confirm = page.getByRole('alertdialog')
  await expect(confirm.getByText('Cancel setup?')).toBeVisible()
  await confirm.getByRole('button', { name: 'Cancel setup' }).click()
  await expect(status(page)).toHaveText('Setup cancelled')
  await expect(card(page).getByRole('button', { name: 'Install' })).toBeVisible()
})

test('failed: the reason and Try again', async ({ page }) => {
  await mockSetup(page, snapshot({ state: 'failed', kind: 'full', error: 'exit_code', exitCode: 3, lines: ['pip failed'] }), { ready: false })
  await openCard(page)
  await expect(status(page)).toHaveText('Setup failed')
  await expect(card(page).getByText('Setup stopped with an error (code 3).', { exact: false })).toBeVisible()
  await expect(card(page).getByRole('button', { name: 'Try again' })).toBeVisible()
})

test('ready with a GPU: Remove asks first and goes back to not installed', async ({ page }) => {
  await mockSetup(page, INSTALLED, { ready: true, gpu: true })
  await openCard(page)
  await expect(status(page)).toHaveText('Ready · GPU (CUDA)')
  await expect(card(page).getByRole('button', { name: 'Install' })).toHaveCount(0)

  await card(page).getByRole('button', { name: 'Remove', exact: true }).click()
  const confirm = page.getByRole('alertdialog')
  await expect(confirm.getByText('Remove deep analysis?')).toBeVisible()
  await confirm.getByRole('button', { name: 'Remove', exact: true }).click()
  await expect(status(page)).toHaveText('Not installed')
})

test('sound model: Download shows its progress, Cancel stops it without asking', async ({ page }) => {
  await mockSetup(page, INSTALLED, { ready: true })
  await openCard(page)
  await expect(soundRow(page).getByRole('status')).toHaveText('Sound model not downloaded')

  await soundRow(page).getByRole('button', { name: 'Download' }).click()
  await expect(soundRow(page).getByRole('status')).toHaveText('Download the sound model (327 MB)')
  await expect(soundRow(page).getByRole('progressbar', { name: 'Sound model progress' })).toBeVisible()
  // Deep analysis itself stays ready while only the model downloads.
  await expect(status(page)).toHaveText('Ready · CPU only')

  await soundRow(page).getByRole('button', { name: 'Cancel', exact: true }).click()
  await expect(page.getByRole('alertdialog')).toHaveCount(0)
  await expect(soundRow(page).getByRole('status')).toHaveText('Sound model not downloaded')
  await expect(soundRow(page).getByRole('button', { name: 'Download' })).toBeVisible()
})

test('sound model ready: the sound profile count', async ({ page }) => {
  await mockSetup(page, snapshot({ ...INSTALLED, soundModel: 'ready' }), { ready: true })
  await page.route('**/api/boogiemix/sound-profiles/status', (route) => route.fulfill({
    json: { modelReady: true, profiled: 1234, total: 5678, running: true, failed: 0, paused: false, hold: null },
  }))
  await openCard(page)
  await expect(soundRow(page).getByRole('status')).toHaveText('Sound model ready')
  await expect(soundRow(page).getByRole('button', { name: 'Download' })).toHaveCount(0)
  await expect(card(page).getByTestId('sound-profiles-progress')).toHaveText('1,234 of 5,678 tracks have a sound profile')
})

test('beat tracking warning: the cause and how many tracks', async ({ page }) => {
  await mockSetup(page, INSTALLED, { ready: true, beatGrid: { problem: 'ffmpeg_missing', tracks: 12 } })
  await openCard(page)
  const warning = card(page).getByTestId('beat-grid-warning')
  await expect(warning).toContainText("Beat tracking isn't working")
  await expect(warning).toContainText(
    "The analysis worker can't find FFmpeg. 12 tracks analysed without beat grids. Mixes use track BPM instead.",
  )
})

test('background mode on: how many tracks are left to analyze', async ({ page }) => {
  await mockSetup(page, INSTALLED, { ready: true })
  const asked: string[] = []
  // Registered after mockSetup, so it answers first.
  await page.route('**/api/boogiemix/deep-analysis/status*', (route) => {
    asked.push(new URL(route.request().url()).search)
    return route.fulfill({
      json: {
        ...deepStatus({ ready: true }),
        controls: { backgroundMode: 'all_music', pauseBackground: false },
        cache: { analyzedTracks: 7, estimatedBytes: 0, oldestCreatedAt: null, newestCreatedAt: null },
        backgroundRemaining: 35487,
      },
    })
  })
  await openCard(page)
  await expect(page.getByText(/tracks in your collection · 7 already analyzed · 35,487 left to analyze$/)).toBeVisible()
  expect(asked).toContain('?remaining=true')
})

test('Linux: status only, with the install.sh hint', async ({ page }) => {
  await mockSetup(page, snapshot({ supported: false, freeBytes: null }), { ready: false })
  await openCard(page)
  await expect(card(page).getByText('sudo ./install.sh --with-boogiemix')).toBeVisible()
  await expect(card(page).getByRole('button', { name: /Install|Try again|Remove/ })).toHaveCount(0)
})
