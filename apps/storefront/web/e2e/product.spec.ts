import { expect, test, type Page } from '@playwright/test'

// Runs against the local Medusa fixture (e2e/analytics-medusa-fixture.mjs); see the storefront README.
const tilda = '/product/22222222-2222-4222-8222-222222222222'
const vale = '/product/44444444-4444-4444-8444-444444444444'
const wren = '/product/55555555-5555-4555-8555-555555555555'

const noHorizontalScroll = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)
const relatedTitles = (page: Page) => page.getByRole('region', { name: 'More pieces' }).getByRole('heading', { level: 3 }).allTextContents()

test('an in-stock piece shows its facts, caps quantity at stock and adds to the bag', async ({ page }) => {
  await page.goto(tilda)
  const article = page.getByRole('article')
  await expect(article.getByRole('heading', { level: 1 })).toHaveText('Tilda Sofa')
  await expect(article).toContainText('Sofas & Armchairs')
  await expect(page.locator('#product-price')).toHaveText(/^R\s18\s999,00$/)
  await expect(article).toContainText('incl. VAT')
  await expect(page.locator('#product-sku')).toHaveText('SKU TILDA-SOFA')
  await expect(article.getByRole('status')).toHaveText('In stock')
  await expect(article.getByText('Pieces included', { exact: true })).toHaveCount(0)
  await expect(article.getByRole('definition')).toHaveText(['Bouclé'])
  await expect(page.locator('[data-main-image] img')).toHaveAttribute('alt', 'Tilda Sofa, view 1 of 1')

  const increase = page.getByRole('button', { name: 'Increase Quantity' })
  await increase.click()
  await expect(page.getByLabel('Quantity: 2')).toBeVisible()
  await expect(increase).toBeDisabled()

  const added = page.waitForRequest((request) => request.url().endsWith('/api/bag') && request.method() === 'POST')
  await page.getByRole('button', { name: 'Add to bag' }).click()
  expect((await added).postDataJSON()).toEqual({ variant_id: 'variant_tilda_sofa', quantity: 2 })
  const drawer = page.getByRole('dialog', { name: 'Your bag' })
  await expect(drawer.getByLabel('Quantity of Tilda Sofa: 2')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('button', { name: 'Add to bag' })).toBeDisabled()

  const returns = page.getByRole('region', { name: 'Delivery and returns' })
  await expect(returns).toContainText('selected areas of Johannesburg and Pretoria')
  await expect(returns).toContainText('We confirm the delivery charge, including VAT, before you pay.')
  await expect(returns).toContainText('collect for free by appointment at 32 4th Street, Wynberg')
  await expect(article.getByRole('link', { name: 'Delivery & returns' })).toHaveAttribute('href', '#product-delivery')
  await expect(returns).toContainText(/If you buy online, you may cancel within 7 days.+Our own policy: .+within 30 days after delivery or collection/)
  await expect(returns.getByRole('note')).toHaveCount(0)
  expect((await relatedTitles(page))[0]).toBe('Test chair')
})

test('a made-to-order piece shows its lead time before adding', async ({ page }) => {
  await page.goto(wren)
  const article = page.getByRole('article')
  await expect(article.getByRole('heading', { level: 1 })).toHaveText('Wren Coffee Table')
  await expect(article.getByRole('status')).toHaveText('Made to order · 42–56 days')
  await expect(article).toContainText(/Estimated ready between .+\./)
  await expect(article).not.toContainText(/made-to-order places|remaining capacity/i)
  await expect(page.getByRole('button', { name: 'Add to bag' })).toBeEnabled()
  const increase = page.getByRole('button', { name: 'Increase Quantity' })
  await increase.click()
  await increase.click()
  await expect(page.getByLabel('Quantity: 3')).toBeVisible()
  await expect(increase).toBeDisabled()
})

test('a piece without a photo gets a named tile, and related pieces start with its category', async ({ page }) => {
  await page.goto(vale)
  await expect(page.getByRole('tablist')).toHaveCount(0)
  await expect(page.locator('[data-main-image] [data-placeholder]')).toHaveText('Vale Bedside Table')
  await expect(page.getByRole('button', { name: /Show image/ })).toHaveCount(0)
  await expect(page.getByRole('article').getByRole('status')).toHaveText('In stock')
  await expect(page.getByRole('button', { name: 'Increase Quantity' })).toBeDisabled()
  // Nothing else is in Bedroom, so related pieces fall back to the rest in catalogue order.
  expect(await relatedTitles(page)).toEqual(['Test chair', 'Tilda Sofa', 'Umbra Dining Table', 'Wren Coffee Table'])
  const collectionLink = page.getByRole('article').getByRole('link', { name: 'Bedroom' })
  await expect(collectionLink).toHaveAttribute('href', '/shop/bedroom')
  await collectionLink.press('Enter')
  await expect(page.getByRole('heading', { level: 1, name: 'Bedroom' })).toBeVisible()
})

test('the gallery and add to bag work from the keyboard', async ({ page }) => {
  await page.goto('/product/11111111-1111-4111-8111-111111111111')
  const second = page.getByRole('button', { name: 'Show image 2 of 2' })
  await second.focus()
  await page.keyboard.press('Enter')
  await expect(second).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('[data-main-image] img')).toHaveAttribute('alt', 'Test chair, view 2 of 2')

  // Buying controls precede the gallery. Both quantity buttons are disabled at one unit.
  await page.getByRole('article').getByRole('link', { name: 'Sofas & Armchairs' }).focus()
  await expect(page.getByRole('article').getByRole('link', { name: 'Sofas & Armchairs' })).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('button', { name: 'Add to bag' })).toBeFocused()
  await page.keyboard.press('Enter')
  const drawer = page.getByRole('dialog', { name: 'Your bag' })
  await expect(drawer.getByRole('heading', { name: 'Test chair' })).toBeVisible()
  await expect.poll(() => drawer.evaluate((element) => element.contains(document.activeElement))).toBe(true)
})

test('colour and size select real SKUs, prices and photos on one grouped page', async ({ page }) => {
  const path = '/product/firstout-group-33333333-3333-4333-8333-333333333333'
  await page.goto(path)
  await expect(page).toHaveTitle('Umbra Dining Table | DasKasas')
  await expect(page.getByText('View all SKUs', { exact: true })).toHaveCount(0)
  const canonical = page.locator('link[rel="canonical"]')
  const description = page.locator('meta[name="description"]')
  const groupDescription = await description.getAttribute('content')
  await expect(canonical).toHaveAttribute('href', new RegExp(`${path}$`))
  const colour = page.getByRole('group', { name: 'Colour', exact: true })
  const size = page.getByRole('group', { name: 'Size', exact: true })
  const article = page.getByRole('article')
  await expect(colour.getByRole('radio', { name: 'Silver' })).toBeChecked()
  await expect(colour.getByRole('radio', { name: 'Bronze' })).toHaveCount(0)
  await expect(size.getByRole('button', { name: '200 cm' })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('[data-main-image] img')).toHaveAttribute('src', '/demo/arc-angle.jpg')

  const gallery = page.getByRole('group', { name: 'Product images' })
  await gallery.getByRole('button', { name: 'Show image 5 of 6' }).click()
  await expect(page.locator('[data-main-image] img')).toHaveAttribute('src', '/demo/arc-detail.jpg')
  await gallery.getByRole('button', { name: 'Show image 6 of 6' }).click()
  await expect(page.locator('[data-main-image] img')).toHaveAttribute('src', '/merchandising/category-coffee-console-tables.webp')

  await colour.getByRole('radio', { name: 'Gold' }).click()
  await expect(page.locator('#product-sku')).toHaveText('SKU UMBRA-GOLD-200')
  await expect(gallery).toHaveCount(0)
  await expect(page.locator('[data-main-image] img')).toHaveAttribute('src', '/hero-sofas.jpg')
  await expect(page.locator('#product-price')).toHaveText(/^R\s36\s500,00$/)
  await expect(article.getByRole('status')).toHaveText('Out of stock')
  await expect(page.getByRole('button', { name: 'Email me when available' })).toBeVisible()

  await size.getByRole('button', { name: '160 cm' }).click()
  await expect(page.locator('#product-sku')).toHaveText('SKU UMBRA-GOLD-160')
  await expect(page.locator('[data-main-image] img')).toHaveAttribute('src', '/demo/arc-front.jpg')
  await expect(article.getByRole('status')).toHaveText('In stock')
  await expect(page.getByRole('button', { name: 'Add to bag' })).toBeEnabled()

  await colour.getByRole('radio', { name: 'Silver' }).click()
  await expect(size.getByRole('button', { name: '200 cm' })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('#product-sku')).toHaveText('SKU UMBRA-TABLE')
  await expect(page).toHaveURL(new RegExp(`${path}$`))

  await page.goto(`${path}?variant=variant_umbra_gold_small`)
  await expect(page).toHaveTitle('Umbra Dining Table – Gold, 160 cm | DasKasas')
  await expect(description).toHaveAttribute('content', 'Umbra Dining Table. Colour: Gold. Size: 160 cm. SKU UMBRA-GOLD-160.')
  await expect(canonical).toHaveAttribute('href', new RegExp(`${path}$`))
  await expect(page.locator('meta[property="og:title"]')).toHaveAttribute('content', 'Umbra Dining Table – Gold, 160 cm | DasKasas')
  await expect(page.locator('meta[property="og:image"]')).toHaveAttribute('content', /\/hero-sofas\.jpg$/)
  await expect(page.locator('#product-sku')).toHaveText('SKU UMBRA-GOLD-160')
  await expect(colour.getByRole('radio', { name: 'Gold' })).toBeChecked()
  await expect(size.getByRole('button', { name: '160 cm' })).toHaveAttribute('aria-pressed', 'true')

  await page.goto(`${path}?variant=unknown`)
  await expect(page).toHaveTitle('Umbra Dining Table | DasKasas')
  await expect(description).toHaveAttribute('content', groupDescription ?? '')
  await expect(canonical).toHaveAttribute('href', new RegExp(`${path}$`))
})

test('the card picker selects a SKU even when a pointer click does not move focus', async ({ page }) => {
  const path = '/product/firstout-group-33333333-3333-4333-8333-333333333333'
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/shop/dining-room')
  await page.getByRole('button', { name: 'Reject optional analytics' }).click()
  const card = page.getByRole('list', { name: 'Pieces' }).getByRole('listitem')
    .filter({ has: page.getByRole('heading', { name: 'Umbra Dining Table', exact: true }) })
  const productTitle = card.getByRole('heading', { name: 'Umbra Dining Table' }).getByRole('link')
  const productPhoto = card.getByRole('link').filter({ has: page.getByRole('img') })
  const badge = card.getByRole('button', { name: /2 colours.*2 sizes/i })
  await expect(productTitle).toHaveAttribute('href', `${path}?variant=variant_umbra_gold_large`)
  await expect(productPhoto).toHaveAttribute('href', `${path}?variant=variant_umbra_gold_large`)
  await badge.click()
  await badge.focus()
  const size = card.getByRole('group', { name: 'Choose size' }).getByRole('button', { name: '160 cm' })
  await size.evaluate((option) => {
    // Exercise the focus sequence of a mouse press that doesn't focus the choice.
    option.addEventListener('mousedown', (event) => {
      event.preventDefault()
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
    }, { once: true })
  })
  await size.click()
  await expect(badge).toHaveAttribute('aria-expanded', 'false')
  await expect(badge).toBeFocused()
  await expect(productTitle).toHaveAttribute('href', `${path}?variant=variant_umbra_gold_small`)
  await expect(productPhoto).toHaveAttribute('href', `${path}?variant=variant_umbra_gold_small`)
  await badge.click()
  await expect(card.getByRole('link', { name: /View all options/ })).toHaveCount(0)
  expect(await noHorizontalScroll(page)).toBe(true)
  await page.keyboard.press('Escape')
  await productTitle.click()
  await expect(page).toHaveURL(/\?variant=variant_umbra_gold_small$/)
  await expect(page.locator('#product-sku')).toHaveText('SKU UMBRA-GOLD-160')
})

for (const path of [tilda, wren, vale]) {
  test(`${path} fits 390px without horizontal scroll`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto(path)
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    await page.getByRole('region', { name: 'More pieces' }).scrollIntoViewIfNeeded()
    expect(await noHorizontalScroll(page)).toBe(true)
  })
}

test('an unknown piece is not found', async ({ page }) => {
  const response = await page.goto('/product/99999999-9999-4999-8999-999999999999')
  expect(response?.status()).toBe(404)
})

test('only available media is offered and tab changes keep the order intact', async ({ page }) => {
  await page.goto(tilda)
  const tabs = page.getByRole('tab')
  await expect(tabs).toHaveText(['Gallery', 'Dimensions'])
  await expect(page.getByRole('group', { name: 'Product images' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Increase Quantity' }).click()
  await tabs.first().press('ArrowRight')
  await expect(tabs.last()).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('tabpanel', { name: 'Dimensions' }).getByRole('definition')).toHaveText(['220 cm', '95 cm', '80 cm'])
  await expect(page.locator('[data-main-image]')).toBeHidden()
  await tabs.first().click()
  await expect(page.locator('[data-main-image]')).toBeVisible()
  await expect(page.getByLabel('Quantity: 2')).toBeVisible()
  await page.goto(wren)
  await expect(page.getByRole('tablist')).toHaveCount(0)
  await expect(page.locator('[data-main-image] img')).toBeVisible()
})

test('the mobile price and quantity stay beside Add to bag while browsing', async ({ page }) => {
  await page.goto(tilda)
  const dock = page.getByRole('group', { name: 'Purchase controls' })
  for (const width of [320, 390, 430, 768]) {
    await page.setViewportSize({ width, height: 812 })
    await page.evaluate(() => window.scrollBy({ top: 100, behavior: 'instant' }))
    const price = await dock.locator('#product-price').boundingBox()
    const add = await dock.getByRole('button', { name: 'Add to bag' }).boundingBox()
    expect(price!.y).toBeGreaterThan(730)
    expect(Math.abs(price!.y - add!.y)).toBeLessThan(12)
    expect(add!.x + add!.width).toBeLessThanOrEqual(width)
    expect(await noHorizontalScroll(page)).toBe(true)
  }
  await page.getByRole('button', { name: 'Reject optional analytics' }).click()
  await page.getByRole('button', { name: 'Increase Quantity' }).click()
  await expect(page.getByLabel('Quantity: 2')).toBeVisible()
})
