/**
 * First-run journey on a brand-new install: choose the data folder, sign in as the default admin,
 * add the fixture library and scan it. Saves the admin session for the desktop and mobile projects.
 */

import { ALBUM_COUNT, ARTISTS, TRACK_COUNT } from '../support/library.ts'
import { devices } from '@playwright/test'
import { ADMIN_STATE, BASE_URL, DATA_DIR, MUSIC_DIR } from '../support/paths.ts'
import { expect, goTo, openSettingsTab, test } from '../support/test.ts'

// Before setup every data route answers 503 by design.
test.use({ allowServerErrors: true })

test('first-run setup, sign-in, add library and scan', async ({ browser, page, request }) => {
  await test.step('setup screen creates the database', async () => {
    await page.goto('/')
    await expect(page.getByRole('heading', { name: 'Set up your server' })).toBeVisible()
    await page.getByRole('textbox', { name: 'Database folder' }).fill(DATA_DIR)
    await page.getByRole('button', { name: 'Set up BoogieBox' }).click()
    await expect(page.getByRole('heading', { name: 'Select a user' })).toBeVisible()
    const status = await (await request.get('/api/system/status')).json()
    expect(status.setupRequired).toBe(false)
  })

  await test.step('default admin signs in without a PIN', async () => {
    await page.getByRole('checkbox', { name: 'Stay logged in' }).check()
    await page.getByRole('button', { name: 'Sign in as admin' }).click()
    await expect(page.getByRole('navigation').getByRole('button', { name: 'Home', exact: true })).toBeVisible()
    const noMusic = page.getByTestId('home-no-music')
    await expect(noMusic.getByRole('img', { name: 'No music in your library. How sad!' })).toBeVisible()
    await expect(noMusic).toContainText('Add a library and run a scan.')
  })

  await test.step('mobile Home shows the same picture while the library is empty', async () => {
    const phone = await browser.newContext({ ...devices['Pixel 7'], baseURL: BASE_URL, storageState: await page.context().storageState() })
    try {
      const mobile = await phone.newPage()
      await mobile.goto('/')
      await expect(mobile.getByRole('navigation', { name: 'Mobile tabs' })).toBeVisible()
      const noMusic = mobile.getByTestId('mobile-home-no-music')
      await expect(noMusic.getByRole('img', { name: 'No music in your library. How sad!' })).toBeVisible()
      await expect(noMusic).toContainText('Add a library and run a scan.')
      await expect(mobile.getByText('Home is quiet right now')).toHaveCount(0)
    } finally {
      await phone.close()
    }
  })

  await test.step('add the fixture library from Settings', async () => {
    await openSettingsTab(page, 'Libraries')
    await page.getByRole('textbox', { name: /^Folder path/ }).fill(MUSIC_DIR)
    await page.getByRole('textbox', { name: 'Name (optional)' }).fill('E2E Music')
    await page.getByRole('button', { name: 'Test path' }).click()
    await expect(page.getByText(/^Path OK/)).toBeVisible()
    await page.getByRole('button', { name: 'Add library' }).click()
    await expect(page.getByText('MUSIC - 0 tracks - 1 folder')).toBeVisible()
  })

  await test.step('scan finds every fixture track', async () => {
    await page.getByRole('button', { name: 'Scan library' }).click()
    await expect(page.getByText(new RegExp(`MUSIC - ${TRACK_COUNT} tracks - 1 folder - Last scan`))).toBeVisible({ timeout: 60_000 })
    await expect(page.getByRole('group', { name: /^Library totals/ }))
      .toHaveAccessibleName(new RegExp(`${TRACK_COUNT} tracks, ${ARTISTS.length} artists, ${ALBUM_COUNT} albums`))
  })

  await test.step('no scan job is left running', async () => {
    await expect
      .poll(async () => (await (await page.request.get('/api/scan-jobs/active')).json()).length, { timeout: 90_000 })
      .toBe(0)
    await goTo(page, 'Home')
    await expect(page.getByText('Recent Albums')).toBeVisible()
    await expect(page.getByTestId('home-no-music')).toHaveCount(0)
    // Nothing played yet: the newest album leads the card instead of "Continue listening".
    const hero = page.getByRole('main').getByRole('region', { name: 'New in your library' })
    await expect(hero.getByRole('button', { name: 'Play album' })).toBeVisible()
    await expect(page.getByRole('main').getByRole('region', { name: 'Continue listening' })).toHaveCount(0)
    // Settings has the left bar to itself, so the new library shows in its list once back Home.
    await expect(page.getByRole('navigation').getByRole('button', { name: 'E2E Music' })).toBeVisible()
  })

  await page.context().storageState({ path: ADMIN_STATE })
})
