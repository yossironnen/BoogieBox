/**
 * The play queue is kept on the server (`/api/play-queue`, one per user, shared with Subsonic apps): a reload
 * restores the queue, the current track and its position, paused, with repeat; a paused page takes a newer
 * queue saved on another device when it gets focus; Clear empties the saved queue.
 */

import type { Page } from '@playwright/test'
import { ALBUMS } from '../../support/library.ts'
import { audioState, dock, expect, expectAudioPlaying, main, openAlbum, openApp, test } from '../../support/test.ts'

type SavedQueue = {
  entries: { id: string; kind: string; track?: { title: string } }[]
  currentIndex: number | null
  positionSec: number
  revision: number
  deviceId: string | null
  changedBy: string | null
  webState: { repeatMode?: string; shuffled?: boolean } | null
}

async function savedQueue(page: Page): Promise<SavedQueue | null> {
  return (await (await page.request.get('/api/play-queue')).json()).queue
}

/** Plays an album from the start and waits for audio. */
async function playAlbum(page: Page, album: (typeof ALBUMS)[number]) {
  await openAlbum(page, album.artist, album.album)
  await main(page).getByRole('button', { name: 'Play All', exact: true }).click()
  await expectAudioPlaying(page)
}

test.beforeEach(async ({ page }) => openApp(page))

test('a reload restores the queue, the current track and its position, paused, with repeat', async ({ page }) => {
  const album = ALBUMS[0]
  let pausedAt = 0
  let revision = 0

  await test.step('play, skip, repeat the queue, pause', async () => {
    await playAlbum(page, album)
    await dock(page).getByRole('button', { name: 'Next track' }).click()
    await expect(dock(page)).toContainText(album.tracks[1].title)
    await expectAudioPlaying(page, 1.5)
    await dock(page).getByRole('button', { name: 'Repeat off' }).click()
    await dock(page).getByRole('button', { name: 'Repeat track' }).click()
    await expect(dock(page).getByRole('button', { name: 'Repeat queue' })).toBeVisible()
    await dock(page).getByRole('button', { name: 'Pause' }).click()
    await expect.poll(async () => (await audioState(page))?.paused).toBe(true)
    pausedAt = (await audioState(page))!.currentTime
    // Queue changes are saved 0.5 s after the last one, so wait for the repeat mode as well as the pause position.
    await expect.poll(async () => {
      const queue = await savedQueue(page)
      return queue?.webState?.repeatMode === 'all' && Math.abs(queue.positionSec - pausedAt) < 0.5
    }).toBe(true)
    const saved = (await savedQueue(page))!
    expect(saved.entries.map((e) => e.track?.title)).toEqual(album.tracks.map((t) => t.title))
    expect(saved).toMatchObject({ currentIndex: 1, changedBy: 'BoogieBox web', webState: { repeatMode: 'all', shuffled: false } })
    revision = saved.revision
  })

  await test.step('reload', async () => {
    await page.reload()
    await expect(dock(page)).toContainText(album.tracks[1].title)
    await expect(dock(page).getByRole('button', { name: 'Play', exact: true })).toBeVisible()
    await expect(dock(page).getByRole('button', { name: 'Repeat queue' })).toBeVisible()
    await expect.poll(async () => Math.abs(((await audioState(page))?.currentTime ?? -10) - pausedAt)).toBeLessThan(0.5)
    expect((await audioState(page))!.paused).toBe(true)
    // Restoring saves nothing back.
    expect((await savedQueue(page))!.revision).toBe(revision)
  })

  await test.step('play continues from the saved position', async () => {
    await dock(page).getByRole('button', { name: 'Play', exact: true }).click()
    await expectAudioPlaying(page, pausedAt + 0.5)
    await expect(dock(page)).toContainText(album.tracks[1].title)
  })
})

test('a paused page takes a newer queue saved on another device when it gets focus', async ({ page }) => {
  const album = ALBUMS[2]
  await playAlbum(page, album)
  await dock(page).getByRole('button', { name: 'Pause' }).click()
  await expect.poll(async () => (await savedQueue(page))?.revision ?? 0).toBeGreaterThan(0)
  const saved = (await savedQueue(page))!

  // Another device saves the album in reverse, starting on its last track (paused pages re-read at most every 5 s).
  const reversed = [...saved.entries].reverse().map((e) => e.id)
  const other = await page.request.put('/api/play-queue', {
    data: { ids: reversed, currentIndex: 0, positionSec: 4, deviceId: 'e2e-other-device', client: 'BoogieBox mobile' },
  })
  expect(other.ok()).toBe(true)
  await page.waitForTimeout(5_500)
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))

  const last = album.tracks[album.tracks.length - 1].title
  await expect(dock(page)).toContainText(last)
  await expect.poll(async () => Math.abs(((await audioState(page))?.currentTime ?? -10) - 4)).toBeLessThan(0.5)
  expect((await audioState(page))!.paused).toBe(true)
  await dock(page).getByRole('button', { name: 'Playback queue' }).click()
  const options = page.getByRole('dialog', { name: 'Playback queue' }).getByRole('listbox', { name: 'Queued tracks' }).getByRole('option')
  await expect(options.first()).toContainText(last)
})

test('a playing page keeps its own queue when another device saves one', async ({ page }) => {
  const album = ALBUMS[0]
  await playAlbum(page, album)
  await expect.poll(async () => (await savedQueue(page))?.revision ?? 0).toBeGreaterThan(0)
  const saved = (await savedQueue(page))!
  const other = await page.request.put('/api/play-queue', {
    data: { ids: [saved.entries[2].id], currentIndex: 0, positionSec: 0, deviceId: 'e2e-other-device', client: 'Amperfy' },
  })
  expect(other.ok()).toBe(true)
  await page.waitForTimeout(5_500)
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await page.waitForTimeout(1_500)
  await expect(dock(page)).toContainText(album.tracks[0].title)
  expect((await audioState(page))!.paused).toBe(false)
})

test('Clear empties the saved queue and a reload starts empty', async ({ page }) => {
  await playAlbum(page, ALBUMS[1])
  await expect.poll(async () => (await savedQueue(page))?.revision ?? 0).toBeGreaterThan(0)
  await dock(page).getByRole('button', { name: 'Playback queue' }).click()
  await page.getByRole('dialog', { name: 'Playback queue' }).getByRole('button', { name: 'Clear', exact: true }).click()
  await expect.poll(async () => await savedQueue(page)).toBeNull()
  await page.reload()
  await expect(page.getByRole('navigation').getByRole('button', { name: 'Home', exact: true })).toBeVisible()
  await page.waitForTimeout(1_500)
  await expect(page.getByRole('button', { name: 'Previous track' })).toHaveCount(0)
})
