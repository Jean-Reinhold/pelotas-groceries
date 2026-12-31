//! Walks the real code through every order of events with one item and two stores, and compares it with the state chart
//! in docs/workflow.md, which TLC draws from spec/Workflow.tla.
//!
//! The code must not do a step that the chart does not have, and the chart must not have a step that the code cannot do.
//! So the model describes the code, and what TLC proves about the model counts for the code.

use groceries::{
    approval::FillState,
    compare::Comparison,
    db::Db,
    error::{Error, Result},
    fill::{self, Cart, Held, HeldItems},
    money::Money,
    product::{Product, StoreId},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write,
    rc::Rc,
};

const STORES: [StoreId; 2] = [StoreId::Nicolini, StoreId::Peruzzo];
const SKU: &str = "7";

/// How the stores answer a change during one run.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Yes,
    No,
    /// The change happens, and the answer never arrives.
    LostAfterChange,
    LostBeforeChange,
    /// The store says yes and does nothing.
    Ignores,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Approve,
    Back,
    Choose(StoreId),
    Run(Answer),
    /// The user pays or empties a cart just before the tool reads a cart for the nth time in this run.
    RunWhile {
        reads: u32,
        store: StoreId,
        pays: bool,
    },
    Pay(StoreId),
    Empty(StoreId),
    SayPaid(StoreId),
    SayNotPaid(StoreId),
}

/// The carts of the stores that have the item, and the user who pays.
#[derive(Default)]
struct Websites {
    carts: BTreeSet<StoreId>,
    paid: u32,
    /// What the user does during the run, after this many reads.
    plan: Option<(u32, StoreId, bool)>,
}

impl Websites {
    /// The item leaves the cart.
    fn leave(&mut self, store: StoreId, pays: bool) -> bool {
        let was_there = self.carts.remove(&store);
        self.paid += u32::from(was_there && pays);
        was_there
    }
}

struct World {
    db: Db,
    line: i64,
    websites: Rc<RefCell<Websites>>,
}

struct FakeCart {
    store: StoreId,
    answer: Answer,
    websites: Rc<RefCell<Websites>>,
}

impl Cart for FakeCart {
    fn read(&mut self) -> Result<HeldItems> {
        let held = Held {
            amount: 1000,
            total: Money(500),
        };
        let mut websites = self.websites.borrow_mut();
        match websites.plan {
            Some((0, store, pays)) => {
                websites.leave(store, pays);
                websites.plan = None;
            }
            Some((reads, store, pays)) => websites.plan = Some((reads - 1, store, pays)),
            None => {}
        }
        let has_it = websites.carts.contains(&self.store);
        Ok(has_it.then(|| (SKU.into(), held)).into_iter().collect())
    }

    fn change(&mut self, _: &str, _: i64, want: i64) -> Result<()> {
        if self.answer == Answer::No {
            return Err(Error::data("the store does not sell it now"));
        }
        if !matches!(self.answer, Answer::LostBeforeChange | Answer::Ignores) {
            let carts = &mut self.websites.borrow_mut().carts;
            if want > 0 {
                carts.insert(self.store);
            } else {
                carts.remove(&self.store);
            }
        }
        if matches!(self.answer, Answer::Yes | Answer::Ignores) {
            return Ok(());
        }
        Err(Error::Network {
            host: "store.example".into(),
            reason: "timeout".into(),
        })
    }
}

impl World {
    fn new() -> World {
        let db = Db::in_memory().unwrap();
        let line = db.add_line("leite 1l", 1).unwrap();
        for store in STORES {
            let product = Product {
                price: Some(Money(500)),
                ..Product::new(store, SKU, "LEITE 1L", "")
            };
            db.choose(line, store, Some(&product), 1, None).unwrap();
            db.set_delivery(store, &Default::default()).unwrap();
        }
        db.pick(line, Some(STORES[0])).unwrap();
        World {
            db,
            line,
            websites: Rc::default(),
        }
    }

    fn carts(&self) -> BTreeSet<StoreId> {
        self.websites.borrow().carts.clone()
    }

    fn paid(&self) -> u32 {
        self.websites.borrow().paid
    }

    fn after(events: &[Event]) -> World {
        let mut world = World::new();
        for event in events {
            world.apply(*event);
        }
        world
    }

    fn plan(&self) -> Option<StoreId> {
        self.db.lines().unwrap().first()?.pick
    }

    fn is_approved(&self) -> bool {
        self.db.approved().unwrap().is_some()
    }

    fn has(&self, state: FillState) -> bool {
        let fills = self.db.fills().unwrap();
        self.is_approved() && fills.values().any(|fill| fill.state == state)
    }

    fn works(&self) -> bool {
        let stopped = self.has(FillState::Gone) || self.has(FillState::Failed);
        self.db.waits_for_fill().unwrap() && !stopped
    }

    /// What the page, the agent and the websites let the user do now. RARE adds what the chart leaves out: the user acts
    /// on a website while the tool works.
    fn events(&self, rare: bool) -> Vec<Event> {
        use Answer::{Ignores, LostAfterChange, LostBeforeChange, No, Yes};
        if self.works() {
            let mut events = [Yes, No, Ignores, LostAfterChange, LostBeforeChange]
                .map(Event::Run)
                .to_vec();
            for reads in (0..5).filter(|_| rare) {
                for store in STORES {
                    let act = |pays| Event::RunWhile { reads, store, pays };
                    events.extend([true, false].map(act));
                }
            }
            return events;
        }
        let mut events = Vec::new();
        if let Some(plan) = self.plan() {
            events.push(if self.is_approved() {
                Event::Back
            } else {
                Event::Approve
            });
            let others = STORES.into_iter().filter(|store| *store != plan);
            events.extend(others.map(Event::Choose));
        }
        let fills = self.db.fills().unwrap();
        for store in STORES {
            if self.carts().contains(&store) {
                events.extend([Event::Pay(store), Event::Empty(store)]);
            } else if self.paid() > 0 && !self.db.placed(store).unwrap().is_empty() {
                events.push(Event::SayPaid(store));
            }
            let asks = fills
                .get(&store)
                .is_some_and(|fill| fill.state == FillState::Gone);
            if asks && self.paid() == 0 {
                events.push(Event::SayNotPaid(store));
            }
        }
        events
    }

    /// Does what the page, the command or the user does.
    fn apply(&mut self, event: Event) {
        match event {
            Event::Approve => {
                let stores = [self.plan().unwrap()];
                let comparison = Comparison::load(&self.db).unwrap();
                let total = comparison.plan_for(&stores).unwrap().total.0;
                self.db.approve(&stores, total).unwrap();
            }
            Event::Back => self.db.revoke().unwrap(),
            Event::Choose(store) => self.db.pick(self.line, Some(store)).unwrap(),
            Event::Run(answer) => self.run(answer),
            Event::RunWhile { reads, store, pays } => {
                self.websites.borrow_mut().plan = Some((reads, store, pays));
                self.run(Answer::Yes);
                self.websites.borrow_mut().plan = None;
            }
            Event::Pay(store) => assert!(self.websites.borrow_mut().leave(store, true)),
            Event::Empty(store) => assert!(self.websites.borrow_mut().leave(store, false)),
            Event::SayPaid(store) => self.db.paid(store).unwrap(),
            Event::SayNotPaid(store) => self.db.forget_cart(store).unwrap(),
        }
        // The page asks for the state every two seconds.
        self.is_approved();
    }

    fn run(&self, answer: Answer) {
        let plan = self.db.approved().unwrap().unwrap();
        let open = |store| -> Result<Box<dyn Cart>> {
            Ok(Box::new(FakeCart {
                store,
                answer,
                websites: self.websites.clone(),
            }))
        };
        fill::run(&self.db, &plan, &open).unwrap();
    }

    /// The words of the state chart, as in spec/Workflow.view.mjs.
    fn state(&self) -> &'static str {
        let Some(plan) = self.plan() else {
            return "Paid, and off the list";
        };
        let carts = self.carts();
        if self.works() {
            "The tool works on the carts"
        } else if self.has(FillState::Gone) {
            "The page asks whether you paid"
        } else if self.has(FillState::Failed) {
            "The page says that a cart is not ready"
        } else if self.paid() > 0 {
            "Paid, and the page does not know it"
        } else if self.is_approved() && carts.iter().any(|store| *store != plan) {
            "The cart is ready, and an old one still has the item"
        } else if self.is_approved() {
            if carts.is_empty() {
                "You emptied the cart"
            } else {
                "The cart is ready"
            }
        } else if carts.is_empty() {
            "On the list"
        } else {
            "On the list, and still in a cart"
        }
    }

    fn words(&self, event: Event) -> &'static str {
        match event {
            Event::Approve => "you approve the plan",
            Event::Back => "you go back",
            Event::Choose(_) => "you choose another store",
            Event::Pay(_) => "you pay on the website",
            Event::Empty(_) => "you empty the cart on the website",
            Event::SayPaid(_) => "you say that you paid",
            Event::SayNotPaid(_) => "you say that you did not pay",
            Event::RunWhile { pays: true, .. } => "you pay while the tool works",
            Event::RunWhile { .. } => "you empty a cart while the tool works",
            Event::Run(_) if self.has(FillState::Gone) => "the tool finds its product gone",
            Event::Run(_) if !self.has(FillState::Failed) => "the tool fills the cart",
            Event::Run(Answer::No | Answer::Ignores) => "the store refuses the change",
            Event::Run(_) => "the store does not answer",
        }
    }

    /// Everything that decides what can happen next.
    fn key(&self) -> String {
        let fills = self.db.fills().unwrap();
        let fills: Vec<_> = fills
            .iter()
            .map(|(store, fill)| (store, fill.state))
            .collect();
        let placed = self.db.stores_with_placed().unwrap();
        let (plan, approved) = (self.plan(), self.is_approved());
        let (carts, paid) = (self.carts(), self.paid());
        format!("{plan:?} {approved} {fills:?} {carts:?} {placed:?} {paid}")
    }
}

type Arrow = (String, String, String);

/// Finds every state of the code, the one with the fewest events first. Returns the steps between them.
fn walk(rare: bool) -> BTreeSet<Arrow> {
    let mut seen = BTreeSet::from([World::new().key()]);
    let mut open = VecDeque::from([Vec::new()]);
    let mut arrows = BTreeSet::new();
    while let Some(path) = open.pop_front() {
        let from = World::after(&path);
        for event in from.events(rare) {
            let path = [&path[..], &[event]].concat();
            let to = World::after(&path);
            check(&path, &from, event, &to);
            if from.state() != to.state() {
                arrows.insert((
                    from.state().into(),
                    to.words(event).into(),
                    to.state().into(),
                ));
            }
            if seen.insert(to.key()) {
                open.push_back(path);
            }
        }
    }
    arrows
}

/// The rules of the model, for one step of the code.
fn check(path: &[Event], from: &World, event: Event, to: &World) {
    let (before, now) = (from.carts(), to.carts());
    let runs = matches!(event, Event::Run(_) | Event::RunWhile { .. });
    let rules = [
        ("you never pay twice", to.paid() <= 1),
        ("no two carts have the item", now.len() <= 1),
        (
            "the item comes into a cart only after you approved that store",
            now.is_subset(&before) || runs && now.iter().eq(from.plan().iter()),
        ),
        (
            "the tool never says that an empty cart is ready",
            !matches!(event, Event::Run(_)) || !to.has(FillState::Done) || !now.is_empty(),
        ),
        ("every run ends", !runs || !to.works()),
    ];
    for (rule, holds) in rules {
        assert!(holds, "broken rule: {rule}\n\n{}", draw(path));
    }
}

/// The shortest way to a bug, as a chart for GitHub.
fn draw(path: &[Event]) -> String {
    let mut chart = String::from("```mermaid\nstateDiagram-v2\n  s0: On the list\n  [*] --> s0\n");
    for (i, event) in path.iter().enumerate() {
        let world = World::after(&path[..=i]);
        let next = i + 1;
        writeln!(chart, "  s{next}: {}", world.state()).unwrap();
        writeln!(chart, "  s{i} --> s{next}: {next}. {}", world.words(*event)).unwrap();
    }
    write!(
        chart,
        "  classDef broken fill:#ffecee,stroke:#e72e3b,color:#cd2834\n  class s{} broken\n```",
        path.len()
    )
    .unwrap();
    // The workflow of GitHub puts this file on its page.
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/target/state-chart");
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(format!("{folder}/failure.md"), &chart).unwrap();
    chart
}

/// The arrows of the first chart in docs/workflow.md.
fn read_chart() -> BTreeSet<Arrow> {
    let text = include_str!("../docs/workflow.md");
    let chart = text.split("```").nth(1).expect("the file has a chart");
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    let mut arrows = BTreeSet::new();
    for line in chart.lines().map(str::trim) {
        let Some((left, words)) = line.split_once(": ") else {
            continue;
        };
        if let Some((from, to)) = left.split_once(" --> ") {
            // One arrow can stand for several steps.
            for words in words.split(" or ") {
                let name = |id| names[id].clone();
                arrows.insert((name(from), words.to_string(), name(to)));
            }
        } else {
            names.insert(left, words.to_string());
        }
    }
    arrows
}

#[test]
fn the_code_does_exactly_the_steps_of_the_state_chart() {
    let (code, chart) = (walk(false), read_chart());
    let list = |arrows: Vec<&Arrow>| -> String {
        let lines = arrows
            .iter()
            .map(|(from, words, to)| format!("  {from} --{words}--> {to}\n"));
        lines.collect()
    };
    assert!(
        code == chart,
        "only the code does this:\n{}only the chart has this:\n{}",
        list(code.difference(&chart).collect()),
        list(chart.difference(&code).collect())
    );
    assert!(code.len() > 20, "the chart has only {} arrows", code.len());
}

/// The chart leaves these events out, because they need a second that nobody hits on purpose. The rules hold anyway.
#[test]
fn the_rules_hold_when_the_user_pays_while_the_tool_works() {
    let arrows = walk(true);
    let words = "you pay while the tool works";
    assert!(arrows.iter().any(|(_, event, _)| event == words));
}
