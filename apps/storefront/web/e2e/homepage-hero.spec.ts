import { resolve } from 'node:path'
import { devices, expect, test, type Locator } from '@playwright/test'

// Opt in to the WebKit mobile layout regression on hosts with that browser installed.
if (process.env.STOREFRONT_TEST_MOBILE_WEBKIT === 'true') {
  test.use({ ...devices['iPhone 14'], browserName: 'webkit' })
}

const heroName = 'Rooms worth coming home to.'
const galleryName = 'Featured furniture'
const roomPhotoDirectory = 'https://medusa.firstout.co.za/static/homepage-rooms-2026-11'
const fixtureRoomPhoto = resolve(__dirname, '../public/demo/arc-angle.jpg')
const fixtureEnabled = process.env.STOREFRONT_TEST_HOMEPAGE_HERO === 'true'
const featured = [
  { name: 'Hamilton Dining Table', href: '/product/455a6170-43a3-4808-b3d2-1681d70a3782', image: 'hamilton' },
  { name: 'Maya Dining Chair', href: '/product/e0b625e6-494b-4b0c-96e8-04524f742258', image: 'maya' },
  { name: 'Parks Console Table', href: '/product/853f5295-1d16-4e50-b9af-96116c9e89dd', image: 'parks' },
  { name: 'Davis Coffee Table Set', href: '/product/1b461e51-2c38-4536-a56c-ce2f9242f32e', image: 'davis' },
  {
    name: 'Simone King Bed – Antique Gold',
    href: '/product/firstout-group-51632a5c-8dfc-55d5-9d12-b1e05f4ac5ee?variant=variant_01M81S4Q7WQVN0Y4AGDAV361BW',
    image: 'simone',
  },
  { name: 'Zoe Dining Chair', href: '/product/c8744ffc-d47e-47c2-9cfb-b2f1011bf629', image: 'zoe' },
] as const

const materials = [
  {
    label: 'Marble', photo: 'detail-hamilton-marble', position: '52% 53%', href: featured[0].href,
    copy: 'Follow the warm brown veins to the edge of the marble. Just below that soft curve, the brushed gold finish catches the light.',
  },
  {
    label: 'Weave', photo: 'detail-maya-weave', position: '50% 49%', href: featured[1].href,
    copy: 'Maya’s back and arms form one gentle curve. Up close, you can pick out the light and dark threads in the grey fabric.',
  },
  {
    label: 'Stitching', photo: 'detail-simone-stitching', position: '57% 51%', href: featured[4].href,
    copy: 'Simone’s headboard gets its pattern from the stitching. Each curved seam leaves a fine line of shadow in the Antique Gold fabric.',
  },
] as const

const roomLinks = [
  ['Sofas & Armchairs', '/shop/sofas-armchairs'],
  ['Dining Room', '/shop/dining-room'],
  ['Bedroom', '/shop/bedroom'],
  ['Coffee & Console Tables', '/shop/coffee-console-tables'],
] as const

async function expectMobileMaterialCrop(image: Locator, viewportWidth: number, position: string) {
  const width = viewportWidth * 0.91
  const box = await image.boundingBox()
  expect(box?.width).toBeCloseTo(width, 0)
  expect(box?.height).toBeCloseTo(width / 1.85, 0)
  await expect(image).toHaveCSS('object-fit', 'cover')
  await expect(image).toHaveCSS('object-position', position)
}

async function expectFeaturedPhotos(gallery: Locator, view: 'room' | 'studio') {
  await expect(gallery.getByRole('link')).toHaveCount(featured.length)
  for (const piece of featured) {
    const link = gallery.getByRole('link', { name: piece.name, exact: true })
    await expect(link).toHaveAttribute('href', piece.href)
    const image = link.locator('img')
    const variantQuery = view === 'studio' && piece.image === 'simone' ? '?finish=antique-gold' : ''
    const directory = view === 'room' ? roomPhotoDirectory : '/merchandising/homepage'
    await expect.poll(async () => decodeURIComponent(await image.getAttribute('src') ?? ''))
      .toContain(`${directory}/${piece.image}-${view}.webp${variantQuery}`)
    await image.scrollIntoViewIfNeeded()
    await expect.poll(() => image.evaluate((element) =>
      element instanceof HTMLImageElement && element.complete && element.naturalWidth > 0)).toBe(true)
  }
}

test.beforeEach(async ({ page }) => {
  await page.route((url) => decodeURIComponent(url.href).includes(roomPhotoDirectory + '/'),
    (route) => route.fulfill({ path: fixtureRoomPhoto, contentType: 'image/jpeg' }))
})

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
      const cards = gallery.getByRole('listitem')
      expect(await cards.locator('a').evaluateAll((links) => links.map((link) => link.getAttribute('href'))))
        .toEqual(featured.map((piece) => piece.href))
      const columns = await cards.evaluateAll((items) => items.map((item) => {
        const { x, y, width } = item.getBoundingClientRect()
        return { x, y, width }
      }))
      if (width === 1440) {
        expect(columns[0].width).toBeGreaterThan(columns[1].width)
        expect(columns[3].x).toBe(columns[0].x)
        expect(columns[3].width).toBe(columns[0].width)
        expect(columns[3].y).toBeGreaterThan(columns[0].y)
      } else {
        expect(columns[5].y).toBe(columns[0].y)
        expect(await gallery.getByRole('list').evaluate((rail) => rail.scrollWidth > rail.clientWidth)).toBe(true)
      }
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

  for (const width of [320, 402, 1440]) {
    test(`material selectors show the approved copy, photo and exact variant at ${width}px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 })
      await page.goto('/')
      const headings = page.getByRole('heading', { name: /^(Featured furniture|A closer look|Shop by category)$/ })
      await expect(headings).toHaveText([galleryName, 'A closer look', 'Shop by category'])
      const section = page.getByRole('region', { name: 'A closer look', exact: true })
      const choices = section.getByRole('group', { name: 'Choose a material detail' })
      for (const [index, material] of materials.entries()) {
        const choice = choices.getByRole('button', { name: material.label, exact: true })
        if (index > 0) await choice.click()
        await expect(choice).toHaveAttribute('aria-pressed', 'true')
        await expect(choices.getByRole('button', { pressed: true })).toHaveCount(1)
        await expect(section.getByText(material.copy, { exact: true })).toBeVisible()
        await expect(section.getByRole('link')).toHaveAttribute('href', material.href)
        const photo = section.getByRole('img')
        await expect.poll(async () => decodeURIComponent(await photo.getAttribute('src') ?? ''))
          .toContain(`/merchandising/homepage/${material.photo}.webp`)
        await photo.scrollIntoViewIfNeeded()
        await expect.poll(() => photo.evaluate((img) =>
          img instanceof HTMLImageElement && img.complete && img.naturalWidth > 0 && img.naturalHeight > 0)).toBe(true)
        if (width <= 670) await expectMobileMaterialCrop(photo, width, material.position)
      }
      const last = choices.getByRole('button', { name: 'Stitching' })
      await last.press('ArrowRight')
      await expect(choices.getByRole('button', { name: 'Marble' })).toBeFocused()
      await expect(section.getByRole('link')).toHaveAttribute('href', materials[0].href)
      await expect(section).not.toContainText(/\d+\s*(?:in stock|units? left|available)/i)
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    })
  }

  test('mobile material photos keep their crop when resized image requests fail', async ({ page }) => {
    const width = 390
    await page.setViewportSize({ width, height: 844 })
    await page.route(
      (url) => url.pathname === '/_next/image'
        && materials.some(({ photo }) => url.searchParams.get('url') === `/merchandising/homepage/${photo}.webp`),
      (route) => route.abort('failed'),
    )
    await page.goto('/')

    const section = page.getByRole('region', { name: 'A closer look', exact: true })
    const image = section.getByRole('img')
    for (const material of materials) {
      const original = new URL(`/merchandising/homepage/${material.photo}.webp`, page.url())
      await section.getByRole('button', { name: material.label, exact: true }).click()
      await image.scrollIntoViewIfNeeded()
      await expect.poll(() => image.evaluate((img) =>
        img instanceof HTMLImageElement && img.complete && img.naturalWidth > 0 && img.naturalHeight > 0
          ? img.currentSrc : null)).toBe(original.href)
      await expectMobileMaterialCrop(image, width, material.position)
    }
  })

  test('a failed studio photo leaves the exact product link and room view usable', async ({ page }) => {
    await page.route((url) => decodeURIComponent(url.href).includes('/merchandising/homepage/maya-studio.webp'),
      (route) => route.abort('failed'))
    await page.goto('/')

    const gallery = page.getByRole('region', { name: galleryName, exact: true })
    const failedPhoto = page.waitForEvent('requestfailed', {
      predicate: (request) => decodeURIComponent(request.url()).includes('/merchandising/homepage/maya-studio.webp'),
    })
    await gallery.getByRole('button', { name: 'Studio', exact: true }).click()
    const maya = gallery.getByRole('link', { name: featured[1].name, exact: true })
    await maya.locator('img').scrollIntoViewIfNeeded()
    await failedPhoto
    await expect(maya).toHaveAttribute('href', featured[1].href)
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
