import { expect, test, type Page } from '@playwright/test'

// The glass header, menu and bag (components/glass-header). Runs against the local Medusa fixture; see the storefront README.
const chair = '/product/11111111-1111-4111-8111-111111111111' // one in stock
const tilda = '/product/22222222-2222-4222-8222-222222222222' // two in stock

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
/** A real click at the control's centre: hit-testing through the header (pointer-events: none, children re-enabled), no scroll-into-view. */
async function clickCentre(page: Page, selector: string) {
  const r = await box(page, selector)
  await page.mouse.click(r.left + r.width / 2, r.top + r.height / 2)
}
const menuDialog = (page: Page) => page.getByRole('dialog', { name: 'Menu', exact: true })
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
    await expect.poll(() => header(page).evaluate((el) => (el as HTMLElement).style.getPropertyValue('--pill-w'))).toMatch(/px$/)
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
    // In the pill the controls sit at its insets: 6px (phone/tablet) or 14px plus the logo's own padding (desktop), bag 14px in.
    const end = await positions(page)
    if (width >= 1024) expect(end.logo - pill.left).toBeCloseTo(14 + (width >= 1280 ? 6 : 2), 0)
    else expect(end.menu! - pill.left).toBeCloseTo(6, 0)
    expect(pill.right - end.bag).toBeCloseTo(14, 0)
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
  // Located by attribute: while the modal is open Base UI hides the rest of the page from the accessibility tree.
  const trigger = page.locator('[data-glass-menu]')
  await expect(trigger).toHaveAccessibleName('Open menu')
  const menu = menuDialog(page)
  const closed = async () => { await expect(menu).toBeHidden(); await expect(trigger).toBeFocused(); await expect(trigger).toHaveAttribute('aria-expanded', 'false') }

  for (const y of [0, 600]) {
    await scrollAndSettle(page, y)
    const scrolled = await page.evaluate(() => scrollY)
    const shape = await box(page, '[data-glass-shape]')
    await clickCentre(page, '[data-glass-menu]')
    await expect(menu).toBeVisible()
    await expect(trigger).toHaveAttribute('aria-expanded', 'true')
    await expect(menu.getByRole('button', { name: 'Close menu' })).toBeFocused()
    const panel = await menu.boundingBox()
    expect(Math.abs(panel!.x - shape.left)).toBeLessThan(1)
    expect(Math.abs(panel!.y - shape.top)).toBeLessThan(1)
    expect(Math.abs(panel!.width - shape.width)).toBeLessThan(1)
    // The close button lands where the menu button was.
    const close = await menu.getByRole('button', { name: 'Close menu' }).boundingBox()
    const menuButton = await box(page, '[data-glass-menu]')
    expect(Math.abs(close!.x - menuButton.left)).toBeLessThan(1)
    await expect(menu.getByRole('link', { name: 'Shop all' })).toHaveAttribute('aria-current', 'page')
    // The page behind is locked: the wheel over the scrim does not scroll it.
    await page.mouse.move(195, 830)
    await page.mouse.wheel(0, 400)
    await frames(page, 3)
    expect(await page.evaluate(() => scrollY)).toBe(scrolled)
    for (let i = 0; i < 12; i += 1) {
      await page.keyboard.press('Tab')
      await expect.poll(() => menu.evaluate((el) => el.contains(document.activeElement))).toBe(true)
    }
    await page.keyboard.press('Escape')
    await closed() // native return: the mouse click focused the menu button, and Base UI returns focus to it
    expect(await page.evaluate(() => scrollY)).toBe(scrolled)
  }

  await clickCentre(page, '[data-glass-menu]')
  await page.mouse.click(195, 820) // outside the panel, on the scrim
  await closed()
  await clickCentre(page, '[data-glass-menu]')
  await menu.getByRole('button', { name: 'Close menu' }).click()
  await closed()
  await clickCentre(page, '[data-glass-menu]')
  await menu.getByRole('link', { name: 'Bedroom' }).click()
  await expect(page).toHaveURL(/\/shop\/bedroom$/)
  await expect(menu).toBeHidden()
  await page.mouse.wheel(0, 300)
  await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(0) // unlocked
})

for (const width of [390, 1440]) {
  test(`at ${width}px the bag grows from the bar and from the pill, one panel at a time`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto(tilda)
    const add = page.getByRole('button', { name: 'Add to bag' })
    await add.click()
    const bag = page.getByRole('dialog', { name: 'Your bag' })
    await expect(bag).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(bag).toBeHidden()
    // Add to bag disables itself while the request runs, so it had lost focus when the bag opened: the header's bag button takes it.
    await expect(page.locator('[data-glass-bag]')).toBeFocused()
    await expect(add).toBeEnabled()

    const button = page.locator('[data-glass-bag]')
    await expect(button).toHaveAccessibleName('Bag, 1 item')
    for (const y of [0, 500]) {
      await scrollAndSettle(page, y)
      const shape = await box(page, '[data-glass-shape]')
      const scrolled = await page.evaluate(() => scrollY)
      await clickCentre(page, '[data-glass-bag]')
      await expect(bag).toBeVisible()
      await expect(bag.getByRole('button', { name: 'Close bag' })).toBeFocused()
      const panel = await bag.boundingBox()
      expect(Math.abs(panel!.x - shape.left)).toBeLessThan(1)
      expect(Math.abs(panel!.y - shape.top)).toBeLessThan(1)
      expect(Math.abs(panel!.width - shape.width)).toBeLessThan(1)
      await expect(bag.getByRole('heading', { name: 'Tilda Sofa' })).toBeVisible()
      await expect(bag.getByRole('button', { name: 'Checkout' })).toBeInViewport()
      if (width >= 1024) {
        const [lines, summary] = await Promise.all([bag.locator('.glass-bag-body').boundingBox(), bag.locator('.glass-bag-side').boundingBox()])
        expect(lines!.x + lines!.width).toBeLessThanOrEqual(summary!.x + 1)
        expect(lines!.width / (lines!.width + summary!.width)).toBeCloseTo(0.6, 1)
      }
      await page.mouse.click(width / 2, 880) // outside
      await expect(bag).toBeHidden()
      await expect(button).toBeFocused() // native: the mouse click focused it
      expect(await page.evaluate(() => scrollY)).toBe(scrolled)
    }

    if (width < 1024) {
      await clickCentre(page, '[data-glass-menu]')
      const menu = menuDialog(page)
      await menu.getByRole('button', { name: 'Bag, 1 item' }).click()
      await expect(menu).toBeHidden()
      await expect(bag).toBeVisible()
      await expect(page.locator('.glass-panel')).toHaveCount(1)
      await page.keyboard.press('Escape')
      await expect(bag).toBeHidden()
      // The menu's bag button that opened it is gone, so focus falls back to the header's bag button.
      await expect(button).toBeFocused()
    }
  })
}

for (const width of [390, 1440]) {
  test(`at ${width}px a long bag scrolls its lines inside the panel with Total and Checkout always in view`, async ({ page }) => {
    await page.route('**/api/bag', (route) => route.fulfill({ json: longBag(17) }))
    await page.setViewportSize({ width, height: 844 })
    await page.goto('/shop')
    await expect(page.getByRole('banner').getByRole('button', { name: 'Bag, 17 items' })).toBeVisible()
    await clickCentre(page, '[data-glass-bag]')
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
  await expect(bag.getByRole('heading', { name: 'Test chair' })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(bag).toBeHidden()
  // Add to bag is now disabled (nothing left to add), so focus falls back to the header's bag button.
  await expect(page.locator('[data-glass-bag]')).toBeFocused()
  await expect(page.getByTestId('bag-count')).toHaveText('1')
  await clickCentre(page, '[data-glass-bag]')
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
  await clickCentre(page, '[data-glass-menu]')
  const menu = menuDialog(page)
  await expect(menu).toBeVisible()
  expect(await menu.evaluate((el) => el.getAnimations().length)).toBe(0)
  await page.keyboard.press('Escape')
  await expect(page.locator('.glass-panel')).toHaveCount(0, { timeout: 150 }) // no 260ms shrink
})

for (const width of [390, 1440]) {
  test(`at ${width}px loading the page shifts no layout`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto('/shop/dining-room')
    await expect.poll(() => header(page).evaluate((el) => (el as HTMLElement).style.getPropertyValue('--pill-w'))).toMatch(/px$/)
    const shifts = await page.evaluate(() => new Promise<{ value: number; sources: string[] }[]>((done) => {
      const entries: { value: number; sources: string[] }[] = []
      new PerformanceObserver((list) => {
        for (const entry of list.getEntries() as (PerformanceEntry & { value: number; sources?: { node?: Node }[] })[]) {
          entries.push({ value: entry.value, sources: (entry.sources ?? []).map((source) => (source.node as Element | undefined)?.className?.toString() ?? '?') })
        }
      }).observe({ type: 'layout-shift', buffered: true })
      setTimeout(() => done(entries), 500)
    }))
    expect(shifts).toEqual([])
  })
}

test('in forced colours the glass drops its filters and keeps a visible edge', async ({ page }) => {
  await page.emulateMedia({ forcedColors: 'active' })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(chair)
  const shape = page.locator('[data-glass-shape]')
  await expect(header(page)).toHaveAttribute('data-glass', 'refract') // Chromium (and Edge) would refract
  await expect(shape).toHaveCSS('backdrop-filter', 'none')
  await expect(shape).toHaveCSS('border-top-style', 'solid')
  await expect(shape).toHaveCSS('border-top-width', '1px')
  await page.getByRole('button', { name: 'Add to bag' }).click()
  const bag = page.getByRole('dialog', { name: 'Your bag' })
  await expect(bag).toBeVisible()
  await expect(bag).toHaveCSS('backdrop-filter', 'none')
  await expect(bag).toHaveCSS('border-bottom-width', '1px')
  await page.keyboard.press('Escape')
  await expect(bag).toBeHidden()
  await clickCentre(page, '[data-glass-menu]')
  await expect(menuDialog(page)).toHaveCSS('border-bottom-style', 'solid')
  await expect(menuDialog(page)).toHaveCSS('backdrop-filter', 'none')
})

test('the tint follows client navigation and content changes without a scroll', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/shop/dining-room')
  const y = (await stickAt(page)) + 110
  await scrollTo(page, y)
  await expect(header(page)).toHaveAttribute('data-under', 'dark')
  // A navigation that keeps the scroll position (as the listing's filters do): no scroll event fires.
  await page.evaluate(() => (window as unknown as { next: { router: { push(href: string, options: { scroll: boolean }): void } } }).next.router.push('/help', { scroll: false }))
  await expect(page).toHaveURL(/\/help$/)
  await expect(header(page)).toHaveAttribute('data-under', 'light')
  expect(await page.evaluate(() => scrollY)).toBe(y)
})

/**
 * Production renders Sign in / Sign up after hydration, once Clerk loads; the local fixture has no Clerk. This adds the
 * same two kit ghost buttons (class `header-auth`, as HeaderAuth renders them) to the header's auth slot after load.
 */
async function lateAuth(page: Page, labels = ['Sign in', 'Sign up']) {
  await page.evaluate((labels) => new Promise<void>((done) => setTimeout(() => {
    const kit = document.querySelector('[data-glass-menu]')!.className.split(' ')
      .filter((name) => !name.startsWith('glass-') && name !== 'size-9').concat('h-8', 'gap-1.5', 'px-2.5', 'header-auth').join(' ')
    for (const label of labels) {
      const button = Object.assign(document.createElement('button'), { type: 'button', className: kit, textContent: label })
      button.dataset.slot = 'button'
      document.querySelector('.glass-auth')!.append(button)
    }
    done()
  }, 300)), labels)
  await frames(page, 3)
}
/** Every visible control in the header row: no two overlap, and each lies inside the glass shape. */
const layoutProblems = (page: Page) => page.evaluate(() => {
  const shape = document.querySelector('[data-glass-shape]')!.getBoundingClientRect()
  const controls = [...document.querySelectorAll<HTMLElement>('.glass-row a, .glass-row button')].filter((el) => el.getClientRects().length && getComputedStyle(el).visibility !== 'hidden')
    .map((el) => ({ name: el.getAttribute('aria-label') || el.textContent!.trim(), box: el.getBoundingClientRect() }))
    .sort((a, b) => a.box.left - b.box.left)
  const problems: string[] = []
  controls.forEach(({ name, box }, i) => {
    if (box.left < shape.left - 0.5 || box.right > shape.right + 0.5) problems.push(`${name} outside the glass (${box.left.toFixed(1)}–${box.right.toFixed(1)} vs ${shape.left.toFixed(1)}–${shape.right.toFixed(1)})`)
    const next = controls[i + 1]
    if (next && next.box.left < box.right - 0.5) problems.push(`${name} (${box.left.toFixed(1)}–${box.right.toFixed(1)}) overlaps ${next.name} (${next.box.left.toFixed(1)}–${next.box.right.toFixed(1)})`)
  })
  return problems
})

for (const width of [1024, 1280, 1440, 1792]) {
  test(`at ${width}px sign-in buttons that render after load still fit the bar and the pill`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto('/shop/dining-room')
    await expect.poll(() => header(page).evaluate((el) => (el as HTMLElement).style.getPropertyValue('--pill-w'))).toMatch(/px$/)
    await lateAuth(page)
    expect(await layoutProblems(page)).toEqual([])
    await scrollAndSettle(page, (await stickAt(page)) + 150)
    expect(await layoutProblems(page)).toEqual([])
    // Either both sign-in buttons show, or (when even the widest pill cannot hold them) the header drops them for the Account link.
    const shown = await page.locator('.glass-auth .header-auth').evaluateAll((els) => els.filter((el) => el.getClientRects().length).length)
    expect([0, 2]).toContain(shown)
    await expect(page.getByRole('banner').getByRole('link', { name: 'Account', exact: true })).toBeVisible()
  })
}

test('sign-in buttons too wide for even the widest pill give way to the Account link, in the bar and the pill', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 900 })
  await page.goto('/shop/dining-room')
  await expect.poll(() => header(page).evaluate((el) => (el as HTMLElement).style.getPropertyValue('--pill-w'))).toMatch(/px$/)
  // Longer labels than HeaderAuth's stand in for anything that widens the group (a larger font, a translation).
  await lateAuth(page, ['Sign in to DasKasas', 'Create an account'])
  await expect(header(page)).toHaveAttribute('data-compact', '')
  await expect(page.locator('.glass-auth .header-auth').first()).toBeHidden()
  await expect(page.getByRole('banner').getByRole('link', { name: 'Account', exact: true })).toBeVisible()
  expect(await layoutProblems(page)).toEqual([])
  await scrollAndSettle(page, (await stickAt(page)) + 150)
  expect(await layoutProblems(page)).toEqual([])
  // A wider window has room again: the buttons come back.
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(header(page)).not.toHaveAttribute('data-compact', '')
  await expect(page.locator('.glass-auth .header-auth').first()).toBeVisible()
  expect(await layoutProblems(page)).toEqual([])
})
