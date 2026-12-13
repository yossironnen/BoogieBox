/**
 * Smaller feature surfaces: favourites, internet radio, themes, Subsonic switch, Activity, Home widgets.
 */

import { fixtureTrack } from '../../support/boogiemix.ts'
import {
  dock, expect, expectAudioPlaying, goTo, main, openAdvancedSection, openAlbum, openApp, openSettingsTab, test, trackRow, uniqueName,
} from '../../support/test.ts'

test.beforeEach(async ({ page }) => openApp(page))

test('favouriting a song shows it in Favourites', async ({ page }) => {
  await openAlbum(page, 'Aurora Static', 'Night Signals')
  const row = trackRow(page, 'Antenna Bloom')
  await row.hover()
  await row.getByRole('button', { name: 'More actions' }).click()
  await page.getByRole('button', { name: 'Add to Favourites' }).click()
  await goTo(page, 'Browse Music')
  await page.getByRole('group', { name: 'Browse by' }).getByRole('button', { name: /^Favourites/ }).click()
  await expect(main(page).getByText('Antenna Bloom', { exact: true })).toBeVisible()
})

test('internet radio station: add, edit, delete', async ({ page }) => {
  const name = uniqueName('E2E Radio')
  await goTo(page, 'Browse Music')
  await page.getByRole('group', { name: 'Browse by' }).getByRole('button', { name: /^Radio/ }).click()
  await main(page).getByRole('button', { name: 'Add station' }).click()
  const form = main(page).getByRole('form', { name: 'Add station' })
  await form.getByLabel('Name').fill(name)
  await form.getByLabel('Stream URL').fill('http://127.0.0.1:9/e2e-stream.mp3')
  await form.getByRole('button', { name: 'Save' }).click()
  await expect(main(page).getByRole('button', { name: `Play ${name}` })).toBeVisible()

  await main(page).getByRole('button', { name: `Edit ${name}` }).click()
  const edit = main(page).getByRole('form', { name: 'Edit station' })
  await edit.getByLabel('Name').fill(`${name} FM`)
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(main(page).getByRole('button', { name: `Play ${name} FM` })).toBeVisible()

  await main(page).getByRole('button', { name: `Delete ${name} FM` }).click()
  await page.getByRole('button', { name: /^Delete$/ }).last().click()
  await expect(main(page).getByRole('button', { name: `Play ${name} FM` })).toHaveCount(0)
})

test('theme mode switch persists across reloads', async ({ page }) => {
  await openSettingsTab(page, 'Appearance')
  const group = page.getByRole('group', { name: 'New design theme mode' })
  await group.getByRole('button', { name: 'Use light theme' }).click()
  await expect(group.getByRole('button', { name: 'Use light theme' })).toHaveAttribute('aria-pressed', 'true')
  await page.reload()
  await openSettingsTab(page, 'Appearance')
  await expect(group.getByRole('button', { name: 'Use light theme' })).toHaveAttribute('aria-pressed', 'true')
  await group.getByRole('button', { name: 'Use dark theme' }).click()
  await expect(group.getByRole('button', { name: 'Use dark theme' })).toHaveAttribute('aria-pressed', 'true')
})

test('vintage theme renders the shell', async ({ page }) => {
  await openSettingsTab(page, 'Appearance')
  const group = page.getByRole('group', { name: 'New design theme mode' })
  await group.getByRole('button', { name: 'Use vintage theme' }).click()
  await goTo(page, 'Home')
  await expect(main(page).getByText('Recent Albums')).toBeVisible()
  await goTo(page, 'Browse Music')
  await expect(page.getByRole('group', { name: 'Browse by' })).toBeVisible()
  await openSettingsTab(page, 'Appearance')
  await group.getByRole('button', { name: 'Use dark theme' }).click()
})

test('Subsonic API switch turns /rest on and off', async ({ page }) => {
  const ping = async () => (await (await page.request.get('/rest/ping?u=admin&p=x&v=1.16.1&c=e2e&f=json')).json())['subsonic-response']
  expect((await ping()).error?.message).toMatch(/turned off/)
  await openAdvancedSection(page, 'Subsonic apps')
  const toggle = page.getByRole('switch', { name: 'Enable Subsonic API' })
  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-checked', 'true')
  await expect.poll(async () => (await ping()).error?.message ?? 'ok').not.toMatch(/turned off/)
  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-checked', 'false')
  await expect.poll(async () => (await ping()).error?.message ?? '').toMatch(/turned off/)
})

test('Activity shows web playback while a track plays', async ({ page }) => {
  await openAlbum(page, 'The Velvet Owls', 'Paper Moons')
  await trackRow(page, 'Folded Orbit').getByRole('button', { name: 'Play', exact: true }).click()
  await expectAudioPlaying(page)
  await goTo(page, 'Activity')
  await expect(main(page).getByText('Folded Orbit').first()).toBeVisible({ timeout: 20_000 })
  await expect(dock(page)).toContainText('Folded Orbit')
})

test('Home leads with the last played album: open, Play album, Shuffle; View all opens Browse', async ({ page }) => {
  const played = await fixtureTrack(page, 'Antenna Bloom')
  expect((await page.request.post(`/api/tracks/${played.id}/played`)).ok()).toBe(true)
  // Home is the start view and already read the recently played list: load it again.
  await openApp(page)
  await goTo(page, 'Home')
  const hero = main(page).getByRole('region', { name: 'Continue listening' })
  await expect(hero.getByRole('button', { name: 'Night Signals' })).toBeVisible()
  await expect(hero).toContainText('Aurora Static')

  await hero.getByRole('button', { name: 'Play album' }).click()
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText('Aurora Static')
  await hero.getByRole('button', { name: 'Shuffle' }).click()
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText('Aurora Static')

  await hero.getByRole('button', { name: 'Night Signals' }).click()
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name: 'Night Signals' })).toBeVisible()
  await goTo(page, 'Home')
  // Browse was left on the album page: View all still lands on the Albums list.
  await main(page).getByRole('button', { name: 'View all' }).click()
  await expect(page.getByRole('group', { name: 'Browse by' })).toBeVisible()
  await expect(page.getByRole('group', { name: 'Browse by' }).getByRole('button', { name: 'Albums' })).toHaveAttribute('aria-pressed', 'true')
})

test('Home Let\'s Boogie! range pills and listening tabs', async ({ page }) => {
  await goTo(page, 'Home')
  const range = main(page).getByRole('radiogroup', { name: 'Boogie date range' })
  await range.getByRole('radio', { name: /last 7 days/ }).click()
  await expect(range.getByRole('radio', { name: /last 7 days/ })).toHaveAttribute('aria-checked', 'true')
  await expect(main(page).getByTestId('boogie-metrics')).toContainText('Listening time')
  const tabs = main(page).getByRole('tablist', { name: 'Playback activity views' })
  await tabs.getByRole('tab', { name: 'Most Played Artists' }).click()
  await expect(tabs.getByRole('tab', { name: 'Most Played Artists' })).toHaveAttribute('aria-selected', 'true')
  await expect(main(page).getByRole('button', { name: /^Open artist / }).first()).toBeVisible()
})

test('Home widgets reflect the library', async ({ page }) => {
  await goTo(page, 'Home')
  for (const album of ['Neon Tides', 'Night Signals', 'Quiet Hours', 'Paper Moons']) {
    await expect(main(page).getByRole('button', { name: `Play album ${album}`, exact: true })).toBeAttached()
  }
  await expect(main(page).getByRole('button', { name: 'Open genre Electronic' })).toBeVisible()
  await expect(main(page).getByRole('button', { name: 'New smart playlist from Electronic' })).toBeVisible()
})

test('Home genre card creates and plays a smart playlist', async ({ page }) => {
  const name = uniqueName('E2E Home Rock')
  await goTo(page, 'Home')
  await expect(main(page).getByText('Auto DJ')).toHaveCount(0)
  await main(page).getByRole('button', { name: 'New smart playlist from Rock' }).click()
  const dialog = page.getByRole('dialog', { name: 'New smart playlist' })
  await expect(dialog.getByRole('combobox', { name: 'Genre' })).toHaveValue('Rock')
  await dialog.getByLabel('Playlist name').fill(name)
  try {
    await dialog.getByRole('button', { name: 'Create and play' }).click()
    await expect(main(page).getByRole('status').filter({ hasText: `Created “${name}” and started playing.` })).toBeVisible()
    await expectAudioPlaying(page)
    await expect(main(page).getByRole('button', { name: `Play ${name}` })).toBeVisible()
  } finally {
    const list: { id: string; name: string }[] = await (await page.request.get('/api/playlists')).json()
    for (const playlist of list.filter(p => p.name === name)) await page.request.delete(`/api/playlists/${playlist.id}`)
  }
})

test('admin reads the server log in Settings → Logs', async ({ page, browser }) => {
  await openSettingsTab(page, 'Logs')
  const logs = page.getByRole('region', { name: 'Logs' })
  const lines = logs.getByTestId('log-lines')
  await expect(lines.getByText(/BoogieBox Rust server listening on/).first()).toBeVisible()
  await expect(logs.getByText(/^Showing \d+ lines · /)).toBeVisible()
  await expect(logs.getByRole('link', { name: 'Download' })).toHaveAttribute('href', /\/api\/admin\/logs\/server\/download$/)

  await logs.getByRole('button', { name: 'Errors' }).click()
  await expect(lines.getByText(/BoogieBox Rust server listening on/)).toHaveCount(0)
  await logs.getByRole('button', { name: 'All' }).click()
  await logs.getByRole('searchbox', { name: 'Search logs' }).fill('listening on')
  await expect(lines.getByText(/BoogieBox Rust server listening on/).first()).toBeVisible()

  const download = await page.request.get('/api/admin/logs/server/download')
  expect(download.status()).toBe(200)
  expect(await download.text()).toContain('listening on')

  // Signed out: no access.
  const anonymous = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  expect((await anonymous.request.get(new URL('/api/admin/logs', page.url()).toString())).status()).toBe(401)
  await anonymous.close()
})
