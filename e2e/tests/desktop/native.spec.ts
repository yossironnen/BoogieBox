/**
 * The desktop app's Hi-Res links (`POST /api/native/stream-tokens`, `/media/n/{token}`) and its Activity row.
 * Playwright can't drive the Tauri shell or its audio engine; this covers the server side the app relies on.
 */

import { request as playwrightRequest, type APIRequestContext, type Page } from '@playwright/test'
import { PROVIDER_URL } from '../../support/providers.ts'
import { BASE_URL } from '../../support/paths.ts'
import { expect, openApp, test } from '../../support/test.ts'

type NativeToken = {
  id: string
  url?: string
  error?: string
  format?: string | null
  sampleRate?: number | null
  bitsPerSample?: number | null
  decode?: string
}

test.beforeEach(async ({ page }) => openApp(page))

async function trackId(page: Page, title: string): Promise<string> {
  const result = await (await page.request.get('/api/search', { params: { q: title, limit: 5 } })).json()
  const track = (result.tracks as Array<{ id: string; title: string }>).find(t => t.title === title)
  expect(track, `track ${title}`).toBeTruthy()
  return String(track!.id)
}

async function links(page: Page, ids: string[]): Promise<NativeToken[]> {
  const res = await page.request.post('/api/native/stream-tokens', { data: { ids, client: 'E2E-PC' } })
  expect(res.ok()).toBe(true)
  return ((await res.json()) as { tokens: NativeToken[] }).tokens
}

/** No cookie: the link itself is the authorization. */
async function anonymous(): Promise<APIRequestContext> {
  return playwrightRequest.newContext({ baseURL: BASE_URL })
}

test('a track link serves the original file with Range, without a session', async ({ page }) => {
  const id = await trackId(page, 'Antenna Bloom')
  const [token] = await links(page, [id])
  expect(token).toMatchObject({ id, decode: 'native' })
  expect(token.url).toMatch(/^\/media\/n\//)
  expect(token.sampleRate).toBeGreaterThan(0)
  expect(token.bitsPerSample).toBeGreaterThan(0)

  const client = await anonymous()
  try {
    const part = await client.get(token.url!, { headers: { Range: 'bytes=0-99' } })
    expect(part.status()).toBe(206)
    expect(part.headers()['content-range']).toMatch(/^bytes 0-99\/\d+$/)
    const body = await part.body()
    expect(body.length).toBe(100)
    expect(body.subarray(0, 4).toString('latin1')).toBe('fLaC')
    expect((await client.get('/media/n/not-a-token')).status()).toBe(404)
  } finally {
    await client.dispose()
  }
})

test('unknown ids answer per item, an empty list is refused', async ({ page }) => {
  const [token] = await links(page, ['00000000-0000-7000-8000-000000000000'])
  expect(token.error).toBe('not_found')
  expect((await page.request.post('/api/native/stream-tokens', { data: { ids: [] } })).status()).toBe(400)
})

test('a radio station link plays live through the relay', async ({ page }) => {
  const created = await page.request.post('/api/radio-stations', {
    data: { name: 'E2E Native Radio', streamUrl: `${PROVIDER_URL}/radio/stream.mp3`, homepageUrl: '' },
  })
  expect(created.status()).toBe(201)
  const station = (await created.json()) as { id: string }
  try {
    const [token] = await links(page, [`radio:${station.id}`])
    expect(token).toMatchObject({ id: `radio:${station.id}`, decode: 'live' })
    expect(token.url).toMatch(/^\/media\/n\//)
    expect(token.format ?? null).toBeNull()
  } finally {
    await page.request.delete(`/api/radio-stations/${station.id}`)
  }
})

test('the desktop engine shows on Activity as "desktop" with its machine name', async ({ page }) => {
  const id = await trackId(page, 'Antenna Bloom')
  const beat = (stopped: boolean) => page.request.post('/api/activity/heartbeat', {
    data: {
      playerId: 'e2e-native-engine', trackId: id, positionSec: 1, durationSec: 5, paused: false, stopped,
      output: 'native', client: 'E2E-PC', outputFormat: 'FLAC 44.1 kHz · 16-bit',
    },
  })
  expect((await beat(false)).status()).toBe(204)
  try {
    const snapshot = await (await page.request.get('/api/activity')).json()
    const row = (snapshot.playing as Array<{ source: string; client?: string; outputFormat?: string }>).find(r => r.source === 'desktop')
    expect(row, 'desktop row').toBeTruthy()
    expect(row!.client).toBe('E2E-PC')
    expect(row!.outputFormat).toBe('FLAC 44.1 kHz · 16-bit')
  } finally {
    await beat(true)
  }
})
