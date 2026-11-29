import { expect, test, type Locator } from '@playwright/test'

const heroName = 'Rooms worth coming home to.'
const galleryName = 'Featured furniture'
const fixtureEnabled = process.env.STOREFRONT_TEST_HOMEPAGE_HERO === 'true'
const featured = [
  {
    name: 'Delphine Sofa',
    href: '/product/f69f8533-f56e-494b-a616-f2ccd562ad8d',
    image: 'delphine',
  },
  {
    name: 'Alexa Dining Chair',
    href: '/product/firstout-group-bad816cb-bf66-531f-8efc-493e4727eda4?variant=variant_01M81S4NKXZYN1DP2TA580BT1Z',
    image: 'alexa',
  },
  {
    name: 'Swank Chair',
    href: '/product/firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203?variant=variant_01M81S4JBGG9C17QASRCZZYK4M',
    image: 'swank',
  },
] as const

const roomLinks = [
  ['Sofas & Armchairs', '/shop/sofas-armchairs'],
  ['Dining Room', '/shop/dining-room'],
  ['Bedroom', '/shop/bedroom'],
  ['Coffee & Console Tables', '/shop/coffee-console-tables'],
] as const

async function expectFeaturedPhotos(gallery: Locator, view: 'room' | 'studio') {
  for (const piece of featured) {
    const link = gallery.getByRole('link', { name: piece.name, exact: true })
    await expect(link).toHaveAttribute('href', piece.href)
    const image = link.locator('img')
    await expect.poll(async () => decodeURIComponent(await image.getAttribute('src') ?? ''))
      .toContain(`/merchandising/homepage/${piece.image}-${view}.webp`)
    await image.scrollIntoViewIfNeeded()
    await expect.poll(() => image.evaluate((element) =>
      element instanceof HTMLImageElement && element.complete && element.naturalWidth > 0)).toBe(true)
  }
}

for (const width of [320, 390, 1440]) {
  test(`homepage room links open and dismiss without horizontal overflow at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto('/')

    const hero = page.getByRole('region', { name: heroName })
    await expect(hero).toHaveCSS('background-color', 'rgb(250, 249, 246)')
    await expect(hero.getByRole('heading', { level: 1 })).toHaveText(heroName)
    await expect(hero.getByRole('link', { name: 'Shop all', exact: true })).toHaveAttribute('href', '/shop')
    const browse = hero.getByRole('button', { name: 'Browse by room', exact: true })
    const rooms = hero.getByRole('navigation', { name: 'Browse by room', exact: true })
    await expect(browse).toHaveAttribute('aria-expanded', 'false')
    await expect(rooms).toBeHidden()
    await browse.press('Space')
    await expect(browse).toHaveAttribute('aria-expanded', 'true')
    for (const [name, href] of roomLinks) {
      await expect(rooms.getByRole('link', { name, exact: true })).toHaveAttribute('href', href)
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)

    await rooms.getByRole('link', { name: 'Bedroom', exact: true }).press('Escape')
    await expect(browse).toHaveAttribute('aria-expanded', 'false')
    await expect(browse).toBeFocused()
    await expect(rooms).toBeHidden()
    await browse.click()
    await rooms.getByRole('link', { name: 'Dining Room', exact: true }).click()
    await expect(page).toHaveURL(/\/shop\/dining-room$/)
  })
}

test.describe('homepage featured photos', () => {
  test.skip(!fixtureEnabled, 'Seed the homepage catalogue and set STOREFRONT_TEST_HOMEPAGE_HERO=true')

  for (const width of [390, 1440]) {
    test(`the room and studio gallery keeps the exact SKU links as photos change at ${width}px`, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: 'reduce' })
      await page.setViewportSize({ width, height: 900 })
      const studioRequests: string[] = []
      page.on('request', (request) => {
        if (request.resourceType() === 'image' && /-studio(?:\.webp|%2Ewebp)/i.test(request.url())) {
          studioRequests.push(request.url())
        }
      })
      await page.goto('/')

      const gallery = page.getByRole('region', { name: galleryName, exact: true })
      const room = gallery.getByRole('button', { name: 'In the room', exact: true })
      const studio = gallery.getByRole('button', { name: 'Studio', exact: true })
      await expect(room).toHaveAttribute('aria-pressed', 'true')
      await expectFeaturedPhotos(gallery, 'room')
      expect(studioRequests).toEqual([])
      await studio.press('Enter')
      await expect(studio).toHaveAttribute('aria-pressed', 'true')
      await expect(room).toHaveAttribute('aria-pressed', 'false')
      expect(await gallery.evaluate((element) => element.getAnimations({ subtree: true }).length)).toBe(0)
      await expectFeaturedPhotos(gallery, 'studio')
      await room.click()
      await expectFeaturedPhotos(gallery, 'room')
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    })
  }

  test('a failed studio photo leaves the exact product link and room view usable', async ({ page }) => {
    await page.route((url) => decodeURIComponent(url.href).includes('/merchandising/homepage/alexa-studio.webp'),
      (route) => route.abort('failed'))
    await page.goto('/')

    const gallery = page.getByRole('region', { name: galleryName, exact: true })
    const failedPhoto = page.waitForEvent('requestfailed', {
      predicate: (request) => decodeURIComponent(request.url()).includes('/merchandising/homepage/alexa-studio.webp'),
    })
    await gallery.getByRole('button', { name: 'Studio', exact: true }).click()
    const alexa = gallery.getByRole('link', { name: featured[1].name, exact: true })
    await alexa.locator('img').scrollIntoViewIfNeeded()
    await failedPhoto
    await expect(alexa).toHaveAttribute('href', featured[1].href)
    await gallery.getByRole('button', { name: 'In the room', exact: true }).click()
    await expectFeaturedPhotos(gallery, 'room')
  })

  test.describe('with JavaScript disabled', () => {
    test.use({ javaScriptEnabled: false })

    test('the homepage serves its initial room photographs and real shopping links', async ({ page }) => {
      await page.goto('/')
      const hero = page.getByRole('region', { name: heroName })
      await expect(hero.getByRole('link', { name: 'Shop all', exact: true })).toHaveAttribute('href', '/shop')
      await expectFeaturedPhotos(hero.getByRole('region', { name: galleryName, exact: true }), 'room')
      await hero.locator('a', { hasText: 'Browse by room' }).click()
      await expect(page).toHaveURL(/#category-tiles-title$/)
      await expect(page.getByRole('heading', { name: 'Shop by category' })).toBeInViewport()
    })
  })
})
