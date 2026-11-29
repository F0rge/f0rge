import { expect, test } from '@playwright/test'

const variantPath = '/product/firstout-group-33333333-3333-4333-8333-333333333333?variant=variant_umbra_gold_large'

test('guest can retry an alert for the chosen variant on mobile', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 })
  let calls = 0
  await page.route('**/api/stock-alerts', async route => {
    const request = route.request()
    expect(request.method()).toBe('POST')
    expect(request.postDataJSON()).toEqual({ variant_id: 'variant_umbra_gold_large', email: 'guest@example.test' })
    calls++
    await route.fulfill(calls === 1
      ? { status: 503, json: { message: 'Stock alerts are temporarily unavailable. Please try again.' } }
      : { status: 202, json: { status: 'pending' } })
  })
  await page.goto(variantPath)
  const form = page.getByRole('region', { name: 'Stock alert' })
  await form.getByRole('textbox', { name: 'Email address' }).fill('guest@example.test')
  await form.getByRole('button', { name: 'Email me when available' }).click()
  await expect(form.getByRole('alert')).toContainText('Please try again.')
  await form.getByRole('button', { name: 'Email me when available' }).click()
  await expect(form.getByRole('heading')).toHaveText('Check your inbox')
  await expect(form).toContainText('guest@example.test')
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.getByRole('button', { name: '160 cm' }).click()
  await expect(form).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Add to bag' })).toBeEnabled()
})

test('opening a confirmation link leaves the alert pending until the shopper clicks', async ({ page }) => {
  let posts = 0
  await page.route('**/api/stock-alerts/confirm', async route => {
    posts++
    expect(route.request().method()).toBe('POST')
    expect(route.request().postDataJSON()).toEqual({ token: 'fixture.confirmation.token' })
    await route.fulfill({ status: 200, json: { status: 'active' } })
  })
  await page.goto('/stock-alerts/confirm#token=fixture.confirmation.token')
  const button = page.getByRole('button', { name: 'Confirm stock alert' })
  await expect(button).toBeVisible()
  expect(posts).toBe(0)
  await button.click()
  await expect(page.getByRole('heading', { name: 'You’re on the list' })).toBeVisible()
  expect(posts).toBe(1)
  expect(new URL(page.url()).hash).toBe('')
})
