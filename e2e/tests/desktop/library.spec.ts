/**
 * Browse: artists, albums, drill-down, artwork, per-format metadata and ratings; scan safety.
 */

import fs from 'node:fs'
import path from 'node:path'
import type { Page } from '@playwright/test'
import { ALBUMS, ARTISTS, CORE_ALBUMS, TRACK_COUNT, TRACK_SECONDS } from '../../support/library.ts'
import { MUSIC_DIR } from '../../support/paths.ts'
import { expect, goTo, main, openAlbum, openApp, openArtist, openSettingsTab, test, trackRow } from '../../support/test.ts'

test.beforeEach(async ({ page }) => openApp(page))

const duration = `0:${String(TRACK_SECONDS).padStart(2, '0')}`

test('Artists tab lists every artist with a count', async ({ page }) => {
  await goTo(page, 'Browse Music')
  const browseBy = page.getByRole('group', { name: 'Browse by' })
  await expect(browseBy.getByRole('button', { name: /^Artists/ })).toContainText(String(ARTISTS.length))
  for (const artist of ARTISTS) await expect(main(page).getByText(artist, { exact: true }).first()).toBeVisible()
})

test('Albums tab lists every album', async ({ page }) => {
  await goTo(page, 'Browse Music')
  await page.getByRole('group', { name: 'Browse by' }).getByRole('button', { name: /^Albums/ }).click()
  for (const album of CORE_ALBUMS) await expect(main(page).getByText(album.album, { exact: true }).first()).toBeVisible()
})

test('alphabet quick-jump enables only letters that have artists', async ({ page }) => {
  await goTo(page, 'Browse Music')
  await expect(page.getByRole('button', { name: 'Jump to A' })).toBeEnabled()
  await expect(page.getByRole('button', { name: 'B unavailable' })).toBeDisabled()
})

test('artist page shows album and track counts', async ({ page }) => {
  await openArtist(page, 'Aurora Static')
  await expect(main(page).getByTestId('artist-stat-albums')).toHaveText('2 albums')
  await expect(main(page).getByTestId('artist-stat-tracks')).toHaveText('5 tracks')
  await expect(main(page).getByText('Neon Tides', { exact: true })).toBeVisible()
  await expect(main(page).getByText('Night Signals', { exact: true })).toBeVisible()
})

for (const album of CORE_ALBUMS) {
  test(`${album.format.toUpperCase()} album "${album.album}" shows tracks, year and duration`, async ({ page }) => {
    await openAlbum(page, album.artist, album.album)
    // A record label from the album details pass may sit between the year and the track count.
    await expect(main(page).getByText(new RegExp(`· ${album.year} · (?:[^·]+ · )?${album.tracks.length} tracks`))).toBeVisible()
    for (const track of album.tracks) {
      await expect(trackRow(page, track.title)).toContainText(duration)
    }
  })
}

test('M4A track numbers come from the number, not the total', async ({ page }) => {
  const trackNumber = async (title: string) => {
    const result = await (await page.request.get('/api/search', { params: { q: title, limit: 5 } })).json()
    const track = (result.tracks as Array<{ title: string; track_number: number | null }>).find(t => t.title === title)
    expect(track, `track ${title}`).toBeTruthy()
    return track!.track_number
  }
  expect(await trackNumber('Blue Hour Waltz')).toBe(1)
  expect(await trackNumber('Window Seat')).toBe(2)
})

test('Track Info shows the bit depth of a lossless file', async ({ page }) => {
  await openAlbum(page, 'Aurora Static', 'Night Signals')
  const row = trackRow(page, 'Antenna Bloom')
  await row.hover()
  await row.getByRole('button', { name: 'More actions' }).click()
  await page.getByRole('button', { name: 'Info', exact: true }).click()
  const info = page.getByRole('dialog')
  const bitDepth = info.getByText('Bit Depth', { exact: true }).locator('xpath=..')
  await expect(bitDepth).toContainText(/\d+-bit/)
  await page.keyboard.press('Escape')
})

test('breadcrumb returns from album to artist to Browse', async ({ page }) => {
  await openAlbum(page, 'The Velvet Owls', 'Paper Moons')
  const crumbs = page.getByRole('navigation', { name: 'Breadcrumb' })
  await crumbs.getByRole('button', { name: 'The Velvet Owls' }).click()
  await expect(main(page).getByText('Paper Moons', { exact: true })).toBeVisible()
  await crumbs.getByRole('button', { name: 'Browse' }).click()
  await expect(page.getByRole('group', { name: 'Browse by' })).toBeVisible()
})

for (const album of CORE_ALBUMS) {
  test(`album art loads for "${album.album}" (${album.art} cover)`, async ({ page }) => {
    await openAlbum(page, album.artist, album.album)
    const cover = main(page).getByRole('img', { name: album.album }).first()
    // Artwork is cached by a post-scan job, so allow a few reloads for it to land.
    await expect(async () => {
      await page.reload()
      await openAlbum(page, album.artist, album.album)
      expect(await cover.evaluate((img: HTMLImageElement) => img.complete && img.naturalWidth > 0)).toBe(true)
    }).toPass({ timeout: 45_000, intervals: [1_000, 3_000, 5_000] })
  })
}

test('genres from every format are indexed', async ({ page }) => {
  await goTo(page, 'Search')
  const genre = main(page).getByRole('combobox').nth(1)
  for (const name of new Set(ALBUMS.map((album) => album.genre))) {
    await expect(genre.locator('option', { hasText: name })).toHaveCount(1)
  }
})

test('rating a track persists after reload', async ({ page }) => {
  await openAlbum(page, 'Mira Kestrel', 'Quiet Hours')
  const rating = main(page).getByRole('slider', { name: 'Window Seat track rating' })
  await rating.getByRole('button', { name: 'Set rating to 4 stars' }).click()
  await expect(rating).toHaveAttribute('aria-valuenow', '4')
  await page.reload()
  await openAlbum(page, 'Mira Kestrel', 'Quiet Hours')
  await expect(main(page).getByRole('slider', { name: 'Window Seat track rating' })).toHaveAttribute('aria-valuenow', '4')
})

test.describe('scan safety', () => {
  const offlineDir = `${MUSIC_DIR}-offline`
  // The brake trips when more than 25% of the library goes missing at once, so two artists' folders are held.
  const heldArtists = ['The Velvet Owls', 'Lumen Drift']
  const held = ALBUMS.filter((album) => heldArtists.includes(album.artist)).reduce((sum, album) => sum + album.tracks.length, 0)
  const heldDirs = heldArtists.map((artist) => ({
    from: path.join(MUSIC_DIR, artist),
    to: path.join(path.dirname(MUSIC_DIR), `held-${artist.toLowerCase().replace(/ /g, '-')}`),
  }))

  // Windows can briefly hold a handle on a folder the server just read; retry the rename.
  async function move(from: string, to: string) {
    await expect(async () => fs.renameSync(from, to)).toPass({ timeout: 15_000 })
  }

  async function scanLibrary(page: Page) {
    await openSettingsTab(page, 'Libraries')
    await page.getByRole('button', { name: 'Scan library' }).click()
    await expect(page.getByText(/^Done - /)).toBeVisible({ timeout: 60_000 })
  }

  const keptWarning = (page: Page) => page.getByRole('alert').filter({ hasText: /tracks? kept:/ })

  // These tests scan by hand; the watcher would add scans of its own for every folder moved.
  async function setWatch(page: Page, enabled: boolean) {
    const [{ id }]: Array<{ id: string }> = await (await page.request.get('/api/libraries')).json()
    expect((await page.request.put(`/api/libraries/${id}/watch`, { data: { enabled } })).ok()).toBe(true)
  }
  test.beforeEach(async ({ page }) => setWatch(page, false))
  test.afterEach(async ({ page }) => setWatch(page, true))

  test.afterAll(() => {
    if (fs.existsSync(offlineDir) && !fs.existsSync(MUSIC_DIR)) fs.renameSync(offlineDir, MUSIC_DIR)
    for (const { from, to } of heldDirs) if (fs.existsSync(to) && !fs.existsSync(from)) fs.renameSync(to, from)
  })

  test('an unavailable library folder keeps its tracks', async ({ page }) => {
    await move(MUSIC_DIR, offlineDir)
    await scanLibrary(page)
    await expect(keptWarning(page))
      .toHaveText(new RegExp(`${TRACK_COUNT} tracks kept: a library folder was unavailable during the last scan\\.`))
    await expect(page.getByText(new RegExp(`MUSIC - ${TRACK_COUNT} tracks - 1 folder`))).toBeVisible()

    await move(offlineDir, MUSIC_DIR)
    await scanLibrary(page)
    await expect(keptWarning(page)).toBeHidden()
    await expect(page.getByText(new RegExp(`MUSIC - ${TRACK_COUNT} tracks - 1 folder`))).toBeVisible()
  })

  test('the mass-removal brake keeps tracks until they are removed on purpose', async ({ page }) => {
    expect(held * 4, 'held tracks must be over a quarter of the library').toBeGreaterThan(TRACK_COUNT)
    for (const { from, to } of heldDirs) await move(from, to)
    await scanLibrary(page)
    await expect(keptWarning(page)).toHaveText(new RegExp(`${held} tracks kept: too many files were missing at once\\.`))
    await expect(page.getByText(new RegExp(`MUSIC - ${TRACK_COUNT} tracks - 1 folder`))).toBeVisible()

    await keptWarning(page).getByRole('button', { name: 'Remove missing tracks' }).click()
    const confirm = page.getByRole('alertdialog', { name: 'Remove missing tracks?' })
    await expect(confirm).toContainText('whose files can\'t be found will be removed')
    await confirm.getByRole('button', { name: 'Remove', exact: true }).click()
    await expect(page.getByRole('status').filter({ hasText: `Removed ${held} tracks.` })).toBeVisible()
    await expect(keptWarning(page)).toBeHidden()
    await expect(page.getByText(new RegExp(`MUSIC - ${TRACK_COUNT - held} tracks - 1 folder`))).toBeVisible()

    for (const { from, to } of heldDirs) await move(to, from)
    await scanLibrary(page)
    await expect(page.getByText(new RegExp(`MUSIC - ${TRACK_COUNT} tracks - 1 folder`))).toBeVisible()
  })
})
