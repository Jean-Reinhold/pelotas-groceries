# From the list to the payment

This chart follows one item of your list. You approve a plan on the page, the tool fills the cart, and you pay on the website of the store. No store tells the tool about your payment. It sees only that its product left the cart.

<!-- chart: workflow -->
```mermaid
---
title: "One item, from the list to the payment"
---
stateDiagram-v2
  state "Legend" as legend {
    lg0: the tool
    lg1: you
    lg2: a question
    lg3: over
  }
  class lg0 purple
  class lg1 blue
  class lg2 yellow
  class lg3 teal
  s0: On the list
  s1: The tool works on the carts
  s2: The cart is ready
  s3: The page says that a cart is not ready
  s4: On the list, and still in a cart
  s5: You emptied the cart
  s6: Paid, and the page does not know it
  s7: Paid, and off the list
  s8: The page asks whether you paid
  [*] --> s0
  s0 --> s1: you approve the plan
  s1 --> s2: the tool fills the cart
  s1 --> s3: the store does not answer or the store refuses the change
  s2 --> s4: you go back or you choose another store
  s2 --> s5: you empty the cart on the website
  s2 --> s6: you pay on the website
  s3 --> s4: you go back or you choose another store
  s3 --> s0: you go back or you choose another store
  s4 --> s0: you empty the cart on the website
  s4 --> s6: you pay on the website
  s4 --> s1: you approve the plan
  s5 --> s0: you go back or you choose another store
  s6 --> s7: you say that you paid
  s3 --> s7: you say that you paid
  s3 --> s6: you go back or you choose another store
  s6 --> s1: you approve the plan
  s1 --> s8: the tool finds its product gone
  s8 --> s1: you say that you did not pay
  s8 --> s0: you go back or you choose another store
  s8 --> s7: you say that you paid
  s8 --> s6: you go back or you choose another store
  class s0 blue
  class s1 purple
  class s2 blue
  class s3 blue
  class s4 blue
  class s5 blue
  class s6 blue
  class s7 teal
  class s8 yellow
  classDef blue fill:#c3e0ff,stroke:#5b8fc7,color:#1c1c1c
  classDef purple fill:#e3d5ff,stroke:#8b6cc9,color:#1c1c1c
  classDef yellow fill:#f5e1ae,stroke:#b98a1f,color:#1c1c1c
  classDef teal fill:#bfe3df,stroke:#3f9188,color:#1c1c1c
```
<!-- end of the chart -->

These rules hold in every order of events, also when a store does not answer, when a run stops early, and when you use the website while the tool works:

- You never pay twice for the same item.
- When the page says that the cart is ready, no other cart still has the item.
- The item comes into a cart only after you approved that store.
- The page never says that an empty cart is ready.
- Every run ends, so the page never waits forever.

You have to tell the truth when the page asks whether you paid.

## What went wrong before

Until December 2026, the tool did not remember what it had put into a cart. The chart shows the shortest way to each of the two bugs.

<!-- chart: old-design -->
```mermaid
---
title: "One item, from the list to the payment"
---
stateDiagram-v2
  state "Legend" as legend {
    lg0: the tool
    lg1: you
    lg2: Breaks NeverTwice or NoForgottenCart
    lg3: Path to the NeverTwice or NoForgottenCart bug
  }
  class lg0 purple
  class lg1 blue
  class lg2 breaks
  class lg3 bugPath
  s0: On the list
  s1: The tool works on the carts
  s2: The cart is ready
  s3: On the list, and still in a cart
  s4: Paid, and the page does not know it
  s5: The cart is ready, and an old one still has the item
  s6: Paid twice
  [*] --> s0
  s0 --> s1: you approve the plan
  s1 --> s1: the tool looks at the carts
  s1 --> s2: the tool fills the cart
  s2 --> s3: you go back or you choose another store
  s3 --> s4: you pay on the website
  s3 --> s1: you approve the plan
  s4 --> s1: you approve the plan
  s1 --> s5: the tool fills the cart
  s1 --> s4: the tool fills the cart
  s4 --> s6: you pay on the website
  classDef breaks fill:#ffecee,stroke:#e72e3b,stroke-width:2.5px,color:#cd2834
  class s0 blue
  class s0 bugPath
  class s1 purple
  class s1 bugPath
  class s2 blue
  class s2 bugPath
  class s3 blue
  class s3 bugPath
  class s4 blue
  class s4 bugPath
  class s5 blue
  class s5 breaks
  class s5 bugPath
  class s6 blue
  class s6 breaks
  class s6 bugPath
  classDef blue fill:#c3e0ff,stroke:#5b8fc7,color:#1c1c1c
  classDef purple fill:#e3d5ff,stroke:#8b6cc9,color:#1c1c1c
  classDef yellow fill:#f5e1ae,stroke:#b98a1f,color:#1c1c1c
  classDef teal fill:#bfe3df,stroke:#3f9188,color:#1c1c1c
```
<!-- end of the chart -->

## Where the chart comes from

[spec/Workflow.tla](../spec/Workflow.tla) is a model in TLA+. TLC checks it in every order of events, and the [statechart](https://github.com/backnotprop/pstack/tree/main/skills/statechart) command of pstack draws it here. [tests/states.rs](../tests/states.rs) then walks the real code through the same events. It fails when the code can do a step that the chart does not have, and when the chart has a step that the code cannot do.

```bash
spec/check.sh             # checks the design, and that the model finds the bugs of weaker designs
spec/chart.sh             # draws the charts above again
cargo test --test states  # compares the code with the first chart
```

You need Java 11 and Node 22.18, or later versions. The scripts download TLC and statechart once.
