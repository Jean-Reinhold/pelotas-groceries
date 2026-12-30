//! Finds the cheapest way to buy a cart: at one store, or split over several stores.

use crate::money::Money;
use serde::{Deserialize, Serialize};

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
#[allow(dead_code)] // Used by the optimizer in the next change.
fn plan(
    cart: &[Costs],
    stores: &[Delivery],
    choice: &[Option<usize>],
    proven: bool,
) -> Option<Plan> {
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
        proven,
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
        let plan = plan(&cart, &stores, &[Some(1), Some(0), None], true).unwrap();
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
}
