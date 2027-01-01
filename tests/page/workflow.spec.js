// The whole workflow, filmed: you ask, the agent chooses and compares, you approve on the page, the tool fills the
// carts, and you pay. The tool and its page are real. The stores are fakes, and the agent repeats a recorded session.
// With LIVE_AGENT=1, Claude Code does the job instead, and its session becomes the new recording.
import {readFile, writeFile} from 'node:fs/promises'
import {fileURLToPath} from 'node:url'
import {live, replay} from './agent/agent.js'
import {Film} from './film.js'
import {expect, STORES, test} from './fixtures.js'

const REQUEST = 'Groceries for the week, please: 6 L of whole milk, 5 kg of white rice, 1 kg of black beans, 500 g of ground coffee, 12 rolls of 2-ply toilet paper and 2 kg of bananas. Where is it cheapest?'
const SITE = /http:\/\/127\.0\.0\.1:\d+\//
const isLive = !!process.env.LIVE_AGENT
const here = path => fileURLToPath(new URL(path, import.meta.url))

/** What the strip below the picture says while the agent runs a command. */
const CAPTIONS = {
  status: 'The agent checks what each store still needs',
  add: 'It writes your list',
  find: 'It looks for each product at seven stores',
  choose: 'It picks an equal product at each store',
  refresh: 'It reads the prices and the delivery fees again',
  compare: 'It compares every store and every split',
  open: 'It opens the comparison on your screen',
  fill: 'The agent reports what is in your carts',
}

/** The end of the SKU of each product, by a word of its name. The ends 9, 10 and 11 are cheaper and look similar. */
const PRODUCTS = {leite: 1, arroz: 2, cafe: 3, feijao: 4, papel: 5, banana: 6}

/** The agent has to decide for every store, and only for the product that you asked for. */
function checkChoices(lines) {
  expect(lines).toHaveLength(6)
  for (const {name, choices} of lines) {
    const plain = name.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
    const [, end] = Object.entries(PRODUCTS).find(([word]) => plain.includes(word))
    expect(Object.keys(choices).sort(), name).toEqual([...STORES].sort())
    for (const {product} of Object.values(choices)) {
      expect(product && Number(product.sku) % 100, `${name}: ${product?.name}`).toBe(end)
    }
  }
}

// The trace makes small pictures of its own, and the film would get them. The film tells more anyway.
test.use({trace: 'off'})

test('the agent buys groceries for a week', async ({browser, context, page, stores, tool}) => {
  test.setTimeout(isLive ? 900_000 : 180_000)
  const film = await Film.create(await browser.newPage())
  const terminal = await context.newPage()
  const story = [['You', REQUEST]]
  const look = seconds => page.waitForTimeout(seconds * 1000)
  const data = () => page.evaluate(async () => (await fetch('/data')).json())
  const commands = []
  // The second command of a kind needs no time to read.
  let isRepeated = false

  let caption = 'You tell the agent what you need'
  const agent = async event => {
    const [kind, text] = event.say ? ['say', event.say.replaceAll('**', '')] : event.run ? ['run', event.run] : [event.status ? 'output failed' : 'output', event.output]
    const last = caption
    if (event.run) {
      // One line can have several commands.
      const names = event.run.match(/(?<=groceries )\w+/g) ?? []
      commands.push(...names)
      caption = CAPTIONS[names[0]] ?? caption
      isRepeated = caption === last
    } else if (event.output) {
      caption = CAPTIONS[commands.at(-1)] ?? caption
    }
    await film.shot(terminal, caption)
    // A recorded sentence can have the address of its own page.
    await terminal.evaluate(([kind, text]) => add(kind, text), [kind, SITE.test(text) ? text.replace(SITE, await tool.page()) : text])
    await look(event.say ? Math.min(4, 1 + text.length / 60) : event.run || isRepeated ? 0.4 : Math.min(2, 0.4 + text.length / 500))
    await film.cut()
  }

  const approve = async () => {
    const times = name => commands.filter(command => command === name).length
    story.push(['Agent', [...new Set(commands)].map(name => `\`${name}\`${times(name) > 1 ? ` ${times(name)} times` : ''}`).join(', ')])
    await page.goto(await tool.page())
    await film.shot(page, 'You see every price, and the cheapest plan with delivery')
    await expect(page.getByRole('button', {name: /^Ready, fill my/})).toBeVisible()
    await look(3)
    await film.shot(page, 'You can change everything. One more liter of milk')
    const total = page.locator('#bill .sum').last()
    const before = await total.textContent()
    await page.getByRole('button', {name: /^One more of/}).first().click()
    await expect(total).not.toHaveText(before)
    await look(1.5)
    await film.shot(page, 'You approve the plan. The agent cannot do that for you')
    await page.getByRole('button', {name: /^Ready, fill my/}).click()
    await expect(page.getByText('Open each cart, check it and pay there.')).toBeVisible({timeout: 20_000})
    await look(2)
    await film.cut()
  }

  const pay = async () => {
    const {names, plans, approved, lines} = await data()
    const plan = plans.find(({orders}) => String(orders.map(order => order.store)) === String(approved))
    checkChoices(lines)
    // The carts have what you approved, and nothing else.
    const {carts} = await stores.state()
    for (const store of STORES) {
      const order = plan.orders.find(order => order.store === store)
      const wanted = (order?.lines ?? []).map(({line, total}) => [lines.find(({id}) => id === line).choices[store].product.sku, total])
      expect(carts[store].map(({sku, total}) => [sku, total]).sort(), names[store]).toEqual(wanted.sort())
    }
    const places = plan.orders.map(({store}) => names[store])
    const cost = `R$ ${(plan.total / 100).toFixed(2)}`
    story.push(['You', `one more liter of milk, and approve ${places.join(' and ')} for ${cost}`])
    story.push(['Tool', `fills ${places.length} carts, and takes nothing else`])

    for (const {store} of plan.orders) {
      const cart = context.waitForEvent('page')
      await film.shot(page, `You open your cart at ${names[store]}`)
      await page.locator(`a[href="/cart/${store}"]`).click()
      await film.shot(await cart, `You check it on the website of ${names[store]}, and pay there yourself`)
      await look(2.5)
      await stores.pay(store)
      await film.shot(page, 'Then you say that you paid, so that nothing is bought twice')
      await (await cart).close()
      page.once('dialog', dialog => dialog.accept())
      await page.locator(`#paid-${store}`).click()
      await expect(page.locator(`#paid-${store}`)).toBeHidden()
      await look(1.5)
    }
    await expect(page.getByText('Your list is empty.')).toBeVisible()
    story.push(['You', 'pay on the website of each store, and say so on the page. The list is empty'])
    await look(1.5)
  }

  let failure
  try {
    await terminal.goto(`file://${here('agent/terminal.html')}`)
    await film.shot(terminal, caption)
    await terminal.evaluate(text => add('you', text), REQUEST)
    await look(2.5)
    await film.cut()

    const events = (isLive ? live : replay)(REQUEST, tool)
    let isApproved = false
    for (let next = await events.next(); !next.done;) {
      const event = next.value
      await agent(event)
      // The agent waits in this command for your approval, so you act while it runs.
      const later = events.next()
      if (event.run?.includes('groceries fill')) {
        await approve()
        isApproved = true
      }
      next = await later
    }
    if (!isApproved) await approve()
    await pay()
  } catch (error) {
    failure = error
    throw error
  } finally {
    await film.develop(here('results'))
    const {model, recorded} = JSON.parse(await readFile(here('agent/session.json'), 'utf8'))
    await writeFile(here('results/film.md'), `### ${failure ? '✗' : '✓'} The agent buys groceries for a week

The \`groceries\` command and its page are real. The stores are fakes on the test machine. ${isLive ? `The agent is ${model}.` : `The agent repeats what ${model} said and did on ${recorded}.`}

| | |
|---|---|
${story.map(([who, what]) => `| ${who} | ${what} |`).join('\n')}

${failure ? `The test failed:\n\n\`\`\`\n${failure.message.replace(/\x1b\[\d*m/g, '')}\n\`\`\`` : `The test checked that

- the agent chose the right product at each of the ${STORES.length} stores, and none of the cheaper ones that look similar
- each cart has exactly what you approved
- nobody asked a store for anything but its catalogue, its fees and a cart, so there was no order`}
`)
  }
})
