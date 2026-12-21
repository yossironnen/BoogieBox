/**
 * Metadata sources (ADR-0016) against the mock providers (support/providers.ts): the Integrations tab's Metadata
 * area (free optional keys, Source order with its Automatic/Custom order and "Not set up" sources, folded provider
 * usage) above Listening history, a saved key making unfinished albums due again, the album details pass (a label from MusicBrainz, shown as
 * "From MusicBrainz" in the album's Edit view, and the progress line), Refresh Metadata Apply caching the picked
 * result's Cover Art Archive cover, covers for albums whose files have none, and TheAudioDB in the artist photo picker.
 */

import type { Page } from '@playwright/test'
import { MOCK, clearProviderRequests, providerRequests } from '../../support/providers.ts'
import { expect, goTo, main, openAlbum, openApp, openArtist, openSettingsTab, test } from '../../support/test.ts'

const ORDER_SETTING = 'metadataProviderOrder'

test.beforeEach(async ({ page }) => {
  // Refresh Metadata shows Cover Art Archive thumbnails straight from the browser; keep the run offline.
  await page.route('https://coverartarchive.org/**', (route) => route.abort())
  await openApp(page)
})

/** The album details pass runs in the metadata scheduler, which a finished scan wakes; MusicBrainz requests are
 * paced 1.1 s apart and the pass shares them with artist and track lookups. Wait for it to give `album` its label. */
async function waitForLabel(page: Page, artist: string, album: string, label: string) {
  const artists = await (await page.request.get('/api/artists')).json() as Array<{ id: string; name: string }>
  const artistId = artists.find((a) => a.name === artist)?.id
  expect(artistId).toBeTruthy()
  const albums = await (await page.request.get(`/api/artists/${artistId}/albums`)).json() as Array<{ id: string; title: string }>
  const albumId = albums.find((a) => a.title === album)?.id
  expect(albumId).toBeTruthy()
  await expect.poll(async () => {
    const detail = await (await page.request.get(`/api/albums/${albumId}`)).json() as { label?: string }
    return detail.label
  }, { timeout: 150_000, intervals: [2_000] }).toBe(label)
}

test('Settings › Integrations: Metadata first with free optional keys, Listening history below', async ({ page }) => {
  await openSettingsTab(page, 'Integrations')
  const metadata = main(page).getByRole('heading', { name: 'Metadata', exact: true })
  const listening = main(page).getByRole('heading', { name: /^Listening history/ })
  await expect(metadata).toBeVisible()
  await expect(listening).toBeVisible()
  const [top, below] = await Promise.all([metadata.boundingBox(), listening.boundingBox()])
  expect(top!.y).toBeLessThan(below!.y)
  await expect(main(page).getByText('Free key', { exact: true })).toHaveCount(2)
  await expect(main(page).getByText('Free account', { exact: true })).toBeVisible()
  await expect(main(page).getByRole('link', { name: /Get a free token/ })).toHaveAttribute('href', 'https://www.discogs.com/settings/developers')
  await expect(main(page).getByRole('link', { name: /Get free keys/ })).toHaveAttribute('href', 'https://developer.spotify.com/dashboard')
  await expect(main(page).locator('#integration-discogs').getByText('Not set up', { exact: true })).toBeVisible()
  await expect(main(page).getByText(/Artist Images/)).toHaveCount(0)

  const usage = main(page).getByRole('button', { name: /Provider usage/ })
  await expect(usage).toHaveAttribute('aria-expanded', 'false')
  await expect(main(page).getByRole('button', { name: 'Refresh provider usage' })).toHaveCount(0)
  await usage.click()
  await expect(usage).toHaveAttribute('aria-expanded', 'true')
  await expect(main(page).getByRole('button', { name: 'Refresh provider usage' })).toBeVisible()
})

test('Settings › Source order: the recommended order, a custom order and back', async ({ page }) => {
  await openSettingsTab(page, 'Integrations')
  const section = main(page).getByText('Source order', { exact: true })
  await section.scrollIntoViewIfNeeded()
  const covers = main(page).getByLabel('Album covers')
  const rows = covers.getByRole('listitem')
  await expect(rows).toHaveCount(3)
  await expect(rows.nth(0)).toContainText('Cover Art Archive')
  await expect(rows.nth(1)).toContainText('Deezer')
  await expect(rows.nth(2)).toContainText('Discogs')
  await expect(rows.nth(2)).toContainText('Not set up')
  await expect(main(page).getByRole('radio', { name: 'Automatic' })).toHaveAttribute('aria-checked', 'true')
  await expect(covers.getByRole('button', { name: /^Move / })).toHaveCount(0)

  try {
    await main(page).getByRole('radio', { name: 'Custom order' }).click()
    await covers.getByRole('button', { name: 'Move Discogs up' }).click()
    await expect(rows.nth(1)).toContainText('Discogs')
    const saved = await (await page.request.get('/api/integrations/provider-order')).json() as {
      mode: string
      kinds: Array<{ key: string; providers: Array<{ id: string; status: string }> }>
    }
    expect(saved.mode).toBe('custom')
    const albumCovers = saved.kinds.find((kind) => kind.key === 'albumCovers')
    expect(albumCovers?.providers.map((p) => p.id)).toEqual(['coverartarchive', 'discogs', 'deezer'])
    expect(albumCovers?.providers.find((p) => p.id === 'discogs')?.status).toBe('needs_key')

    await main(page).getByRole('button', { name: 'Reset to recommended order' }).click()
    await expect(rows.nth(1)).toContainText('Deezer')
    await main(page).getByRole('radio', { name: 'Automatic' }).click()
    await expect(main(page).getByRole('radio', { name: 'Automatic' })).toHaveAttribute('aria-checked', 'true')
  } finally {
    await page.request.put('/api/settings', { data: { [ORDER_SETTING]: JSON.stringify({ mode: 'auto' }) } })
  }
})

test('album details: a label from MusicBrainz shows "From MusicBrainz" in Edit, and the progress line counts it', async ({ page }) => {
  test.setTimeout(210_000)
  await waitForLabel(page, 'Aurora Static', 'Night Signals', MOCK.nightSignalsLabel)
  await openAlbum(page, 'Aurora Static', 'Night Signals')
  await main(page).getByRole('button', { name: 'Edit album' }).click()
  // The Edit Album modal has no dialog role: find its fields on the page.
  await expect(page.getByPlaceholder('e.g. Columbia')).toHaveValue(MOCK.nightSignalsLabel)
  await expect(page.getByText('From MusicBrainz', { exact: true })).toBeVisible()
  await expect(page.getByRole('option', { name: 'EP', exact: true })).toHaveCount(1)
  await page.getByRole('button', { name: 'Cancel' }).click()

  await openSettingsTab(page, 'Integrations')
  await expect(main(page).getByText(/^Album details: \d+ of \d+ albums looked up \(\d+%\)\.$/)).toBeVisible()
})

test('saving a Discogs token makes the albums the pass could not complete due again', async ({ page }) => {
  test.setTimeout(210_000)
  type Status = { albumDetailsChecked?: number; albumDetailsTotal?: number }
  const checked = async () => ((await (await page.request.get('/api/radio/metadata/status')).json()) as Status).albumDetailsChecked ?? 0
  // The pass has looked at the library (the label test above waits for it; on its own this waits here).
  await waitForLabel(page, 'Aurora Static', 'Night Signals', MOCK.nightSignalsLabel)
  await expect.poll(checked, { timeout: 150_000, intervals: [2_000] }).toBeGreaterThan(1)
  const before = await checked()
  try {
    const saved = await page.request.put('/api/settings', { data: { discogsToken: 'e2e-discogs-token' } })
    expect(saved.ok()).toBeTruthy()
    expect(await checked()).toBeLessThan(before)
  } finally {
    await page.request.put('/api/settings', { data: { discogsToken: '' } })
  }
})

test('Refresh Metadata Apply caches the picked result’s cover from Cover Art Archive', async ({ page }) => {
  // Keep the album's text as it is for later specs: only the cover step reaches the server.
  await page.route('**/api/albums/*/metadata', (route) => route.request().method() === 'PUT'
    ? route.fulfill({ json: { ok: true } })
    : route.continue())
  try {
    await openAlbum(page, 'Aurora Static', 'Neon Tides')
    await main(page).getByRole('button', { name: 'Refresh metadata' }).first().click()
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('button', { name: 'Search', exact: true }).click()
    await expect(dialog.getByText('Neon Tides', { exact: true })).toBeVisible()
    await clearProviderRequests()
    const cached = page.waitForResponse((res) => res.url().includes('/cover/from-result'))
    await dialog.getByRole('button', { name: 'Apply' }).click()
    expect((await cached).status()).toBe(200)
    const urls = (await providerRequests()).map((r) => r.url)
    expect(urls).toContain(`/caa/release-group/${MOCK.neonTidesReleaseGroup}/front-1200`)
  } finally {
    await page.unrouteAll({ behavior: 'ignoreErrors' })
  }
})

// Harbor Glass 2016 has no picture anywhere (the mock Cover Art Archive has one for its release id); the 2019 folder
// holds one image with a name that doesn't say cover.
test('albums without a named or embedded cover get one in the grid', async ({ page }) => {
  await expect(async () => {
    await openApp(page)
    await goTo(page, 'Browse Music')
    await page.getByRole('group', { name: 'Browse by' }).getByRole('button', { name: /^Albums/ }).click()
    await page.getByRole('button', { name: 'Browse refine options' }).click()
    await page.getByRole('dialog', { name: 'Browse refine options' }).getByRole('button', { name: 'Show all', exact: true }).click()
    await page.keyboard.press('Escape')
    const covers = main(page).getByRole('img', { name: 'Harbor Glass', exact: true })
    await expect(covers).toHaveCount(2, { timeout: 3_000 })
    await expect.poll(() => covers.evaluateAll((imgs) => imgs.every((img) => (img as HTMLImageElement).naturalWidth > 0)), { timeout: 3_000 }).toBe(true)
  }).toPass({ timeout: 45_000, intervals: [1_000, 3_000, 5_000] })
})

test('the artist photo picker offers TheAudioDB’s photo for an artist with a MusicBrainz id', async ({ page }) => {
  await openArtist(page, 'Aurora Static')
  await main(page).getByRole('button', { name: 'Edit artist' }).click()
  await page.getByRole('button', { name: 'Browse provider photos…' }).click()
  await expect(page.getByText('TheAudioDB', { exact: true })).toBeVisible()
  await expect(page.getByRole('img', { name: 'TheAudioDB' })).toHaveAttribute('src', new RegExp(`${MOCK.auroraPhotoPath}$`))
})
