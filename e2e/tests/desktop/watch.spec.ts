/**
 * Scan when files change: the switch in Settings › Scanning, and a real run of it. Files added, renamed and deleted
 * in the library folder are scanned about 30 s after the last change, without anyone pressing Scan.
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import type { Page } from '@playwright/test'
import { TRACK_COUNT } from '../../support/library.ts'
import { MUSIC_DIR, resolveFfmpeg, resolveServerBuild, RUN_DIR } from '../../support/paths.ts'
import { expect, main, openApp, openSettingsTab, test } from '../../support/test.ts'

type Library = { id: string; track_count: number; watch_enabled: boolean }
type Track = { id: string; title: string; file_path: string }

const ARTIST = 'Wren Halloway'
const artistDir = path.join(MUSIC_DIR, ARTIST)
const albumDir = path.join(artistDir, 'Paper Lanterns')

async function library(page: Page): Promise<Library> {
  return (await (await page.request.get('/api/libraries')).json())[0]
}

async function find(page: Page, title: string): Promise<Track | undefined> {
  const result = await (await page.request.get('/api/search', { params: { q: title, limit: 5 } })).json()
  return (result.tracks as Track[]).find((track) => track.title === title)
}

function makeTrack(file: string, title: string, number: number) {
  execFileSync(resolveFfmpeg(resolveServerBuild().releaseDir), [
    '-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', `sine=frequency=${850 + number * 30}:duration=${10 + number}`,
    '-metadata', `title=${title}`, '-metadata', `artist=${ARTIST}`, '-metadata', `album_artist=${ARTIST}`,
    '-metadata', 'album=Paper Lanterns', '-metadata', `track=${number}/2`, '-metadata', 'genre=Folk',
    '-c:a', 'libmp3lame', '-b:a', '128k', '-id3v2_version', '3', file,
  ])
}

test.beforeEach(async ({ page }) => openApp(page))

test('the switch is on by default, saves at once and is kept', async ({ page }) => {
  const watch = main(page).getByRole('switch', { name: 'Scan E2E Music when files change' })
  try {
    await openSettingsTab(page, 'Scanning')
    await expect(main(page).getByText('Scan when files change', { exact: true })).toBeVisible()
    await expect(watch).toBeChecked()
    await watch.click()
    await expect(watch).not.toBeChecked()
    expect((await library(page)).watch_enabled).toBe(false)

    await page.reload()
    await openSettingsTab(page, 'Scanning')
    await expect(watch).not.toBeChecked()
    await watch.click()
    await expect(watch).toBeChecked()
    expect((await library(page)).watch_enabled).toBe(true)
  } finally {
    await page.request.put(`/api/libraries/${(await library(page)).id}/watch`, { data: { enabled: true } })
  }
})

test('files added, renamed and deleted are scanned by themselves; a renamed one stays the same track', async ({ page }) => {
  // Two waits of about 30 s each: the server lets a folder go quiet before it scans.
  test.setTimeout(180_000)
  const settle = { timeout: 75_000, intervals: [1_000] }
  const staging = path.join(RUN_DIR, 'watch-staging')
  const file = (name: string) => path.join(albumDir, name)
  try {
    fs.mkdirSync(staging, { recursive: true })
    makeTrack(path.join(staging, '01 Dusk Signal.mp3'), 'Dusk Signal', 1)
    makeTrack(path.join(staging, '02 Wick and Wire.mp3'), 'Wick and Wire', 2)

    await test.step('added', async () => {
      fs.cpSync(staging, albumDir, { recursive: true })
      await expect.poll(async () => (await library(page)).track_count, settle).toBe(TRACK_COUNT + 2)
    })

    const before = (await find(page, 'Dusk Signal'))!
    await test.step('one renamed, one deleted', async () => {
      await expect(async () => fs.renameSync(file('01 Dusk Signal.mp3'), file('01 Dusk Signal (remaster).mp3'))).toPass({ timeout: 15_000 })
      fs.rmSync(file('02 Wick and Wire.mp3'))
      await expect.poll(async () => (await library(page)).track_count, settle).toBe(TRACK_COUNT + 1)
      const after = (await (await page.request.get(`/api/tracks/${before.id}`)).json()) as Track
      expect(path.basename(after.file_path)).toBe('01 Dusk Signal (remaster).mp3')
      expect(await find(page, 'Wick and Wire')).toBeUndefined()
    })
  } finally {
    // Back to the fixture library for the specs that follow, without waiting for the watcher.
    fs.rmSync(staging, { recursive: true, force: true })
    fs.rmSync(artistDir, { recursive: true, force: true })
    await page.request.post(`/api/libraries/${(await library(page)).id}/scan`)
    await expect.poll(async () => (await library(page)).track_count, { timeout: 60_000 }).toBe(TRACK_COUNT)
  }
})
