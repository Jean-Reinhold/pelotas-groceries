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
}
