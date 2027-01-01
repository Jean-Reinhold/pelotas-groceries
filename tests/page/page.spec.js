// The controls of the page, each one with the real tool behind it.
import {expect, test} from './fixtures.js'

const total = page => page.locator('#bill .sum').last()
const ready = page => page.getByRole('button', {name: /^Ready, fill my/})
const order = (page, store) => page.locator('#bill dl').filter({hasText: store})

/** Opens the page with milk, rice and coffee. Stok Center alone is the cheapest at first. */
test.beforeEach(async ({page, tool}) => {
  await tool.must('groceries add "leite integral 1l:6=Whole milk, 1 L" "arroz branco 5kg=White rice, 5 kg" "cafe tradicional 500g=Ground coffee, 500 g"')
  for (const line of [1, 2, 3]) {
    await tool.must(`groceries choose ${line} treichel:10${line} nicolini:500${line} stok-center:700${line}`)
  }
  await page.goto(await tool.must('groceries open'))
  await expect(total(page)).toHaveText('R$ 93.44')
})

test('a click on a photo buys the item at that store, and undo gives the cheapest plan back', async ({page}) => {
  await page.getByRole('button', {name: 'Buy LEITE LV SERRANA INTEGRAL 1L at Nicolini for R$ 26.34'}).click()
  await expect(total(page)).toHaveText('R$ 98.03')
  await expect(ready(page)).toHaveText('Ready, fill my 2 carts')
  await page.getByRole('button', {name: 'Undo my choice'}).click()
  await expect(total(page)).toHaveText('R$ 93.44')
  await expect(ready(page)).toHaveText('Ready, fill my cart')
})

test('several clicks change a quantity once, and the agent sees it', async ({page, tool}) => {
  const sent = []
  page.on('request', request => request.url().endsWith('/quantity') && sent.push(request.postDataJSON()))
  const more = page.getByRole('button', {name: 'One more of Whole milk, 1 L'})
  await more.click()
  await more.click()
  await expect(total(page)).toHaveText('R$ 104.02')
  expect(sent).toEqual([{line: 1, quantity: 8}])
  expect(await tool.must('groceries cart')).toMatch(/^1 +8 +leite integral 1l$/m)
  await page.getByLabel('Quantity of Whole milk, 1 L').fill('0')
  await page.getByLabel('Quantity of Whole milk, 1 L').blur()
  await page.getByRole('button', {name: 'Remove Ground coffee, 500 g'}).click()
  await expect(page.locator('#heads')).toContainText('2 items')
  expect(sent).toHaveLength(1)
})

test('a delivery fee that the user corrects can change the cheapest plan', async ({page}) => {
  const fee = page.locator('#deliveries details').filter({hasText: 'Stok Center'})
  await fee.locator('summary').click()
  await fee.getByLabel('Fee, R$').fill('30')
  await fee.getByRole('button', {name: 'Save'}).click()
  await expect(total(page)).toHaveText('R$ 99.13')
  await expect(page.getByRole('radio', {name: /^Nicolini R\$ 99\.13 Cheapest/})).toBeChecked()
  await expect(page.getByText('Treichel alone needs an order of at least R$ 200.00.')).toBeVisible()
})

test('only a member of a club gets its price', async ({page}) => {
  await page.getByRole('checkbox', {name: 'Stok Center'}).uncheck()
  await expect(total(page)).toHaveText('R$ 96.44')
  await expect(page.getByText('Club members pay R$ 28.90')).toBeVisible()
})

test('nobody can approve a price that changed since the page showed it', async ({page, tool}) => {
  const old = await page.evaluate(async () => (await fetch('/data')).text())
  await page.route('**/data', route => route.fulfill({body: old}))
  await tool.must('groceries delivery stok-center 20')
  await ready(page).click()
  await expect(page.getByText('the prices changed since this page showed them')).toBeVisible()
  expect((await tool.run('groceries fill')).output).toContain('the user approved no plan')
})

test('a new fee ends the approval, and the old cart loses its products', async ({page, stores, tool}) => {
  await ready(page).click()
  await expect(order(page, 'Stok Center')).toContainText('Cart ready. 3 products are in the cart.')
  await tool.must('groceries delivery stok-center 30')
  await expect(page.getByText('The order changed after you approved it, so no cart fills now.')).toBeVisible()
  await expect(total(page)).toHaveText('R$ 99.13')
  await expect(order(page, 'Stok Center')).toContainText('Has the products of your last plan.')
  await ready(page).click()
  await expect(order(page, 'Nicolini')).toContainText('Cart ready. 3 products are in the cart.')
  await expect(order(page, 'Stok Center')).toContainText('3 products of your last plan left it.')
  const {carts} = await stores.state()
  expect([carts['stok-center'].length, carts.nicolini.length]).toEqual([0, 3])
})

for (const [answer, button, products] of [['paid', 'I paid this order', 0], ['did not pay', 'I did not pay', 3]]) {
  test(`asks before it fills a cart twice, and the user ${answer}`, async ({page, stores}) => {
    page.on('dialog', dialog => dialog.accept())
    await ready(page).click()
    await expect(order(page, 'Stok Center')).toContainText('Cart ready.')
    await stores.pay('stok-center')
    await page.getByRole('button', {name: 'Change my order'}).click()
    await ready(page).click()
    await expect(page.getByText('Did you pay for them?')).toBeVisible()
    await expect(page.getByText('No cart changed.')).toBeVisible()
    expect((await stores.state()).carts['stok-center']).toEqual([])
    await page.getByRole('button', {name: button}).click()
    await expect(page.getByText(products ? 'Cart ready.' : 'Your list is empty.')).toBeVisible()
    expect((await stores.state()).carts['stok-center']).toHaveLength(products)
  })
}

test('a store that refuses does not stop the other one, and the page says why', async ({page, stores}) => {
  await page.getByRole('button', {name: 'Buy LEITE LV SERRANA INTEGRAL 1L at Nicolini for R$ 26.34'}).click()
  await expect(ready(page)).toHaveText('Ready, fill my 2 carts')
  await stores.refuse('nicolini')
  await ready(page).click()
  await expect(order(page, 'Nicolini')).toContainText('pelotas.supernicolini.com.br')
  await expect(order(page, 'Stok Center')).toContainText('Cart ready.')
  await expect(page.getByText('A cart is not ready. Go back, and click the button again.')).toBeVisible()
  await expect(page.getByRole('button', {name: 'Change my order'})).toBeEnabled()
})

test('a page that the agent closed says so, and takes no approval', async ({page, tool}) => {
  await tool.must('groceries close')
  await expect(page.getByText('The agent closed this page. These are the last prices.')).toBeVisible()
  await expect(ready(page)).toBeDisabled()
})

test('a name with code in it is only a text', async ({page, tool}) => {
  const name = '<img src=x onerror=alert(1)>'
  page.on('dialog', dialog => { throw new Error(dialog.message()) })
  await tool.must(`groceries add "chocolate=${name}"`)
  await expect(page.getByRole('heading', {name})).toBeVisible()
})

test('fits a phone', async ({page}) => {
  await page.setViewportSize({width: 390, height: 844})
  await expect(ready(page)).toBeInViewport({ratio: 1})
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390)
  await page.getByRole('button', {name: 'One more of Whole milk, 1 L'}).click()
  await expect(page.getByLabel('Quantity of Whole milk, 1 L')).toHaveValue('7')
})
