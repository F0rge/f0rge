import { expect, test } from '@playwright/test'

const sourceSkuId = process.env.STOREFRONT_TEST_SKU_ID
const draftSkuId = process.env.STOREFRONT_TEST_DRAFT_SKU_ID

test('draft product is absent from discovery and direct navigation', async ({ page }) => {
  test.skip(!draftSkuId, 'Set STOREFRONT_TEST_DRAFT_SKU_ID to a Medusa draft source SKU ID')

  await page.goto('/shop')
  await expect(page.locator(`a:visible[href="/product/${draftSkuId}"]`)).toHaveCount(0)
  const response = await page.goto(`/product/${draftSkuId}`)
  expect(response?.status()).toBe(404)
  await expect(page.getByRole('heading', { name: 'We can’t find this piece.' })).toBeVisible()
  await expect(page.getByRole('link', { name: 'Explore all pieces' })).toBeVisible()
})

test('catalogue metadata and non-production robots policy describe public routes', async ({ page }) => {
  await page.goto('/shop')
  await expect(page).toHaveTitle(/Shop furniture \| DasKasas/)
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', 'http://localhost:3004/shop')
  await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', /noindex/)
  await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', /Browse sofas and armchairs.*Filter by price and availability/)
  await expect(page.locator('meta[property="og:title"]')).toHaveAttribute('content', 'Shop furniture | DasKasas')
  await expect(page.locator('meta[property="og:url"]')).toHaveAttribute('content', 'http://localhost:3004/shop')
  await expect(page.locator('meta[property="og:image"]')).toHaveAttribute('content', 'http://localhost:3004/hero-sofas.jpg')

  if (sourceSkuId) {
    await page.goto(`/product/${sourceSkuId}`)
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', `http://localhost:3004/product/${sourceSkuId}`)
    await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', /\S.{14,}/)
  }
})

test('the homepage keeps its canonical and private pages have no canonical', async ({ page }) => {
  const canonical = page.locator('link[rel="canonical"]')
  await page.goto('/')
  await expect(canonical).toHaveAttribute('href', /^http:\/\/localhost:3004\/?$/)

  for (const path of ['/account', '/account/sign-in', '/bag', '/checkout', '/order/confirmation']) {
    const response = await page.goto(path)
    expect(response?.headers()['x-robots-tag']).toContain('noindex')
    await expect(canonical).toHaveCount(0)
  }
})

test('the homepage describes the catalogue and keeps the shared showroom link working', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/')

  await expect(page).toHaveTitle('DasKasas | Sofas, Dining Tables & Bedroom Furniture')
  await expect(page.locator('meta[name="description"]')).toHaveAttribute('content',
    'Shop sofas, armchairs, dining tables, beds and coffee tables online at DasKasas.')
  const introduction = page.getByRole('region', { name: 'Rooms worth coming home to.' })
  await expect(introduction.getByText('Shop sofas, armchairs, dining tables and bedroom furniture online.')).toBeInViewport()
  await expect(introduction.getByRole('link', { name: 'Shop all' })).toHaveAttribute('href', '/shop')
  await page.getByRole('link', { name: 'Visit our showroom at Bedford Square, Bedfordview.' }).click()
  const showroom = page.getByRole('region', { name: 'Visit the showroom' })
  await expect(showroom.getByRole('heading', { name: 'Find us' })).toBeInViewport()
  await expect(page).toHaveURL(/#visit$/)
})

test('mobile keyboard path reaches a piece and its gallery without horizontal overflow', async ({ page }) => {
  test.skip(!sourceSkuId, 'Set STOREFRONT_TEST_SKU_ID to a published product with a gallery')

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/shop')
  await page.keyboard.press('Tab')
  await expect(page.getByRole('link', { name: 'Skip to content' })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.locator('#main-content')).toBeInViewport()
  const productLink = page.getByRole('list', { name: 'Pieces' }).getByRole('heading', { level: 3 })
    .getByRole('link').and(page.locator(`[href="/product/${sourceSkuId}"]`))
  await expect(productLink).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)

  await productLink.focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(new RegExp(`/product/${sourceSkuId}$`))
  const galleryChoice = page.getByRole('button', { name: /^Show image 2 of / })
  await expect(galleryChoice).toBeVisible()
  const initialHeroSrc = await page.locator('[data-main-image] img').getAttribute('src')
  await galleryChoice.focus()
  await page.keyboard.press('Enter')
  await expect(galleryChoice).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('[data-main-image] img')).not.toHaveAttribute('src', initialHeroSrc || '')
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
})
