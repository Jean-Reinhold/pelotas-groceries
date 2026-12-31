// The words of the state chart. `statechart` of pstack asks these functions for each state and each step.
// tests/states.rs has the same words for the states of the real code.
export const title = 'One item, from the list to the payment'

export const state = ({listed, plan, approved, result, cart, step, paid}) => {
  if (paid > 1) return 'Paid twice'
  if (!listed) return 'Paid, and off the list'
  if (step !== 'idle') return 'The tool works on the carts'
  if (Object.values(result).includes('gone')) return 'The page asks whether you paid'
  if (Object.values(result).includes('failed')) return 'The page says that a cart is not ready'
  if (paid) return 'Paid, and the page does not know it'
  if (approved && cart.some(store => store !== plan)) return 'The cart is ready, and an old one still has the item'
  if (approved) return cart.length ? 'The cart is ready' : 'You emptied the cart'
  return cart.length ? 'On the list, and still in a cart' : 'On the list'
}

const words = {
  Approve: 'you approve the plan',
  Back: 'you go back',
  ChangePlan: 'you choose another store',
  SayPaid: 'you say that you paid',
  SayNotPaid: 'you say that you did not pay',
  Pay: 'you pay on the website',
  Empty: 'you empty the cart on the website',
  Fills: 'the tool fills the cart',
  Refused: 'the store refuses the change',
  AnswerLost: 'the store does not answer',
}
export const step = (action, from, to) => action === 'TakeOutFails'
  ? words[to.cart.length < from.cart.length ? 'AnswerLost' : 'Refused']
  : words[action] ?? (Object.values(to.result).includes('gone') ? 'the tool finds its product gone'
    : action === 'TakeOut' ? 'the tool takes the item out of the old cart' : 'the tool looks at the carts')

export const group = ({listed, step, result}) =>
  !listed ? 'over' : step !== 'idle' ? 'the tool' : Object.values(result).includes('gone') ? 'a question' : 'you'
export const colors = {'the tool': 'purple', you: 'blue', 'a question': 'yellow', over: 'teal'}
