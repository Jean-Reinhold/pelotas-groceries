//! Prices the cart at each store alone and at every combination of stores, with delivery.

use crate::{
    cart::{Choice, Line},
    db::Db,
    delivery,
    error::{Error, Result},
    money::Money,
    optimize::{self, Costs, Delivery},
    product::StoreId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Comparison {
    pub lines: Vec<Line>,
    /// The fee per store. A store without an entry has an unknown fee, which counts as zero.
    /// Its published minimum order still applies.
    pub deliveries: BTreeMap<StoreId, Delivery>,
    /// When the first delivery of each store arrives at the latest. A store without an entry shows no time.
    pub arrivals: BTreeMap<StoreId, String>,
    /// The stores whose club prices count.
    pub clubs: BTreeSet<StoreId>,
    /// Plans whose delivery fees are all known. The best plan comes first.
    pub plans: Vec<Plan>,
    /// Plans with an unknown delivery fee. Their total has no delivery for that store, so it is
    /// too low, and nobody can compare it with the plans above.
    pub incomplete: Vec<Plan>,
    /// Lines without a decision of the agent. The plans treat the product as missing at that store.
    pub undecided: Vec<Gap>,
    /// Lines whose product the store cannot sell in this quantity, or whose price is unknown.
    pub unavailable: Vec<Gap>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub line: i64,
    pub store: StoreId,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plan {
    pub orders: Vec<Order>,
    /// The IDs of the lines that none of these stores has.
    pub missing: Vec<i64>,
    pub total: Money,
    /// False when the delivery fee of a store is unknown. The real total is then higher.
    pub delivery_known: bool,
    pub proven: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub store: StoreId,
    pub lines: Vec<OrderLine>,
    pub items: Money,
    pub delivery: Option<Money>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderLine {
    pub line: i64,
    pub packs: u32,
    /// What one pack costs on average. A club price can have a limit, so the packs can differ.
    pub price: Money,
    pub total: Money,
}

/// The stores whose club prices this user pays: the clubs of the user, and the ones that are open to everybody.
pub fn active_clubs(db: &Db) -> Result<BTreeSet<StoreId>> {
    let mut clubs = db.clubs()?;
    clubs.extend(
        StoreId::ALL
            .into_iter()
            .filter(|store| store.club_is_open()),
    );
    Ok(clubs)
}

/// What a choice costs in total. None means that the user cannot buy it.
pub fn cost(choice: &Choice, clubs: &BTreeSet<StoreId>) -> Option<Money> {
    let product = choice.product.as_ref()?;
    let in_stock = product.max_quantity.is_none_or(|max| choice.packs <= max);
    product
        .total(clubs.contains(&product.store), choice.packs)
        .filter(|_| in_stock)
}

/// Gives every store without a fee the highest known one, so that an assumption never makes a store look cheap.
fn assume_fees(deliveries: &mut BTreeMap<StoreId, Delivery>) {
    let Some(fee) = deliveries.values().map(|delivery| delivery.fee).max() else {
        return;
    };
    for store in StoreId::ALL {
        deliveries.entry(store).or_insert_with(|| {
            let rule = delivery::published(store);
            Delivery {
                fee: fee.max(rule.fee),
                assumed: true,
                ..rule
            }
        });
    }
}

/// Lines with the same product become one product in the cart. A club limit, a bulk price and the stock count for all
/// of them together. None means that the store has too few.
fn price_together(
    ordered: &mut [OrderLine],
    choices: &BTreeMap<i64, &Choice>,
    clubs: &BTreeSet<StoreId>,
) -> Option<()> {
    let mut same: BTreeMap<&str, Vec<&mut OrderLine>> = BTreeMap::new();
    for line in ordered {
        let product = choices[&line.line].product.as_ref()?;
        same.entry(&product.sku).or_default().push(line);
    }
    for lines in same.into_values().filter(|lines| lines.len() > 1) {
        let mut packs: u32 = lines.iter().map(|line| line.packs).sum();
        let all = Choice {
            packs,
            ..choices[&lines[0].line].clone()
        };
        let mut total = cost(&all, clubs)?;
        for line in lines {
            // The last line gets the rest, so the lines add up to the total.
            line.total = Money(total.0 * i64::from(line.packs) / i64::from(packs));
            line.price = one(line.total, line.packs);
            total = total - line.total;
            packs -= line.packs;
        }
    }
    Some(())
}

/// What one pack costs on average.
fn one(total: Money, packs: u32) -> Money {
    let packs = i64::from(packs);
    Money((total.0 + packs / 2) / packs)
}

impl Comparison {
    pub fn new(
        lines: Vec<Line>,
        deliveries: BTreeMap<StoreId, Delivery>,
        clubs: BTreeSet<StoreId>,
    ) -> Comparison {
        // A store takes part when the agent looked at it for at least one line.
        let stores: Vec<StoreId> = lines
            .iter()
            .flat_map(|l| l.choices.keys().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (mut undecided, mut unavailable) = (Vec::new(), Vec::new());
        let costs: Vec<Costs> = lines
            .iter()
            .map(|line| {
                // A pick counts only while the store can sell the product.
                let can_sell = |store: &StoreId| {
                    line.choices
                        .get(store)
                        .and_then(|c| cost(c, &clubs))
                        .is_some()
                };
                let pick = line.pick.filter(can_sell);
                let at = |&store: &StoreId| {
                    let gap = Gap {
                        line: line.id,
                        store,
                    };
                    let Some(choice) = line.choices.get(&store) else {
                        undecided.push(gap);
                        return None;
                    };
                    let cost =
                        cost(choice, &clubs).filter(|_| pick.is_none_or(|pick| pick == store));
                    if pick.is_none() && cost.is_none() && choice.product.is_some() {
                        unavailable.push(gap);
                    }
                    cost
                };
                stores.iter().map(at).collect()
            })
            .collect();
        let rules: Vec<Delivery> = stores
            .iter()
            .map(|s| {
                deliveries
                    .get(s)
                    .copied()
                    .unwrap_or_else(|| delivery::published(*s))
            })
            .collect();
        let to_order = |order: &optimize::Order| {
            let store = stores[order.store];
            let choice = |i: &usize| (lines[*i].id, &lines[*i].choices[&store]);
            let choices: BTreeMap<i64, &Choice> = order.lines.iter().map(choice).collect();
            let order_line = |i: &usize| {
                let (line, choice) = choice(i);
                let total = costs[*i][order.store].unwrap_or_default();
                OrderLine {
                    line,
                    packs: choice.packs,
                    price: one(total, choice.packs),
                    total,
                }
            };
            let mut ordered: Vec<OrderLine> = order.lines.iter().map(order_line).collect();
            price_together(&mut ordered, &choices, &clubs)?;
            let items = ordered.iter().map(|line| line.total).sum();
            let delivery = rules[order.store].cost(items)?;
            Some(Order {
                store,
                lines: ordered,
                items,
                delivery: deliveries.contains_key(&store).then_some(delivery),
            })
        };
        let mut plans: Vec<Plan> = optimize::compare(&costs, &rules)
            .into_iter()
            .filter_map(|plan| {
                let orders: Vec<Order> = plan.orders.iter().map(to_order).collect::<Option<_>>()?;
                let cost = |order: &Order| order.items + order.delivery.unwrap_or_default();
                Some(Plan {
                    delivery_known: orders.iter().all(|order| order.delivery.is_some()),
                    missing: plan.missing.into_iter().map(|i| lines[i].id).collect(),
                    total: orders.iter().map(cost).sum(),
                    proven: plan.proven,
                    orders,
                })
            })
            .filter(|plan: &Plan| {
                // Nobody wants two deliveries of the same shop, and its website shows the cart of one branch only.
                let has = |store| plan.orders.iter().any(|order| order.store == store);
                !(has(StoreId::GuanabaraDomPedro) && has(StoreId::GuanabaraDAlmeida))
            })
            .collect();
        // Lines with the same product can cost less together than the optimizer knew.
        plans.sort_by_key(|plan| (plan.missing.len(), plan.total, plan.orders.len()));
        let (plans, incomplete) = plans.into_iter().partition(|plan| plan.delivery_known);
        Comparison {
            lines,
            deliveries,
            arrivals: BTreeMap::new(),
            clubs,
            plans,
            incomplete,
            undecided,
            unavailable,
        }
    }

    pub fn load(db: &Db) -> Result<Comparison> {
        let lines = db.lines()?;
        if lines.is_empty() {
            return Err(Error::input(
                "the cart is empty. Run: groceries add \"leite integral 1l:6\"",
            ));
        }
        let mut deliveries = db.deliveries()?;
        assume_fees(&mut deliveries);
        Ok(Comparison {
            arrivals: db.arrivals()?,
            ..Comparison::new(lines, deliveries, active_clubs(db)?)
        })
    }

    /// When the last order of a plan arrives. None when a store shows no time.
    pub fn arrives(&self, plan: &Plan) -> Option<&str> {
        let times = plan.orders.iter().map(|o| self.arrivals.get(&o.store));
        times
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .max()
            .map(String::as_str)
    }

    /// How many chosen products have a price that is older than a day. Prices often change every day.
    pub fn old_prices(&self, now: i64) -> usize {
        let choices = self.lines.iter().flat_map(|line| line.choices.values());
        choices
            .filter(|choice| choice.product.as_ref().is_some_and(|p| p.price.is_some()))
            .filter(|choice| now - choice.read_at > 24 * 3600)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::Product;

    fn choice(
        store: StoreId,
        price: i64,
        club: Option<i64>,
        packs: u32,
        max: Option<u32>,
    ) -> (StoreId, Choice) {
        let product = Product {
            price: Some(Money(price)),
            club_price: club.map(Money),
            max_quantity: max,
            // Products with the same price are the same product in these tests.
            ..Product::new(store, price.to_string(), "P", "")
        };
        (
            store,
            Choice {
                packs,
                product: Some(product),
                read_at: 0,
                note: None,
            },
        )
    }

    fn line(id: i64, choices: impl IntoIterator<Item = (StoreId, Choice)>) -> Line {
        Line {
            id,
            name: format!("line {id}"),
            label: None,
            quantity: 1,
            choices: choices.into_iter().collect(),
            pick: None,
        }
    }

    fn fee(cents: i64) -> Delivery {
        Delivery {
            fee: Money(cents),
            ..Delivery::default()
        }
    }

    #[test]
    fn compares_single_orders_with_a_split() {
        use StoreId::{Nicolini, Treichel};
        let lines = vec![
            line(
                1,
                [
                    choice(Treichel, 10000, None, 2, None),
                    choice(Nicolini, 50000, None, 1, None),
                ],
            ),
            line(
                2,
                [
                    choice(Treichel, 9000, None, 1, None),
                    choice(Nicolini, 3000, None, 1, None),
                ],
            ),
            line(3, [choice(Treichel, 400, None, 1, None)]),
        ];
        let minimum = Delivery {
            minimum: Money(20000),
            ..fee(990)
        };
        let result = Comparison::new(
            lines,
            [(Treichel, minimum), (Nicolini, fee(999))].into(),
            BTreeSet::new(),
        );
        let summary: Vec<_> = result
            .plans
            .iter()
            .map(|p| {
                (
                    p.orders.iter().map(|o| o.store).collect::<Vec<_>>(),
                    p.total.0,
                    p.missing.clone(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    vec![Treichel, Nicolini],
                    20000 + 400 + 990 + 3000 + 999,
                    vec![]
                ),
                (vec![Treichel], 20000 + 9000 + 400 + 990, vec![]),
                (vec![Nicolini], 53000 + 999, vec![3]),
            ]
        );
        assert_eq!(
            result.undecided,
            [Gap {
                line: 3,
                store: Nicolini
            }]
        );
        let order = &result.plans[0].orders[0];
        assert_eq!(
            (
                order.lines[0].packs,
                order.lines[0].price,
                order.lines[0].total
            ),
            (2, Money(10000), Money(20000))
        );
    }

    #[test]
    fn never_ranks_a_plan_with_an_unknown_delivery_fee() {
        let lines = vec![line(
            1,
            [
                choice(StoreId::Peruzzo, 100, None, 1, None),
                choice(StoreId::Nicolini, 5000, None, 1, None),
            ],
        )];
        let result = Comparison::new(
            lines,
            [(StoreId::Nicolini, fee(999))].into(),
            BTreeSet::new(),
        );
        let stores = |plans: &[Plan]| plans.iter().map(|p| p.orders[0].store).collect::<Vec<_>>();
        assert_eq!(stores(&result.plans), [StoreId::Nicolini]);
        assert_eq!(stores(&result.incomplete), [StoreId::Peruzzo]);
        assert_eq!(result.incomplete[0].orders[0].delivery, None);
    }

    #[test]
    fn uses_the_club_price_only_for_members() {
        let lines = vec![line(1, [choice(StoreId::Peruzzo, 398, Some(349), 1, None)])];
        let total = |clubs: BTreeSet<StoreId>| {
            Comparison::new(lines.clone(), [(StoreId::Peruzzo, fee(0))].into(), clubs).plans[0]
                .total
        };
        assert_eq!(total(BTreeSet::new()), Money(398));
        assert_eq!(total([StoreId::Nicolini].into()), Money(398));
        assert_eq!(total([StoreId::Peruzzo].into()), Money(349));
    }

    #[test]
    fn reports_a_product_with_too_little_stock() {
        // Above the minimum order of Treichel.
        let lines = vec![line(
            1,
            [
                choice(StoreId::Peruzzo, 398, None, 6, Some(5)),
                choice(StoreId::Treichel, 5000, None, 6, Some(6)),
            ],
        )];
        let result = Comparison::new(
            lines,
            [(StoreId::Treichel, fee(990))].into(),
            BTreeSet::new(),
        );
        assert_eq!(
            result.unavailable,
            [Gap {
                line: 1,
                store: StoreId::Peruzzo
            }]
        );
        assert_eq!(result.plans[0].orders[0].store, StoreId::Treichel);
    }

    #[test]
    fn buys_a_picked_item_at_its_store_while_it_is_sold_there() {
        use StoreId::{Nicolini, Treichel};
        let fees = || [(Treichel, fee(0)), (Nicolini, fee(0))].into();
        let mut picked = line(
            1,
            [
                choice(Treichel, 100, None, 1, None),
                choice(Nicolini, 900, None, 1, None),
            ],
        );
        picked.pick = Some(Nicolini);
        let result = Comparison::new(vec![picked.clone()], fees(), BTreeSet::new());
        assert_eq!(
            (result.plans[0].orders[0].store, result.plans[0].total),
            (Nicolini, Money(900))
        );
        assert_eq!(result.unavailable, []);

        picked.choices.insert(
            Nicolini,
            Choice {
                packs: 1,
                product: None,
                read_at: 0,
                note: None,
            },
        );
        let result = Comparison::new(vec![picked], fees(), BTreeSet::new());
        assert_eq!(result.plans[0].orders[0].store, Treichel);
    }

    #[test]
    fn never_splits_an_order_between_the_branches_of_guanabara() {
        use StoreId::{GuanabaraDAlmeida, GuanabaraDomPedro, Nicolini};
        let stores = [GuanabaraDomPedro, GuanabaraDAlmeida, Nicolini];
        // Each line is cheaper at another store, so a split over all three would cost least.
        let lines = (1..=3)
            .map(|id| {
                let price = |at: usize| if at + 1 == id { 8000 } else { 9500 };
                let choices = (0..3).map(|at| choice(stores[at], price(at), None, 1, None));
                line(id as i64, choices)
            })
            .collect();
        let result = Comparison::new(lines, stores.map(|s| (s, fee(0))).into(), BTreeSet::new());
        let both = |p: &Plan| p.orders.iter().filter(|o| o.store != Nicolini).count() == 2;
        assert_eq!(result.plans.len(), 5);
        assert!(!result.plans.iter().any(both));
    }

    #[test]
    fn counts_a_club_limit_and_the_stock_for_all_lines_with_the_same_product() {
        let total = |limit, stock| {
            let lines = [1, 2].map(|id| {
                let (store, mut choice) = choice(StoreId::Peruzzo, 500, Some(400), 2, Some(stock));
                choice.product.as_mut().unwrap().club_limit = Some(limit);
                line(id, [(store, choice)])
            });
            let (fees, clubs) = ([(StoreId::Peruzzo, fee(0))], [StoreId::Peruzzo]);
            let result = Comparison::new(lines.to_vec(), fees.into(), clubs.into());
            let plan = result.plans.into_iter().next()?;
            let lines: Vec<i64> = plan.orders[0].lines.iter().map(|l| l.total.0).collect();
            assert_eq!(lines.iter().sum::<i64>(), plan.total.0);
            Some(plan.total)
        };
        assert_eq!(total(4, 4), Some(Money(1600)));
        assert_eq!(total(3, 4), Some(Money(1700)));
        assert_eq!(total(4, 3), None);
    }

    #[test]
    fn assumes_the_highest_known_fee() {
        let mut fees = BTreeMap::new();
        assume_fees(&mut fees);
        assert!(fees.is_empty());
        fees = [
            (StoreId::Treichel, fee(990)),
            (StoreId::Nicolini, fee(1099)),
        ]
        .into();
        assume_fees(&mut fees);
        assert_eq!(
            (
                fees[&StoreId::Treichel].fee,
                fees[&StoreId::Treichel].assumed
            ),
            (Money(990), false)
        );
        let guess = fees[&StoreId::GuanabaraDomPedro];
        assert_eq!(
            (guess.fee, guess.minimum, guess.assumed),
            (Money(1099), Money(5000), true)
        );
        // Stok Center publishes a higher fee for its fast delivery.
        assert_eq!(fees[&StoreId::StokCenter].fee, Money(1490));
    }

    #[test]
    fn a_plan_arrives_with_its_last_order() {
        use StoreId::{Nicolini, Treichel};
        let lines = vec![
            line(1, [choice(Treichel, 100, None, 1, None)]),
            line(2, [choice(Nicolini, 100, None, 1, None)]),
        ];
        let fees = [(Treichel, fee(0)), (Nicolini, fee(0))].into();
        let mut result = Comparison::new(lines, fees, BTreeSet::new());
        let both = result.plans[0].clone();
        assert_eq!(both.orders.len(), 2);
        result.arrivals = [(Treichel, "2099-01-02T12:00".into())].into();
        assert_eq!(result.arrives(&both), None);
        result.arrivals.insert(Nicolini, "2099-01-01T20:00".into());
        assert_eq!(result.arrives(&both), Some("2099-01-02T12:00"));
    }

    #[test]
    fn counts_the_prices_that_are_older_than_a_day() {
        let mut item = line(
            1,
            [StoreId::Treichel, StoreId::Nicolini].map(|s| choice(s, 500, None, 1, None)),
        );
        item.choices.get_mut(&StoreId::Treichel).unwrap().read_at = 100_000;
        let result = Comparison::new(vec![item], BTreeMap::new(), BTreeSet::new());
        assert_eq!(result.old_prices(100_000 + 3600), 1);
        assert_eq!(result.old_prices(100_000 + 25 * 3600), 2);
    }
}
