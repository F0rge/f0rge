import { expect, test, type Page } from '@playwright/test'

const menu = [
  ['Sofas & Armchairs', '/shop/sofas-armchairs'],
  ['Dining Room', '/shop/dining-room'],
  ['Bedroom', '/shop/bedroom'],
  ['Coffee & Console Tables', '/shop/coffee-console-tables'],
  ['Shop all', '/shop'],
  ['Help', '/help'],
] as const

const noHorizontalScroll = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)

async function expectLogoOnlyHomeLink(page: Page) {
  const homeLink = page.getByRole('banner').getByRole('link', { name: 'DasKasas home' })
  const logo = homeLink.locator('img')
  await expect(homeLink).toHaveText('')
  await expect(logo).toBeVisible()
  await expect.poll(() => logo.evaluate((image) => image instanceof HTMLImageElement && image.naturalWidth)).toBeGreaterThan(0)
  return homeLink
}

test('DasKasas serves the browser-tab icon as a PNG', async ({ page }) => {
  await page.goto('/shop')
  const icon = page.locator('head link[rel="icon"]')
  await expect(icon).toHaveCount(1)
  await expect(icon).toHaveAttribute('type', 'image/png')
  await expect(icon).toHaveAttribute('sizes', '64x64')

  const url = await icon.evaluate((link) => link instanceof HTMLLinkElement ? link.href : '')
  const response = await page.request.get(url)
  await expect(response).toBeOK()
  expect(response.headers()['content-type']).toMatch(/^image\/png(?:;|$)/)
})

test('DasKasas desktop navigation shows the four categories, Shop all and Help', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto('/shop')
  const header = page.getByRole('banner')
  const nav = page.getByRole('navigation', { name: 'Main navigation' })
  await expect(nav.getByRole('link')).toHaveText(menu.map(([label]) => label))
  for (const [label, href] of menu) await expect(nav.getByRole('link', { name: label, exact: true })).toHaveAttribute('href', href)
  await expect(header.getByRole('button', { name: 'Bag, 0 items' })).toBeVisible()
  await expect(header.getByRole('link', { name: 'Account', exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Open menu' })).toBeHidden()
  const homeLink = await expectLogoOnlyHomeLink(page)
  await homeLink.click()
  await expect(page).toHaveURL(/\/$/)
  await expect(page).toHaveTitle(/DasKasas/)
})

for (const width of [390, 320]) {
  test(`mobile navigation supports keyboard, dismissal and route selection at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 })
    await page.goto('/shop')
    await expectLogoOnlyHomeLink(page)
    await page.keyboard.press('Tab')
    await expect(page.getByRole('link', { name: 'Skip to content' })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.locator('#main-content')).toBeInViewport()

    const trigger = page.getByRole('button', { name: 'Open menu' })
    await trigger.focus()
    await page.keyboard.press('Enter')
    // The phone menu is a glass panel named "Menu" (was the drawer titled by the logo, "DasKasas").
    const dialog = page.getByRole('dialog', { name: 'Menu', exact: true })
    await expect(dialog).toBeVisible()
    const logo = dialog.locator('img')
    await expect(logo).toBeVisible()
    await expect(logo).toHaveAttribute('src', '/brand/dk-champagne.png')
    await expect.poll(() => dialog.evaluate((element) => element.contains(document.activeElement))).toBe(true)
    const mobileNav = dialog.getByRole('navigation', { name: 'Mobile navigation' })
    await expect(mobileNav.getByRole('link')).toHaveText([...menu.map(([label]) => label), 'Account'])
    for (let index = 0; index < 10; index += 1) {
      await page.keyboard.press('Tab')
      await expect.poll(() => dialog.evaluate((element) => element.contains(document.activeElement))).toBe(true)
    }
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    await expect(trigger).toBeFocused()

    await page.goto('/')
    await trigger.click()
    await mobileNav.getByRole('link', { name: 'Shop all' }).click()
    await expect(page).toHaveURL(/\/shop$/)
    await expect(dialog).toBeHidden()
    expect(await noHorizontalScroll(page)).toBe(true)
    await expect(page.getByRole('banner').getByRole('button', { name: 'Bag, 0 items' })).toBeVisible()

    await trigger.click()
    await dialog.getByRole('button', { name: 'Close menu' }).click()
    await expect(dialog).toBeHidden()
    await expect(trigger).toBeFocused()
  })
}

for (const { path, width } of [
  { path: '/missing-storefront-page', width: 1440 },
  { path: '/shop/nonexistent-category', width: 390 },
]) {
  test(`the 404 at ${path} hides page branding until recovery`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    const response = await page.goto(path)
    expect(response?.status()).toBe(404)
    const main = page.getByRole('main')
    await expect(main.getByRole('heading', { name: 'We can’t find this piece.' })).toBeVisible()
    await expect(main.getByText('DasKasas', { exact: true })).toHaveCount(0)
    await expect(page.getByRole('link', { name: 'DasKasas home', exact: true })).toHaveCount(0)
    await expect(page.getByRole('banner').getByRole('button', { name: 'Bag, 0 items' })).toBeVisible()

    if (width === 390) {
      await page.getByRole('button', { name: 'Open menu' }).click()
      const drawer = page.getByRole('dialog', { name: 'Menu', exact: true })
      await expect(drawer.locator('img')).toHaveAttribute('src', '/brand/dk-champagne.png')
      await expect(drawer.getByRole('navigation', { name: 'Mobile navigation' })).toBeVisible()
      await drawer.getByRole('button', { name: 'Close menu' }).click()
    } else {
      await expect(page.getByRole('navigation', { name: 'Main navigation' })).toBeVisible()
    }

    await main.getByRole('link', { name: /^Explore all pieces/ }).click()
    await expect(page).toHaveURL(/\/shop$/)
    await expectLogoOnlyHomeLink(page)
    const footerBrand = page.getByRole('contentinfo').getByRole('link', { name: 'DasKasas home' })
    await expect(footerBrand.locator('img')).toHaveCount(2)
    const footerWordmark = footerBrand.locator('img[src="/brand/daskasas-geometric.png"]')
    await footerWordmark.scrollIntoViewIfNeeded()
    await expect.poll(() => footerWordmark.evaluate((image) => image instanceof HTMLImageElement && image.naturalWidth)).toBeGreaterThan(0)
  })
}

for (const width of [1440, 390]) {
  test(`the delivery link leaves its heading below the sticky header at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto('/shop')
    await page.getByRole('link', { name: 'Delivery to selected areas in Johannesburg and Pretoria' }).click()
    await expect(page).toHaveURL(/\/help#delivery$/)
    const delivery = page.getByRole('region', { name: 'Delivery and collection' })
    const heading = delivery.getByRole('heading', { name: 'Delivery and collection', exact: true })
    await expect(heading).toBeInViewport()
    const header = page.getByRole('banner')
    await expect.poll(async () => {
      const [top, bottom] = await Promise.all([heading.evaluate((element) => element.getBoundingClientRect().top), header.evaluate((element) => element.getBoundingClientRect().bottom)])
      return top >= bottom
    }).toBe(true)
    const headerTop = await header.evaluate((element) => element.getBoundingClientRect().top)
    expect(headerTop).toBeGreaterThanOrEqual(0)
    expect(headerTop).toBeLessThanOrEqual(1)
  })
}

test('the showroom logo settles after hovering and honours reduced motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.goto('/#visit')
  const showroom = page.getByRole('region', { name: 'Visit the showroom' })
  const mark = showroom.locator('[data-reed-wake]')
  const light = mark.locator('canvas')
  const hoverMark = () => mark.hover({ force: true })

  await mark.scrollIntoViewIfNeeded()
  await expect(light).toBeHidden()
  await hoverMark()
  await expect.poll(() => light.evaluate((node) => Number(getComputedStyle(node).opacity))).toBeGreaterThan(0)
  await expect(light).toBeHidden()

  await showroom.getByRole('heading', { name: 'Find us' }).hover()
  await hoverMark()
  await expect(light).toBeVisible()
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await expect(light).toBeHidden()
  await expect(mark).toHaveAttribute('data-active', 'false')
  await showroom.getByRole('heading', { name: 'Find us' }).hover()
  await hoverMark()
  await expect(mark).toHaveAttribute('data-active', 'false')
})

test('the footer links to showroom details and the published privacy policy names the Information Officer', async ({ page }) => {
  for (const route of ['/', '/shop', '/bag', '/policies/privacy']) {
    await page.goto(route)
    const footer = page.getByRole('contentinfo')
    await expect(footer).toContainText('delivery to selected areas in Johannesburg and Pretoria')
    await expect(footer.getByRole('link', { name: 'Contact and showroom details' })).toHaveAttribute('href', '/help#contact')
    await expect(footer.getByRole('link', { name: 'Cindy@daskasas.co.za' })).toHaveAttribute('href', 'mailto:Cindy@daskasas.co.za')
  }
  const policy = page.locator('article')
  const emails = await policy.evaluate((element) => [...new Set((element as HTMLElement).innerText.match(/[\w.+-]+@[\w-]+(?:\.[\w-]+)+/g) ?? [])])
  expect(emails).toEqual(['Cindy@daskasas.co.za', 'enquiries@inforegulator.org.za', 'POPIAComplaints@inforegulator.org.za'])
  for (const email of emails) {
    await expect(policy.getByRole('link', { name: email, exact: true }).first()).toHaveAttribute('href', `mailto:${email}`)
  }
  await expect(policy).toContainText('Our Information Officer is Cindy Gomes.')
  await expect(policy).not.toContainText(/\[PLACEHOLDER:|Draft for owner/)
  await page.getByRole('contentinfo').getByRole('link', { name: 'Contact and showroom details' }).click()
  await expect(page).toHaveURL(/\/help#contact$/)
  const contact = page.getByRole('region', { name: 'Contact us' })
  await expect(contact).toContainText('Shop GL15, Bedford Square, Smith Road, Bedfordview, Johannesburg, 2007')
  for (const fact of ['09:00–18:00', '09:00–17:00', '09:00–15:00', '+27 63 025 4010', '010 745 1980']) {
    await expect(contact).toContainText(fact)
  }
})

test('public contact links retain Cloudflare opt-out comments in the HTML response', async ({ request }) => {
  const showroom = 'Cindy@daskasas.co.za'
  const regulator = ['enquiries@inforegulator.org.za', 'POPIAComplaints@inforegulator.org.za']
  const addressesByRoute = {
    '/': [showroom, showroom],
    '/account': [showroom],
    '/help': [showroom, showroom],
    '/policies/paia': [showroom, ...regulator],
    '/policies/privacy': [showroom, ...regulator],
  }
  for (const [route, addresses] of Object.entries(addressesByRoute)) {
    const response = await request.get(route)
    await expect(response).toBeOK()
    const html = await response.text()
    const markedAddresses = [...html.matchAll(/<!--email_off--><a [^>]*href="mailto:([^"]+)"[^>]*>\1<\/a><!--\/email_off-->/g)]
      .map((match) => match[1])
    for (const address of new Set(addresses)) {
      expect(markedAddresses.filter((marked) => marked === address).length, route)
        .toBeGreaterThanOrEqual(addresses.filter((expected) => expected === address).length)
    }
    expect(markedAddresses, route).toHaveLength([...html.matchAll(/<a [^>]*href="mailto:/g)].length)
    expect(html, route).not.toMatch(/href="[^"\n]*\/cdn-cgi\/l\/email-protection/)
  }
})

test('the footer reopens the cookie choice', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('storefront-analytics-consent-v1', 'rejected'))
  await page.goto('/')
  const choices = page.getByRole('region', { name: 'Your privacy choices' })
  await expect(choices).toBeHidden()
  await expect(page.getByRole('button', { name: 'Privacy settings' })).toHaveCount(0)
  await page.getByRole('contentinfo').getByRole('button', { name: 'Cookie settings' }).click()
  await expect(choices).toBeVisible()
  await expect(choices.getByRole('button', { name: 'Accept optional analytics' })).toBeVisible()
})

test('old routes redirect permanently', async ({ request }) => {
  for (const [from, to] of [['/collections', '/shop'], ['/support', '/help']]) {
    const response = await request.get(from, { maxRedirects: 0 })
    expect(response.status()).toBe(308)
    expect(new URL(response.headers().location, 'http://localhost').pathname).toBe(to)
  }
})

for (const width of [1280, 390]) {
  test(`the home page fits ${width}px without horizontal scroll`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    await page.goto('/')
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    await expect(page.getByRole('heading', { name: 'Selected pieces', exact: true })).toHaveCount(0)
    await expect(page.getByRole('region', { name: 'Shop by category' }).getByRole('link')).toHaveCount(4)
    expect(await noHorizontalScroll(page)).toBe(true)
  })
}
