/**
 * Smooth Order and Suggestions in the playlist view. The release suite has no sound model, so the app is told
 * profiles exist and the order and the suggestions are answered in the browser with real fixture tracks
 * (support/playlists.ts); adding a suggestion reaches the server.
 */

import type { Page } from '@playwright/test'
import { mockSoundProfilesExist } from '../../support/boogiemix.ts'
import { mockSmoothOrder, mockSuggestions, playlistTitles, queueTitles, SUGGESTED, withPlaylist } from '../../support/playlists.ts'
import { dock, expect, expectAudioPlaying, goTo, main, openApp, test, uniqueName } from '../../support/test.ts'

const TITLES = ['Cardboard Comet', 'Window Seat', 'Blue Hour Waltz']

const smoothOrder = (page: Page) => main(page).getByRole('button', { name: 'Play in smooth order' })
const suggestions = (page: Page) => main(page).getByRole('region', { name: 'Suggestions' })
const suggestedTitles = (page: Page) => suggestions(page).getByRole('button', { name: /^Play / })
  .evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label')!.replace(/^Play /, '')))

async function openPlaylist(page: Page, name: string) {
  await goTo(page, 'Playlists')
  await main(page).getByText(name, { exact: true }).click()
  await expect(main(page).getByRole('button', { name: 'Back to Playlists' })).toBeVisible()
}

test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

test.describe('with sound profiles', () => {
  test.beforeEach(async ({ page }) => {
    await mockSoundProfilesExist(page)
    await openApp(page)
  })

  test('Smooth Order plays the order it gets and leaves the playlist as it was', async ({ page }) => {
    await withPlaylist(page, 'E2E Smooth', TITLES, async ({ id, name, tracks }) => {
      const ordered = [tracks[2], tracks[0], tracks[1]]
      await mockSmoothOrder(page, id, ordered)
      await openPlaylist(page, name)
      await smoothOrder(page).click()
      await expectAudioPlaying(page)
      await expect(dock(page)).toContainText(ordered[0].title)
      await expect.poll(() => queueTitles(page)).toEqual(ordered.map((track) => track.title))
      expect(await playlistTitles(page, id)).toEqual(TITLES)
    })
  })

  test('Smooth Order is off under 3 tracks', async ({ page }) => {
    await withPlaylist(page, 'E2E Smooth Short', TITLES.slice(0, 2), async ({ name }) => {
      await openPlaylist(page, name)
      await expect(smoothOrder(page)).toBeDisabled()
      await expect(smoothOrder(page)).toHaveAccessibleDescription('Smooth Order needs at least 3 tracks')
    })
  })

  test('Smooth Order is off over 500 tracks', async ({ page }) => {
    await withPlaylist(page, 'E2E Smooth Long', TITLES, async ({ id, name, tracks }) => {
      await page.route(`**/api/playlists/${id}/tracks`, (route) => route.fulfill({
        json: Array.from({ length: 501 }, (_, i) => ({ ...tracks[0], id: `long-${i}`, playlist_track_id: `long-row-${i}`, position: i })),
      }))
      await openPlaylist(page, name)
      await expect(smoothOrder(page)).toBeDisabled()
      await expect(smoothOrder(page)).toHaveAccessibleDescription('Smooth Order works on up to 500 tracks')
    })
  })

  test('the server says when the tracks have no sound profiles', async ({ page }) => {
    await withPlaylist(page, 'E2E Smooth None', TITLES, async ({ name }) => {
      await openPlaylist(page, name)
      await smoothOrder(page).click()
      await expect(main(page).getByText('These tracks don’t have sound profiles yet.')).toBeVisible()
    })
  })

  test('Suggestions: Add puts the next one in the same place, Refresh shows the rest and then asks again', async ({ page }) => {
    await withPlaylist(page, 'E2E Suggest', TITLES, async ({ id, name }) => {
      const seen = await mockSuggestions(page, id, SUGGESTED)
      await openPlaylist(page, name)
      await expect(suggestions(page)).toBeVisible()
      expect(await suggestedTitles(page)).toEqual(SUGGESTED.slice(0, 6))

      await suggestions(page).getByRole('button', { name: `Add ${SUGGESTED[1]} to this playlist` }).click()
      await expect.poll(() => suggestedTitles(page))
        .toEqual([SUGGESTED[0], SUGGESTED[6], ...SUGGESTED.slice(2, 6)])
      await expect(main(page).getByRole('button', { name: `Remove ${SUGGESTED[1]} from playlist` })).toBeVisible()
      expect(await playlistTitles(page, id)).toEqual([...TITLES, SUGGESTED[1]])

      const refresh = suggestions(page).getByRole('button', { name: 'Refresh suggestions' })
      await refresh.click()
      await expect.poll(() => suggestedTitles(page)).toEqual([SUGGESTED[7]])
      expect(seen.requests).toBe(1)
      await refresh.click()
      // The mock still suggests the added track; the section leaves it out.
      await expect.poll(() => suggestedTitles(page)).toEqual([SUGGESTED[0], ...SUGGESTED.slice(2, 7)])
      expect(seen.requests).toBe(2)

      await suggestions(page).getByRole('button', { name: `Play ${SUGGESTED[0]}` }).click()
      await expectAudioPlaying(page)
      await expect(dock(page)).toContainText(SUGGESTED[0])
    })
  })

  test('a smart playlist has Smooth Order but no Suggestions', async ({ page }) => {
    const name = uniqueName('E2E Smart Sound')
    const created = await page.request.post('/api/playlists', {
      data: {
        name, kind: 'smart',
        definition: {
          schemaVersion: 1,
          root: { mode: 'all', children: [{ field: 'genre', operator: 'is', value: 'Rock' }] },
          sort: [{ field: 'title', direction: 'asc' }],
        },
      },
    })
    expect(created.status()).toBe(201)
    const { id }: { id: string } = await created.json()
    try {
      const seen = await mockSuggestions(page, id, SUGGESTED)
      await openPlaylist(page, name)
      await expect(main(page).getByText('Cardboard Comet', { exact: true })).toBeVisible()
      await expect(smoothOrder(page)).toBeEnabled()
      await expect(suggestions(page)).toHaveCount(0)
      expect(seen.requests).toBe(0)
    } finally {
      await page.request.delete(`/api/playlists/${id}`)
    }
  })
})

test('without sound profiles there is no Smooth Order and no Suggestions', async ({ page }) => {
  await openApp(page)
  await withPlaylist(page, 'E2E No Profiles', TITLES, async ({ id, name }) => {
    const seen = await mockSuggestions(page, id, SUGGESTED)
    const status = page.waitForResponse('**/api/boogiemix/sound-profiles/status')
    await page.reload()
    expect((await (await status).json()).profiled).toBe(0)
    await openPlaylist(page, name)
    await expect(main(page).getByRole('button', { name: `Remove ${TITLES[0]} from playlist` })).toBeVisible()
    await expect(smoothOrder(page)).toHaveCount(0)
    await expect(suggestions(page)).toHaveCount(0)
    expect(seen.requests).toBe(0)
  })
})
