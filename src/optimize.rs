//! Finds the cheapest way to buy a cart: at one store, or split over several stores.

use crate::money::Money;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, hash_map::Entry};

/// What a store charges to deliver one order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub fee: Money,
    /// The smallest order that the store accepts, without the fee.
    #[serde(default)]
    pub minimum: Money,
    /// Orders from this amount have free delivery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_from: Option<Money>,
    /// Nobody read this fee. It is the highest fee of the other stores.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assumed: bool,
    /// The user set this fee, so a refresh does not replace it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_user: bool,
}

impl Delivery {
    /// The fee for an order. None means that the store does not accept the order.
    pub fn cost(&self, items: Money) -> Option<Money> {
        if items < self.minimum {
            None
        } else if self.free_from.is_some_and(|free| items >= free) {
            Some(Money::ZERO)
        } else {
            Some(self.fee)
        }
    }
}

/// The most states that the exact search keeps for one line of the cart.
const LIMIT: usize = 200_000;

/// Finds the cheapest plan that orders from every one of the chosen stores.
///
/// Goes through the cart line by line. Two choices lead to the same state when every store has the same
/// order amount, so only the cheaper one can be part of the best plan. An amount above the last limit
/// of a store (minimum order or free delivery) changes nothing more, so all of these count as equal.
/// A quick search with few states gives a first plan. The exact search then drops every state that
/// cannot become cheaper than that plan.
///
/// With BELOW, only a plan that costs less counts. None means that there is no such plan, or that these stores do not
/// accept any split of the cart.
pub fn cheapest(
    cart: &[Costs],
    stores: &[Delivery],
    chosen: &[usize],
    below: Option<Money>,
) -> Option<Plan> {
    let (quick, _) = search(cart, stores, chosen, 64, below);
    let below = quick.as_ref().map(|plan| plan.total).or(below);
    let (best, is_complete) = search(cart, stores, chosen, LIMIT, below);
    best.or(quick).map(|plan| Plan {
        proven: is_complete,
        ..plan
    })
}

/// Finds the cheapest plan for every store alone, and for every combination that costs less than each part of it that
/// has the same lines. Nobody needs the other combinations: one more order never makes the others arrive earlier.
/// Plans with fewer missing lines come first, then the cheaper ones.
pub fn compare(cart: &[Costs], stores: &[Delivery]) -> Vec<Plan> {
    let mut plans = Vec::new();
    // For each set of stores: how many lines it has, and the lowest total of the set and of these parts.
    let mut known: Vec<(usize, Option<Money>)> = vec![(0, None); 1 << stores.len()];
    // The number of a part is smaller than the number of the set, so the parts come first.
    for set in 1..known.len() {
        let chosen: Vec<usize> = (0..stores.len())
            .filter(|store| set >> store & 1 == 1)
            .collect();
        let has = |costs: &&Costs| chosen.iter().any(|store| costs[*store].is_some());
        let lines = cart.iter().filter(has).count();
        let parts = chosen.iter().map(|store| known[set ^ (1 << store)]);
        let below = parts
            .filter(|part| part.0 == lines)
            .filter_map(|part| part.1)
            .min();
        let plan = cheapest(cart, stores, &chosen, below);
        known[set] = (lines, plan.as_ref().map(|plan| plan.total).or(below));
        plans.extend(plan);
    }
    plans.sort_by_key(|plan| (plan.missing.len(), plan.total, plan.orders.len()));
    plans
}

struct State {
    /// The order amount per chosen store, up to its last limit.
    amounts: Vec<i64>,
    cost: i64,
    parent: usize,
    store: usize,
}

/// Returns the cheapest plan that it finds, and whether it looked at every state that can cost less than BELOW.
fn search(
    cart: &[Costs],
    stores: &[Delivery],
    chosen: &[usize],
    limit: usize,
    below: Option<Money>,
) -> (Option<Plan>, bool) {
    // At least one centavo, so that an amount of zero always means "no order".
    let caps: Vec<i64> = chosen
        .iter()
        .map(|s| {
            stores[*s]
                .minimum
                .max(stores[*s].free_from.unwrap_or_default())
                .0
                .max(1)
        })
        .collect();
    let options = |line: usize| {
        chosen
            .iter()
            .enumerate()
            .filter_map(move |(i, store)| cart[line][*store].map(|cost| (i, cost.0)))
    };
    let mut lines: Vec<usize> = (0..cart.len())
        .filter(|line| options(*line).next().is_some())
        .collect();
    // Lines with a large price difference first: they decide the plan, so bad states end early.
    lines.sort_by_key(|line| {
        let mut prices: Vec<i64> = options(*line).map(|(_, cost)| cost).collect();
        prices.sort_unstable();
        std::cmp::Reverse(prices.get(1).map_or(i64::MAX, |second| second - prices[0]))
    });
    let below = below.map_or(i64::MAX, |below| below.0);
    // What the lines after the present one cost at least in total, and what they can add to the order of each store.
    let mut rest: i64 = lines
        .iter()
        .filter_map(|line| options(*line).map(|(_, cost)| cost).min())
        .sum();
    let mut reach: Vec<i64> = vec![0; chosen.len()];
    for (store, cost) in lines.iter().flat_map(|line| options(*line)) {
        reach[store] += cost;
    }
    let mut most: i64 = lines
        .iter()
        .filter_map(|line| options(*line).map(|(_, cost)| cost).max())
        .sum();

    let mut is_complete = true;
    let mut layers = vec![vec![State {
        amounts: vec![0; chosen.len()],
        cost: 0,
        parent: 0,
        store: 0,
    }]];
    for line in &lines {
        rest -= options(*line).map(|(_, cost)| cost).min().unwrap_or(0);
        most -= options(*line).map(|(_, cost)| cost).max().unwrap_or(0);
        options(*line).for_each(|(store, cost)| reach[store] -= cost);
        // The fees that a state cannot avoid. None means that it cannot reach every minimum order.
        let fees = |amounts: &[i64]| -> Option<i64> {
            let (mut fees, mut short) = (0, 0);
            for ((amount, reach), store) in amounts.iter().zip(&reach).zip(chosen) {
                let rule = &stores[*store];
                let missing = (rule.minimum.0.max(1) - amount).max(0);
                if missing > *reach {
                    return None;
                }
                short += missing;
                if rule.free_from.is_none_or(|free| amount + reach < free.0) {
                    fees += rule.fee.0;
                }
            }
            (short <= most).then_some(fees)
        };
        let mut next: Vec<State> = Vec::new();
        let mut seen: HashMap<Vec<i64>, usize> = HashMap::new();
        for (parent, state) in layers[layers.len() - 1].iter().enumerate() {
            for (store, price) in options(*line) {
                let cost = state.cost + price;
                let mut amounts = state.amounts.clone();
                amounts[store] = (amounts[store] + price).min(caps[store]);
                if fees(&amounts).is_none_or(|fees| cost + rest + fees >= below) {
                    continue;
                }
                match seen.entry(amounts) {
                    Entry::Occupied(at) => {
                        let old = &mut next[*at.get()];
                        if cost < old.cost {
                            (old.cost, old.parent, old.store) = (cost, parent, store);
                        }
                    }
                    Entry::Vacant(at) => {
                        next.push(State {
                            amounts: at.key().clone(),
                            cost,
                            parent,
                            store,
                        });
                        at.insert(next.len() - 1);
                    }
                }
            }
        }
        if next.len() > limit {
            is_complete = false;
            next = keep_best(next, limit, &caps);
        }
        layers.push(next);
    }

    let last = &layers[layers.len() - 1];
    let finish = |state: &State| -> Option<i64> {
        let fees = chosen.iter().zip(&state.amounts).map(|(store, amount)| {
            (*amount > 0)
                .then(|| stores[*store].cost(Money(*amount)))
                .flatten()
                .map(|fee| fee.0)
        });
        Some(state.cost + fees.sum::<Option<i64>>()?)
    };
    let totals = last
        .iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, finish(s)?)))
        .filter(|(_, total)| *total < below);
    let Some((mut at, _)) = totals.min_by_key(|(_, total)| *total) else {
        return (None, is_complete);
    };
    let mut choice = vec![None; cart.len()];
    for (line, layer) in lines.iter().zip(&layers[1..]).rev() {
        choice[*line] = Some(chosen[layer[at].store]);
        at = layer[at].parent;
    }
    (plan(cart, stores, &choice), is_complete)
}

/// Keeps half of the states for a low cost, and half for being close to the limits of the stores.
fn keep_best(mut states: Vec<State>, limit: usize, caps: &[i64]) -> Vec<State> {
    states.sort_unstable_by_key(|state| state.cost);
    let mut far = states.split_off(limit / 2);
    let short = |s: &State| {
        s.amounts
            .iter()
            .zip(caps)
            .map(|(amount, cap)| cap - amount)
            .sum::<i64>()
    };
    far.sort_by_cached_key(|state| state.cost + short(state));
    far.truncate(limit - states.len());
    states.append(&mut far);
    states
}

/// One line of the cart: what it costs at each store. None means that the store does not have it.
pub type Costs = Vec<Option<Money>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// The position of the store in the list of deliveries.
    pub store: usize,
    /// The positions of the cart lines to buy there.
    pub lines: Vec<usize>,
    pub items: Money,
    pub delivery: Money,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub orders: Vec<Order>,
    /// The cart lines that none of these stores has.
    pub missing: Vec<usize>,
    pub total: Money,
    /// No cheaper split exists for these stores. False only when a huge cart had to stop early.
    pub proven: bool,
}

/// Makes the plan for a choice of store per line. None means that a store does not accept its order.
fn plan(cart: &[Costs], stores: &[Delivery], choice: &[Option<usize>]) -> Option<Plan> {
    let mut orders: Vec<Order> = Vec::new();
    let mut missing = Vec::new();
    for (line, store) in choice.iter().enumerate() {
        let Some(store) = *store else {
            missing.push(line);
            continue;
        };
        let cost = cart[line][store]?;
        match orders.iter_mut().find(|order| order.store == store) {
            Some(order) => {
                order.lines.push(line);
                order.items += cost;
            }
            None => orders.push(Order {
                store,
                lines: vec![line],
                items: cost,
                delivery: Money::ZERO,
            }),
        }
    }
    for order in &mut orders {
        order.delivery = stores[order.store].cost(order.items)?;
    }
    orders.sort_by_key(|order| order.store);
    let total = orders
        .iter()
        .map(|order| order.items + order.delivery)
        .sum();
    Some(Plan {
        orders,
        missing,
        total,
        proven: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delivery(fee: i64, minimum: i64, free_from: Option<i64>) -> Delivery {
        Delivery {
            fee: Money(fee),
            minimum: Money(minimum),
            free_from: free_from.map(Money),
            ..Delivery::default()
        }
    }

    #[test]
    fn charges_delivery_by_order_size() {
        let rule = delivery(990, 5000, Some(20000));
        assert_eq!(rule.cost(Money(4999)), None);
        assert_eq!(rule.cost(Money(5000)), Some(Money(990)));
        assert_eq!(rule.cost(Money(19999)), Some(Money(990)));
        assert_eq!(rule.cost(Money(20000)), Some(Money::ZERO));
    }

    fn costs(prices: &[i64]) -> Costs {
        prices
            .iter()
            .map(|price| (*price > 0).then_some(Money(*price)))
            .collect()
    }

    #[test]
    fn adds_up_a_plan_with_delivery() {
        let cart = [costs(&[1000, 900]), costs(&[500, 0]), costs(&[0, 0])];
        let stores = [delivery(990, 0, None), delivery(1099, 0, None)];
        let plan = plan(&cart, &stores, &[Some(1), Some(0), None]).unwrap();
        assert_eq!(plan.total, Money(900 + 1099 + 500 + 990));
        assert_eq!(plan.missing, [2]);
        assert_eq!(
            plan.orders
                .iter()
                .map(|o| (o.store, o.lines.clone()))
                .collect::<Vec<_>>(),
            [(0, vec![1]), (1, vec![0])]
        );
    }

    #[test]
    fn moves_a_line_to_reach_a_minimum_order() {
        // Alone, each line is cheapest at store 0 except the last. Store 1 accepts orders from R$ 20,00.
        let cart = [
            costs(&[1000, 1050]),
            costs(&[1000, 1300]),
            costs(&[5000, 1000]),
        ];
        let stores = [delivery(0, 0, None), delivery(0, 2000, None)];
        let plan = cheapest(&cart, &stores, &[0, 1], None).unwrap();
        assert_eq!((plan.total, plan.proven), (Money(1050 + 1000 + 1000), true));
        assert_eq!(plan.orders[1].lines, [0, 2]);
    }

    #[test]
    fn pays_more_for_an_item_to_get_free_delivery() {
        let cart = [costs(&[1000, 1100]), costs(&[0, 6900])];
        let stores = [delivery(990, 0, None), delivery(1500, 0, Some(8000))];
        assert_eq!(
            cheapest(&cart, &stores, &[1], None).unwrap().total,
            Money(8000)
        );
        // Both stores: R$ 10,00 + 9,90 and R$ 69,00 + 15,00.
        assert_eq!(
            cheapest(&cart, &stores, &[0, 1], None).unwrap().total,
            Money(1000 + 990 + 6900 + 1500)
        );
    }

    #[test]
    fn rejects_stores_that_do_not_accept_the_order() {
        let cart = [costs(&[1000, 900])];
        let stores = [delivery(0, 5000, None), delivery(0, 0, None)];
        assert_eq!(cheapest(&cart, &stores, &[0], None), None);
        assert_eq!(cheapest(&cart, &stores, &[0, 1], None), None);
        assert_eq!(
            cheapest(&cart, &stores, &[1], None).unwrap().total,
            Money(900)
        );
    }

    /// Tries every choice of store for every line.
    fn brute_force(cart: &[Costs], stores: &[Delivery], chosen: &[usize]) -> Option<Money> {
        let mut choices: Vec<Vec<Option<usize>>> = vec![vec![]];
        for line in cart {
            let mut options: Vec<Option<usize>> = chosen
                .iter()
                .filter(|s| line[**s].is_some())
                .map(|s| Some(*s))
                .collect();
            if options.is_empty() {
                options.push(None);
            }
            choices = choices
                .iter()
                .flat_map(|c| options.iter().map(move |o| [&c[..], &[*o]].concat()))
                .collect();
        }
        choices
            .iter()
            .filter_map(|choice| plan(cart, stores, choice))
            .filter(|plan| plan.orders.len() == chosen.len())
            .map(|plan| plan.total)
            .min()
    }

    /// Repeatable random numbers (xorshift).
    struct Random(u64);
    impl Random {
        fn below(&mut self, limit: i64) -> i64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit as u64) as i64
        }
    }

    fn random_case(
        random: &mut Random,
        lines: usize,
        stores: usize,
    ) -> (Vec<Costs>, Vec<Delivery>) {
        let cart = (0..lines)
            .map(|_| {
                let base = 200 + random.below(3000);
                (0..stores)
                    .map(|_| (random.below(5) > 0).then(|| Money(base + random.below(base / 2))))
                    .collect()
            })
            .collect();
        let stores = (0..stores)
            .map(|_| {
                let minimum = [0, 2000, 5000][random.below(3) as usize];
                let free = (random.below(3) == 0).then(|| minimum + 3000 + random.below(4000));
                delivery(random.below(2000), minimum, free)
            })
            .collect();
        (cart, stores)
    }

    #[test]
    fn finds_the_same_total_as_brute_force() {
        let mut random = Random(20261230);
        let mut accepted = 0;
        for case in 0..400 {
            let (cart, stores) = random_case(&mut random, 7, 3);
            for chosen in [&[0][..], &[1], &[0, 1], &[1, 2], &[0, 1, 2]] {
                let plan = cheapest(&cart, &stores, chosen, None);
                let expected = brute_force(&cart, &stores, chosen);
                assert_eq!(
                    plan.as_ref().map(|p| p.total),
                    expected,
                    "case {case}, stores {chosen:?}: {cart:?} {stores:?}"
                );
                accepted += usize::from(plan.is_some_and(|plan| plan.proven));
            }
        }
        assert!(accepted > 500, "only {accepted} cases had a plan");
    }

    #[test]
    fn leaves_out_only_combinations_that_cost_no_less_than_a_part_of_them() {
        let mut random = Random(31);
        let sets: Vec<Vec<usize>> = (1..16)
            .map(|set| (0..4).filter(|store| set >> store & 1 == 1).collect())
            .collect();
        for case in 0..150 {
            let (cart, stores) = random_case(&mut random, 6, 4);
            let has = |costs: &Costs, set: &[usize]| set.iter().any(|s| costs[*s].is_some());
            let known = sets.iter().map(|set| {
                let lines = cart.iter().filter(|costs| has(costs, set)).count();
                (set, lines, brute_force(&cart, &stores, set))
            });
            let known: Vec<_> = known.collect();
            let mut expected = Vec::new();
            for (set, lines, total) in &known {
                let mut parts = known
                    .iter()
                    .filter(|part| part.0 != *set && part.0.iter().all(|s| set.contains(s)));
                if let Some(total) = total
                    && !parts.any(|part| part.1 == *lines && part.2.is_some_and(|t| t <= *total))
                {
                    expected.push(((*set).clone(), *total));
                }
            }
            let found = compare(&cart, &stores).into_iter().map(|plan| {
                assert!(plan.proven);
                let stores: Vec<usize> = plan.orders.iter().map(|order| order.store).collect();
                (stores, plan.total)
            });
            let mut found: Vec<_> = found.collect();
            found.sort();
            expected.sort();
            assert_eq!(found, expected, "case {case}: {cart:?} {stores:?}");
        }
    }

    #[test]
    fn compares_each_store_alone_and_every_combination() {
        let cart = [costs(&[1000, 900]), costs(&[3000, 5000]), costs(&[0, 700])];
        let stores = [delivery(500, 0, None), delivery(300, 0, None)];
        let plans = compare(&cart, &stores);
        let summary: Vec<_> = plans
            .iter()
            .map(|p| {
                (
                    p.orders.iter().map(|o| o.store).collect::<Vec<_>>(),
                    p.missing.len(),
                    p.total.0,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (vec![0, 1], 0, 900 + 3000 + 700 + 800),
                (vec![1], 0, 6900),
                (vec![0], 1, 4500)
            ]
        );
        assert_eq!(compare(&[], &stores), []);
    }

    #[test]
    fn handles_a_large_cart() {
        let mut random = Random(7);
        let (cart, mut stores) = random_case(&mut random, 60, 6);
        stores[0].minimum = Money(20000);
        let start = std::time::Instant::now();
        let plans = compare(&cart, &stores);
        assert!(!plans.is_empty());
        eprintln!(
            "{} plans, {} proven, {:?}",
            plans.len(),
            plans.iter().filter(|p| p.proven).count(),
            start.elapsed()
        );
    }
}
