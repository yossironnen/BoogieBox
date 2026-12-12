/**
 * App shell: every top-level view and Settings tab renders without errors, and the build reports the
 * expected version.
 */

import { ALBUM_COUNT, ARTISTS, TRACK_COUNT } from '../../support/library.ts'
import { appVersion } from '../../support/paths.ts'
import { expect, goTo, main, openApp, openSettingsTab, test } from '../../support/test.ts'

test.beforeEach(async ({ page }) => openApp(page))

test('sidebar shows the version the server reports', async ({ page, request }) => {
  const status = await (await request.get('/api/system/status')).json()
  await expect(page.getByText(`v${status.version}`, { exact: true })).toBeVisible()
  if (process.env.BOOGIEBOX_E2E_SERVER_EXE === undefined && status.version !== appVersion()) {
    test.info().annotations.push({ type: 'warning', description: `Testing ${status.version}; VERSION is ${appVersion()}` })
  }
})

const VIEWS = [
  { view: 'Home', expectText: 'Recent Albums' },
  { view: 'Search', expectRole: ['textbox', 'Search titles, artists, albums...'] },
  { view: 'Browse Music', expectRole: ['group', 'Browse by'] },
  { view: 'Playlists', expectRole: ['textbox', 'Search playlists'] },
  { view: 'Mixes', expectRole: ['textbox', 'Search mixes or playlists…'] },
  { view: 'Activity', expectRole: ['tablist', 'Filter activity'] },
] as const

for (const entry of VIEWS) {
  test(`${entry.view} view renders`, async ({ page }) => {
    await goTo(page, entry.view)
    if ('expectText' in entry) await expect(main(page).getByText(entry.expectText).first()).toBeVisible()
    else await expect(main(page).getByRole(entry.expectRole[0], { name: entry.expectRole[1] })).toBeVisible()
  })
}

test('Home has the BoogieBox command bar above its widgets', async ({ page }) => {
  await goTo(page, 'Home')
  const bar = main(page).locator('[data-command-bar="boogiebox"]')
  await expect(bar).toBeVisible()
  await expect(bar).toContainText('BoogieBox')
})

for (const tab of ['Appearance', 'Playback', 'Connected apps', 'Libraries', 'Scanning', 'Integrations', 'Users', 'Advanced', 'Logs', 'About']) {
  test(`Settings → ${tab} renders`, async ({ page }) => {
    await openSettingsTab(page, tab)
    await expect(page.getByRole('tab', { name: tab, exact: true })).toHaveAttribute('aria-selected', 'true')
  })
}

test('Settings groups its sections and finds a setting from the search box', async ({ page }) => {
  await openSettingsTab(page, 'Appearance')
  const tabs = page.getByRole('tablist', { name: 'Settings sections' })
  await expect(tabs).toHaveAttribute('aria-orientation', 'vertical')
  for (const group of ['Personal', 'Server', 'System']) await expect(tabs.getByText(group, { exact: true })).toBeVisible()
  await expect(page.locator('[data-command-bar="settings"]').getByTestId('command-bar-watermark')).toHaveText('Settings')

  const search = page.getByRole('combobox', { name: 'Search settings' })
  await search.fill('crossfade')
  await page.getByRole('listbox', { name: 'Matching settings' }).getByRole('option', { name: /Track transitions/ }).click()
  await expect(page.getByRole('tab', { name: 'Advanced', exact: true })).toHaveAttribute('aria-selected', 'true')
  await expect(page.locator('#advanced-transitions')).toBeInViewport()
  await expect(search).toHaveValue('')

  await search.fill('vinyl')
  await search.press('Enter')
  await expect(page.getByRole('tab', { name: 'Playback', exact: true })).toHaveAttribute('aria-selected', 'true')
  await expect(page.getByRole('region', { name: 'Vinyl Mode' })).toBeInViewport()
})

test('sidebar can collapse and expand', async ({ page }) => {
  await page.getByRole('button', { name: 'Collapse left menu' }).click()
  await page.getByRole('button', { name: /Expand left menu/ }).click()
  await expect(page.getByRole('button', { name: 'Collapse left menu' })).toBeVisible()
})

test('library totals and status indicators are shown', async ({ page }) => {
  const totals = new RegExp(`^Library totals: ${TRACK_COUNT} tracks, ${ARTISTS.length} artists, ${ALBUM_COUNT} albums`)
  await expect(page.getByRole('group', { name: totals })).toBeVisible()
  await expect(page.getByRole('img', { name: 'Library scan: Idle' })).toBeVisible()
  await expect(page.getByRole('button', { name: /^Activity · / })).toBeVisible()
})
