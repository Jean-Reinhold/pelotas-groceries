const money = cents => (cents / 100).toLocaleString('pt-BR', {style: 'currency', currency: 'BRL'})
const $ = id => document.getElementById(id)

// Names come from the stores, so they always go in as text and never as HTML.
const el = (tag, props = {}, ...children) => {
  const {store, ...rest} = props
  const node = Object.assign(document.createElement(tag), rest)
  if (store) node.dataset.store = store
  node.append(...children.filter(child => child != null))
  return node
}
const fig = cents => el('span', {className: 'fig', textContent: money(cents)})
const web = url => (/^https:/.test(url ?? '') ? url : null)
const list = words => new Intl.ListFormat('pt-BR', {type: 'conjunction'}).format(words)

// The page where the user pays. The tool never opens a checkout step itself.
const CART = {
  'treichel': 'https://delivery.atacadotreichel.com.br/checkout/#/cart',
  'guanabara-dom-pedro': null, 'guanabara-d-almeida': null, 'nicolini': null, 'peruzzo': null, 'amazon': null,
}

let data, selected, shown, busy = false
const key = plan => plan.orders.map(order => order.store).join('+')
const lineName = id => data.lines.find(line => line.id === id)?.name ?? `linha ${id}`
const storeNames = plan => list(plan.orders.map(order => data.names[order.store]))
const fees = plan => plan.orders.reduce((sum, order) => sum + order.delivery, 0)
const current = () => data.plans.find(plan => key(plan) === selected) ?? data.plans[0]

function planRow(plan, highest) {
  const input = el('input', {type: 'radio', name: 'plan', checked: key(plan) === selected, disabled: !!data.approved})
  input.onchange = () => { selected = key(plan); render() }
  const items = el('i', {className: 'items'}), fee = el('i', {className: 'fee'})
  items.style.width = `${(plan.total - fees(plan)) / highest * 100}%`
  fee.style.width = `${fees(plan) / highest * 100}%`
  return el('label', {className: 'plan'}, input,
    el('span', {className: 'names', textContent: storeNames(plan)}),
    el('span', {className: 'bar', ariaHidden: 'true'}, items, fee),
    el('span', {className: 'fig sum', textContent: money(plan.total)}),
    plan.missing.length ? el('span', {className: 'warn', textContent: `Não tem: ${list(plan.missing.map(lineName))}`}) : null)
}

function receipt(order) {
  const fill = data.fills[order.store]
  const items = order.lines.map(item => {
    const {product, note} = data.lines.find(line => line.id === item.line).choices[order.store]
    const image = web(product.image), link = web(product.url)
    return el('li', {},
      image ? el('img', {src: image, alt: '', loading: 'lazy'}) : el('span', {className: 'noimg'}),
      el('span', {className: 'name'},
        link ? el('a', {href: link, target: '_blank', rel: 'noreferrer', textContent: product.name}) : product.name,
        el('span', {className: 'count fig', textContent: `${item.packs} × ${money(item.price)}`}),
        note ? el('span', {className: 'warn', textContent: `Diferente do pedido: ${note}`}) : null),
      fig(item.total))
  })
  const row = (name, cents, className = '') => [el('dt', {className, textContent: name}), el('dd', {className: `fig ${className}`, textContent: cents ? money(cents) : 'Grátis'})]
  const states = {filling: 'Montando o carrinho…', done: 'Carrinho pronto. Confira e pague no site.', failed: `Não deu certo: ${fill?.message}`}
  const cart = web(CART[order.store])
  return el('article', {className: 'receipt', store: order.store},
    el('h3', {textContent: data.names[order.store]}),
    fill ? el('p', {className: `state ${fill.state === 'failed' ? 'warn' : ''}`, textContent: states[fill.state]}) : null,
    el('ul', {}, ...items),
    el('dl', {}, ...row('Produtos', order.items), ...row('Entrega', order.delivery), ...row('Total', order.items + order.delivery, 'sum')),
    fill?.state === 'done' && cart ? el('a', {className: 'pay', href: cart, target: '_blank', rel: 'noreferrer', textContent: 'Conferir e pagar'}) : null,
    fill?.state === 'done' && !cart ? el('p', {className: 'state', textContent: 'O carrinho está aberto na janela do Chrome.'}) : null)
}

function matrix() {
  const stores = Object.keys(data.names).filter(store => data.lines.some(line => line.choices[store]))
  const head = el('tr', {}, el('th', {scope: 'col', textContent: 'Item'}), ...stores.map(store => el('th', {scope: 'col', store, textContent: data.names[store]})))
  const rows = data.lines.map(line => {
    const costs = stores.map(store => data.costs[line.id]?.[store] ?? null)
    const low = Math.min(...costs.filter(cost => cost != null))
    return el('tr', {}, el('th', {scope: 'row', textContent: `${line.quantity} × ${line.name}`}),
      ...stores.map((store, i) => {
        const choice = line.choices[store]
        if (costs[i] == null) return el('td', {className: 'none', textContent: !choice ? 'A decidir' : choice.product ? 'Indisponível' : 'Não tem'})
        return el('td', {className: costs[i] === low ? 'low' : ''}, fig(costs[i]),
          el('small', {textContent: `${choice.packs} × ${choice.product.name}`}),
          choice.note ? el('small', {className: 'warn', textContent: `Diferente: ${choice.note}`}) : null)
      }))
  })
  $('matrix').replaceChildren(el('thead', {}, head), el('tbody', {}, ...rows))
}

function hero(plan) {
  if (!plan) {
    $('headline').textContent = 'Ainda não dá para comparar'
    $('summary').textContent = 'Nenhum mercado com frete conhecido aceita este carrinho.'
    return
  }
  const count = plan.orders.length
  $('headline').replaceChildren(count === 1 ? `Compre tudo em ${storeNames(plan)} por ` : `Divida em ${count} mercados e pague `, fig(plan.total))
  const single = data.plans.find(other => other.orders.length === 1 && !other.missing.length)
  const parts = [`${money(plan.total - fees(plan))} em produtos e ${money(fees(plan))} de entrega.`]
  if (single && count > 1 && !plan.missing.length && single.total > plan.total) parts.push(`São ${money(single.total - plan.total)} a menos que comprar tudo em ${storeNames(single)}.`)
  if (single && count > 1 && !plan.missing.length && single.total <= plan.total) parts.push(`Comprar tudo em ${storeNames(single)} sai ${money(plan.total - single.total)} mais barato.`)
  if (plan.missing.length) parts.push(`Falta comprar: ${list(plan.missing.map(lineName))}.`)
  $('summary').textContent = parts.join(' ')
}

function incomplete() {
  const open = data.incomplete.filter(plan => plan.orders.length === 1)
  $('incomplete').hidden = !open.length
  $('incomplete').replaceChildren(
    el('p', {}, el('strong', {textContent: `${list(open.map(storeNames))} ${open.length === 1 ? 'está' : 'estão'} fora da comparação.`})),
    el('p', {textContent: 'O frete só aparece no site, depois do endereço. Informe o valor ao agente para comparar.'}))
}

function action(plan) {
  $('action').hidden = !plan
  if (!plan) return
  const fills = plan.orders.map(order => data.fills[order.store]?.state)
  const done = data.approved && fills.every(state => state === 'done')
  const names = storeNames(plan)
  $('approve').hidden = !!data.approved
  $('back').hidden = !data.approved || fills.includes('filling')
  $('approve').disabled = $('back').disabled = busy
  $('approve').textContent = plan.orders.length === 1 ? 'Montar o carrinho' : `Montar os ${plan.orders.length} carrinhos`
  $('action-text').replaceChildren(done ? 'Carrinhos prontos. Falta só pagar.' : data.approved ? 'Aprovado. O agente vai montar os carrinhos.' : `${names}: `, ...(data.approved ? [] : [fig(plan.total)]))
  $('action-note').textContent = done ? 'Confira cada carrinho e pague no site do mercado.' : 'Nenhum pedido é feito. Você confere e paga em cada site.'
}

function render() {
  if (data.approved) selected = data.approved.join('+')
  const plan = current()
  selected = plan && key(plan)
  // The best plans, always each store alone, and always the selected one.
  const plans = data.plans.filter((other, i) => i < 5 || other.orders.length === 1 || other === plan)
  const highest = Math.max(...plans.map(other => other.total))
  const focused = document.activeElement?.name === 'plan'
  hero(plan)
  $('plans').replaceChildren(...plans.map(other => planRow(other, highest)))
  if (focused) $('plans').querySelector(':checked')?.focus()
  $('orders').replaceChildren(...(plan?.orders ?? []).map(receipt))
  incomplete()
  matrix()
  action(plan)
}

async function send(path, body) {
  busy = true
  action(current())
  try {
    const response = await fetch(path, {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body)})
    const answer = await response.json()
    await load()
    if (!response.ok) $('action-note').textContent = `Os preços mudaram. Confira o plano de novo. (${answer.message})`
  } finally {
    busy = false
    $('approve').disabled = $('back').disabled = false
  }
}
$('approve').onclick = () => { const plan = current(); send('/approve', {stores: plan.orders.map(order => order.store), total: plan.total}) }
$('back').onclick = () => send('/revoke', {})

async function load() {
  const text = await (await fetch('/data')).text()
  if (text === shown) return
  shown = text
  data = JSON.parse(text)
  const ready = data.plans?.length > 0 || data.incomplete?.length > 0
  document.querySelector('main').hidden = !ready
  $('empty').hidden = ready
  $('empty').textContent = data.message ?? ''
  if (ready) render()
  else $('action').hidden = true
  $('status').textContent = `Atualizado às ${new Date().toLocaleTimeString('pt-BR', {hour: '2-digit', minute: '2-digit'})}`
}

async function poll() {
  try {
    await load()
    setTimeout(poll, 2000)
  } catch {
    // The agent closed the site. The page keeps the last comparison.
    $('status').textContent = 'Site fechado. Esta é a última comparação.'
    $('action').hidden = true
  }
}
poll()
