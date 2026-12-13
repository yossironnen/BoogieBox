/**
 * Sound journeys on desktop: "Journey from here…" in the track menu, picking the destination (search or the queue),
 * the length chips, playing, queueing and saving the path. The release suite has no sound model, so profiles are
 * mocked and the path for one seed is answered in the browser with real fixture tracks (support/boogiemix.ts); a
 * start without a mock reaches the server, which has no profile for it.
 */

import { fixtureTrack, mockSoundJourney, mockSoundProfilesExist, type FixtureTrack } from '../../support/boogiemix.ts'
import { dock, expect, expectAudioPlaying, openAlbum, openApp, test, trackRow } from '../../support/test.ts'
import type { Page } from '@playwright/test'

const SEED = { artist: 'The Velvet Owls', album: 'Paper Moons', title: 'Cardboard Comet' }
const MIDDLE = ['Antenna Bloom']
const DESTINATION = 'Window Seat'
const NO_PROFILE_END = 'Harbor Lights'

let counts: string[] = []

test.beforeEach(async ({ page }) => {
  await mockSoundProfilesExist(page)
  await openApp(page)
  const seed = await fixtureTrack(page, SEED.title)
  const middle: FixtureTrack[] = await Promise.all(MIDDLE.map((title) => fixtureTrack(page, title)))
  counts = await mockSoundJourney(page, seed, middle, [await fixtureTrack(page, NO_PROFILE_END)])
})
test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

const panel = (page: Page) => page.getByRole('dialog', { name: 'Sound Journey' })
const path = (page: Page) => panel(page).getByRole('list', { name: 'Sound Journey' })

async function openJourney(page: Page, title = SEED.title) {
  await openAlbum(page, SEED.artist, SEED.album)
  const row = trackRow(page, title)
  await row.hover()
  await row.getByRole('button', { name: 'More actions' }).click()
  await page.getByRole('button', { name: 'Journey from here…' }).click()
  await expect(panel(page)).toContainText('Where to?')
}

async function searchAndPick(page: Page, title: string) {
  await panel(page).getByRole('searchbox', { name: 'Search for the destination song' }).fill(title)
  await panel(page).getByRole('list', { name: 'Search for the destination song' })
    .getByRole('button', { name: new RegExp(`^${title}`) }).first().click()
}

test('a journey to a searched song lists the path, follows the length chips and plays from the start', async ({ page }) => {
  await openJourney(page)
  await searchAndPick(page, DESTINATION)
  await expect(path(page).getByRole('button')).toHaveCount(3)
  await expect(path(page).getByRole('button').first()).toContainText(SEED.title)
  await expect(path(page).getByRole('button').last()).toContainText(DESTINATION)
  await expect(panel(page)).toContainText(`${SEED.title}→${DESTINATION}`)
  expect(counts.at(-1)).toBe('25')

  const lengths = panel(page).getByRole('group', { name: 'Journey length' })
  await expect(lengths.getByRole('button', { name: '25 tracks' })).toHaveAttribute('aria-pressed', 'true')
  await lengths.getByRole('button', { name: '40 tracks' }).click()
  await expect(lengths.getByRole('button', { name: '40 tracks' })).toHaveAttribute('aria-pressed', 'true')
  await expect.poll(() => counts.at(-1)).toBe('40')

  await panel(page).getByRole('button', { name: 'Play journey' }).click()
  await expect(panel(page)).toHaveCount(0)
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText(SEED.title)
})

test('the queue offers destinations; a stop plays from there and Change destination goes back', async ({ page }) => {
  await openAlbum(page, SEED.artist, SEED.album)
  await trackRow(page, SEED.title).getByRole('button', { name: 'Play' }).first().click()
  await expectAudioPlaying(page)
  await openJourney(page)
  const fromQueue = panel(page).getByRole('list', { name: 'From your queue' })
  await expect(fromQueue.getByRole('button').first()).toBeVisible()
  await expect(fromQueue).not.toContainText(SEED.title)
  const picked = (await fromQueue.getByRole('button').first().locator('span span').first().textContent()) ?? ''
  await fromQueue.getByRole('button').first().click()
  await expect(path(page).getByRole('button').last()).toContainText(picked)

  await panel(page).getByRole('button', { name: 'Change destination' }).click()
  await expect(panel(page)).toContainText('Where to?')
  await searchAndPick(page, DESTINATION)
  await path(page).getByRole('button', { name: `Play from ${MIDDLE[0]}` }).click()
  await expect(panel(page)).toHaveCount(0)
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText(MIDDLE[0])
})

test('Save as playlist names it after both ends and numbers a second copy; Add to queue closes the panel', async ({ page }) => {
  const name = `Journey: ${SEED.title} → ${DESTINATION}`
  try {
    for (const saved of [name, `${name} (2)`]) {
      await openJourney(page)
      await searchAndPick(page, DESTINATION)
      await panel(page).getByRole('button', { name: 'Save as playlist' }).click()
      await expect(panel(page).getByRole('status')).toHaveText(`Saved as playlist “${saved}”.`)
      await expect(panel(page).getByRole('button', { name: 'Save as playlist' })).toBeDisabled()
      await panel(page).getByRole('button', { name: 'Close' }).click()
    }
    const list: { id: string; name: string; track_count: number }[] = await (await page.request.get('/api/playlists')).json()
    expect(list.find((p) => p.name === name)?.track_count).toBe(3)

    await openJourney(page)
    await searchAndPick(page, DESTINATION)
    await panel(page).getByRole('button', { name: 'Add to queue' }).click()
    await expect(panel(page)).toHaveCount(0)
  } finally {
    const list: { id: string; name: string }[] = await (await page.request.get('/api/playlists')).json()
    for (const playlist of list.filter((p) => p.name.startsWith(name))) await page.request.delete(`/api/playlists/${playlist.id}`)
  }
})

test('a destination without a sound profile asks for another; a start without one says so', async ({ page }) => {
  await openJourney(page)
  await searchAndPick(page, NO_PROFILE_END)
  await expect(panel(page).getByRole('status')).toHaveText('That song has no sound profile yet. Pick another.')
  await expect(panel(page)).toContainText('Where to?')
  await panel(page).getByRole('button', { name: 'Close' }).click()

  // No mock for this start: the real server has no profile for it.
  await openJourney(page, 'Ink Sky')
  await searchAndPick(page, DESTINATION)
  await expect(panel(page).getByRole('status')).toHaveText('This track has no sound profile yet.')
})
