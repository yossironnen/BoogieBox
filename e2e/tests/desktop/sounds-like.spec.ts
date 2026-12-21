/**
 * Deep Analysis 2.0 "Sounds Like This" and Sound Radio on desktop: the track menu entries, the modal, playing from
 * it, and the dock's wave button; "Sonically Similar" albums on the album page. The release suite has no sound model, so the app is told profiles exist and the
 * picks for one seed track are answered in the browser with real fixture tracks (support/boogiemix.ts); a track
 * without a mock reaches the server, which has no profile for it.
 */

import { fixtureTrack, mockSimilarAlbums, mockSoundProfilesExist, mockSoundsLike } from '../../support/boogiemix.ts'
import { dock, expect, expectAudioPlaying, main, openAlbum, openApp, test, trackRow } from '../../support/test.ts'
import type { Page } from '@playwright/test'

const SEED = { artist: 'The Velvet Owls', album: 'Paper Moons', title: 'Cardboard Comet' }
const SIMILAR = ['Window Seat', 'Antenna Bloom']

test.beforeEach(async ({ page }) => {
  await mockSoundProfilesExist(page)
  await openApp(page)
  const seed = await fixtureTrack(page, SEED.title)
  await mockSoundsLike(page, seed, await Promise.all(SIMILAR.map((title) => fixtureTrack(page, title))))
})
test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

async function trackMenu(page: Page, title: string) {
  await openAlbum(page, SEED.artist, SEED.album)
  const row = trackRow(page, title)
  await row.hover()
  await row.getByRole('button', { name: 'More actions' }).click()
}

const panel = (page: Page) => page.getByRole('dialog', { name: 'Sounds Like This' })

test('Sounds Like This lists similar tracks and plays the one picked', async ({ page }) => {
  await trackMenu(page, SEED.title)
  await page.getByRole('button', { name: 'Sounds Like This' }).click()
  await expect(panel(page)).toContainText(SEED.title)
  await expect(panel(page)).toContainText(SEED.artist)
  const list = panel(page).getByRole('list', { name: 'Sounds Like This' })
  await expect(list.getByRole('button')).toHaveCount(SIMILAR.length)
  await expect(list.getByRole('button').first()).toContainText(SIMILAR[0])

  await list.getByRole('button', { name: `Play ${SIMILAR[1]}` }).click()
  await expect(panel(page)).toHaveCount(0)
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText(SIMILAR[1])
})

test('Sound Radio from the track menu starts with the track itself', async ({ page }) => {
  await trackMenu(page, SEED.title)
  await page.getByRole('button', { name: 'Sound Radio' }).click()
  await expectAudioPlaying(page)
  await expect(dock(page)).toContainText(SEED.title)
  // Sound Radio shows no panel when it starts.
  await expect(panel(page)).toHaveCount(0)
})

test('a track without a sound profile says so', async ({ page }) => {
  await trackMenu(page, 'Ink Sky')
  await page.getByRole('button', { name: 'Sounds Like This' }).click()
  await expect(panel(page).getByRole('status')).toHaveText('This track has no sound profile yet.')
  await panel(page).getByRole('button', { name: 'Close' }).click()
  await expect(panel(page)).toHaveCount(0)
})

test('the dock wave button opens Sounds Like This for the playing track, whose Sound Radio button plays', async ({ page }) => {
  await openAlbum(page, SEED.artist, SEED.album)
  await trackRow(page, SEED.title).getByRole('button', { name: 'Play' }).first().click()
  await expectAudioPlaying(page)
  await dock(page).getByRole('button', { name: 'Sounds Like This' }).click()
  await expect(panel(page)).toContainText(SEED.title)
  await panel(page).getByRole('button', { name: 'Sound Radio' }).click()
  await expect(panel(page)).toHaveCount(0)
  await expect(dock(page)).toContainText(SEED.title)
  await expectAudioPlaying(page)
})

test('an album page ends with Sonically Similar albums, and a tile opens its album', async ({ page }) => {
  await mockSimilarAlbums(page, ['Quiet Hours', 'Night Signals'])
  await openAlbum(page, SEED.artist, SEED.album)
  await expect(main(page).getByText('Sonically Similar', { exact: true })).toBeVisible()
  const first = main(page).getByTitle('Quiet Hours – Mira Kestrel', { exact: true })
  await expect(first).toBeVisible()
  await expect(main(page).getByTitle('Night Signals – Aurora Static', { exact: true })).toBeVisible()
  await first.click()
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name: 'Quiet Hours' })).toBeVisible()
  await expect(trackRow(page, 'Blue Hour Waltz')).toBeVisible()
})

test('Sonically Similar stays away when no album has a sound profile', async ({ page }) => {
  const answered = page.waitForResponse((res) => /\/api\/albums\/[^/]+\/sounds-like/.test(res.url()))
  await openAlbum(page, SEED.artist, SEED.album)
  const res = await answered
  expect(res.status()).toBe(200)
  expect((await res.json()).albums).toEqual([])
  await expect(trackRow(page, SEED.title)).toBeVisible()
  await expect(main(page).getByText('Sonically Similar', { exact: true })).toHaveCount(0)
})
