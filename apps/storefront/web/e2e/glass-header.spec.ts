import { expect, test, type Page } from '@playwright/test'

// The glass header, menu and bag (components/glass-header). Runs against the local Medusa fixture; see the storefront README.
const chair = '/product/11111111-1111-4111-8111-111111111111'

const header = (page: Page) => page.locator('[data-glass-header]')
const progress = (page: Page) => header(page).evaluate((el) => Number((el as HTMLElement).style.getPropertyValue('--p')))
const frames = (page: Page, n = 2) => page.evaluate((count) => new Promise<void>((done) => {
  const tick = () => (--count ? requestAnimationFrame(tick) : done())
  requestAnimationFrame(tick)
}), n)
async function scrollTo(page: Page, y: number) {
  await page.evaluate((top) => { window.scrollTo({ top, behavior: 'instant' }) }, y)
  await frames(page)
}
/** Scrolls and waits out any glide (a jump of more than a third of the morph glides for 320ms). */
async function scrollAndSettle(page: Page, y: number) {
  await scrollTo(page, y)
  const target = y === 0 ? 0 : 1
  await expect.poll(() => progress(page)).toBe(target)
}
const stickAt = (page: Page) => page.evaluate(() => (document.querySelector('[data-glass-header]')!.previousElementSibling as HTMLElement).offsetHeight)
const box = (page: Page, selector: string) => page.evaluate((s) => {
  const r = document.querySelector(s)!.getBoundingClientRect()
  return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height, radius: parseFloat(getComputedStyle(document.querySelector(s)!).borderTopLeftRadius) }
}, selector)

/** Where the previous header put things: 1400px frame, 16/24px gutters (see the approved mockup's check script). */
function topOfPage(width: number) {
  const gutter = width >= 768 ? 24 : 16, inner = Math.min(width, 1400)
  const left = (width - inner) / 2 + gutter, right = width - (width - inner) / 2 - gutter
  return width >= 1024 ? { logo: left, bag: right + 4 } : { menu: left - 12, logo: left + 44, bag: right + 4 }
}
const positions = (page: Page) => page.evaluate(() => {
  const at = (s: string) => { const el = document.querySelector(s); return el?.getClientRects().length ? el.getBoundingClientRect() : null }
  return { menu: at('[data-glass-menu]')?.left, logo: at('[data-storefront-brand-link] img')!.left, bag: at('[data-glass-bag]')!.right }
})

function longBag(lines: number) {
  const items = Array.from({ length: lines }, (_, i) => ({
    id: `cali_line_${i}`, variant_id: `variant_line_${i}`, product_id: `prod_line_${i}`, title: `Fixture piece ${i + 1}`,
    thumbnail: ['/demo/arc-front.jpg', '/demo/arc-angle.jpg', '/hero-sofas.jpg'][i % 3], quantity: 1, max_quantity: 3, unit_price: 1000 + i, total: 1000 + i,
  }))
  const subtotal = items.reduce((sum, item) => sum + item.total, 0)
  return { id: 'cart_long', currency_code: 'zar', items, subtotal, total: subtotal, hold: null }
}

for (const [width, height] of [[390, 844], [768, 1024], [1024, 768], [1440, 900]]) {
  test(`at ${width}px the bar starts full width at the old header's positions and morphs into the pill without a jump`, async ({ page }) => {
    await page.setViewportSize({ width, height })
    await page.goto('/shop')
    await expect(header(page)).toHaveAttribute('data-morph', '')
    expect(await progress(page)).toBe(0)
    const bar = await box(page, '[data-glass-shape]')
    expect(Math.abs(bar.left)).toBeLessThan(0.5)
    expect(Math.abs(width - bar.right)).toBeLessThan(0.5)
    expect(bar.radius).toBe(0)
    const start = await positions(page)
    for (const [key, want] of Object.entries(topOfPage(width))) expect(Math.abs(start[key as keyof typeof start]! - want), key).toBeLessThan(0.6)

    // Walk through the morph: the page below never moves and nothing in the row changes size.
    const probe = () => page.evaluate(() => ({
      main: document.getElementById('main-content')!.getBoundingClientRect().top + scrollY,
      header: document.querySelector('[data-glass-header]')!.getBoundingClientRect().height,
      widths: [...document.querySelectorAll('.glass-row a, .glass-row button')].filter((el) => el.getClientRects().length).map((el) => Math.round(el.getBoundingClientRect().width * 100) / 100),
    }))
    const before = await probe()
    const stick = await stickAt(page)
    let last = 0
    for (let y = 0; y <= stick + 120; y += 8) {
      await scrollTo(page, y)
      const now = await probe()
      expect(now.main).toBeCloseTo(before.main, 1)
      expect(now.header).toBeCloseTo(before.header, 1)
      expect(now.widths).toEqual(before.widths)
      const p = await progress(page)
      expect(p).toBeGreaterThanOrEqual(last)
      last = p
    }
    expect(last).toBe(1)
    const pill = await box(page, '[data-glass-shape]')
    expect(pill.left).toBeGreaterThanOrEqual(16)
    expect(width - pill.right).toBeGreaterThanOrEqual(16)
    expect(pill.top).toBeGreaterThan(0)
    expect(pill.radius).toBeCloseTo(pill.height / 2, 1)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    const targets = await page.evaluate(() => [...document.querySelectorAll('.glass-row a, .glass-row button')].filter((el) => el.getClientRects().length)
      .filter((el) => { const r = el.getBoundingClientRect(); return r.width < 44 || r.height < 44 }).length)
    expect(targets).toBe(0)

    // A jump back to the top glides rather than snapping, then lands on the bar.
    await scrollTo(page, 900)
    await page.evaluate(() => { window.scrollTo({ top: 0, behavior: 'instant' }) })
    await frames(page, 4)
    const mid = await progress(page)
    expect(mid).toBeGreaterThan(0)
    expect(mid).toBeLessThan(1)
    await expect.poll(() => progress(page)).toBe(0)
  })
}

test('the glass tints over the dark banner, refracts in Chromium and the lens follows hover and focus', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/shop/dining-room')
  await expect(header(page)).toHaveAttribute('data-glass', 'refract')
  await expect(page.locator('[data-glass-map]')).toHaveAttribute('href', /^data:image\/png/)
  await scrollTo(page, (await stickAt(page)) + 110)
  await expect(header(page)).toHaveAttribute('data-under', 'dark')
  await scrollTo(page, 700)
  await expect(header(page)).toHaveAttribute('data-under', 'light')

  const nav = page.getByRole('navigation', { name: 'Main navigation' })
  const lens = page.locator('.glass-lens')
  const lensOver = async (name: string) => {
    const [l, a] = await Promise.all([lens.boundingBox(), nav.getByRole('link', { name, exact: true }).boundingBox()])
    return Math.abs(l!.x - a!.x) < 1 && Math.abs(l!.width - a!.width) < 1
  }
  await expect(nav.getByRole('link', { name: 'Dining Room' })).toHaveAttribute('aria-current', 'page')
  await expect.poll(() => lensOver('Dining Room')).toBe(true)
  await nav.getByRole('link', { name: 'Help' }).hover()
  await expect.poll(() => lensOver('Help')).toBe(true)
  await page.mouse.move(700, 600)
  await expect.poll(() => lensOver('Dining Room')).toBe(true)
  await nav.getByRole('link', { name: 'Bedroom' }).focus()
  await expect.poll(() => lensOver('Bedroom')).toBe(true)
})

test('the phone menu grows from the bar or pill, traps focus and every way out returns focus to the menu button', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/shop')
  const trigger = page.getByRole('button', { name: 'Open menu' })
  const menu = page.getByRole('dialog', { name: 'DasKasas' })
  const closed = async () => { await expect(menu).toBeHidden(); await expect(trigger).toBeFocused(); await expect(trigger).toHaveAttribute('aria-expanded', 'false') }

  for (const y of [0, 600]) {
    await scrollAndSettle(page, y)
    const scrolled = await page.evaluate(() => scrollY)
    const shape = await box(page, '[data-glass-shape]')
    // A Playwright click first scrolls the sticky button "into view", which moves the page; a real click does not.
    await trigger.dispatchEvent('click')
    await expect(menu).toBeVisible()
    await expect(trigger).toHaveAttribute('aria-expanded', 'true')
    await expect(menu.getByRole('button', { name: 'Close', exact: true })).toBeFocused()
    const panel = await menu.boundingBox()
    expect(Math.abs(panel!.x - shape.left)).toBeLessThan(1)
    expect(Math.abs(panel!.y - shape.top)).toBeLessThan(1)
    expect(Math.abs(panel!.width - shape.width)).toBeLessThan(1)
    // The close button lands where the menu button was.
    const close = await menu.getByRole('button', { name: 'Close', exact: true }).boundingBox()
    const menuButton = await box(page, '[data-glass-menu]')
    expect(Math.abs(close!.x - menuButton.left)).toBeLessThan(1)
    await expect(menu.getByRole('link', { name: 'Shop all' })).toHaveAttribute('aria-current', 'page')
    expect(await page.evaluate(() => getComputedStyle(document.documentElement).overflow)).toBe('hidden')
    for (let i = 0; i < 12; i += 1) {
      await page.keyboard.press('Tab')
      await expect.poll(() => menu.evaluate((el) => el.contains(document.activeElement))).toBe(true)
    }
    await page.keyboard.press('Escape')
    await closed()
    expect(await page.evaluate(() => scrollY)).toBe(scrolled)
  }

  await trigger.click()
  await page.mouse.click(195, 820) // outside the panel, on the scrim
  await closed()
  await trigger.click()
  await menu.getByRole('button', { name: 'Close', exact: true }).click()
  await closed()
  await trigger.click()
  await menu.getByRole('link', { name: 'Bedroom' }).click()
  await expect(page).toHaveURL(/\/shop\/bedroom$/)
  await expect(menu).toBeHidden()
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).overflow)).not.toBe('hidden')
})

for (const width of [390, 1440]) {
  test(`at ${width}px the bag grows from the bar and from the pill, one panel at a time`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto(chair)
    await page.getByRole('button', { name: 'Add to bag' }).click()
    const bag = page.getByRole('dialog', { name: 'Your bag' })
    await expect(bag).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(bag).toBeHidden()

    const button = page.getByRole('banner').getByRole('button', { name: 'Bag, 1 item' })
    for (const y of [0, 500]) {
      await scrollAndSettle(page, y)
      const shape = await box(page, '[data-glass-shape]')
      const scrolled = await page.evaluate(() => scrollY)
      await button.dispatchEvent('click') // see the menu test: Playwright's click would scroll the page first
      await expect(bag).toBeVisible()
      await expect(bag.getByRole('button', { name: 'Close bag' })).toBeFocused()
      const panel = await bag.boundingBox()
      expect(Math.abs(panel!.x - shape.left)).toBeLessThan(1)
      expect(Math.abs(panel!.y - shape.top)).toBeLessThan(1)
      expect(Math.abs(panel!.width - shape.width)).toBeLessThan(1)
      await expect(bag.getByRole('heading', { name: 'Test chair' })).toBeVisible()
      await expect(bag.getByRole('button', { name: 'Checkout' })).toBeInViewport()
      if (width >= 1024) {
        const [lines, summary] = await Promise.all([bag.locator('.glass-bag-body').boundingBox(), bag.locator('.glass-bag-side').boundingBox()])
        expect(lines!.x + lines!.width).toBeLessThanOrEqual(summary!.x + 1)
        expect(lines!.width / (lines!.width + summary!.width)).toBeCloseTo(0.6, 1)
      }
      await page.mouse.click(width / 2, 880) // outside
      await expect(bag).toBeHidden()
      await expect(button).toBeFocused()
      expect(await page.evaluate(() => scrollY)).toBe(scrolled)
    }

    if (width < 1024) {
      await page.getByRole('button', { name: 'Open menu' }).click()
      const menu = page.getByRole('dialog', { name: 'DasKasas' })
      await menu.getByRole('button', { name: 'Bag, 1 item' }).click()
      await expect(menu).toBeHidden()
      await expect(bag).toBeVisible()
      await expect(page.locator('dialog[open]')).toHaveCount(1)
      await page.keyboard.press('Escape')
      await expect(bag).toBeHidden()
    }
  })
}

for (const width of [390, 1440]) {
  test(`at ${width}px a long bag scrolls its lines inside the panel with Total and Checkout always in view`, async ({ page }) => {
    await page.route('**/api/bag', (route) => route.fulfill({ json: longBag(17) }))
    await page.setViewportSize({ width, height: 844 })
    await page.goto('/shop')
    await page.getByRole('banner').getByRole('button', { name: 'Bag, 17 items' }).click()
    const bag = page.getByRole('dialog', { name: 'Your bag' })
    await expect(bag).toBeVisible()
    await expect(bag).toHaveAccessibleDescription('17 items')
    await expect(bag.getByRole('listitem')).toHaveCount(17)
    const panel = await bag.boundingBox()
    expect(panel!.y + panel!.height).toBeLessThanOrEqual(844)
    await expect(bag.getByRole('button', { name: 'Checkout' })).toBeInViewport({ ratio: 1 })
    await expect(bag.getByTestId('bag-total')).toBeInViewport({ ratio: 1 })
    await expect(bag.locator('.glass-bag-body img').first()).toHaveAttribute('loading', 'lazy')

    const body = bag.locator('.glass-bag-body')
    expect(await body.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true)
    await expect(body).toHaveCSS('--fb', '36px')
    await body.hover()
    await page.mouse.wheel(0, 400)
    await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(100)
    expect(await page.evaluate(() => scrollY)).toBe(0)
    await expect(body).toHaveCSS('--ft', '36px')
    await expect(bag.getByRole('button', { name: 'Checkout' })).toBeInViewport({ ratio: 1 })
  })
}

test('the bag shows the stock cap and the empty state in the glass panel', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(chair)
  await page.getByRole('button', { name: 'Add to bag' }).click()
  const bag = page.getByRole('dialog', { name: 'Your bag' })
  // One in stock: the stepper cannot go higher.
  await expect(bag.getByRole('button', { name: 'Increase Quantity of Test chair' })).toBeDisabled()
  await expect(page.getByTestId('bag-count')).toHaveText('1')
  await bag.getByRole('button', { name: 'Remove Test chair' }).click()
  await expect(bag.getByText('Your bag is empty.')).toBeVisible()
  await expect(bag).toHaveAccessibleDescription('0 items')
  await expect(bag.getByRole('button', { name: 'Checkout' })).toHaveCount(0)
  await expect(page.getByTestId('bag-count')).toHaveCount(0)
})

test('with reduced motion the bar switches to the pill at a threshold and panels close at once', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/shop')
  const stick = await stickAt(page)
  for (const [y, want] of [[stick + 20, 0], [stick + 49, 0], [stick + 51, 1], [stick + 80, 1], [0, 0]] as const) {
    await scrollTo(page, y)
    expect(await progress(page), `at ${y}`).toBe(want)
  }
  await page.getByRole('button', { name: 'Open menu' }).click()
  const menu = page.getByRole('dialog', { name: 'DasKasas' })
  expect(await menu.evaluate((el) => el.getAnimations().length)).toBe(0)
  await page.keyboard.press('Escape')
  await expect(menu).toBeHidden({ timeout: 150 }) // no 260ms shrink
  await expect(page.locator('dialog[data-closing]')).toHaveCount(0)
})
