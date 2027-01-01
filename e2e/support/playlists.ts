/**
 * Playlists for specs that need one filled: made and removed over the API, so the test can go straight to its subject.
 */

import { expect, type Page } from '@playwright/test'
import { fixtureTrack, type FixtureTrack } from './boogiemix.ts'
import { uniqueName } from './test.ts'

export type FilledPlaylist = { id: string; name: string; tracks: FixtureTrack[] }

/** Runs `body` with a new manual playlist holding these fixture tracks, and deletes the playlist afterwards. */
export async function withPlaylist(
  page: Page, prefix: string, titles: string[], body: (playlist: FilledPlaylist) => Promise<void>,
): Promise<void> {
  const name = uniqueName(prefix)
  const created = await page.request.post('/api/playlists', { data: { name } })
  expect(created.ok()).toBe(true)
  const { id }: { id: string } = await created.json()
  try {
    const tracks: FixtureTrack[] = []
    for (const title of titles) {
      const track = await fixtureTrack(page, title)
      expect((await page.request.post(`/api/playlists/${id}/tracks`, { data: { track_id: track.id } })).ok()).toBe(true)
      tracks.push(track)
    }
    await body({ id, name, tracks })
  } finally {
    await page.request.delete(`/api/playlists/${id}`)
  }
}

/** Titles of a playlist as the server has it, in order. */
export async function playlistTitles(page: Page, id: string): Promise<string[]> {
  const tracks: Array<{ title: string }> = await (await page.request.get(`/api/playlists/${id}/tracks`)).json()
  return tracks.map((track) => track.title)
}

/** Titles in the signed-in user's saved play queue, in order. */
export async function queueTitles(page: Page): Promise<string[]> {
  const { queue }: { queue: { entries: { track?: { title: string } }[] } | null } =
    await (await page.request.get('/api/play-queue')).json()
  return (queue?.entries ?? []).map((entry) => entry.track?.title ?? '')
}

/** Answers `GET /api/playlists/{id}/smooth-order` with these tracks in this order. */
export async function mockSmoothOrder(page: Page, id: string, ordered: FixtureTrack[]) {
  await page.route(`**/api/playlists/${id}/smooth-order`, (route) => route.fulfill({
    json: { trackIds: ordered.map((track) => track.id) },
  }))
}

/** Answers `GET /api/playlists/{id}/suggestions` with real fixture tracks. Returns a counter of the requests. */
export async function mockSuggestions(page: Page, id: string, titles: string[]): Promise<{ requests: number }> {
  const tracks = await Promise.all(titles.map((title) => fixtureTrack(page, title)))
  const seen = { requests: 0 }
  await page.route(`**/api/playlists/${id}/suggestions*`, (route) => {
    seen.requests += 1
    return route.fulfill({ json: { tracks: tracks.map((track, i) => ({ ...track, similarity: 0.9 - i * 0.05 })) } })
  })
  return seen
}

/** Eight fixture tracks to suggest: six fit on screen, two wait. */
export const SUGGESTED = [
  'Harbor Lights', 'Glass Current', 'Low Tide Radio', 'Antenna Bloom', 'Static Lullaby', 'Ink Sky',
  'Folded Orbit', 'Gull Parade',
]
