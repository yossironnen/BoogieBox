/**
 * Settings › Advanced › BoogieMix "Deep analysis setup" card. A real setup downloads 2–5 GB, so the setup and
 * status endpoints are answered in the browser (page.route): the card's states, buttons, progress and output.
 */

import type { Page, Route } from '@playwright/test'
import { expect, openApp, openSettingsTab, test } from '../../support/test.ts'

type Snapshot = {
  supported: boolean
  state: 'idle' | 'running' | 'succeeded' | 'failed' | 'cancelled'
  step: { index: number; total: number; key: string } | null
  startedAtMs: number | null
  finishedAtMs: number | null
  error: string | null
  exitCode: number | null
  lines: string[]
  installed: boolean
  freeBytes: number | null
  requiredBytes: number
}

const GB = 1024 ** 3

const snapshot = (over: Partial<Snapshot> = {}): Snapshot => ({
  supported: true, state: 'idle', step: null, startedAtMs: null, finishedAtMs: null, error: null, exitCode: null,
  lines: [], installed: false, freeBytes: 40 * GB, requiredBytes: 6 * GB, ...over,
})

const RUNNING = snapshot({
  state: 'running', step: { index: 4, total: 8, key: 'torch' }, startedAtMs: Date.now(),
  lines: ['##BB-STEP 4/8 torch', 'Collecting torch'],
})

/**
 * Answers the setup endpoints from `state` (the card's actions move it on) and sets the deep-analysis runtime
 * the card reads from the status endpoint (`ready` = PyTorch and Demucs load).
 */
async function mockSetup(page: Page, initial: Snapshot, runtime: { ready: boolean; gpu?: boolean }) {
  let state = initial
  const answer = (route: Route, body: Snapshot) => route.fulfill({ json: body })
  await page.route('**/api/boogiemix/deep-analysis/setup', (route) => answer(route, state))
  await page.route('**/api/boogiemix/deep-analysis/setup/install', (route) => { state = RUNNING; return answer(route, state) })
  await page.route('**/api/boogiemix/deep-analysis/setup/cancel', (route) => {
    state = snapshot({ state: 'cancelled', lines: RUNNING.lines })
    return answer(route, state)
  })
  await page.route('**/api/boogiemix/deep-analysis/setup/remove', (route) => {
    state = snapshot()
    runtime = { ready: false }
    return answer(route, state)
  })
  // Synthetic: the real status probes Python (slow), which isn't what these tests are about.
  await page.route('**/api/boogiemix/deep-analysis/status', (route) => route.fulfill({ json: deepStatus(runtime) }))
}

function deepStatus(runtime: { ready: boolean; gpu?: boolean }) {
  const component = (available: boolean) => ({ available, version: null, detail: null })
  return {
    enabled: runtime.ready,
    runtime: {
      pythonAvailable: runtime.ready, ffmpegAvailable: true, demucsCallable: runtime.ready, torchAvailable: runtime.ready,
      gpuAvailable: !!runtime.gpu, enabled: runtime.ready, details: [], missingCapabilities: [],
      summary: runtime.ready ? 'Deep analysis is ready.' : 'Deep analysis is not available.',
      python: component(runtime.ready), ffmpeg: component(true), demucs: component(runtime.ready),
      torch: component(runtime.ready), gpu: component(!!runtime.gpu),
    },
    queue: { pending: 0, running: 0, failed: 0, skipped: 0, done: 0 },
    cache: { analyzedTracks: 0, estimatedBytes: 0, oldestCreatedAt: null, newestCreatedAt: null },
    controls: { backgroundMode: 'off', pauseBackground: false },
  }
}

const card = (page: Page) => page.getByTestId('boogiemix-setup-card')
const status = (page: Page) => card(page).getByRole('status')

async function openCard(page: Page) {
  await openSettingsTab(page, 'Advanced')
  await card(page).scrollIntoViewIfNeeded()
  await expect(card(page).getByText('Deep analysis setup')).toBeVisible()
}

test.beforeEach(async ({ page }) => openApp(page))
test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

test('not installed: Install shows step progress and output; Cancel stops it', async ({ page }) => {
  await mockSetup(page, snapshot(), { ready: false })
  await openCard(page)
  await expect(status(page)).toHaveText('Not installed')
  await expect(card(page).getByText(/Needs 6 GB free · .* free now/)).toBeVisible()

  await card(page).getByRole('button', { name: 'Install' }).click()
  await expect(status(page)).toHaveText('Installing · step 4 of 8: Installing PyTorch (the largest download)')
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
  await mockSetup(page, snapshot({ state: 'failed', error: 'exit_code', exitCode: 3, lines: ['pip failed'] }), { ready: false })
  await openCard(page)
  await expect(status(page)).toHaveText('Setup failed')
  await expect(card(page).getByText('Setup stopped with an error (code 3).', { exact: false })).toBeVisible()
  await expect(card(page).getByRole('button', { name: 'Try again' })).toBeVisible()
})

test('ready with a GPU: Remove asks first and goes back to not installed', async ({ page }) => {
  await mockSetup(page, snapshot({ state: 'succeeded', installed: true }), { ready: true, gpu: true })
  await openCard(page)
  await expect(status(page)).toHaveText('Ready · GPU (CUDA)')
  await expect(card(page).getByRole('button', { name: 'Install' })).toHaveCount(0)

  await card(page).getByRole('button', { name: 'Remove', exact: true }).click()
  const confirm = page.getByRole('alertdialog')
  await expect(confirm.getByText('Remove deep analysis?')).toBeVisible()
  await confirm.getByRole('button', { name: 'Remove', exact: true }).click()
  await expect(status(page)).toHaveText('Not installed')
})

test('Linux: status only, with the install.sh hint', async ({ page }) => {
  await mockSetup(page, snapshot({ supported: false, freeBytes: null }), { ready: false })
  await openCard(page)
  await expect(card(page).getByText('sudo ./install.sh --with-boogiemix')).toBeVisible()
  await expect(card(page).getByRole('button', { name: /Install|Try again|Remove/ })).toHaveCount(0)
})
