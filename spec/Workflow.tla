------------------------------ MODULE Workflow ------------------------------
(* One item of the list on its way to the payment, with stores that sell it.
   You approve a plan on the page, the tool fills the cart, and you pay on the website of the store.
   No store tells the tool about a payment. The tool sees only that its product left the cart.
   src/fill.rs has the run of the tool, src/approval.rs the approval, and src/placed.rs the memory. *)
EXTENDS Naturals

CONSTANTS
  Stores,
  Rare,       \* also the rare events: you use the website while the tool works, and a run stops early
  Remembers,  \* the tool remembers what it put into a cart. FALSE is a weaker design
  LooksFirst  \* the tool looks at every used cart before it changes one. FALSE looks only at the cart that it fills

VARIABLES
  listed,   \* the item is on the list
  plan,     \* the store where the plan buys it
  approved, \* you approved this plan
  result,   \* what the page says about each cart
  cart,     \* the carts that have the item
  placed,   \* the carts where the tool remembers it
  step,     \* what the tool does next
  paid      \* how often you paid for the item

vars == <<listed, plan, approved, result, cart, placed, step, paid>>
None == "none"
Nothing == [s \in Stores |-> None]

Init ==
  /\ listed = TRUE /\ plan \in Stores /\ approved = FALSE /\ result = Nothing
  /\ cart = {} /\ placed = {} /\ step = "idle" /\ paid = 0

-----------------------------------------------------------------------------
(* The page and the agent. While a cart fills, the page has no button to go back. *)

Approve ==
  /\ listed /\ ~approved /\ step = "idle"
  /\ approved' = TRUE /\ result' = Nothing /\ step' = "look"
  /\ UNCHANGED <<listed, plan, cart, placed, paid>>

Back ==
  /\ approved /\ step = "idle"
  /\ approved' = FALSE /\ result' = Nothing
  /\ UNCHANGED <<listed, plan, cart, placed, step, paid>>

\* A new price or quantity ends the approved too.
ChangePlan(s) ==
  /\ listed /\ step = "idle" /\ s # plan
  /\ plan' = s /\ approved' = FALSE /\ result' = Nothing
  /\ UNCHANGED <<listed, cart, placed, step, paid>>

\* You tell the truth. The item leaves the list, and nobody can approve it again.
SayPaid(s) ==
  /\ paid > 0 /\ s \in placed /\ s \notin cart /\ step = "idle"
  /\ listed' = FALSE /\ approved' = FALSE /\ result' = Nothing /\ placed' = placed \ {s}
  /\ UNCHANGED <<plan, cart, step, paid>>

SayNotPaid(s) ==
  /\ paid = 0 /\ approved /\ result[s] = "gone" /\ step = "idle"
  /\ placed' = placed \ {s} /\ result' = [result EXCEPT ![s] = None] /\ step' = "look"
  /\ UNCHANGED <<listed, plan, approved, cart, paid>>

\* The command of the agent goes on with an approved plan that has no result.
FillAgain ==
  /\ Rare /\ approved /\ step = "idle" /\ result[plan] \in {None, "gone"}
  /\ step' = "look"
  /\ UNCHANGED <<listed, plan, approved, result, cart, placed, paid>>

-----------------------------------------------------------------------------
(* The website of the store. *)

CanAct == Rare \/ step = "idle"

Pay(s) ==
  /\ CanAct /\ s \in cart
  /\ paid' = paid + 1 /\ cart' = cart \ {s}
  /\ UNCHANGED <<listed, plan, approved, result, placed, step>>

Empty(s) ==
  /\ CanAct /\ s \in cart
  /\ cart' = cart \ {s}
  /\ UNCHANGED <<listed, plan, approved, result, placed, step, paid>>

-----------------------------------------------------------------------------
(* The run of the tool. Each step reads one cart and changes it. A lock lets only one run work at a time.
   The second between the read and the change of one cart is not part of this model. Cart.tla has it. *)

Lost(s) == s \in placed /\ s \notin cart
Others == placed \ {plan}

Ask(lost) ==
  /\ result' = [s \in Stores |-> IF s \in lost THEN "gone" ELSE result[s]]
  /\ step' = "idle"
  /\ UNCHANGED <<listed, plan, approved, cart, placed, paid>>

Look ==
  /\ step = "look"
  /\ LET lost == {s \in placed : Lost(s)} IN
     IF LooksFirst /\ lost # {} THEN Ask(lost)
     ELSE step' = "change" /\ UNCHANGED <<listed, plan, approved, result, cart, placed, paid>>

TakeOut(s) ==
  /\ step = "change" /\ s \in Others
  /\ IF Lost(s) /\ LooksFirst THEN Ask({s})
     ELSE /\ cart' = cart \ {s} /\ placed' = placed \ {s}
          /\ UNCHANGED <<listed, plan, approved, result, step, paid>>

\* The store can take the item out although its answer never arrives. The run stops, so that no second cart gets it.
TakeOutFails(s) ==
  /\ step = "change" /\ s \in Others /\ ~Lost(s)
  /\ cart' \in {cart, cart \ {s}}
  /\ result' = [result EXCEPT ![s] = "failed"] /\ step' = "idle"
  /\ UNCHANGED <<listed, plan, approved, placed, paid>>

Fills ==
  /\ step = "change" /\ Others = {} /\ ~Lost(plan)
  /\ cart' = cart \cup {plan}
  /\ placed' = IF Remembers THEN placed \cup {plan} ELSE placed
  /\ result' = [result EXCEPT ![plan] = "done"] /\ step' = "idle"
  /\ UNCHANGED <<listed, plan, approved, paid>>

FindsNothing ==
  /\ step = "change" /\ Others = {} /\ Lost(plan)
  /\ Ask({plan})

Refused ==
  /\ step = "change" /\ Others = {} /\ ~Lost(plan) /\ plan \notin cart
  /\ result' = [result EXCEPT ![plan] = "failed"] /\ step' = "idle"
  /\ UNCHANGED <<listed, plan, approved, cart, placed, paid>>

\* The store can add the product although its answer never arrives.
AnswerLost ==
  /\ step = "change" /\ Others = {} /\ ~Lost(plan) /\ plan \notin cart
  /\ cart' \in {cart, cart \cup {plan}}
  /\ placed' = IF Remembers THEN placed \cup {plan} ELSE placed
  /\ result' = [result EXCEPT ![plan] = "failed"] /\ step' = "idle"
  /\ UNCHANGED <<listed, plan, approved, paid>>

StopsEarly ==
  /\ Rare /\ step # "idle"
  /\ step' = "idle"
  /\ UNCHANGED <<listed, plan, approved, result, cart, placed, paid>>

Tool == Look \/ (\E s \in Stores : TakeOut(s) \/ TakeOutFails(s)) \/ Fills \/ FindsNothing \/ Refused \/ AnswerLost
You == Approve \/ Back \/ \E s \in Stores : ChangePlan(s) \/ SayPaid(s) \/ SayNotPaid(s) \/ Pay(s) \/ Empty(s)
Over == ~listed /\ cart = {} /\ UNCHANGED vars

Next == Tool \/ You \/ FillAgain \/ StopsEarly \/ Over
Spec == Init /\ [][Next]_vars /\ WF_vars(Tool)

-----------------------------------------------------------------------------
\* You never pay twice for the same item.
NeverTwice == paid <= 1

\* When the page says that the cart is ready, no other cart still has the item.
NoForgottenCart == (approved /\ result[plan] = "done") => cart \subseteq {plan}

\* The item comes into a cart only after you approved this store.
OnlyApproved == [][\A s \in Stores : (s \in cart' \ cart) => (approved /\ plan = s)]_vars

\* The tool never says that an empty cart is ready.
ReadyIsTrue == [][(result'[plan] = "done" /\ result[plan] # "done") => plan \in cart']_vars

\* Every run comes to an end, so the page never waits forever.
RunsEnd == (step # "idle") ~> (step = "idle")
=============================================================================
