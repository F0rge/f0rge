import { expect, test, type CDPSession, type Locator } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('storefront-analytics-consent-v1', 'rejected'))
})

test('the questions index opens Delivery, supports keyboard navigation and keeps its contact and policy links', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/')
  const questions = page.getByRole('region', { name: 'Questions', exact: true })
  const tabs = questions.getByRole('tablist').getByRole('tab')
  const answer = questions.getByRole('tabpanel')
  await expect(tabs).toHaveCount(6)
  const delivery = questions.getByRole('tab', { name: 'Delivery' })
  await expect(delivery).toHaveAttribute('aria-selected', 'true')
  await expect(answer.getByRole('heading')).toHaveText('Do you deliver?')
  await expect(answer).toContainText('selected areas in Johannesburg and Pretoria')
  await expect(answer.getByRole('link', { name: 'Delivery and collection details' })).toHaveAttribute('href', '/help#delivery')
  await delivery.focus()
  await page.keyboard.press('End')
  await expect(tabs.last()).toBeFocused()
  await expect(answer.getByRole('link', { name: 'Cindy@daskasas.co.za' })).toHaveAttribute('href', 'mailto:Cindy@daskasas.co.za')
  await page.keyboard.press('ArrowRight')
  await expect(tabs.first()).toBeFocused()
  await expect(answer.getByRole('heading')).toHaveText('Do you deliver?')
  await questions.getByRole('button', { name: 'Previous question' }).click()
  await expect(answer.getByRole('heading')).toHaveText('How do I contact you?')
  await questions.getByRole('button', { name: 'Next question' }).click()
  await expect(tabs.first()).toHaveAttribute('aria-selected', 'true')
  await questions.getByRole('tab', { name: 'Returns', exact: true }).click()
  await expect(answer).toContainText('7 days')
  await expect(answer).toContainText('30 days')
  await expect(answer.getByRole('link', { name: 'Read the return policy' })).toHaveAttribute('href', '/policies/returns')
  await page.keyboard.press('ArrowRight')
  await expect(answer.getByRole('heading')).toHaveText('What if a piece is faulty, wrong or damaged?')
  await expect(answer.getByRole('link', { name: 'Read the return policy' })).toHaveAttribute('href', '/policies/returns')
  expect(await questions.evaluate(el => el.getAnimations({ subtree: true }).length)).toBe(0)
})

for (const width of [390, 1280]) {
  test(`the Oversized DK is confined to its stage and leaves contact details clear at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto('/#visit')
    const showroom = page.getByRole('region', { name: 'Visit the showroom' })
    const logo = showroom.locator('[data-reed-wake]')
    const bounds = await logo.evaluate(el => {
      const stage = el.parentElement!
      const art = el.getBoundingClientRect()
      const box = stage.getBoundingClientRect()
      const copy = el.closest('section')!.querySelectorAll('h3, address, table, a')
      return {
        ratio: art.width / box.width,
        crop: getComputedStyle(stage).overflowX,
        overlapsCopy: Array.from(copy).some(item => {
          const text = item.getBoundingClientRect()
          return text.left < box.right && text.right > box.left && text.top < box.bottom && text.bottom > box.top
        }),
      }
    })
    expect(bounds.ratio).toBeCloseTo(1.29, 2)
    expect(bounds.crop).toMatch(/^(hidden|clip)$/)
    expect(bounds.overlapsCopy).toBe(false)
    await expect(showroom.getByRole('link')).toHaveCount(4)
  })
}

type Offset = { x: number; y: number }

// Run native touch input so browser scrolling, pointer cancellation and link activation all participate.
async function drag(session: CDPSession, target: Locator, delta: Offset, padding = false) {
  await target.evaluate(el => el.scrollIntoView({ block: 'center', behavior: 'instant' }))
  const { x, y } = await target.evaluate((el, nearBottom) => {
    // An inline policy link can wrap. Touch a painted fragment of the link.
    const box = Array.from(el.getClientRects()).at(-1)
    if (!box) throw new Error('The touch target is not visible')
    return { x: box.x + box.width / 2, y: nearBottom ? box.bottom - 8 : box.y + box.height / 2 }
  }, padding)
  await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] })
  for (let step = 1; step <= 8; step++) {
    await session.send('Input.dispatchTouchEvent', {
      type: 'touchMove',
      touchPoints: [{ x: x + delta.x * step / 8, y: y + delta.y * step / 8 }],
    })
  }
  await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
}

test.describe('mobile question gestures', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })

  test('swiping the answer heading or card padding advances one question per swipe and links still open on tap', async ({ page, context }) => {
    await page.goto('/')
    const questions = page.getByRole('region', { name: 'Questions', exact: true })
    const answer = questions.getByRole('tabpanel')
    const heading = answer.getByRole('heading')
    const touch = await context.newCDPSession(page)
    await expect(heading).toHaveText('Do you deliver?')
    await drag(touch, heading, { x: -110, y: 3 })
    await expect(heading).toHaveText('Where can I collect my order?')
    await drag(touch, answer, { x: 110, y: -3 }, true)
    await expect(heading).toHaveText('Do you deliver?')
    await page.setViewportSize({ width: 320, height: 640 })
    const returns = questions.getByRole('tab', { name: 'Returns', exact: true })
    await returns.tap()
    const policy = answer.getByRole('link', { name: 'Read the return policy' })
    await drag(touch, policy, { x: 90, y: 0 })
    await expect(heading).toHaveText('Do I need an account to order?')
    await expect(heading).toBeInViewport()
    const header = page.getByRole('banner')
    await expect.poll(async () => {
      const [title, banner] = await Promise.all([heading.boundingBox(), header.boundingBox()])
      return !!title && !!banner && title.y >= banner.y + banner.height
    }).toBe(true)
    await expect(page).toHaveURL(/\/$/)
    await returns.tap()
    await policy.tap()
    await expect(page).toHaveURL(/\/policies\/returns\/?$/)
  })

  test('answer swipes apply at the compact breakpoint and stop above it', async ({ page, context }) => {
    await page.setViewportSize({ width: 760, height: 900 })
    await page.goto('/')
    const heading = page.getByRole('tabpanel').getByRole('heading')
    const touch = await context.newCDPSession(page)
    await drag(touch, heading, { x: -110, y: 0 })
    await expect(heading).toHaveText('Where can I collect my order?')
    await page.setViewportSize({ width: 761, height: 900 })
    await drag(touch, heading, { x: -110, y: 0 })
    await expect(heading).toHaveText('Where can I collect my order?')
  })

  test('short and vertical drags keep the question selected and the tab rail scrolls independently', async ({ page, context }) => {
    await page.goto('/')
    const questions = page.getByRole('region', { name: 'Questions', exact: true })
    const rail = questions.getByRole('tablist')
    const delivery = rail.getByRole('tab', { name: 'Delivery' })
    const heading = questions.getByRole('tabpanel').getByRole('heading')
    const touch = await context.newCDPSession(page)
    await drag(touch, heading, { x: -9, y: 2 })
    await expect(delivery).toHaveAttribute('aria-selected', 'true')
    await drag(touch, rail, { x: -120, y: 0 })
    await expect.poll(() => rail.evaluate(el => el.scrollLeft)).toBeGreaterThan(45)
    await expect(delivery).toHaveAttribute('aria-selected', 'true')
    const returns = rail.getByRole('tab', { name: 'Returns', exact: true })
    await returns.tap()
    await heading.evaluate(el => el.scrollIntoView({ block: 'center', behavior: 'instant' }))
    const scrollBefore = await page.evaluate(() => window.scrollY)
    await drag(touch, heading, { x: 4, y: -100 })
    await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(scrollBefore + 20)
    await expect(returns).toHaveAttribute('aria-selected', 'true')
  })
})
