/**
 * Shared `test` for the UI release suite. Every test fails on uncaught page errors, app console errors and
 * HTTP 5xx responses, so a page that "looks fine" but is throwing still fails the release check.
 */

import { test as base, expect, type Locator, type Page } from '@playwright/test'

type Guard = { allowServerErrors: boolean; allowConsoleErrors: RegExp[] }

// The browser logs every non-2xx sub-resource (missing artist photos, 404 artwork retries) as a console
// error; those are expected with a tag-only fixture library and are covered by HTTP status checks instead.
const IGNORED_CONSOLE = [/Failed to load resource/]

export const test = base.extend<Guard & { guard: void }>({
  allowServerErrors: [false, { option: true }],
  allowConsoleErrors: [[], { option: true }],
  guard: [
    async ({ page, allowServerErrors, allowConsoleErrors }, use, testInfo) => {
      // Tests share one signed-in admin, and the play queue is kept on the server per user: start each test
      // without the queue the previous one left (a page load would restore it). Before sign-in this is a 401.
      await page.request.put('/api/play-queue', { data: { ids: [], currentIndex: null }, failOnStatusCode: false }).catch(() => {})
      const problems: string[] = []
      page.on('pageerror', (error) => problems.push(`Uncaught: ${error.message}`))
      page.on('console', (msg) => {
        if (msg.type() !== 'error') return
        const text = msg.text()
        if ([...IGNORED_CONSOLE, ...allowConsoleErrors].some((re) => re.test(text))) return
        problems.push(`console.error: ${text}`)
      })
      page.on('response', (res) => {
        if (!allowServerErrors && res.status() >= 500) problems.push(`HTTP ${res.status()} ${res.request().method()} ${res.url()}`)
      })
      await use()
      if (problems.length > 0) {
        await testInfo.attach('page-problems', { body: problems.join('\n'), contentType: 'text/plain' })
        expect(problems, 'page errors, app console errors or HTTP 5xx during the test').toEqual([])
      }
    },
    { auto: true },
  ],
})

export { expect }

/** A CSS custom property on :root, e.g. the page color of the theme in use. */
export function rootToken(page: Page, name: string): Promise<string> {
  return page.evaluate((key) => getComputedStyle(document.documentElement).getPropertyValue(key).trim(), name)
}

/** Clicks a theme mode button and waits until the server has stored the choice. */
export async function pickTheme(page: Page, button: string): Promise<void> {
  const saved = page.waitForResponse((res) => res.request().method() === 'PUT' && res.url().endsWith('/api/user/settings')
    && (res.request().postData() ?? '').includes('uiThemeMode'))
  await page.getByRole('group', { name: 'New design theme mode' }).getByRole('button', { name: button, exact: true }).click()
  expect((await saved).ok(), `${button} is stored by the server`).toBe(true)
}

/** Forgets this browser's cached theme, so the next load can only take it from the server. */
export async function forgetCachedTheme(page: Page): Promise<void> {
  await page.evaluate(() => Object.keys(localStorage)
    .filter((key) => key.startsWith('boogiebox.ui.hybridThemeMode'))
    .forEach((key) => localStorage.removeItem(key)))
}

export function main(page: Page): Locator {
  return page.getByRole('main')
}

/**
 * Desktop sidebar navigation. While Settings is open it has the left bar to itself (no app menu,
 * so no "Settings" button); its Home row, after "Back to Settings" when inside Advanced, gives the menu back.
 */
export async function goTo(page: Page, view: 'Home' | 'Search' | 'Browse Music' | 'Playlists' | 'Mixes' | 'Activity' | 'Settings') {
  const nav = page.getByRole('navigation')
  const inSettings = (await nav.getByRole('button', { name: 'Settings', exact: true }).count()) === 0
  if (inSettings) {
    if (view === 'Settings') return
    const back = nav.getByRole('button', { name: 'Back to Settings' })
    if (await back.count()) await back.click()
    await nav.getByRole('button', { name: 'Home', exact: true }).click()
    await expect(nav.getByRole('button', { name: 'Settings', exact: true })).toBeVisible()
    if (view === 'Home') return
  }
  await nav.getByRole('button', { name: view, exact: true }).click()
}

export async function openSettingsTab(page: Page, tab: string) {
  await goTo(page, 'Settings')
  const nav = page.getByRole('navigation')
  const tabs = nav.getByRole('tablist', { name: 'Settings sections' })
  const back = nav.getByRole('button', { name: 'Back to Settings' })
  // Settings reopens where it was left this session, which can be inside Advanced.
  await expect(tabs.or(back)).toBeVisible()
  if (await back.isVisible()) await back.click()
  await tabs.getByRole('tab', { name: tab, exact: true }).click()
}

/** Opens one section of Settings › Advanced (the list drills into Advanced, one section at a time). */
export async function openAdvancedSection(page: Page, section: string) {
  await openSettingsTab(page, 'Advanced')
  await page.getByRole('tablist', { name: 'Advanced sections' }).getByRole('tab', { name: section, exact: true }).click()
}

/** Loads the app and waits for the signed-in desktop shell. */
export async function openApp(page: Page) {
  await page.goto('/')
  await expect(page.getByRole('navigation').getByRole('button', { name: 'Home', exact: true })).toBeVisible()
}

export async function openArtist(page: Page, artist: string) {
  await goTo(page, 'Browse Music')
  await page.getByRole('group', { name: 'Browse by' }).getByRole('button', { name: /^Artists/ }).click()
  await main(page).getByText(artist, { exact: true }).first().click()
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name: artist })).toBeVisible()
}

export async function openAlbum(page: Page, artist: string, album: string) {
  await openArtist(page, artist)
  await main(page).getByText(album, { exact: true }).first().click()
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name: album })).toBeVisible()
}

/** A track row in album/artist track lists: the nearest ancestor of the title that has its own Play button. */
export function trackRow(page: Page, title: string): Locator {
  return main(page).getByText(title, { exact: true }).first().locator('xpath=ancestor::*[.//button[@aria-label="Play" or @title="Play"]][1]')
}

/** The desktop playback dock. */
export function dock(page: Page): Locator {
  return page.locator('xpath=//button[@aria-label="Previous track"]/ancestor::*[.//button[@aria-label="Playback queue"]][1]')
}

export type AudioState = { src: string; currentTime: number; paused: boolean; error: number | null }

/** State of the audio element currently holding a track (the player keeps a second element for preloading). */
export async function audioState(page: Page): Promise<AudioState | null> {
  return page.evaluate(() => {
    const els = Array.from(document.querySelectorAll('audio')).filter((a) => a.currentSrc || a.src)
    const active = els.find((a) => !a.paused) ?? els[0]
    if (!active) return null
    return { src: active.currentSrc || active.src, currentTime: active.currentTime, paused: active.paused, error: active.error?.code ?? null }
  })
}

/** Waits until audio is actually advancing past `seconds`, i.e. the stream decoded and is playing. */
export async function expectAudioPlaying(page: Page, seconds = 1) {
  await expect
    .poll(async () => {
      const state = await audioState(page)
      if (state?.error) throw new Error(`Media error ${state.error} for ${state.src}`)
      return state && !state.paused ? state.currentTime : -1
    }, { timeout: 20_000, message: 'audio should start and advance' })
    .toBeGreaterThan(seconds)
}

export type MediaSessionSnapshot = {
  title: string | null
  artist: string | null
  album: string | null
  artwork: string[]
  playbackState: string
  handlers: string[]
}

/**
 * Records the app's MediaSession action handlers so tests can press the OS controls. Call before
 * `openApp` (it is an init script); then use `mediaSession` and `pressMediaKey`.
 */
export async function captureMediaSession(page: Page) {
  await page.addInitScript(() => {
    const session = navigator.mediaSession
    if (!session) return
    const handlers: Record<string, ((details: object) => void) | null> = {}
    ;(window as unknown as { __bbMediaHandlers: typeof handlers }).__bbMediaHandlers = handlers
    const original = session.setActionHandler.bind(session)
    session.setActionHandler = (action, handler) => {
      handlers[action] = handler as ((details: object) => void) | null
      original(action, handler)
    }
  })
}

export async function mediaSession(page: Page): Promise<MediaSessionSnapshot> {
  return page.evaluate(() => {
    const session = navigator.mediaSession
    const handlers = (window as unknown as { __bbMediaHandlers?: Record<string, unknown> }).__bbMediaHandlers ?? {}
    return {
      title: session.metadata?.title ?? null,
      artist: session.metadata?.artist ?? null,
      album: session.metadata?.album ?? null,
      artwork: Array.from(session.metadata?.artwork ?? []).map((art) => art.src),
      playbackState: session.playbackState,
      handlers: Object.keys(handlers).filter((action) => handlers[action]).sort(),
    }
  })
}

/** Invokes the app's MediaSession handler for `action`, as an OS media key would. */
export async function pressMediaKey(page: Page, action: string, details: Record<string, unknown> = {}) {
  await page.evaluate(([name, extra]) => {
    const handlers = (window as unknown as { __bbMediaHandlers?: Record<string, ((d: object) => void) | null> }).__bbMediaHandlers
    const handler = handlers?.[name as string]
    if (!handler) throw new Error(`no MediaSession handler for ${name}`)
    handler({ action: name, ...(extra as object) })
  }, [action, details] as const)
}

export function uniqueName(prefix: string): string {
  return `${prefix} ${Date.now().toString(36)}`
}
