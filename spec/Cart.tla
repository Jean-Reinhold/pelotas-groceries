-------------------------------- MODULE Cart --------------------------------
(* Filling a cart of Treichel, while another run fills it too and the user changes it on the website.
   The store has no conditional write, so the cart can change between read, write and check.
   A run writes once and never repeats a write. When the answer gets lost, it reports a failure. *)
EXTENDS Store, FiniteSets

CONSTANTS
  Products, Runs, MaxQty,
  MinQty,    \* 0 for a product that leaves the cart, because the new plan does not have it. 1 for the others
  WebMoves,  \* website changes that fit between the read and the end of one run
  UseLock    \* a second run waits until the first one ends

VARIABLES
  cart,
  op,      \* the product and the quantity that each run has to set
  pc, result,
  seen,    \* the cart that each run read, forgotten when it ends
  lock,
  moves,   \* website changes since the last read
  webUsed, \* the website changed the cart at some time
  harm     \* changes of a product that the run was not asked to change

SameLimit(s) == MaxQty

Free == "free"
vars == <<cart, op, pc, seen, result, lock, moves, webUsed, harm>>

Line == [sku : Products, qty : 1..MaxQty]
Carts == {c \in UNION {[1..n -> Line] : n \in 0..Cardinality(Products)} :
            \A i, j \in DOMAIN c : i # j => c[i].sku # c[j].sku}
Ops == [sku : Products, n : MinQty..MaxQty]

Init ==
  /\ cart \in Carts
  /\ op \in [Runs -> Ops]
  /\ pc = [p \in Runs |-> "begin"]
  /\ seen = [p \in Runs |-> <<>>]
  /\ result = [p \in Runs |-> "none"]
  /\ lock = Free /\ moves = 0 /\ webUsed = FALSE /\ harm = {}

Read(p) ==
  /\ pc[p] = "begin"
  /\ UseLock => lock = Free
  /\ lock' = IF UseLock THEN p ELSE lock
  /\ seen' = [seen EXCEPT ![p] = cart]
  /\ pc' = [pc EXCEPT ![p] = "write"]
  /\ moves' = 0
  /\ UNCHANGED <<cart, op, result, webUsed, harm>>

Change(p, new) ==
  /\ cart' = new
  /\ harm' = IF \E s \in Products \ {op[p].sku} : Qty(new, s) # Qty(cart, s)
             THEN harm \cup {[run |-> p, raised |-> Raises(op[p], seen[p])]} ELSE harm

Write(p) ==
  /\ pc[p] = "write"
  /\ Change(p, Written(op[p], seen[p], cart))
  /\ pc' = [pc EXCEPT ![p] = "check"]
  /\ UNCHANGED <<op, seen, result, lock, moves, webUsed>>

End(p, verdict) ==
  /\ result' = [result EXCEPT ![p] = verdict]
  /\ pc' = [pc EXCEPT ![p] = "done"]
  /\ seen' = [seen EXCEPT ![p] = <<>>]
  /\ lock' = IF UseLock THEN Free ELSE lock

\* The store can process a request whose answer never arrives.
WriteLost(p) ==
  /\ pc[p] = "write"
  /\ Change(p, Written(op[p], seen[p], cart)) \/ Change(p, cart)
  /\ End(p, "failed")
  /\ UNCHANGED <<op, moves, webUsed>>

Check(p) ==
  /\ pc[p] = "check"
  /\ End(p, IF Succeeds(op[p], seen[p], cart) THEN "ok" ELSE "failed")
  /\ UNCHANGED <<cart, op, moves, webUsed, harm>>

Website ==
  /\ moves < WebMoves
  /\ \E p \in Runs : pc[p] # "done"
  /\ \/ \E i \in DOMAIN cart, q \in 0..MaxQty : cart' = Update(cart, i, q)
     \/ \E s \in Products, q \in 1..MaxQty : ~Has(cart, s) /\ cart' = Post(cart, s, q)
  /\ cart' # cart
  /\ moves' = moves + 1 /\ webUsed' = TRUE
  /\ UNCHANGED <<op, pc, seen, result, lock, harm>>

Finished == (\A p \in Runs : pc[p] = "done") /\ UNCHANGED vars

Next == Finished \/ Website \/ \E p \in Runs : Read(p) \/ Write(p) \/ WriteLost(p) \/ Check(p)
Spec == Init /\ [][Next]_vars /\ WF_vars(\E p \in Runs : Read(p) \/ Write(p) \/ Check(p))

-----------------------------------------------------------------------------
\* Adding to the cart never changes another product.
RaisesAreSafe == \A h \in harm : ~h.raised

\* A run that changed another product never reports success.
NoSilentHarm == \A h \in harm : result[h.run] # "ok"

\* Without website changes, no run changes another product.
AloneIsSafe == ~webUsed => harm = {}

\* Every run ends.
AllFinish == <>(\A p \in Runs : pc[p] = "done")
=============================================================================
