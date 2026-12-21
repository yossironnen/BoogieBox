/**
 * Album editions and artist credits on the Lumen Drift fixtures: spelling variants become one album at scan,
 * duplicate copies show once, versions of one album group into one card, featured artists, the Now Playing
 * artist chooser, Settings › Libraries (Check editions, Artist credits) and the smart playlist fields they added.
 */

import type { Page } from '@playwright/test'
import { EDITIONS, RELEASE_TAGGED, SPLIT, TRACK_COUNT } from '../../support/library.ts'
import { dock, expect, expectAudioPlaying, goTo, main, openAlbum, openApp, openArtist, openSettingsTab, test, trackRow, uniqueName } from '../../support/test.ts'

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
      // Salt Meridian and the split Harbor Glass each hold two versions.
      await expect(main(page).getByTestId(/versions-(badge|chip)/)).toHaveText(['2 versions', '2 versions'])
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

test('an album holding two MusicBrainz releases splits into one album per release, shown as versions', async ({ page }) => {
  await browseTab(page, 'Albums')
  await expect(main(page).getByText(SPLIT.album, { exact: true })).toHaveCount(1)
  await main(page).getByText(SPLIT.album, { exact: true }).click()
  await expect(breadcrumb(page, SPLIT.album)).toBeVisible()
  await expect(trackRow(page, 'Lamp Tide')).toBeVisible()
  const showsLater = (await trackRow(page, 'Quay Bell').count()) > 0
  const [shown, other] = showsLater ? [SPLIT.later, SPLIT.first] : [SPLIT.first, SPLIT.later]
  const expectTracks = async (edition: typeof SPLIT.first) => {
    for (const title of edition.tracks) await expect(trackRow(page, title)).toHaveCount(1)
    if (edition === SPLIT.first) await expect(trackRow(page, 'Quay Bell')).toHaveCount(0)
  }
  await expectTracks(shown)
  const others = main(page).getByTestId('other-versions')
  await expect(others.getByRole('button')).toHaveCount(2)
  await others.locator('button:not([aria-current])').click()
  await expect(main(page).getByText(String(other.year)).first()).toBeVisible()
  await expectTracks(other)
})

test('original year: the smart rule matches the reissue by its original year', async ({ page }) => {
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

test('original year: the artist page sorts a reissue with its original', async ({ page }) => {
  // Pinned, the 2022 deluxe edition of the 2017 album stands for its group; Tidewater is from 2020.
  const index: Array<{ albumId: string; pinned: boolean }> = await (await page.request.get('/api/album-versions')).json()
  const albums: Array<{ id: string; title: string }> = await (await page.request.get('/api/albums')).json()
  const deluxe = albums.find((a) => a.title === EDITIONS.deluxe)
  expect(index.map((v) => String(v.albumId))).toContain(String(deluxe?.id))
  try {
    expect((await page.request.put(`/api/albums/${deluxe!.id}/version-pin`)).ok()).toBe(true)
    await openArtist(page, EDITIONS.artist)
    const year = main(page).getByRole('button', { name: /^Year/ })
    await year.click()
    if (!(await year.textContent())?.includes('↑')) await year.click()
    await expect(year).toContainText('↑')
    const tiles = main(page).getByRole('button', { name: /^Play album / })
    const names = () => tiles.evaluateAll((els) => els.map((el) => el.getAttribute('aria-label')?.replace('Play album ', '')))
    await expect.poll(names).toEqual([EDITIONS.deluxe, expect.stringMatching(EDITIONS.merged)])
    await year.click()
    await expect.poll(names).toEqual([expect.stringMatching(EDITIONS.merged), EDITIONS.deluxe])
  } finally {
    await unpinAll(page)
  }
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
  // The scan already merged the "Vol. 2" spelling and split Harbor Glass, so nothing is left to do.
  await expect(report.getByText('Albums the next scan would merge', { exact: true })).toHaveCount(0)
  await expect(report.getByTestId('editions-coverage'))
    .toHaveText(`${RELEASE_TAGGED} of ${TRACK_COUNT} tracks have a release id · 0 have a version tag`)

  await expect(main(page).getByText('Artist credits', { exact: true }).first()).toBeVisible()
  await main(page).getByLabel('Try an artist name').fill('Nova Pier feat. Gale Rook')
  const preview = main(page).getByTestId('credit-preview')
  await expect(preview).toContainText('Nova Pier')
  await expect(preview).toContainText('Gale Rook')
})

// The fixture's scan has already merged and split everything it can, so the rows a next scan would act on are mocked.
test('Check editions says which albums are locked and where untagged tracks stay', async ({ page }) => {
  await page.route('**/api/admin/editions/preview', (route) => route.fulfill({ json: {
    tracksTotal: 9, tracksWithReleaseId: 5, tracksWithVersion: 0, groups: [], copies: [],
    merges: [{ key: 'm', albums: [
      { id: 'm1', title: 'Tidewater', albumArtist: 'Lumen Drift', trackCount: 2, locked: false, survivor: true },
      { id: 'm2', title: 'Tidewater!', albumArtist: 'Lumen Drift', trackCount: 1, locked: true, survivor: false },
    ] }],
    splits: [{
      albumId: 's1', title: 'Harbor Glass', albumArtist: 'Coral Ledger', locked: true, untaggedTracks: 2,
      editions: [{ key: 'a', label: '2016', trackCount: 4, year: 2016 }, { key: 'b', label: '2019', trackCount: 1, year: 2019 }],
    }],
  } }))
  try {
    await openSettingsTab(page, 'Libraries')
    const report = main(page).getByTestId('album-editions-report')
    await report.getByRole('button', { name: 'Check editions' }).click()
    await expect(report.getByText('Albums the next scan would split', { exact: true })).toBeVisible()
    await expect(report.getByText("Locked, won't split", { exact: true })).toBeVisible()
    await expect(report.getByText('2 untagged tracks stay with the first edition', { exact: true })).toBeVisible()
    await expect(report.getByText('Albums the next scan would merge', { exact: true })).toBeVisible()
    await expect(report.getByText("Tidewater! — Lumen Drift · 1 track · Locked, won't merge", { exact: true })).toBeVisible()
  } finally {
    await page.unrouteAll({ behavior: 'ignoreErrors' })
  }
})

test('Artist credits: a never-split name and a library source are saved', async ({ page }) => {
  const RULES = '/api/admin/artist-credits/rules'
  const { separators, titleFeat, exceptions } = await (await page.request.get(RULES)).json()
  const libraries: Array<{ id: string }> = await (await page.request.get('/api/libraries')).json()
  const sources = `/api/admin/artist-credits/libraries/${libraries[0].id}`
  const switches = await (await page.request.get(sources)).json()
  const kept = 'Nova Pier feat. Gale Rook'
  const panel = main(page).getByTestId('artist-credit-settings')
  const remove = panel.getByRole('button', { name: `Remove ${kept}`, exact: true })
  const discogs = panel.getByRole('button', { name: 'Discogs matches', exact: true })
  try {
    await openSettingsTab(page, 'Libraries')
    await panel.getByLabel('Filter or add a never-split name').fill(kept)
    await panel.getByRole('button', { name: 'Add', exact: true }).click()
    await expect(remove).toBeVisible()
    await panel.getByLabel('Try an artist name').fill(kept)
    await expect(panel.getByTestId('credit-preview').getByText('never split', { exact: true })).toBeVisible()
    await panel.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(panel.getByRole('status')).toContainText('Saved.')

    await expect(discogs).toHaveAttribute('aria-pressed', String(switches.discogs))
    const saved = page.waitForResponse((res) => res.request().method() === 'PUT' && res.url().endsWith(sources))
    await discogs.click()
    expect((await saved).ok()).toBe(true)

    await openApp(page)
    await openSettingsTab(page, 'Libraries')
    await expect(remove).toBeVisible()
    await expect(discogs).toHaveAttribute('aria-pressed', String(!switches.discogs))
  } finally {
    expect((await page.request.put(RULES, { data: { separators, titleFeat, exceptions } })).ok()).toBe(true)
    expect((await page.request.put(sources, { data: switches })).ok()).toBe(true)
  }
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

test('search results, playlist rows and the queue link each credited artist', async ({ page }) => {
  const openFeatured = `Open artist ${EDITIONS.featured}`

  await test.step('search', async () => {
    await goTo(page, 'Search')
    await main(page).getByRole('textbox', { name: 'Search titles, artists, albums...' }).fill(EDITIONS.featTrack)
    await expect(main(page).getByRole('button', { name: `Open artist ${EDITIONS.artist}` }).first()).toBeVisible()
    await main(page).getByRole('button', { name: openFeatured }).first().click()
    await expect(breadcrumb(page, EDITIONS.featured)).toBeVisible()
  })

  const name = uniqueName('E2E Credits')
  const created = await page.request.post('/api/playlists', { data: { name } })
  expect(created.ok()).toBe(true)
  const playlist: { id: string } = await created.json()
  try {
    await test.step('playlist row', async () => {
      const result = await (await page.request.get('/api/search', { params: { q: EDITIONS.featTrack, limit: 5 } })).json()
      const track = (result.tracks as Array<{ id: string; title: string }>).find((t) => t.title === EDITIONS.featTrack)!
      expect((await page.request.post(`/api/playlists/${playlist.id}/tracks`, { data: { track_id: track.id } })).ok()).toBe(true)
      await goTo(page, 'Playlists')
      await main(page).getByText(name, { exact: true }).click()
      const row = main(page).getByText(EDITIONS.featTrack, { exact: true }).locator('xpath=ancestor::*[@draggable][1]')
      await row.getByRole('button', { name: openFeatured }).click()
      await expect(breadcrumb(page, EDITIONS.featured)).toBeVisible()
    })
  } finally {
    await page.request.delete(`/api/playlists/${playlist.id}`)
  }

  await test.step('queue', async () => {
    await openArtist(page, EDITIONS.artist)
    await main(page).getByText(EDITIONS.merged).click()
    await trackRow(page, EDITIONS.featTrack).getByRole('button', { name: 'Play' }).first().click()
    await expectAudioPlaying(page)
    await dock(page).getByRole('button', { name: 'Pause' }).click()
    await page.getByRole('button', { name: 'Playback queue' }).click()
    const queue = page.getByRole('dialog', { name: 'Playback queue' })
    await queue.getByRole('button', { name: openFeatured }).click()
    await expect(breadcrumb(page, EDITIONS.featured)).toBeVisible()
    await expect(queue).toBeHidden()
  })
})
