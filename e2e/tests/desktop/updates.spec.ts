/**
 * The daily update check against the mock GitHub releases feed (support/providers.ts, never real GitHub):
 * Settings › About "Updates" card and the admin sidebar notice for a newer release, "Up to date", an unreachable
 * feed and the switch. Every test leaves the feed on `current` with a fresh check, so no notice leaks into later specs.
 */

import type { Page } from '@playwright/test'
import { MOCK_NEWER_RELEASE, clearProviderRequests, providerRequests, setUpdateFeed, type UpdateFeedMode } from '../../support/providers.ts'
import { expect, openApp, openSettingsTab, test } from '../../support/test.ts'

const card = (page: Page) => page.getByTestId('about-updates')

async function openUpdatesCard(page: Page) {
  await openSettingsTab(page, 'About')
  await expect(card(page).getByRole('switch', { name: 'Check for updates' })).toBeVisible()
}

async function checkNow(page: Page) {
  await card(page).getByRole('button', { name: 'Check now' }).click()
  await expect(card(page).getByText('Checking…')).toHaveCount(0)
}

/** Puts the feed back on the current version and refreshes the cached result. */
async function resetFeed(page: Page, mode: UpdateFeedMode = 'current') {
  await setUpdateFeed(mode)
  await page.request.put('/api/settings', { data: { updateCheckEnabled: 'true' } })
  expect((await page.request.post('/api/admin/updates/check')).ok()).toBe(true)
}

test.beforeEach(async ({ page }) => openApp(page))
test.afterEach(async ({ page }) => resetFeed(page))

test('a newer release shows on the About card and in the sidebar', async ({ page }) => {
  await setUpdateFeed('newer')
  await openUpdatesCard(page)
  await checkNow(page)
  const notice = page.getByTestId('about-update-notice')
  await expect(notice).toContainText(`BoogieBox ${MOCK_NEWER_RELEASE.version} is available. Update the server.`)
  await expect(notice).toHaveAttribute('href', MOCK_NEWER_RELEASE.url)

  await page.reload()
  const sidebar = page.getByTestId('sidebar-update-notice')
  await expect(sidebar).toBeVisible()
  await expect(sidebar).toHaveAttribute('href', MOCK_NEWER_RELEASE.url)
})

test('the current release reads "Up to date" and shows no sidebar notice', async ({ page }) => {
  await setUpdateFeed('current')
  await openUpdatesCard(page)
  await checkNow(page)
  await expect(card(page).getByText('Up to date.')).toBeVisible()
  await expect(card(page).getByText(/^Last checked /)).toBeVisible()
  await expect(page.getByTestId('sidebar-update-notice')).toHaveCount(0)
})

test('switched off: no request to GitHub and Check now is disabled', async ({ page }) => {
  await openUpdatesCard(page)
  const toggle = card(page).getByRole('switch', { name: 'Check for updates' })
  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-checked', 'false')
  await expect(card(page).getByText('Update checks are off.')).toBeVisible()
  await expect(card(page).getByRole('button', { name: 'Check now' })).toBeDisabled()

  await clearProviderRequests()
  expect((await page.request.post('/api/admin/updates/check')).status()).toBe(409)
  expect((await providerRequests()).filter(r => r.url.startsWith('/gh/'))).toEqual([])

  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-checked', 'true')
})

test.describe('feed unreachable', () => {
  // "Check now" answers 502 by design when GitHub can't be reached.
  test.use({ allowServerErrors: true })

  test('an unreachable feed reports the error and keeps the cached result', async ({ page }) => {
    await resetFeed(page)
    await setUpdateFeed('unreachable')
    await openUpdatesCard(page)
    await checkNow(page)
    await expect(card(page).getByText(/^Error: /)).toBeVisible()
    await page.reload()
    await openUpdatesCard(page)
    await expect(card(page).getByText('Up to date.')).toBeVisible()
  })
})
