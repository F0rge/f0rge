import { devices, expect, test, type Locator, type Page } from '@playwright/test'

// Runs against the local Medusa fixture (e2e/analytics-medusa-fixture.mjs): one or two pieces per category,
// one uncategorised piece (Yara Floor Lamp) and one made-to-order piece (Wren Coffee Table).
const categories = [
  ['Sofas & Armchairs', ['Test chair', 'Tilda Sofa']],
  ['Dining Room', ['Umbra Dining Table']],
  ['Bedroom', ['Vale Bedside Table']],
  ['Coffee & Console Tables', ['Wren Coffee Table']],
] as const
const byName = ['Test chair', 'Tilda Sofa', 'Umbra Dining Table', 'Vale Bedside Table', 'Wren Coffee Table', 'Yara Floor Lamp']
const byPrice = ['Yara Floor Lamp', 'Test chair', 'Vale Bedside Table', 'Wren Coffee Table', 'Tilda Sofa', 'Umbra Dining Table']

const grid = (page: Page) => page.getByRole('list', { name: 'Pieces' })
const titles = (page: Page) => grid(page).getByRole('heading', { level: 3 }).allTextContents()
const noHorizontalScroll = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)
const card = (page: Page, title: string) => grid(page).getByRole('listitem').filter({ has: page.getByRole('heading', { level: 3, name: title, exact: true }) })
// The photo link sits in the horizontal scroller; its index is the photo in view.
const photoInView = (photos: Locator) => photos.evaluate((link) => Math.round(link.parentElement!.scrollLeft / link.parentElement!.clientWidth))

test('the menu opens each category with only its pieces; an uncategorised piece is only in Shop all', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto('/shop')
  await expect(page.getByRole('heading', { level: 1, name: 'Shop all' })).toBeVisible()
  expect(await titles(page)).toEqual(byName)
  for (const [name, pieces] of categories) {
    await page.getByRole('navigation', { name: 'Main navigation' }).getByRole('link', { name, exact: true }).click()
    const heading = name === 'Sofas & Armchairs' ? 'Find a sofa or armchair' : name
    await expect(page.getByRole('heading', { level: 1, name: heading })).toBeVisible()
    await expect(page.getByRole('heading', { level: 2, name: 'Pieces', exact: true })).toHaveCount(1)
    await expect(grid(page).getByRole('heading', { level: 3 })).toHaveText([...pieces])
    await expect(page.getByRole('status').filter({ hasText: /piece/ })).toHaveText(`${pieces.length} ${pieces.length === 1 ? 'piece' : 'pieces'}`)
    await expect(grid(page)).not.toContainText('Yara Floor Lamp')
    await expect(page.getByRole('region', { name: 'Other categories' }).getByRole('link')).toHaveCount(3)
  }
})

test('the sofa category describes the range and helps shoppers choose a sofa', async ({ page }) => {
  await page.goto('/shop/sofas-armchairs')
  await expect(page).toHaveTitle('Sofas & Armchairs Online | DasKasas')
  await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', /Shop straight sofas, corner sofas and armchairs at DasKasas/)
  const guide = page.getByRole('region', { name: 'Choosing a sofa for your living room' })
  await expect(guide).toContainText('For an L-shaped sofa, check which side the return sits on')
  await expect(guide).toContainText('A U-shaped layout also needs a clear opening')
  await expect(guide).toContainText('If you only need one seat, measure the full width of an armchair or accent chair')
})

test('the sofa guide links to fit advice for the Avanzi when it is published', async ({ page }) => {
  await page.goto('/shop/sofas-armchairs')
  const guide = page.getByRole('region', { name: 'Choosing a sofa for your living room' })
  const avanzi = guide.getByRole('link', { name: 'See the Avanzi L-Shaped Sofa' })
  if (process.env.STOREFRONT_TEST_AVANZI_GUIDANCE !== 'true') {
    await expect(avanzi).toHaveCount(0)
    return
  }
  await avanzi.press('Enter')
  const fitAdvice = page.getByRole('region', { name: 'Will the Avanzi fit your room?' })
  await expect(fitAdvice).toContainText('Mark out both sides of this L-shaped sofa on your floor.')
  await expect(fitAdvice.getByRole('link', { name: 'Ask us to confirm the dimensions' })).toHaveAttribute('href', '/help#contact')
})

test('the bedroom guide helps shoppers choose a chair and leads them to the seating catalogue', async ({ page }) => {
  await page.goto('/shop/bedroom')
  await expect(page).toHaveTitle('Bedroom Furniture Online | DasKasas')
  await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', /Shop beds, headboards and bedside tables/)
  const guide = page.getByRole('region', { name: 'Choosing bedroom furniture' })
  await expect(guide).toContainText('For a bedroom chair, check that you can walk between the chair and the bed')
  const seatingLink = guide.getByRole('link', { name: 'Browse armchairs and accent chairs' })
  await expect(seatingLink).toHaveAttribute('href', '/shop/sofas-armchairs')
  await seatingLink.press('Enter')
  await expect(page.getByRole('heading', { level: 1, name: 'Find a sofa or armchair' })).toBeVisible()
})

test('availability filter, sort and counts agree with the grid', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto('/shop')
  const filters = page.getByRole('complementary', { name: 'Filters' })
  const count = page.getByRole('status').filter({ hasText: /piece/ })
  const inStock = filters.getByRole('checkbox', { name: 'In stock (5)' })
  const madeToOrder = filters.getByRole('checkbox', { name: 'Made to order (1)' })
  await expect(count).toHaveText('6 pieces')

  await inStock.check()
  await expect(count).toHaveText('5 pieces')
  expect(await titles(page)).toEqual(byName.filter((title) => title !== 'Wren Coffee Table'))
  await inStock.uncheck()
  await madeToOrder.check()
  await expect(count).toHaveText('1 piece')
  await expect(grid(page).getByRole('heading', { level: 3 })).toHaveText(['Wren Coffee Table'])
  await expect(card(page, 'Wren Coffee Table')).toContainText('Made to order')
  await inStock.check()
  await expect(count).toHaveText('6 pieces')
  await filters.getByRole('button', { name: 'Clear all' }).click()
  await expect(inStock).not.toBeChecked()

  await page.getByRole('combobox', { name: 'Sort by' }).click()
  await page.getByRole('option', { name: 'Price, low to high' }).click()
  await expect(grid(page).getByRole('heading', { level: 3 })).toHaveText(byPrice)
  await page.getByRole('combobox', { name: 'Sort by' }).click()
  await page.getByRole('option', { name: 'Price, high to low' }).click()
  await expect(grid(page).getByRole('heading', { level: 3 })).toHaveText([...byPrice].reverse())
  await inStock.check()
  await expect(grid(page).getByRole('heading', { level: 3 })).toHaveText([...byPrice].reverse().filter((title) => title !== 'Wren Coffee Table'))
})

test('the shop and category pages explain delivery and link to shopping help', async ({ page }) => {
  for (const path of ['/shop', '/shop/sofas-armchairs', '/shop/dining-room', '/shop/bedroom', '/shop/coffee-console-tables']) {
    await page.goto(path)
    await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', /delivery to selected areas in Johannesburg and Pretoria/i)
    await expect(page.getByRole('link', { name: 'Delivery details', exact: true })).toHaveAttribute('href', '/help#delivery')
    const help = page.getByRole('region', { name: 'Delivery and shopping help' })
    await expect(help).toContainText('selected areas in Johannesburg and Pretoria')
    await expect(help.getByRole('link', { name: 'Contact us about a piece' })).toHaveAttribute('href', '/help#contact')
    await expect(help.getByRole('link', { name: 'Delivery and collection policy' })).toHaveAttribute('href', '/policies/delivery')
    await expect(help.getByRole('link', { name: 'Return policy' })).toHaveAttribute('href', '/policies/returns')
  }
})

test('category and price filters combine, keep counts in sync and survive reload and back', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto('/shop?utm_source=fixture')
  const filters = page.getByRole('complementary', { name: 'Filters' })
  await expect(filters.getByRole('link')).toHaveCount(0)
  await filters.getByRole('checkbox', { name: 'Sofas & Armchairs (2)' }).check()
  await filters.getByRole('checkbox', { name: 'Under R7 500 (1)' }).check()
  await expect(grid(page).getByRole('heading')).toHaveText(['Test chair'])
  await expect(page).toHaveURL(/utm_source=fixture&categories=sofas-armchairs&price=under-7500/)
  await page.reload()
  await expect(grid(page).getByRole('heading')).toHaveText(['Test chair'])
  await page.goBack()
  await expect(grid(page).getByRole('heading')).toHaveText(['Test chair', 'Tilda Sofa'])
  await expect(filters.getByRole('checkbox', { name: 'Under R7 500 (1)' })).not.toBeChecked()
})

test('desktop card arrows and keyboard keep the shopper on the listing', async ({ page }) => {
  await page.goto('/shop')
  const chair = card(page, 'Test chair')
  const photos = chair.getByRole('link', { name: 'Test chair, 2 photos' })
  const next = chair.getByRole('button', { name: 'Next photo of Test chair' })
  const previous = chair.getByRole('button', { name: 'Previous photo of Test chair' })
  await expect(chair.getByRole('img', { name: 'Test chair, photo 1 of 2' })).toHaveCSS('object-fit', 'contain')
  await chair.hover()
  await next.click()
  await expect.poll(() => photoInView(photos)).toBe(1)
  await expect(chair.getByText('Photo 2 of 2')).toHaveAttribute('aria-live', 'polite')
  await expect(next).toBeDisabled()
  await photos.press('ArrowLeft')
  await expect.poll(() => photoInView(photos)).toBe(0)
  await expect(previous).toBeDisabled()
  await expect(grid(page).getByRole('button', { name: 'Next photo of Tilda Sofa' })).toHaveCount(0)
  await expect(page).toHaveURL(/\/shop$/)
  await chair.getByRole('link', { name: 'Test chair', exact: true }).click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Test chair')
})

test('a mouse drag swipes the photos without opening the piece', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto('/shop')
  const photos = card(page, 'Test chair').getByRole('link', { name: 'Test chair, 2 photos' })
  const box = (await photos.boundingBox())!
  await page.mouse.move(box.x + box.width * 0.8, box.y + box.height / 2)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width * 0.2, box.y + box.height / 2, { steps: 8 })
  await page.mouse.up()
  await expect.poll(() => photoInView(photos)).toBe(1)
  await expect(page).toHaveURL(/\/shop$/)
})

test('card badges keep alerts visible and select real colour and size combinations', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto('/shop')
  const sofa = card(page, 'Tilda Sofa')
  await expect(sofa).toContainText(/17% off, save R\s4\s000/)
  await expect(sofa.locator('s')).toHaveText(/Was R\s22\s999,00/)
  await expect(card(page, 'Test chair')).toContainText('Just arrived')
  await expect(card(page, 'Wren Coffee Table')).toContainText('Made to order')
  await expect(card(page, 'Yara Floor Lamp')).not.toContainText(/In stock|Just arrived|Made to order|% off/)
  await expect(grid(page)).not.toContainText('In stock')

  const table = card(page, 'Umbra Dining Table')
  const productPath = '/product/firstout-group-33333333-3333-4333-8333-333333333333'
  const badge = table.getByRole('button', { name: /2 colours.*2 sizes/i })
  const colour = table.getByRole('group', { name: 'Choose colour' })
  const size = table.getByRole('group', { name: 'Choose size' })
  const title = table.getByRole('heading', { level: 3 }).getByRole('link')
  await expect(title).toHaveAttribute('href', `${productPath}?variant=variant_umbra_gold_large`)
  await badge.focus()
  await badge.press('Enter')
  await expect(colour.getByRole('button')).toHaveCount(2)
  await expect(colour.getByRole('button', { name: 'Gold' })).toHaveAttribute('aria-pressed', 'true')
  await expect(size.getByRole('button', { name: '200 cm' })).toHaveAttribute('aria-pressed', 'true')
  await size.getByRole('button', { name: '160 cm' }).click()
  await expect(badge).toHaveAttribute('aria-expanded', 'false')
  await expect(badge).toBeFocused()
  await expect(table.getByRole('img', { name: 'Umbra Dining Table, photo 1 of 1' })).toHaveAttribute('src', /\/demo\/arc-front\.jpg$/)
  await expect(table).toContainText(/R\s37\s000,00/)
  await expect(title).toHaveAttribute('href', `${productPath}?variant=variant_umbra_gold_small`)

  await page.getByRole('complementary', { name: 'Filters' }).getByRole('checkbox', { name: /^In stock/ }).check()
  await badge.click()
  await expect(size.getByRole('button', { name: '160 cm' })).toHaveAttribute('aria-pressed', 'true')
  await colour.getByRole('button', { name: 'Silver' }).click()
  await expect(title).toHaveAttribute('href', productPath)
  await badge.click()
  await expect(size.getByRole('button', { name: '200 cm' })).toHaveAttribute('aria-pressed', 'true')
  await page.keyboard.press('Escape')
  await expect(badge).toBeFocused()
  await expect(badge).toHaveAttribute('aria-expanded', 'false')
  await expect(sofa.getByRole('button', { name: /colours|fabrics|sizes/ })).toHaveCount(0)
})

test('fabric options open beneath the badge on mobile and respect reduced motion', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/shop')
  await page.getByRole('button', { name: 'Reject optional analytics' }).click()
  const lamp = card(page, 'Yara Floor Lamp')
  const badge = lamp.getByRole('button', { name: /2 fabrics/i })
  const title = lamp.getByRole('heading')
  await badge.scrollIntoViewIfNeeded()
  const before = await title.boundingBox()
  await badge.click()
  const group = lamp.getByRole('group', { name: 'Choose fabric' })
  const silk = group.getByRole('button', { name: 'Silk' })
  await expect(silk).toBeVisible()
  const buttonBox = (await badge.boundingBox())!
  const optionBox = (await silk.boundingBox())!
  expect(optionBox.y).toBeGreaterThanOrEqual(buttonBox.y + buttonBox.height)
  expect(optionBox.y + optionBox.height).toBeLessThan(before!.y)
  expect(Math.abs((await title.boundingBox())!.y - before!.y)).toBeLessThan(1)
  const panel = page.locator(`[id="${await badge.getAttribute('aria-controls')}"]`)
  expect(await panel.evaluate(el => el.getAnimations({ subtree: true }).length)).toBe(0)
  await silk.click()
  await expect(title.getByRole('link')).toHaveAttribute('href', /variant=variant_yara_silk$/)
  await expect(lamp).toContainText(/R\s2\s499,00/)
  await badge.click()
  await lamp.getByText(/R\s2\s499,00/).click()
  await expect(badge).toHaveAttribute('aria-expanded', 'false')
  expect(await noHorizontalScroll(page)).toBe(true)
})

test.describe('touch product cards', () => {
  test.use({ viewport: devices['iPhone 13'].viewport, hasTouch: true, isMobile: true })

  test('a native horizontal touch swipe exposes the next photo', async ({ context, page }) => {
    await page.goto('/shop')
    await page.getByRole('button', { name: 'Reject optional analytics' }).click()
    await expect(page.getByRole('region', { name: 'Your privacy choices' })).toBeHidden()
    const photos = card(page, 'Test chair').getByRole('link', { name: 'Test chair, 2 photos' })
    const track = photos.locator('..')
    await track.evaluate((element) => element.scrollIntoView({ block: 'center' }))
    const rect = await track.boundingBox()
    expect(rect).not.toBeNull()
    const { x, y, width, height } = rect!
    const session = await context.newCDPSession(page)
    const hit = (ratio: number) => ({ x: x + width * ratio, y: y + height / 2 })
    await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [hit(0.9)] })
    for (const ratio of [0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1]) {
      await session.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [hit(ratio)] })
    }
    await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
    await expect.poll(() => photoInView(photos)).toBe(1)
    await expect(page).toHaveURL(/\/shop$/)
  })
})

test('an unknown category is a 404 and the old query forms move to the category path', async ({ page, request }) => {
  expect((await page.goto('/shop/garden'))?.status()).toBe(404)
  const old = await request.get('/shop?collection=dining-room', { maxRedirects: 0 })
  expect(old.status()).toBe(308)
  expect(old.headers().location).toMatch(/\/shop\/dining-room$/)
})

test('the home page links each category with its count', async ({ page }) => {
  await page.goto('/')
  await expect(page).toHaveTitle('DasKasas | Online Furniture in Johannesburg & Pretoria')
  await expect(page.locator('meta[name="description"]')).toHaveAttribute(
    'content', 'Shop sofas, dining tables, beds and more at DasKasas. We deliver to selected areas in Johannesburg and Pretoria and confirm the cost before you pay.',
  )
  // The hero photos are covered by homepage-hero.spec.ts.
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Rooms worth coming home to.')
  const tiles = page.getByRole('region', { name: 'Shop by category' })
  await expect(tiles.getByRole('link')).toHaveText([/Sofas & Armchairs.*2 pieces/, /Dining Room.*1 piece/, /Bedroom.*1 piece/, /Coffee & Console Tables.*1 piece/])
  expect(await tiles.getByRole('link').evaluateAll((links) => links.map((link) => link.getAttribute('href')))).toEqual([
    '/shop/sofas-armchairs', '/shop/dining-room', '/shop/bedroom', '/shop/coffee-console-tables',
  ])
  expect(await tiles.locator('img').evaluateAll((images) => images.map((image) => image.getAttribute('src')))).toEqual([
    '/merchandising/category-sofas-armchairs.webp',
    '/merchandising/category-dining-room.webp',
    '/merchandising/category-bedroom.webp',
    '/merchandising/category-coffee-console-tables.webp',
  ])
  await tiles.getByRole('link', { name: /Bedroom/ }).click()
  await expect(page).toHaveURL(/\/shop\/bedroom$/)
})

test('at 390px the filters sit in a drawer and nothing scrolls sideways', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/shop')
  await expect(page.getByRole('complementary', { name: 'Filters' })).toBeHidden()
  await page.getByRole('button', { name: 'Filters' }).click()
  const drawer = page.getByRole('dialog', { name: 'Filters' })
  await drawer.getByRole('checkbox', { name: 'Made to order (1)' }).check()
  await drawer.getByRole('button', { name: 'Show 1 piece' }).click()
  await expect(drawer).toBeHidden()
  await expect(grid(page).getByRole('heading', { level: 3 })).toHaveText(['Wren Coffee Table'])
  await expect(page.getByRole('button', { name: 'Filters 1' })).toBeVisible()
  expect(await noHorizontalScroll(page)).toBe(true)
  await page.goto('/shop/sofas-armchairs')
  const openFilters = page.getByRole('button', { name: 'Filters' })
  const sort = page.getByRole('combobox', { name: 'Sort by' })
  const [filterBox, sortBox] = await Promise.all([openFilters.boundingBox(), sort.boundingBox()])
  expect(filterBox?.y).toBe(sortBox?.y)
  expect(filterBox?.height).toBe(44)
  expect(sortBox?.height).toBe(44)
  await openFilters.click()
  await expect(drawer.getByRole('group', { name: 'Category' })).toHaveCount(0)
  await drawer.getByRole('checkbox', { name: 'Under R7 500 (1)' }).check()
  await drawer.getByRole('button', { name: 'Show 1 piece' }).click()
  await expect(page).toHaveURL(/sofas-armchairs\?price=under-7500/)
  await expect(grid(page).getByRole('heading')).toHaveText(['Test chair'])
  await page.reload()
  await expect(grid(page).getByRole('heading')).toHaveText(['Test chair'])
  await page.goBack()
  await expect(grid(page).getByRole('heading')).toHaveText(['Test chair', 'Tilda Sofa'])
  expect(await noHorizontalScroll(page)).toBe(true)
})

// Start the fixture with STOREFRONT_TEST_SUBCATEGORIES=true: Dining Room then has 5 dining chairs and 2 dining tables
// (Umbra and Chela, both over R15 000), and no other category has a sub-category.
test.describe('sub-category shelves', () => {
  test.skip(process.env.STOREFRONT_TEST_SUBCATEGORIES !== 'true', 'needs the sub-category fixture')
  const chairs = ['Alba Dining Chair', 'Amahle Dining Chair', 'Casablanca Dining Chair', 'Ines Dining Chair', 'Kora Dining Chair']
  const shelf = (page: Page, name: string) => page.getByRole('region', { name, exact: true })
  const shelfTitles = (page: Page, name: string) => shelf(page, name).getByRole('list', { name }).getByRole('heading', { level: 3 })
  const jumps = (page: Page) => page.getByRole('navigation', { name: 'Sections' }).getByRole('link')

  test('desktop overview shows one row per shelf, largest first, and View all swaps in the flat list', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 1000 })
    await page.goto('/shop/dining-room?utm_source=fixture')
    await expect(jumps(page)).toHaveText(['Dining chairs5', 'Dining tables2'])
    await expect(jumps(page).first()).toHaveAccessibleName('Dining chairs, 5 pieces')
    await expect(page.getByRole('status').filter({ hasText: /piece/ })).toHaveText('7 pieces')
    await expect(shelf(page, 'Dining chairs')).toContainText('5 pieces')
    await expect(shelfTitles(page, 'Dining chairs').filter({ visible: true })).toHaveText(chairs.slice(0, 3))
    await expect(shelfTitles(page, 'Dining tables')).toHaveText(['Chela Dining Table', 'Umbra Dining Table'])
    await expect(shelf(page, 'Dining tables').getByRole('link', { name: /View all/ })).toHaveCount(0)
    const tableCard = shelf(page, 'Dining tables').getByRole('listitem').first()
    expect((await tableCard.boundingBox())!.width).toBeLessThan(500)

    const viewAll = shelf(page, 'Dining chairs').getByRole('link', { name: 'View all 5 dining chairs' })
    await viewAll.click()
    await expect(page).toHaveURL(/\/shop\/dining-room\?utm_source=fixture&type=dining-chairs$/)
    const back = page.getByRole('link', { name: 'All dining room' })
    await expect(back).toBeFocused()
    await expect(page.getByRole('heading', { level: 2, name: 'Dining chairs' })).toBeVisible()
    await expect(page.getByRole('list', { name: 'Dining chairs' }).getByRole('heading', { level: 3 })).toHaveText(chairs)
    await expect(page.getByRole('navigation', { name: 'Sections' })).toHaveCount(0)
    await expect(page.getByRole('status').filter({ hasText: /piece/ })).toHaveText('5 pieces')

    await back.click()
    await expect(page).toHaveURL(/\/shop\/dining-room\?utm_source=fixture$/)
    await expect(page.getByRole('heading', { level: 2, name: 'Dining chairs' })).toBeFocused()
    // The back control is a navigation of its own, so browser Back returns to the list, then to the overview.
    await page.goBack()
    await expect(page).toHaveURL(/type=dining-chairs$/)
    await expect(page.getByRole('list', { name: 'Dining chairs' }).getByRole('heading', { level: 3 })).toHaveText(chairs)
    await page.goBack()
    await expect(page).toHaveURL(/\?utm_source=fixture$/)
    await expect(jumps(page)).toHaveCount(2)
  })

  test('phone overview shows two by two with a full-width View all, and a jump link clears the sticky header', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/shop/dining-room')
    await expect(shelfTitles(page, 'Dining chairs').filter({ visible: true })).toHaveText(chairs.slice(0, 4))
    const button = shelf(page, 'Dining chairs').getByRole('link', { name: 'View all 5 dining chairs' })
    await expect(button).toHaveCount(1)
    const box = (await button.boundingBox())!
    expect(box.height).toBeGreaterThanOrEqual(44)
    expect(box.width).toBeGreaterThan(340)
    expect(await noHorizontalScroll(page)).toBe(true)

    await jumps(page).filter({ hasText: 'Dining tables' }).click()
    const heading = shelf(page, 'Dining tables').getByRole('heading', { level: 2 })
    await expect.poll(async () => (await heading.boundingBox())!.y).toBeGreaterThan(64)
    await expect.poll(async () => (await heading.boundingBox())!.y).toBeLessThan(140)
    await expect(heading).toBeInViewport()

    await button.click()
    await expect(page).toHaveURL(/\?type=dining-chairs$/)
    await expect(page.getByRole('link', { name: 'All dining room' })).toBeFocused()
  })

  test('filters apply inside shelves, hide empty ones and fall back to the empty state', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 1000 })
    await page.goto('/shop/dining-room')
    const filters = page.getByRole('complementary', { name: 'Filters' })
    await filters.getByRole('checkbox', { name: 'Under R7 500 (5)' }).check()
    await expect(jumps(page)).toHaveAccessibleName('Dining chairs, 5 pieces')
    await expect(shelf(page, 'Dining tables')).toHaveCount(0)
    await expect(page.getByRole('status').filter({ hasText: /piece/ })).toHaveText('5 pieces')
    await filters.getByRole('checkbox', { name: 'Under R7 500 (5)' }).uncheck()
    await filters.getByRole('checkbox', { name: 'R30 000 and up (1)' }).check()
    await expect(jumps(page)).toHaveAccessibleName('Dining tables, 1 piece')
    await page.goto('/shop/dining-room?type=dining-tables&price=under-7500')
    await expect(page.getByRole('heading', { level: 2, name: 'No pieces found' })).toBeVisible()
    await expect(page.getByRole('link', { name: 'All dining room' })).toBeVisible()
    // Its shelf is filtered out, so the back control hands focus to the listing title.
    await page.getByRole('link', { name: 'All dining room' }).click()
    await expect(page.getByRole('heading', { level: 1, name: 'Dining Room' })).toBeFocused()
    await page.goBack()
    await page.getByRole('complementary', { name: 'Filters' }).getByRole('button', { name: 'Clear all' }).click()
    await expect(page).toHaveURL(/\?type=dining-tables$/)
    await expect(page.getByRole('list', { name: 'Dining tables' }).getByRole('heading', { level: 3 })).toHaveText(['Chela Dining Table', 'Umbra Dining Table'])
  })

  test('a shared type link server-renders the list; unknown types and Shop all ignore it', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 1000 })
    const html = await (await page.goto('/shop/dining-room?type=dining-tables&sort=price-desc'))!.text()
    expect(html).toMatch(/id="shop-type-back"[^>]*>[^]*?All (<!-- -->)?dining room/)
    expect(html).toMatch(/<h2 id="shop-pieces-title"[^>]*>Dining tables<\/h2>/)
    expect(html).not.toContain('aria-label="Sections"')
    await expect(page.getByRole('list', { name: 'Dining tables' }).getByRole('heading', { level: 3 })).toHaveText(['Umbra Dining Table', 'Chela Dining Table'])
    await page.goto('/shop/dining-room?type=sideboards')
    await expect(jumps(page)).toHaveCount(2)
    await page.goto('/shop?type=dining-chairs')
    await expect(page.getByRole('navigation', { name: 'Sections' })).toHaveCount(0)
    await expect(grid(page).getByRole('heading', { level: 3 })).toHaveCount(12)
    await page.goto('/shop/bedroom?type=dining-chairs')
    await expect(page.getByRole('navigation', { name: 'Sections' })).toHaveCount(0)
    await expect(grid(page).getByRole('heading', { level: 3 })).toHaveText(['Vale Bedside Table'])
  })
})
