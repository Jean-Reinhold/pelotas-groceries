const $ = id => document.getElementById(id)
const amount = new Intl.NumberFormat('en-US', {minimumFractionDigits: 2, maximumFractionDigits: 2})
const money = cents => `R$ ${amount.format(cents / 100)}`
const list = words => new Intl.ListFormat('en', {type: 'conjunction'}).format(words)
const count = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`
const web = url => (/^https:/.test(url ?? '') ? url : null)

// Names come from the stores, so they always go in as text and never as HTML.
const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props)
  node.append(...children.filter(child => child != null))
  return node
}

// CHOSEN is the plan that the user clicked. Without one, the cheapest counts.
let data, chosen, shown, busy = false, wasApproved = false, hasEnded = false

const key = plan => plan.orders.map(order => order.store).join('+')
const storesOf = plan => list(plan.orders.map(order => data.names[order.store]))
// A number and its unit stay on one line.
const together = text => text.replace(/(\d) (?=(?:kg|g|ml|L|l|m)\b)/g, '$1\u00a0')
const title = line => together(line.label || line.name)
// Three of the stores write their names in capitals, which are hard to read.
const readable = name => together(/[a-zà-ú]/.test(name.replace(/\d+[a-z]+/g, '')) ? name
  : name.toLowerCase().replace(/(^|[\s/.(+-])([a-zà-ú])/g, (all, before, letter) => before + letter.toUpperCase()).replace(/\b(De|Da|Do|E|Em|Com|Para|Ao|C)\b(?=[\s/])/g, word => word.toLowerCase()))
const without = plan => list(plan.missing.map(id => title(data.lines.find(line => line.id === id))))
const current = () => data.plans.find(plan => key(plan) === (data.approved?.join('+') ?? chosen)) ?? data.plans[0]

// Arrival times are in the time of Pelotas, such as "2026-12-31T12:00", so texts compare like times.
const arrival = store => data.arrivals[store] ?? null
const arrives = plan => plan.orders.map(order => arrival(order.store)).reduce((last, time) => (last && time ? (time > last ? time : last) : null))
const dayTime = time => new Date(time).toLocaleString('en-GB', {weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit'})

// Says when a price is only for members, and when a part of the quantity costs more.
function clubText({store, price, club_price, club_limit}, packs) {
  if (!club_price) return null
  if (!data.clubs.includes(store)) return `Club members pay ${money(club_price)}`
  return club_limit != null && packs > club_limit ? `Club price for ${club_limit}, the rest at ${money(price)}` : 'Club price'
}

// Says that the quantity has a lower price, and from which quantity the next one starts.
function bulkText({steps = []}, packs) {
  const now = steps.findLast(step => step.from <= packs), next = steps.find(step => step.from > packs)
  return [now && `Lower price from ${now.from}`, next && `${money(next.price)} each from ${next.from}`].filter(Boolean).join('. ')
}

function offer(line, store, plan) {
  const name = el('span', {className: 'store', textContent: data.names[store]})
  const choice = line.choices[store], cost = data.costs[line.id]?.[store]
  if (cost == null) {
    const reason = !choice ? 'Not checked yet' : choice.product ? 'Out of stock' : 'Not sold here'
    return el('li', {className: 'offer none'}, name, reason)
  }
  const {product, packs, note} = choice
  const bought = !!plan?.orders.some(order => order.store === store && order.lines.some(item => item.line === line.id))
  const photo = web(product.image), page = web(product.url)
  const button = el('button', {type: 'button', id: `offer-${line.id}-${store}`, disabled: !!data.approved || !data.deliveries[store]},
    photo ? el('img', {src: photo, alt: '', loading: 'lazy'}) : el('span', {className: 'nophoto'}),
    el('span', {className: 'price', textContent: money(cost)}),
    packs > 1 ? el('span', {className: 'each', textContent: `${packs} × ${money(Math.round(cost / packs))}`}) : null)
  button.ariaPressed = bought
  button.ariaLabel = `Buy ${product.name} at ${data.names[store]} for ${money(cost)}`
  button.onclick = () => { chosen = null; send('/pick', {line: line.id, store}) }
  return el('li', {className: bought ? 'offer bought' : 'offer'}, name, button,
    page ? el('a', {href: page, target: '_blank', rel: 'noreferrer', textContent: readable(product.name)}) : readable(product.name),
    clubText(product, packs) ? el('span', {className: 'club', textContent: clubText(product, packs)}) : null,
    bulkText(product, packs) ? el('span', {className: 'club', textContent: bulkText(product, packs)}) : null,
    note ? el('span', {className: 'alert', textContent: `Differs: ${note}`}) : null)
}

// Waits for the last of several clicks before it sends the quantity.
const waiting = new Map()
function quantity(line) {
  const input = el('input', {type: 'number', id: `quantity-${line.id}`, min: 1, max: 999, required: true, value: line.quantity})
  input.ariaLabel = `Quantity of ${title(line)}`
  const save = () => {
    clearTimeout(waiting.get(line.id))
    if (input.reportValidity()) waiting.set(line.id, setTimeout(() => send('/quantity', {line: line.id, quantity: input.valueAsNumber}), 400))
  }
  const step = (sign, by, word) => {
    const button = el('button', {type: 'button', id: `${word}-${line.id}`, textContent: sign})
    button.ariaLabel = `One ${word} of ${title(line)}`
    button.onclick = () => { input.value = Math.min(999, Math.max(1, (input.valueAsNumber || line.quantity) + by)); save() }
    return button
  }
  input.onchange = save
  const remove = el('button', {type: 'button', className: 'link', textContent: 'Remove'})
  remove.ariaLabel = `Remove ${title(line)}`
  remove.onclick = () => send('/remove', {line: line.id})
  return el('div', {className: 'quantity'}, el('div', {className: 'stepper'}, step('\u2212', -1, 'less'), input, step('+', 1, 'more')), remove)
}

// The time when the tool read the oldest price that the page shows.
function age() {
  const times = data.lines.flatMap(line => Object.values(line.choices)).filter(choice => choice.product?.price != null).map(choice => choice.read_at * 1000)
  if (!times.length) return ''
  const oldest = Math.min(...times), old = Date.now() - oldest > 24 * 3600 * 1000
  return !oldest ? ' Some prices have no date. Ask the agent to refresh them.'
    : old ? ` Some prices are from ${dayTime(oldest)}. Ask the agent to refresh them.` : ` Prices read since ${dayTime(oldest)}.`
}

function items(plan) {
  const stores = Object.keys(data.names).filter(store => data.lines.some(line => line.choices[store]))
  document.body.style.setProperty('--stores', stores.length)
  $('hint').textContent = data.approved ? 'You approved the products with a yellow price.'
    : `You buy the products with a yellow price. Click another photo to buy that item there.${age()}`
  $('heads').replaceChildren(el('span', {textContent: count(data.lines.length, 'item')}),
    el('div', {className: 'stores'}, ...stores.map(store => el('span', {}, data.names[store],
      !data.deliveries[store] ? el('small', {textContent: 'Delivery fee missing'}) : data.deliveries[store].assumed ? el('small', {textContent: 'Fee assumed'}) : null))))
  $('rows').replaceChildren(...data.lines.map(line => {
    const undo = line.pick && !data.approved ? el('button', {type: 'button', className: 'link', id: `undo-${line.id}`, textContent: 'Undo my choice'}) : null
    if (undo) undo.onclick = () => { chosen = null; send('/pick', {line: line.id, store: null}) }
    return el('article', {className: 'item'},
      el('div', {}, el('h2', {textContent: title(line)}), 
        data.approved ? el('p', {className: 'muted', textContent: `Quantity ${line.quantity}`}) : quantity(line), undo),
      el('ul', {className: 'stores'}, ...stores.map(store => offer(line, store, plan))))
  }))
}

function option(plan) {
  const best = data.plans[0], more = plan.total - best.total
  const input = el('input', {type: 'radio', name: 'plan', id: `plan-${key(plan)}`, checked: plan === current()})
  input.onchange = () => { chosen = key(plan); render() }
  const time = arrives(plan)
  const first = data.plans.filter(other => !other.missing.length).map(arrives).filter(Boolean).sort()[0]
  const text = plan.missing.length ? `Without ${without(plan)}` : plan === best ? 'Cheapest' : more ? `${money(more)} more` : 'Same price'
  return el('label', {className: 'option'}, input, el('span', {textContent: storesOf(plan)}),
    el('span', {className: 'total', textContent: money(plan.total)}),
    el('small', {className: plan.missing.length ? 'alert' : 'muted', textContent: text}),
    plan.orders.some(order => data.deliveries[order.store]?.assumed) ? el('small', {className: 'muted', textContent: 'Delivery fee assumed'}) : null,
    el('small', {className: 'muted', textContent: time ? `Arrives by ${dayTime(time)}${!plan.missing.length && time === first ? ', the fastest' : ''}` : 'Arrival time unknown'}))
}

function options(plan) {
  $('options').hidden = !!data.approved || !plan
  // The cheapest two, and each store alone.
  const main = data.plans.filter((other, i) => i < 2 || other.orders.length === 1)
  const rest = data.plans.filter(other => !main.includes(other))
  // Say why a store is not in the list.
  const small = Object.keys(data.names).filter(store => data.deliveries[store]?.minimum && !main.some(other => key(other) === store) && data.lines.some(line => data.costs[line.id]?.[store] != null))
  $('best').replaceChildren(...main.map(option),
    ...small.map(store => el('p', {className: 'muted minimum', textContent: `${data.names[store]} alone needs an order of at least ${money(data.deliveries[store].minimum)}.`})))
  $('more').hidden = !rest.length
  $('more').firstElementChild.textContent = `${count(rest.length, 'more combination')}`
  $('more').lastElementChild.replaceChildren(...rest.map(option))
  if (rest.includes(plan)) $('more').open = true
}

function deliveries() {
  const stores = Object.keys(data.names).filter(store => data.lines.some(line => line.choices[store]?.product))
  $('deliveries').hidden = !!data.approved
  // Keep an open form while the user types.
  if ($('deliveries').contains(document.activeElement) && document.activeElement.tagName === 'INPUT') return
  $('deliveries').lastElementChild.replaceChildren(...stores.map(store => {
    const known = data.deliveries[store], time = arrival(store)
    const fee = el('input', {id: `fee-${store}`, inputMode: 'decimal', placeholder: '9.90', required: true, autocomplete: 'off', value: known && !known.assumed ? amount.format(known.fee / 100) : ''})
    const until = el('input', {id: `until-${store}`, type: 'datetime-local', value: time ?? ''})
    const form = el('form', {}, el('label', {}, 'Fee, R$', fee), el('label', {}, 'Arrives by', until), el('button', {textContent: 'Save'}))
    form.onsubmit = event => { event.preventDefault(); document.activeElement.blur(); send('/delivery', {store, fee: fee.value, arrives: until.value}) }
    const text = known ? `${known.fee ? money(known.fee) : 'Free'}${known.assumed ? ' assumed' : ''}, ${time ? `by ${dayTime(time)}` : 'time unknown'}` : 'Fee missing, so not compared'
    return el('details', {}, el('summary', {id: `delivery-${store}`}, el('strong', {textContent: data.names[store]}), el('span', {className: known ? 'muted' : 'alert', textContent: text})), form)
  }))
}

function clubs() {
  const offers = store => data.lines.some(line => line.choices[store]?.product?.club_price)
  const stores = Object.keys(data.names).filter(store => !data.open_clubs.includes(store) && (offers(store) || data.clubs.includes(store)))
  $('clubs').hidden = !!data.approved || !stores.length
  $('clubs').lastElementChild.replaceChildren(...stores.map(store => {
    const box = el('input', {type: 'checkbox', id: `club-${store}`, checked: data.clubs.includes(store)})
    box.onchange = () => { chosen = null; send('/club', {store, member: box.checked}) }
    return el('label', {}, box, data.names[store])
  }))
}

function bill(plan) {
  $('pay').hidden = !plan
  if (!plan) return
  const row = (name, value, className = '') => [el('dt', {className, textContent: name}), el('dd', {className, textContent: value})]
  const button = (word, store, text, action) => {
    const node = el('button', {type: 'button', id: `${word}-${store}`, textContent: text, disabled: busy})
    node.onclick = action
    return node
  }
  const paid = store => button('paid', store, 'I paid this order', () => {
    if (confirm(`Did you pay at ${data.names[store]}? Its items leave your list.`)) send('/paid', {store})
  })
  const state = store => {
    const fill = data.fills[store]
    if (!data.approved) return null
    if (fill?.state === 'done') return el('dt', {className: 'state'}, `Cart ready. ${fill.message} `,
      el('a', {href: `/cart/${store}`, target: '_blank', rel: 'noreferrer', textContent: 'Open the cart'}), el('div', {}, paid(store)))
    if (fill?.state === 'failed') return el('dt', {className: 'state alert', textContent: fill.message})
    if (fill?.state === 'gone') return el('dt', {className: 'state'}, el('span', {className: 'alert', textContent: fill.message}),
      el('div', {}, paid(store), button('not-paid', store, 'I did not pay', () => send('/not-paid', {store}))))
    return el('dt', {className: 'state muted', textContent: fill ? 'Filling the cart' : 'Waiting for the other cart'})
  }
  // The carts of the last plan, at stores where this plan buys nothing.
  const others = Object.keys(data.names).filter(store => !plan.orders.some(order => order.store === store))
  const old = others.filter(store => data.approved ? data.fills[store] : data.placed.includes(store))
  const oldState = store => !data.approved ? el('dt', {className: 'state muted', textContent: 'Has the products of your last plan. They leave this cart when you fill the new one.'})
    : data.fills[store].state === 'done' ? el('dt', {className: 'state', textContent: data.fills[store].message}) : state(store)
  $('bill').replaceChildren(
    ...plan.orders.map(order => el('dl', {className: data.approved ? '' : 'detail'}, el('dt', {className: 'name', textContent: data.names[order.store]}),
      ...row(count(order.lines.length, 'item'), money(order.items)), ...row(data.deliveries[order.store]?.assumed ? 'Delivery, assumed' : 'Delivery', order.delivery ? money(order.delivery) : 'Free'), ...row('Arrives by', arrival(order.store) ? dayTime(arrival(order.store)) : 'Unknown'), state(order.store))),
    ...old.map(store => el('dl', {}, el('dt', {className: 'name', textContent: data.names[store]}), oldState(store))),
    el('dl', {}, ...row('Total', money(plan.total), 'sum')))
  const states = [...plan.orders.map(order => data.fills[order.store]?.state), ...old.map(store => data.fills[store]?.state)]
  $('approve').hidden = !!data.approved
  $('approve').textContent = `Ready, fill ${plan.orders.length === 1 ? 'my cart' : `my ${plan.orders.length} carts`}`
  $('back').hidden = !data.approved || states.includes('filling')
  $('approve').disabled = $('back').disabled = busy
  $('note').className = hasEnded ? 'alert' : ''
  $('note').textContent = hasEnded ? 'The order changed after you approved it, so no cart fills now. Look at it again.'
    : data.approved && states.every(state => state === 'done') ? 'Open each cart, check it and pay there. Then say here that you paid. Nothing is ordered until you pay.'
    : data.approved && states.includes('gone') ? 'Answer first, so that you do not buy anything twice. No cart changed.'
    : data.approved && states.includes('failed') && !states.includes('filling') ? 'A cart is not ready. Go back, and click the button again.'
    : data.approved ? 'The carts fill now. This takes a few seconds.'
    : [plan.missing.length ? `You still need ${without(plan)}.` : '',
      'This does not place an order. You check each cart and pay yourself.'].filter(Boolean).join(' ')
}

function render() {
  // An approval that ends without a click here ended because a price or the list changed.
  hasEnded = !data.approved && (hasEnded || wasApproved && !busy)
  wasApproved = !!data.approved
  const plan = current(), focused = document.activeElement?.id
  items(plan)
  options(plan)
  deliveries()
  clubs()
  bill(plan)
  if (focused && document.activeElement?.id !== focused) document.getElementById(focused)?.focus({preventScroll: true})
}

async function send(path, body) {
  busy = true
  let problem
  try {
    const response = await fetch(path, {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body)})
    if (!response.ok) problem = (await response.json()).message
    await load()
  } catch {
    problem = 'The page has no connection to the agent. Ask it to open the page again.'
  }
  busy = false
  // The page was drawn while it was busy, and no button may stay disabled.
  if (data.lines?.length) render()
  if (problem) { $('note').className = 'alert'; $('note').textContent = problem }
}
$('approve').onclick = () => { const plan = current(); send('/approve', {stores: plan.orders.map(order => order.store), total: plan.total}) }
$('back').onclick = () => send('/revoke', {})
$('options').onsubmit = event => event.preventDefault()

async function load() {
  const text = await (await fetch('/data')).text()
  if (text === shown) return
  shown = text
  data = JSON.parse(text)
  const ready = data.lines?.length > 0
  document.querySelector('main').hidden = !ready
  $('empty').hidden = ready
  $('empty').textContent = data.message ?? ''
  if (ready) render()
  $('status').textContent = data.message && ready ? data.message
    : `Updated at ${new Date().toLocaleTimeString('en-GB', {hour: '2-digit', minute: '2-digit'})}`
}

async function poll() {
  try {
    await load()
    setTimeout(poll, 2000)
  } catch {
    // The agent closed the site. The page keeps the last comparison.
    $('status').textContent = 'The agent closed this page. These are the last prices.'
    $('approve').disabled = $('back').disabled = true
  }
}
poll()
