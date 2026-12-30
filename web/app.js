const money = cents => (cents / 100).toLocaleString('pt-BR', {style: 'currency', currency: 'BRL'})
const $ = id => document.getElementById(id)

// Names come from the stores, so they always go in as text and never as HTML.
const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props)
  node.append(...children.filter(child => child != null))
  return node
}
const web = url => (/^https:/.test(url ?? '') ? url : null)

let data, selected, shown
const key = plan => plan.orders.map(order => order.store).join('+')
const names = plan => plan.orders.map(order => data.names[order.store]).join(' + ')
const lineName = id => data.lines.find(line => line.id === id)?.name ?? `linha ${id}`

function planCard(plan) {
  // Without the delivery fee, the total says nothing about the price of the order.
  const button = el('button', {type: 'button'},
    el('span', {textContent: names(plan)}),
    el('span', {className: 'total num', textContent: plan.delivery_known ? money(plan.total) : 'frete desconhecido'}),
    el('span', {className: 'muted', textContent: plan.orders.length === 1 ? '1 pedido' : `${plan.orders.length} pedidos`}),
    plan.missing.length ? el('span', {className: 'warn', textContent: `Falta: ${plan.missing.map(lineName).join(', ')}`}) : null)
  button.setAttribute('aria-pressed', key(plan) === selected)
  button.onclick = () => { selected = key(plan); render() }
  return el('li', {}, button)
}

function orderCard(order) {
  const items = order.lines.map(item => {
    const {product, note} = data.lines.find(line => line.id === item.line).choices[order.store]
    const image = web(product.image)
    const link = web(product.url)
    return el('li', {},
      image ? el('img', {src: image, alt: '', loading: 'lazy'}) : el('span', {className: 'noimg'}),
      el('span', {},
        link ? el('a', {href: link, target: '_blank', rel: 'noreferrer', textContent: product.name}) : product.name,
        el('span', {className: 'muted num', textContent: ` ${item.packs} × ${money(item.price)}`}),
        note ? el('span', {className: 'warn note', textContent: `Diferente do pedido: ${note}`}) : null),
      el('span', {className: 'num', textContent: money(item.total)}))
  })
  const row = (name, value, className = '') => [el('dt', {className, textContent: name}), el('dd', {className: `num ${className}`, textContent: value})]
  return el('article', {className: 'order'},
    el('h3', {textContent: data.names[order.store]}),
    el('ul', {}, ...items),
    el('dl', {},
      ...row('Produtos', money(order.items)),
      ...row('Entrega', order.delivery == null ? 'a confirmar' : order.delivery ? money(order.delivery) : 'grátis'),
      ...row('Total', order.delivery == null ? 'a confirmar' : money(order.items + order.delivery), 'sum')))
}

function matrix() {
  const stores = Object.keys(data.names).filter(store => data.lines.some(line => line.choices[store]))
  const head = el('tr', {}, el('th', {scope: 'col', textContent: 'Item'}), ...stores.map(store => el('th', {scope: 'col', textContent: data.names[store]})))
  const rows = data.lines.map(line => {
    const costs = stores.map(store => data.costs[line.id]?.[store] ?? null)
    const low = Math.min(...costs.filter(cost => cost != null))
    return el('tr', {},
      el('th', {scope: 'row', textContent: `${line.quantity} × ${line.name}`}),
      ...stores.map((store, i) => {
        const choice = line.choices[store]
        if (costs[i] == null) return el('td', {className: 'muted', textContent: !choice ? 'a decidir' : choice.product ? 'indisponível' : 'não tem'})
        return el('td', {className: costs[i] === low ? 'low' : ''},
          el('span', {className: 'num', textContent: money(costs[i])}),
          el('small', {textContent: `${choice.packs} × ${choice.product.name}`}),
          choice.note ? el('small', {className: 'warn', textContent: `Diferente: ${choice.note}`}) : null)
      }))
  })
  $('matrix').replaceChildren(el('thead', {}, head), el('tbody', {}, ...rows))
}

function render() {
  // The best plans, and always each store alone.
  const plans = data.plans.filter((plan, i) => i < 6 || plan.orders.length === 1)
  const open = data.incomplete.filter(plan => plan.orders.length === 1)
  const plan = [...data.plans, ...data.incomplete].find(plan => key(plan) === selected) ?? data.plans[0] ?? open[0]
  selected = plan && key(plan)
  $('plans').replaceChildren(...plans.map(planCard))
  $('incomplete').replaceChildren(...open.map(planCard))
  $('incomplete-box').hidden = !open.length
  $('orders').replaceChildren(...(plan?.orders ?? []).map(orderCard))
  const single = data.plans.find(other => other.orders.length === 1 && !other.missing.length)
  const saved = plan && single && !plan.missing.length && plan.delivery_known && single.delivery_known ? single.total - plan.total : 0
  $('notes').textContent = saved > 0 ? `Economia de ${money(saved)} sobre comprar tudo em ${names(single)}.` : ''
  matrix()
}

async function update() {
  try {
    const response = await fetch('/data')
    const text = await response.text()
    if (text !== shown) {
      shown = text
      data = JSON.parse(text)
      const ready = data.plans?.length > 0 || data.incomplete?.length > 0
      document.querySelector('main').hidden = !ready
      if (ready) render()
      $('status').textContent = data.message ?? `${data.lines.length} itens. Atualizado às ${new Date().toLocaleTimeString('pt-BR')}`
    }
    setTimeout(update, 2000)
  } catch {
    // The agent closed the site. The page keeps the last comparison.
    $('status').textContent = 'Site fechado. Esta é a última comparação.'
  }
}
update()
