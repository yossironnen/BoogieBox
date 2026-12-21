/**
 * Artist page: Top 5 Songs (songs in the library play, the others are listed only) and the album sections as tiles
 * or as a table. The mock providers' top songs are never fixture titles (`providers.spec.ts` checks those rows), so
 * the owned rows come from a top-songs answer given in the browser.
 */

import type { Page } from '@playwright/test'
import { audioState, dock, expect, expectAudioPlaying, main, openApp, openArtist, test } from '../../support/test.ts'

const ARTIST = 'Aurora Static'

test.beforeEach(async ({ page }) => openApp(page))
test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

async function mockTopSongs(page: Page, names: string[]) {
  await page.route('**/api/artists/*/top-songs', (route) => route.fulfill({
    json: { source: 'listenbrainz', tracks: names.map((name, i) => ({ name, listens: 900 - i * 100, url: 'https://listenbrainz.org/' })) },
  }))
}

test('Top 5 Songs: a song in the library plays with the other owned ones queued; a missing one is only listed', async ({ page }) => {
  await mockTopSongs(page, ['Harbor Lights', 'Northern Wire', 'Low Tide Radio'])
  await openArtist(page, ARTIST)
  await expect(main(page).getByText('2 of 3 in your library')).toBeVisible()
  await expect(main(page).getByText('Not in library', { exact: true })).toHaveCount(1)
  await expect(main(page).getByRole('button', { name: 'Play Northern Wire' })).toHaveCount(0)
  await expect(main(page).getByRole('link', { name: /Harbor Lights|Northern Wire|Low Tide Radio/ })).toHaveCount(0)

  // Clicking the missing song does nothing.
  await main(page).getByText('Northern Wire', { exact: true }).click()
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name: ARTIST })).toBeVisible()
  expect(await audioState(page)).toBeNull()

  const owned = main(page).getByRole('button', { name: 'Play Harbor Lights', exact: true })
  await owned.click()
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText('Harbor Lights')
  await expect(owned).toHaveAttribute('aria-current', 'true')

  await dock(page).getByRole('button', { name: 'Next track' }).click()
  await expect(dock(page)).toContainText('Low Tide Radio')
  await expect(main(page).getByRole('button', { name: 'Play Low Tide Radio', exact: true })).toHaveAttribute('aria-current', 'true')
})

test('Play Top 5 starts with the first song in the library', async ({ page }) => {
  await mockTopSongs(page, ['Northern Wire', 'Static Lullaby', 'Glass Current'])
  await openArtist(page, ARTIST)
  await main(page).getByRole('button', { name: 'Play Top 5' }).click()
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText('Static Lullaby')
})

test('albums open as tiles, the table is one click away and the choice is remembered', async ({ page }) => {
  const grid = main(page).getByRole('button', { name: 'Grid view', exact: true })
  const table = main(page).getByRole('button', { name: 'Table view', exact: true })
  const tilePlay = main(page).getByRole('button', { name: 'Play album Neon Tides', exact: true })
  const rowPlay = main(page).getByRole('button', { name: 'Play Neon Tides', exact: true })

  await openArtist(page, ARTIST)
  await expect(grid).toHaveAttribute('aria-pressed', 'true')
  await expect(tilePlay).toBeAttached()
  await expect(main(page).getByText('2021', { exact: true })).toBeVisible()
  await expect(rowPlay).toHaveCount(0)

  await table.click()
  await expect(table).toHaveAttribute('aria-pressed', 'true')
  await expect(rowPlay).toBeAttached()
  await expect(main(page).getByText('3 tracks · 1m 30s', { exact: true })).toBeVisible()
  await expect(tilePlay).toHaveCount(0)

  await openApp(page)
  await openArtist(page, ARTIST)
  await expect(table).toHaveAttribute('aria-pressed', 'true')
  await expect(rowPlay).toBeAttached()

  await grid.click()
  await expect(tilePlay).toBeAttached()
  await main(page).getByText('Neon Tides', { exact: true }).click()
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name: 'Neon Tides' })).toBeVisible()
})
