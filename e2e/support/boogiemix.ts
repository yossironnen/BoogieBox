/**
 * Synthetic BoogieMix answers for specs that mock deep analysis in the browser (page.route): the release suite
 * has no PyTorch and no sound model, so these states can't come from the real server.
 */

import type { Page } from '@playwright/test'

export type DeepRuntime = { ready: boolean; gpu?: boolean; beatGrid?: { problem: string; tracks: number } | null }

/** `GET /api/boogiemix/deep-analysis/status` for a runtime that is (or isn't) ready. */
export function deepStatus(runtime: DeepRuntime) {
  const component = (available: boolean) => ({ available, version: null, detail: null })
  return {
    enabled: runtime.ready,
    runtime: {
      pythonAvailable: runtime.ready, ffmpegAvailable: true, demucsCallable: runtime.ready, torchAvailable: runtime.ready,
      gpuAvailable: !!runtime.gpu, enabled: runtime.ready, details: [], missingCapabilities: [],
      summary: runtime.ready ? 'Deep analysis is ready.' : 'Deep analysis is not available.',
      python: component(runtime.ready), ffmpeg: component(true), demucs: component(runtime.ready),
      torch: component(runtime.ready), gpu: component(!!runtime.gpu),
    },
    queue: { pending: 0, running: 0, failed: 0, skipped: 0, done: 0 },
    cache: { analyzedTracks: 0, estimatedBytes: 0, oldestCreatedAt: null, newestCreatedAt: null },
    controls: { backgroundMode: 'off', pauseBackground: false },
    beatGrid: runtime.beatGrid ?? null,
  }
}

/**
 * Makes the app believe tracks have sound profiles, so "Sounds Like This" and Sound Radio are offered. Call before
 * the page loads: the app asks once and keeps the answer for five minutes.
 */
export async function mockSoundProfilesExist(page: Page) {
  await page.route('**/api/boogiemix/sound-profiles/status', (route) => route.fulfill({
    json: { modelReady: true, profiled: 3, total: 10, running: false, failed: 0, paused: false, hold: null },
  }))
}

export type FixtureTrack = { id: string | number; title: string; artist?: string; album?: string; duration?: number }

/** A fixture track as the server returns it (the search endpoint), so a mocked answer can carry real tracks. */
export async function fixtureTrack(page: Page, title: string): Promise<FixtureTrack> {
  const result = await (await page.request.get('/api/search', { params: { q: title, limit: 5 } })).json()
  const track = (result.tracks as FixtureTrack[]).find((t) => t.title === title)
  if (!track) throw new Error(`fixture track ${title} not found`)
  return track
}

/**
 * Answers `GET /api/tracks/{seed}/sounds-like` and `/sound-radio` with real fixture tracks (the server has no
 * profiles to pick from). Other tracks still reach the server, which answers 409 `no_profile`.
 */
export async function mockSoundsLike(page: Page, seed: FixtureTrack, similar: FixtureTrack[]) {
  await page.route(`**/api/tracks/${seed.id}/sounds-like*`, (route) => route.fulfill({
    json: { seed, tracks: similar.map((track, i) => ({ ...track, similarity: 0.9 - i * 0.1 })) },
  }))
  await page.route(`**/api/tracks/${seed.id}/sound-radio*`, (route) => route.fulfill({
    json: { seed, tracks: [seed, ...similar] },
  }))
}

/**
 * Answers `GET /api/albums/{id}/sounds-like` for every album with these real fixture albums ("Sonically Similar" on
 * the album page). Without it the server answers an empty list: it has no profiles.
 */
export async function mockSimilarAlbums(page: Page, titles: string[]) {
  const all = await (await page.request.get('/api/albums')).json() as Array<{ id: string; title: string }>
  const albums = titles.map((title) => {
    const album = all.find((a) => a.title === title)
    if (!album) throw new Error(`fixture album ${title} not found`)
    return album
  })
  await page.route('**/api/albums/*/sounds-like*', (route) => route.fulfill({
    json: { albums: albums.map((album, i) => ({ ...album, similarity: 0.9 - i * 0.1 })) },
  }))
}

/**
 * Answers `GET /api/tracks/{seed}/journey?to=…` with real fixture tracks: the seed, `middle`, then the destination
 * (whichever track was picked). `noProfileEnd` destinations get the server's 409 `no_profile_end`. Returns the
 * `count` of every request, so a spec can see the length chips at work. Other starts still reach the server.
 */
export async function mockSoundJourney(
  page: Page, seed: FixtureTrack, middle: FixtureTrack[], noProfileEnd: FixtureTrack[] = [],
): Promise<string[]> {
  const counts: string[] = []
  await page.route(`**/api/tracks/${seed.id}/journey*`, async (route) => {
    const url = new URL(route.request().url())
    counts.push(url.searchParams.get('count') ?? '')
    const to = url.searchParams.get('to') ?? ''
    if (noProfileEnd.some((t) => String(t.id) === to)) {
      return route.fulfill({ status: 409, json: { error: 'no_profile_end' } })
    }
    const end = await (await page.request.get(`/api/tracks/${to}`)).json() as FixtureTrack
    const stops = [seed, ...middle, end]
    return route.fulfill({
      json: {
        tracks: stops.map((t, i) => ({ ...t, to_start: i / (stops.length - 1), to_end: 1 - i / (stops.length - 1) })),
      },
    })
  })
  return counts
}
