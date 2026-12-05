/**
 * Album editions and artist credits on the Lumen Drift fixtures: spelling variants become one album at scan,
 * duplicate copies show once, versions of one album group into one card, featured artists, the Now Playing
 * artist chooser, Settings › Libraries (Check editions, Artist credits) and the smart playlist fields they added.
 */

import type { Page } from '@playwright/test'
import { EDITIONS } from '../../support/library.ts'
import { dock, expect, expectAudioPlaying, goTo, main, openAlbum, openApp, openArtist, openSettingsTab, test, trackRow } from '../../support/test.ts'

test.beforeEach(async ({ page }) => openApp(page))

const breadcrumb = (page: Page, name: string) =>
  page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name })

async function browseTab(page: Page, tab: 'Artists' | 'Albums') {
  await goTo(page, 'Browse Music')
  await page.getByRole('group', { name: 'Browse by' }).getByRole('button', { name: new RegExp(`^${tab}`) }).click()
}

async function refine(page: Page) {
  await page.getByRole('button', { name: 'Browse refine options' }).click()
  return page.getByRole('dialog', { name: 'Browse refine options' })
}

/** Drops every version pin the admin holds, so later tests see the default primary version. */
async function unpinAll(page: Page) {
  const index: Array<{ albumId: string; pinned: boolean }> = await (await page.request.get('/api/album-versions')).json()
  for (const version of index.filter((v) => v.pinned)) {
    await page.request.delete(`/api/albums/${version.albumId}/version-pin`)
  }
}

test('spellings of one album ("Vol 2" / "Vol. 2") become one album holding both tracks', async ({ page }) => {
  await openArtist(page, EDITIONS.artist)
  const merged = main(page).getByText(EDITIONS.merged)
  await expect(merged).toHaveCount(1)
  await merged.click()
  for (const title of EDITIONS.mergedTracks) await expect(trackRow(page, title)).toBeVisible()
})

test('duplicate copies show once with a copies chip; Track Info lists the other copy', async ({ page }) => {
  await openAlbum(page, EDITIONS.artist, EDITIONS.album)
  await expect(main(page).getByText(EDITIONS.copied, { exact: true })).toHaveCount(1)
  const row = trackRow(page, EDITIONS.copied)
  await expect(row.getByTestId('copies-chip')).toHaveText('2 copies')
  await row.hover()
  await row.getByRole('button', { name: 'More actions' }).click()
  await page.getByRole('button', { name: 'Info', exact: true }).click()
  const info = page.getByRole('dialog')
  // The FLAC copy is the preferred one, so the MP3 is the other copy.
  await expect(info.getByTestId('track-other-copies')).toContainText(/MP3 · .*Salt Meridian/)
})

test('versions: one card with a badge, Show all, album page label, year line, other versions and pin', async ({ page }) => {
  try {
    await test.step('Albums groups the deluxe edition into the original', async () => {
      await browseTab(page, 'Albums')
      await expect(main(page).getByText(EDITIONS.album, { exact: true })).toBeVisible()
      await expect(main(page).getByText(EDITIONS.deluxe, { exact: true })).toHaveCount(0)
      await expect(main(page).getByTestId(/versions-(badge|chip)/)).toHaveText(['2 versions'])
    })

    await test.step('Refine › Versions › Show all lists both, with a chip', async () => {
      const panel = await refine(page)
      await panel.getByRole('button', { name: 'Show all', exact: true }).click()
      await page.keyboard.press('Escape')
      await expect(main(page).getByText(EDITIONS.deluxe, { exact: true })).toBeVisible()
      await expect(page.getByTitle('Versions: Show all')).toBeVisible()
      const again = await refine(page)
      await again.getByRole('button', { name: 'Group', exact: true }).click()
      await page.keyboard.press('Escape')
      await expect(main(page).getByText(EDITIONS.deluxe, { exact: true })).toHaveCount(0)
    })

    await test.step('album page: other versions, then the deluxe label and year line', async () => {
      await main(page).getByText(EDITIONS.album, { exact: true }).click()
      const others = main(page).getByTestId('other-versions')
      await expect(others).toContainText(EDITIONS.deluxe)
      await others.getByRole('button', { name: new RegExp(EDITIONS.deluxe.replace(/[()]/g, '\\$&')) }).click()
      await expect(breadcrumb(page, EDITIONS.deluxe)).toBeVisible()
      await expect(main(page).getByTestId('edition-label')).toHaveText('Deluxe Edition')
      await expect(main(page).getByText(`${EDITIONS.deluxeYear} · originally ${EDITIONS.year}`)).toBeVisible()
    })

    await test.step('Show this version first puts the deluxe card in the grid', async () => {
      const pin = main(page).getByRole('button', { name: 'Show this version first' })
      await pin.click()
      await expect(main(page).getByRole('button', { name: 'Stop showing this version first' })).toHaveAttribute('aria-pressed', 'true')
      await browseTab(page, 'Albums')
      await expect(main(page).getByText(EDITIONS.deluxe, { exact: true })).toBeVisible()
      await expect(main(page).getByText(EDITIONS.album, { exact: true })).toHaveCount(0)
    })
  } finally {
    await unpinAll(page)
  }
})

test('original year: the artist page sorts and the smart rule matches the reissue by its original year', async ({ page }) => {
  const preview = await (await page.request.post('/api/playlists/smart-preview', {
    data: { definition: {
      schemaVersion: 1,
      root: { mode: 'all', children: [
        { field: 'original_year', operator: 'is', value: EDITIONS.year },
        { field: 'artist', operator: 'contains', value: EDITIONS.artist },
      ] },
      sort: [{ field: 'title', direction: 'asc' }],
    } },
  })).json()
  // The deluxe edition is from a later year, but its original year is the original's.
  expect(preview.tracks.map((t: { title: string }) => t.title)).toContain(EDITIONS.deluxeOnly)

  await goTo(page, 'Playlists')
  await main(page).getByRole('button', { name: 'New smart playlist' }).click()
  const dialog = page.getByRole('dialog', { name: 'New smart playlist' })
  const field = dialog.getByRole('combobox', { name: 'Field' })
  await expect(field.getByRole('option', { name: 'Original year' })).toHaveCount(1)
  await expect(field.getByRole('option', { name: 'Composer' })).toHaveCount(1)
  await dialog.getByRole('button', { name: 'Cancel' }).click()
  await expect(dialog).toBeHidden()
})

test('featured artists: hidden by default, Featured › Show lists them, artist page stats and credits', async ({ page }) => {
  await browseTab(page, 'Artists')
  await expect(main(page).getByText(EDITIONS.featured, { exact: true })).toHaveCount(0)
  // The combined "A feat. B" text is never an artist of its own.
  await expect(main(page).getByText(EDITIONS.featTag, { exact: true })).toHaveCount(0)
  const panel = await refine(page)
  await panel.getByRole('button', { name: 'Show', exact: true }).click()
  await page.keyboard.press('Escape')
  await main(page).getByText(EDITIONS.featured, { exact: true }).first().click()
  await expect(breadcrumb(page, EDITIONS.featured)).toBeVisible()
  await expect(main(page).getByTestId('artist-stat-featured')).toContainText('1 featured on')
  await expect(main(page).getByTestId('artist-credits')).toContainText(EDITIONS.featTrack)
})

test('album track rows link each credited artist', async ({ page }) => {
  await openArtist(page, EDITIONS.artist)
  await main(page).getByText(EDITIONS.merged).click()
  const row = trackRow(page, EDITIONS.featTrack)
  await row.getByRole('button', { name: `Open artist ${EDITIONS.featured}` }).click()
  await expect(breadcrumb(page, EDITIONS.featured)).toBeVisible()
})

test('Track Info has Details and Credits tabs; Save only on Details', async ({ page }) => {
  await openArtist(page, EDITIONS.artist)
  await main(page).getByText(EDITIONS.merged).click()
  const row = trackRow(page, EDITIONS.featTrack)
  await row.hover()
  await row.getByRole('button', { name: 'More actions' }).click()
  await page.getByRole('button', { name: 'Info', exact: true }).click()
  const info = page.getByRole('dialog')
  await expect(info.getByRole('button', { name: 'Save' })).toBeVisible()
  await info.getByRole('tab', { name: 'Credits' }).click()
  await expect(info).toContainText(EDITIONS.featured)
  await expect(info.getByRole('button', { name: 'Save' })).toHaveCount(0)
  await info.getByRole('tab', { name: 'Details' }).click()
  await expect(info.getByRole('button', { name: 'Save' })).toBeVisible()
})

test('Now Playing artist line offers each credited artist', async ({ page }) => {
  await openArtist(page, EDITIONS.artist)
  await main(page).getByText(EDITIONS.merged).click()
  await trackRow(page, EDITIONS.featTrack).getByRole('button', { name: 'Play' }).first().click()
  await expectAudioPlaying(page)
  try {
    await dock(page).getByRole('button', { name: /^Open artist / }).click()
    const chooser = page.getByRole('menu', { name: 'Go to artist' })
    await expect(chooser.getByRole('menuitem', { name: new RegExp(EDITIONS.artist) })).toBeVisible()
    await chooser.getByRole('menuitem', { name: new RegExp(EDITIONS.featured) }).click()
    await expect(breadcrumb(page, EDITIONS.featured)).toBeVisible()
  } finally {
    await dock(page).getByRole('button', { name: 'Pause' }).click()
  }
})

test('Settings › Libraries: Check editions reports copies and groups; Artist credits previews a split', async ({ page }) => {
  await openSettingsTab(page, 'Libraries')
  const report = main(page).getByTestId('album-editions-report')
  await report.getByRole('button', { name: 'Check editions' }).click()
  await expect(report.getByText('Duplicate copies', { exact: true })).toBeVisible()
  await expect(report).toContainText('1 track has more than one copy')
  await expect(report).toContainText('Preferred')
  await expect(report.getByText('Edition groups', { exact: true })).toBeVisible()
  await expect(report).toContainText('Deluxe Edition · 3 tracks')
  // The scan already merged the "Vol. 2" spelling, so nothing is left to merge.
  await expect(report.getByText('Albums the next scan would merge', { exact: true })).toHaveCount(0)

  await expect(main(page).getByText('Artist credits', { exact: true }).first()).toBeVisible()
  await main(page).getByLabel('Try an artist name').fill('Nova Pier feat. Gale Rook')
  const preview = main(page).getByTestId('credit-preview')
  await expect(preview).toContainText('Nova Pier')
  await expect(preview).toContainText('Gale Rook')
})

test('the smart artist rule also matches featured artists; the artist header plays what the artist is on', async ({ page }) => {
  const preview = await (await page.request.post('/api/playlists/smart-preview', {
    data: { definition: {
      schemaVersion: 1,
      root: { mode: 'all', children: [{ field: 'artist', operator: 'contains', value: EDITIONS.featured }] },
      sort: [{ field: 'title', direction: 'asc' }],
    } },
  })).json()
  expect(preview.tracks.map((t: { title: string }) => t.title)).toEqual([EDITIONS.featTrack])

  await openArtist(page, EDITIONS.artist)
  await expect(main(page).getByRole('button', { name: `Shuffle everything ${EDITIONS.artist} is on` })).toBeVisible()
  await main(page).getByRole('button', { name: `Play ${EDITIONS.artist}`, exact: true }).click()
  await expectAudioPlaying(page)
  await dock(page).getByRole('button', { name: 'Pause' }).click()
})
