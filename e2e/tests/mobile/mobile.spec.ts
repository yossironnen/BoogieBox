/**
 * Mobile shell (phone viewport): tabs, browse drill-down, search and playback with the mini player.
 */

import { deepStatus, fixtureTrack, mockSoundJourney, mockSoundProfilesExist, mockSoundsLike } from '../../support/boogiemix.ts'
import { EDITIONS } from '../../support/library.ts'
import { IMPORTED_TITLES, writeImportFixture } from '../../support/m3u.ts'
import { mockSmoothOrder, mockSuggestions, playlistTitles, queueTitles, SUGGESTED, withPlaylist } from '../../support/playlists.ts'
import {
  audioState, captureMediaSession, expect, expectAudioPlaying, forgetCachedTheme, mediaSession, pickTheme, pressMediaKey, rootToken, test, uniqueName,
} from '../../support/test.ts'
import type { Page } from '@playwright/test'

const tabs = (page: Page) => page.getByRole('navigation', { name: 'Mobile tabs' })

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(tabs(page)).toBeVisible()
})

test('home shows recent albums and the tab bar', async ({ page }) => {
  await expect(page.getByRole('heading', { name: 'Recently Added Music' })).toBeVisible()
  for (const tab of ['Home', 'Browse', 'Search', 'Playlists', 'Now']) {
    await expect(tabs(page).getByRole('button', { name: tab, exact: true })).toBeVisible()
  }
})

test('every tab renders', async ({ page }) => {
  for (const tab of ['Browse', 'Search', 'Playlists', 'Now', 'Home']) {
    await tabs(page).getByRole('button', { name: tab, exact: true }).click()
    await expect(page.getByRole('main')).toBeVisible()
  }
})

test('browse artist → album → play a track', async ({ page }) => {
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: /^Mira Kestrel/ }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /^Quiet Hours/ }).click()
  const tracks = page.getByLabel('Album tracks')
  await expect(tracks.getByRole('button', { name: /^Blue Hour Waltz/ })).toBeVisible()
  await tracks.getByRole('button', { name: /^Window Seat/ }).click()
  await expectAudioPlaying(page)
  await expect(page.getByRole('button', { name: /^Open now playing for Mira Kestrel/ })).toBeVisible()
})

test('search finds and plays a track', async ({ page }) => {
  await tabs(page).getByRole('button', { name: 'Search', exact: true }).click()
  await page.getByRole('searchbox', { name: 'Search your music library' })
    .or(page.getByRole('textbox', { name: 'Search your music library' }))
    .fill('Cardboard')
  const hit = page.getByRole('main').getByText('Cardboard Comet', { exact: true }).first()
  await expect(hit).toBeVisible()
  await hit.click()
  await expectAudioPlaying(page)
})

test('Now Playing shows the current track and transport works', async ({ page }) => {
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: /^The Velvet Owls/ }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /^Paper Moons/ }).click()
  await page.getByLabel('Album tracks').getByRole('button', { name: /^Cardboard Comet/ }).click()
  await expectAudioPlaying(page)
  await tabs(page).getByRole('button', { name: 'Now', exact: true }).click()
  await expect(page.getByRole('main').getByText('Cardboard Comet').first()).toBeVisible()
  await page.getByRole('main').getByRole('button', { name: 'Next track' }).click()
  await expect(page.getByRole('main').getByText('Ink Sky').first()).toBeVisible()
  await page.getByRole('main').getByRole('button', { name: 'Pause' }).click()
  await expect(page.getByRole('main').getByRole('button', { name: 'Play', exact: true })).toBeVisible()
})

test('OS media controls follow the mobile player', async ({ page }) => {
  await captureMediaSession(page)
  await page.reload()
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: /^The Velvet Owls/ }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /^Paper Moons/ }).click()
  await page.getByLabel('Album tracks').getByRole('button', { name: /^Cardboard Comet/ }).click()
  await expectAudioPlaying(page)
  await expect.poll(async () => (await mediaSession(page)).title).toBe('Cardboard Comet')
  await pressMediaKey(page, 'nexttrack')
  await expect.poll(async () => (await mediaSession(page)).title).toBe('Ink Sky')
  await pressMediaKey(page, 'pause')
  await expect.poll(async () => (await mediaSession(page)).playbackState).toBe('paused')
})

test('import an M3U from the Playlists tab', async ({ page }) => {
  const name = uniqueName('E2E Mobile Import')
  const file = writeImportFixture(`${name}.m3u`)
  await tabs(page).getByRole('button', { name: 'Playlists', exact: true }).click()
  const chooser = page.waitForEvent('filechooser')
  await page.getByRole('main').getByRole('button', { name: 'Import playlist' }).click()
  await (await chooser).setFiles(file)

  const sheet = page.getByRole('dialog', { name: 'Import playlist' })
  await expect(sheet.locator('[data-import-tile="matched"]')).toContainText('4')
  await expect(sheet.getByText('Not found · 1')).toBeVisible()
  await expect(sheet.getByRole('status')).toHaveText("4 tracks will be added, in the file's order")
  await sheet.getByRole('button', { name: 'Create playlist' }).click()
  await expect(sheet).toBeHidden()
  await expect(page.getByRole('status').filter({ hasText: 'Playlist imported' })).toContainText('4 tracks added. 3 lines were left out.')
  for (const title of IMPORTED_TITLES) {
    await expect(page.getByRole('main').getByText(title, { exact: true }).first()).toBeVisible()
  }

  const playlists: Array<{ id: string; name: string }> = await (await page.request.get('/api/playlists')).json()
  const created = playlists.find((p) => p.name === name)!
  expect((await page.request.delete(`/api/playlists/${created.id}`)).ok()).toBe(true)
})

test('build a smart playlist on the phone and open its rule-picked tracks', async ({ page }) => {
  const name = uniqueName('E2E Mobile Smart')
  const rockTitles = ['Cardboard Comet', 'Folded Orbit', 'Ink Sky']
  await tabs(page).getByRole('button', { name: 'Playlists', exact: true }).click()
  try {
    await page.getByRole('main').getByRole('button', { name: 'New smart playlist' }).click()
    const sheet = page.getByRole('dialog', { name: 'New smart playlist' })
    await sheet.getByLabel('Playlist name').fill(name)
    await sheet.getByRole('combobox', { name: 'Field' }).selectOption('genre')
    await sheet.getByRole('combobox', { name: 'Genre' }).fill('Rock')
    await sheet.getByRole('button', { name: 'Add rule' }).first().click()
    await sheet.getByRole('combobox', { name: 'Field' }).nth(1).selectOption('artist')
    await sheet.getByRole('combobox', { name: 'Condition' }).nth(1).selectOption('contains')
    await sheet.getByRole('combobox', { name: 'Artist name' }).fill('velvet')
    const summary = sheet.getByRole('button', { name: /Show tracks/ })
    await expect(summary).toContainText('3 tracks')
    await summary.click()
    await expect(sheet.getByRole('list', { name: 'First tracks' }).getByRole('listitem')).toHaveCount(3)
    await sheet.getByRole('button', { name: 'Create playlist' }).click()
    await expect(sheet).toBeHidden()

    await expect(page.getByRole('heading', { name })).toBeVisible()
    await expect(page.getByText('Picked by rules. Edit the rules to change the tracks.')).toBeVisible()
    for (const title of rockTitles) await expect(page.getByRole('button', { name: `Play ${title}` })).toBeVisible()
    await expect(page.getByRole('button', { name: /^Reorder / })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Add', exact: true })).toHaveCount(0)

    await page.getByRole('button', { name: 'Rules', exact: true }).click()
    const editor = page.getByRole('dialog', { name: 'Edit rules' })
    await expect(editor.getByRole('combobox', { name: 'Genre' })).toHaveValue('Rock')
    await editor.getByRole('button', { name: 'Close rules' }).click()
    await expect(editor).toBeHidden()

    await page.getByRole('button', { name: 'Back' }).click()
    const card = page.getByRole('button', { name: new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')} — Smart playlist · 3 tracks · `) })
    await expect(card.getByTestId('smart-badge')).toBeVisible()
  } finally {
    const list: { id: string; name: string }[] = await (await page.request.get('/api/playlists')).json()
    for (const playlist of list.filter(p => p.name === name)) await page.request.delete(`/api/playlists/${playlist.id}`)
  }
})

test('steering pills on a phone: the pills that are on, and Reset', async ({ page }) => {
  // Too few fixture tracks for the server to offer pills, so one is turned on over the API.
  const name = uniqueName('E2E Mobile Steer')
  const created = await page.request.post('/api/playlists', {
    data: {
      name, kind: 'smart',
      definition: {
        schemaVersion: 1,
        root: { mode: 'all', children: [{ field: 'genre', operator: 'is_present' }] },
        sort: [{ field: 'title', direction: 'asc' }],
        limit: { maxTracks: 4 },
        steer: [{ kind: 'signal', signal: 'popular' }],
      },
    },
  })
  expect(created.status()).toBe(201)
  const playlist: { id: string } = await created.json()
  try {
    await tabs(page).getByRole('button', { name: 'Playlists', exact: true }).click()
    const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    await page.getByRole('button', { name: new RegExp(`^${escaped} — Smart playlist`) }).click()
    await expect(page.getByRole('heading', { name })).toBeVisible()
    const pills = page.getByRole('group', { name: 'Steer this playlist' })
    const pill = pills.getByRole('button', { name: 'Most played here', pressed: true })
    await expect(pill).toBeVisible()
    expect((await pill.boundingBox())!.height).toBeGreaterThanOrEqual(44)
    await expect(page.getByRole('status').filter({ hasText: /tracks? changed$/ })).toBeVisible()
    await pills.getByRole('button', { name: 'Reset' }).click()
    await expect(pills).toBeHidden()
    const view = await (await page.request.get(`/api/playlists/${playlist.id}/steer`)).json()
    expect(view.active).toEqual([])
  } finally {
    await page.request.delete(`/api/playlists/${playlist.id}`)
  }
})

test.describe('390 px phone', () => {
  test.use({ viewport: { width: 390, height: 844 } })

  test('the Equalizer sheet fits the screen', async ({ page }) => {
    await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
    await page.getByLabel('Artists').getByRole('button', { name: /^Mira Kestrel/ }).click()
    await page.getByLabel('Albums').getByRole('button', { name: /^Quiet Hours/ }).click()
    await page.getByLabel('Album tracks').getByRole('button', { name: /^Blue Hour Waltz/ }).click()
    await expectAudioPlaying(page)
    await tabs(page).getByRole('button', { name: 'Now', exact: true }).click()
    await page.getByRole('main').getByRole('button', { name: 'Open equalizer' }).click()
    const sheet = page.getByRole('dialog', { name: 'Equalizer' })
    await expect(sheet.locator('canvas')).toBeVisible()
    // Anything past the screen edge is clipped. Only the band strip scrolls sideways, so its chips may run past it.
    const clipped = await sheet.evaluate((root) => {
      const limit = window.innerWidth
      const strip = root.querySelector('[aria-label="EQ bands"]')
      const name = (el: Element) => `${el.tagName.toLowerCase()}${el.getAttribute('aria-label') ? `[${el.getAttribute('aria-label')}]` : ''}`
      const all = [root, ...root.querySelectorAll<HTMLElement>('*')]
      const past = all
        .filter(el => !(strip && strip !== el && strip.contains(el)))
        .filter(el => el.getBoundingClientRect().width > 0 && el.getBoundingClientRect().right > limit + 0.5)
        .map(el => `${name(el)} right=${Math.round(el.getBoundingClientRect().right)}`)
      const sideways = all
        .filter(el => el !== strip && el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0)
        .map(el => `${name(el)} scrolls sideways ${el.scrollWidth} > ${el.clientWidth}`)
      return [...past, ...sideways]
    })
    expect(clipped).toEqual([])
    await expect(sheet.getByRole('checkbox', { name: 'Use my saved EQ' })).toBeVisible()
    await expect(sheet.getByRole('button', { name: 'Save for this song' })).toBeEnabled()
    await sheet.getByRole('group', { name: 'EQ bands' }).getByRole('button', { name: /^Band 2 / }).click()
    for (const control of [
      sheet.getByRole('spinbutton', { name: 'Band 2 Q' }),
      sheet.getByRole('slider', { name: 'Band 2 gain' }),
      sheet.getByRole('button', { name: 'Close equalizer' }),
    ]) {
      const box = (await control.boundingBox())!
      expect(box.x + box.width, String(control)).toBeLessThanOrEqual(390)
    }
    await sheet.getByRole('button', { name: 'Close equalizer' }).click()
  })
})

test('the Now Playing Sleep tool starts and cancels a timer', async ({ page }) => {
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: /^The Velvet Owls/ }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /^Paper Moons/ }).click()
  await page.getByLabel('Album tracks').getByRole('button', { name: /^Cardboard Comet/ }).click()
  await expectAudioPlaying(page)
  await tabs(page).getByRole('button', { name: 'Now', exact: true }).click()
  await page.getByRole('main').getByRole('button', { name: 'Sleep', exact: true }).click()
  const sheet = page.getByRole('dialog', { name: 'Sleep timer' })
  await sheet.getByRole('button', { name: 'End of album' }).click()
  await expect(sheet).toBeHidden()
  const running = page.getByRole('main').getByRole('button', { name: 'Sleep timer: end of album' })
  await expect(running).toContainText('End')
  await running.click()
  await page.getByRole('dialog', { name: 'Sleep timer' }).getByRole('button', { name: 'Cancel timer' }).click()
  await expect(page.getByRole('main').getByRole('button', { name: 'Sleep', exact: true })).toBeVisible()
})

test('Settings › Scrobbling offers Libre.fm, ListenBrainz and an own server, and no Last.fm', async ({ page }) => {
  // Settings opens from Now Playing, which needs a track.
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: /^The Velvet Owls/ }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /^Paper Moons/ }).click()
  await page.getByLabel('Album tracks').getByRole('button', { name: /^Cardboard Comet/ }).click()
  await expectAudioPlaying(page)
  await tabs(page).getByRole('button', { name: 'Now', exact: true }).click()
  await page.getByRole('button', { name: 'Open settings' }).click()
  const section = page.getByRole('region', { name: 'Scrobbling' })
  await section.scrollIntoViewIfNeeded()
  await expect(section.getByRole('button', { name: 'Connect Libre.fm' })).toBeVisible()
  await expect(section.getByRole('button', { name: 'Connect ListenBrainz' })).toBeVisible()
  await expect(section.getByRole('button', { name: 'Connect server' })).toBeVisible()
  await expect(section.getByText(/last\.fm/i)).toHaveCount(0)
})

test('the theme picker recolors the mobile app; desktop-only Vintage shows Dark', async ({ page }) => {
  const setTheme = (mode: string) => page.request.put('/api/user/settings', { data: { uiThemeMode: mode } })
  // Settings opens from Now Playing, which needs a track.
  const openPicker = async () => {
    await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
    await page.getByLabel('Artists').getByRole('button', { name: /^The Velvet Owls/ }).click()
    await page.getByLabel('Albums').getByRole('button', { name: /^Paper Moons/ }).click()
    await page.getByLabel('Album tracks').getByRole('button', { name: /^Cardboard Comet/ }).click()
    await expectAudioPlaying(page)
    await tabs(page).getByRole('button', { name: 'Now', exact: true }).click()
    await page.getByRole('button', { name: 'Open settings' }).click()
  }
  const mode = (name: string) => page.getByRole('button', { name: `Use ${name} theme`, exact: true })
  try {
    await openPicker()
    const pageColor = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor)
    const colors = new Set([await pageColor()])
    for (const name of ['light', 'dark (classic)']) {
      await pickTheme(page, `Use ${name} theme`)
      await expect(mode(name)).toHaveAttribute('aria-pressed', 'true')
      await expect.poll(async () => colors.has(await pageColor()), `${name} has its own page color`).toBe(false)
      colors.add(await pageColor())
    }
    await pickTheme(page, 'Use dark theme')
    await expect.poll(pageColor).toBe([...colors][0])
    const dark = await rootToken(page, '--bg')

    expect((await setTheme('vintage')).ok()).toBe(true)
    await forgetCachedTheme(page)
    await page.reload()
    await openPicker()
    await expect(mode('dark')).toHaveAttribute('aria-pressed', 'true')
    expect(await rootToken(page, '--bg')).toBe(dark)
  } finally {
    await setTheme('dark')
  }
})

test('album versions and copies: badge on the artist page, label, Other versions, pin and copies chip', async ({ page }) => {
  try {
    await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
    await page.getByLabel('Artists').getByRole('button', { name: new RegExp(`^${EDITIONS.artist}`) }).click()
    const albums = page.getByLabel('Albums')
    await expect(albums.getByTestId('versions-badge')).toHaveText('2 versions')
    await albums.getByRole('button', { name: new RegExp(EDITIONS.album) }).click()
    await expect(page.getByTestId('other-versions')).toContainText(EDITIONS.deluxe)
    await expect(page.getByLabel('Album tracks').getByTestId('copies-chip')).toHaveText('2 copies')
    const pin = page.getByRole('button', { name: 'Show this version first' })
    await pin.click()
    await expect(page.getByRole('button', { name: 'Stop showing this version first' })).toHaveAttribute('aria-pressed', 'true')
    await page.getByRole('button', { name: 'Stop showing this version first' }).click()
    await expect(page.getByRole('button', { name: 'Show this version first' })).toHaveAttribute('aria-pressed', 'false')
  } finally {
    const index: Array<{ albumId: string; pinned: boolean }> = await (await page.request.get('/api/album-versions')).json()
    for (const version of index.filter((v) => v.pinned)) await page.request.delete(`/api/albums/${version.albumId}/version-pin`)
  }
})

test('Track Actions › Go To Artist on a search result offers each credited artist', async ({ page }) => {
  await tabs(page).getByRole('button', { name: 'Search', exact: true }).click()
  await page.getByRole('searchbox', { name: 'Search your music library' })
    .or(page.getByRole('textbox', { name: 'Search your music library' }))
    .fill(EDITIONS.featTrack)
  await page.getByRole('button', { name: `More actions for ${EDITIONS.featTrack}` }).first().click()
  const goTo = page.getByRole('button', { name: 'Go To Artist' })
  await expect(goTo).toContainText(EDITIONS.featured)
  await goTo.click()
  const chooser = page.getByRole('menu', { name: 'Go to artist' })
  await expect(chooser.getByRole('menuitem', { name: new RegExp(EDITIONS.artist) })).toBeVisible()
  await chooser.getByRole('menuitem', { name: new RegExp(EDITIONS.featured) }).click()
  await expect(page.getByRole('heading', { name: EDITIONS.featured })).toBeVisible()
})

/** Plays Cardboard Comet and opens the Now tab. */
async function playAndOpenNow(page: Page) {
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: /^The Velvet Owls/ }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /^Paper Moons/ }).click()
  await page.getByLabel('Album tracks').getByRole('button', { name: /^Cardboard Comet/ }).click()
  await expectAudioPlaying(page)
  await tabs(page).getByRole('button', { name: 'Now', exact: true }).click()
}

test.describe('Sounds Like This and Sound Radio', () => {
  const SIMILAR = ['Window Seat', 'Antenna Bloom']

  test.beforeEach(async ({ page }) => {
    // The app asks whether profiles exist once per load, so mock that first and load again.
    await mockSoundProfilesExist(page)
    await page.reload()
    await expect(tabs(page)).toBeVisible()
    const seed = await fixtureTrack(page, 'Cardboard Comet')
    await mockSoundsLike(page, seed, await Promise.all(SIMILAR.map((title) => fixtureTrack(page, title))))
  })
  test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

  test('Track Actions offer both with their sublines; the sheet plays a pick', async ({ page }) => {
    await tabs(page).getByRole('button', { name: 'Search', exact: true }).click()
    await page.getByRole('searchbox', { name: 'Search your music library' })
      .or(page.getByRole('textbox', { name: 'Search your music library' }))
      .fill('Cardboard')
    await page.getByRole('button', { name: 'More actions for Cardboard Comet' }).first().click()
    await expect(page.getByRole('button', { name: 'Sounds Like This' })).toContainText('Tracks with a similar sound')
    await expect(page.getByRole('button', { name: 'Sound Radio' })).toContainText('Play this track, then similar ones')
    await page.getByRole('button', { name: 'Sounds Like This' }).click()

    const sheet = page.getByRole('dialog', { name: 'Sounds Like This' })
    await expect(sheet).toContainText('Cardboard Comet · The Velvet Owls')
    await sheet.getByRole('button', { name: `Play ${SIMILAR[0]}` }).click()
    await expect(sheet).toBeHidden()
    await expectAudioPlaying(page)
    await expect(page.getByRole('button', { name: /^Open now playing for Mira Kestrel/ })).toBeVisible()
  })

  test('the Now Playing wave tool opens the sheet for the playing track', async ({ page }) => {
    await playAndOpenNow(page)
    await page.getByRole('main').getByRole('button', { name: 'Sounds Like This' }).click()
    const sheet = page.getByRole('dialog', { name: 'Sounds Like This' })
    await expect(sheet.getByRole('button', { name: `Play ${SIMILAR[1]}` })).toBeVisible()
    await expect(sheet.getByRole('button', { name: 'Sound Radio' })).toBeVisible()
  })
})

test.describe('Journey From Here', () => {
  test.beforeEach(async ({ page }) => {
    await mockSoundProfilesExist(page)
    await page.reload()
    await expect(tabs(page)).toBeVisible()
    await mockSoundJourney(page, await fixtureTrack(page, 'Cardboard Comet'), [await fixtureTrack(page, 'Antenna Bloom')])
  })
  test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

  test('Track Actions open the journey sheet; a searched destination gives a path that plays', async ({ page }) => {
    await tabs(page).getByRole('button', { name: 'Search', exact: true }).click()
    await page.getByRole('searchbox', { name: 'Search your music library' })
      .or(page.getByRole('textbox', { name: 'Search your music library' }))
      .fill('Cardboard')
    await page.getByRole('button', { name: 'More actions for Cardboard Comet' }).first().click()
    await page.getByRole('button', { name: 'Journey From Here' }).click()

    const sheet = page.getByRole('dialog', { name: 'Sound Journey' })
    await expect(sheet).toContainText('Where to?')
    await sheet.getByRole('searchbox', { name: 'Search for the destination song' }).fill('Window Seat')
    await sheet.getByRole('list', { name: 'Search for the destination song' })
      .getByRole('button', { name: /^Window Seat/ }).first().click()
    const path = sheet.getByRole('list', { name: 'Sound Journey' })
    await expect(path.getByRole('button')).toHaveCount(3)
    await expect(path.getByRole('button').last()).toContainText('Window Seat')
    await sheet.getByRole('button', { name: 'Play journey' }).click()
    await expect(sheet).toBeHidden()
    await expectAudioPlaying(page)
    await expect(page.getByRole('button', { name: /^Open now playing for The Velvet Owls/ })).toBeVisible()
  })
})

test('admin tools: BoogieMix analysis shows the beat tracking warning', async ({ page }) => {
  await page.route('**/api/boogiemix/deep-analysis/status', (route) => route.fulfill({
    json: deepStatus({ ready: true, beatGrid: { problem: 'madmom_missing', tracks: 1 } }),
  }))
  try {
    await playAndOpenNow(page)
    await page.getByRole('button', { name: 'Open settings' }).click()
    await page.getByRole('button', { name: 'Open admin tools' }).click()
    const warning = page.getByTestId('beat-grid-warning')
    await warning.scrollIntoViewIfNeeded()
    await expect(warning).toContainText("Beat tracking isn't working")
    await expect(warning).toContainText("madmom isn't installed. 1 track analysed without a beat grid.")
  } finally {
    await page.unrouteAll({ behavior: 'ignoreErrors' })
  }
})

test('admin tools: Source order lists the sources in order with arrows only in a custom order', async ({ page }) => {
  await playAndOpenNow(page)
  await page.getByRole('button', { name: 'Open settings' }).click()
  await page.getByRole('button', { name: 'Open admin tools' }).click()
  await expect(page.getByText('Source order', { exact: true })).toBeVisible()
  await expect(page.getByText('Metadata sources', { exact: true })).toHaveCount(0)
  const covers = page.getByLabel('Album covers')
  await covers.scrollIntoViewIfNeeded()
  await expect(covers.getByRole('listitem').first()).toContainText('Cover Art Archive')
  await expect(covers.getByText('Not set up')).toBeVisible()
  await expect(covers.getByRole('button', { name: /^Move / })).toHaveCount(0)
  await expect(page.getByLabel('Artist photos').getByText('TheAudioDB', { exact: true })).toBeVisible()
})

test('Now Playing artist line offers each credited artist', async ({ page }) => {
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: new RegExp(`^${EDITIONS.artist}`) }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /Tidewater Vol\.? 2/ }).click()
  await page.getByLabel('Album tracks').getByRole('button', { name: new RegExp(`^${EDITIONS.featTrack}`) }).click()
  await expectAudioPlaying(page)
  await tabs(page).getByRole('button', { name: 'Now', exact: true }).click()
  await page.getByRole('button', { name: `Go to artist ${EDITIONS.featTag}` }).click()
  const chooser = page.getByRole('menu', { name: 'Go to artist' })
  await expect(chooser.getByRole('menuitem', { name: new RegExp(EDITIONS.artist) })).toBeVisible()
  await chooser.getByRole('menuitem', { name: new RegExp(EDITIONS.featured) }).click()
  await expect(page.getByRole('heading', { name: EDITIONS.featured })).toBeVisible()
})

test('a reload keeps the queue in the mini player, paused where it was', async ({ page }) => {
  await tabs(page).getByRole('button', { name: 'Browse', exact: true }).click()
  await page.getByLabel('Artists').getByRole('button', { name: /^Mira Kestrel/ }).click()
  await page.getByLabel('Albums').getByRole('button', { name: /^Quiet Hours/ }).click()
  await page.getByLabel('Album tracks').getByRole('button', { name: /^Window Seat/ }).click()
  await expectAudioPlaying(page, 1.5)
  await page.getByRole('button', { name: 'Pause' }).first().click()
  await expect.poll(async () => (await audioState(page))?.paused).toBe(true)
  const pausedAt = (await audioState(page))!.currentTime
  await expect.poll(async () => {
    const saved = (await (await page.request.get('/api/play-queue')).json()).queue
    return saved ? Math.abs(saved.positionSec - pausedAt) : 99
  }).toBeLessThan(0.5)
  expect((await (await page.request.get('/api/play-queue')).json()).queue.changedBy).toBe('BoogieBox mobile')

  await page.reload()
  await expect(tabs(page)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Open now playing for Mira Kestrel - Window Seat' })).toBeVisible()
  await expect.poll(async () => Math.abs(((await audioState(page))?.currentTime ?? -10) - pausedAt)).toBeLessThan(0.5)
  expect((await audioState(page))!.paused).toBe(true)
})

test('BoogieMix: FLAC file format warns about the lossy tracks in the playlist', async ({ page }) => {
  const name = uniqueName('E2E Mobile Mix')
  const created = await page.request.post('/api/playlists', { data: { name } })
  expect(created.ok()).toBe(true)
  const playlist: { id: string } = await created.json()
  try {
    for (const title of ['Harbor Lights', 'Antenna Bloom']) {
      const track = await fixtureTrack(page, title)
      expect((await page.request.post(`/api/playlists/${playlist.id}/tracks`, { data: { track_id: track.id } })).ok()).toBe(true)
    }
    await tabs(page).getByRole('button', { name: 'Playlists', exact: true }).click()
    const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    await page.getByRole('button', { name: new RegExp(`^${escaped}`) }).first().click()
    await expect(page.getByRole('heading', { name })).toBeVisible()
    await page.getByRole('button', { name: /Build a BoogieMix/ }).click()
    const format = page.getByRole('combobox', { name: 'BoogieMix file format' })
    await expect(format).toHaveValue('mp3')
    await expect(page.getByText(/keep MP3 quality/)).toHaveCount(0)
    await format.selectOption('flac')
    await expect(page.getByText('1 of 2 tracks are MP3; those parts of the mix keep MP3 quality.')).toBeVisible()
  } finally {
    await page.request.delete(`/api/playlists/${playlist.id}`)
  }
})

async function openPlaylist(page: Page, name: string) {
  await tabs(page).getByRole('button', { name: 'Playlists', exact: true }).click()
  await page.getByRole('button', { name: new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`) }).first().click()
  await expect(page.getByRole('heading', { name })).toBeVisible()
}

test.describe('playlists with sound profiles', () => {
  const TITLES = ['Cardboard Comet', 'Window Seat', 'Blue Hour Waltz']

  test.beforeEach(async ({ page }) => {
    await mockSoundProfilesExist(page)
    await page.reload()
    await expect(tabs(page)).toBeVisible()
  })
  test.afterEach(async ({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }))

  test('Smooth Order plays the order it gets', async ({ page }) => {
    await withPlaylist(page, 'E2E Mobile Smooth', TITLES, async ({ id, name, tracks }) => {
      const ordered = [tracks[2], tracks[0], tracks[1]]
      await mockSmoothOrder(page, id, ordered)
      await openPlaylist(page, name)
      await page.getByRole('button', { name: 'Play in smooth order' }).click()
      await expectAudioPlaying(page)
      await expect.poll(() => queueTitles(page)).toEqual(ordered.map((track) => track.title))
      expect(await playlistTitles(page, id)).toEqual(TITLES)
    })
  })

  test('Smooth Order under 3 tracks: a tap says why it is off', async ({ page }) => {
    await withPlaylist(page, 'E2E Mobile Short', TITLES.slice(0, 2), async ({ name }) => {
      await openPlaylist(page, name)
      // Marked as off, but it answers a tap.
      await page.getByRole('button', { name: 'Play in smooth order' }).click({ force: true })
      await expect(page.getByText('Smooth Order needs at least 3 tracks')).toBeVisible()
    })
  })

  test('Suggestions: Add puts the next one in the same place and in the playlist', async ({ page }) => {
    await withPlaylist(page, 'E2E Mobile Suggest', TITLES, async ({ id, name }) => {
      await mockSuggestions(page, id, SUGGESTED)
      await openPlaylist(page, name)
      const section = page.getByRole('region', { name: 'Suggestions' })
      const rows = section.getByRole('button', { name: /^Play / })
      await expect(rows).toHaveCount(6)
      await section.getByRole('button', { name: `Add ${SUGGESTED[0]} to this playlist` }).click()
      await expect(rows.first()).toHaveAccessibleName(`Play ${SUGGESTED[6]}`)
      await expect(rows).toHaveCount(6)
      expect(await playlistTitles(page, id)).toEqual([...TITLES, SUGGESTED[0]])
      await section.getByRole('button', { name: 'Refresh suggestions' }).click()
      await expect(rows).toHaveCount(1)
      await expect(rows.first()).toHaveAccessibleName(`Play ${SUGGESTED[7]}`)
    })
  })
})

test('swiping a playlist track away removes it for good', async ({ page }) => {
  await withPlaylist(page, 'E2E Mobile Swipe', ['Cardboard Comet', 'Window Seat'], async ({ id, name }) => {
    await openPlaylist(page, name)
    const row = page.getByRole('button', { name: 'Play Cardboard Comet', exact: true })
    await row.scrollIntoViewIfNeeded()
    const box = (await row.boundingBox())!
    const y = box.y + box.height / 2
    await page.mouse.move(box.x + box.width * 0.8, y)
    await page.mouse.down()
    await page.mouse.move(box.x + box.width * 0.1, y, { steps: 12 })
    await page.mouse.up()
    await page.getByRole('button', { name: 'Remove track', exact: true }).click()
    await expect(row).toHaveCount(0)
    await expect.poll(() => playlistTitles(page, id)).toEqual(['Window Seat'])
  })
})

test('settings: Match the beat is offered while Crossfade is on, and is kept', async ({ page }) => {
  const settings = async () => (await (await page.request.get('/api/settings')).json()) as Record<string, string>
  try {
    await playAndOpenNow(page)
    await page.getByRole('button', { name: 'Open settings' }).click()
    const crossfade = page.getByRole('switch', { name: 'Crossfade' })
    const matchTheBeat = page.getByRole('switch', { name: 'Match the beat' })
    await expect(crossfade).not.toBeChecked()
    await expect(matchTheBeat).toHaveCount(0)
    await crossfade.click()
    await expect(matchTheBeat).not.toBeChecked()
    await expect(page.getByText('Ready for 0 % of your library')).toBeVisible()
    await matchTheBeat.click()
    await expect(matchTheBeat).toBeChecked()
    await expect.poll(async () => (await settings()).crossfadeBeatMatch).toBe('true')
    expect((await settings()).crossfadeMode).toBe('crossfade')
    await crossfade.click()
    await expect(matchTheBeat).toHaveCount(0)
  } finally {
    await page.request.put('/api/settings', { data: { crossfadeMode: 'off', crossfadeBeatMatch: 'false' } })
  }
})
