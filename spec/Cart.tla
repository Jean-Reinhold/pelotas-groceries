-------------------------------- MODULE Cart --------------------------------
(* The cart commands of lib/treichel.sh, with several commands running at once,
   the user changing the same cart on the website, and responses that get lost.
   The store has no conditional write, so the cart can change between read and write. *)
EXTENDS Store, FiniteSets

CONSTANTS
  Skus, Commands, MaxQty,
  WebMoves,   \* website changes that fit between the read and the end of one command
  UseLock     \* commands wait for each other

VARIABLES
  cart,    \* sequence of [sku, qty], in the order of the website
  start,   \* the cart at the beginning, forgotten after a website change
  op,      \* what each command has to do
  pc, result,
  seen,    \* the cart that each command read, forgotten when it ends
  lock,
  moves,   \* website changes since the last read
  webUsed, \* the website changed the cart at some time
  harm     \* commands that changed a SKU that they were not asked to change

SameLimit(s) == MaxQty

vars == <<cart, start, op, pc, seen, result, lock, moves, webUsed, harm>>
Free == "free"

Line == [sku : Skus, qty : 1..MaxQty]
Carts == {c \in UNION {[1..n -> Line] : n \in 0..Cardinality(Skus)} :
            \A i, j \in DOMAIN c : i # j => c[i].sku # c[j].sku}
Ops == [kind : {"add"}, sku : Skus, n : 1..MaxQty] \cup [kind : {"set"}, sku : Skus, n : 0..MaxQty]

Init ==
  /\ cart \in Carts /\ start = cart
  /\ op \in [Commands -> Ops]
  /\ pc = [p \in Commands |-> "begin"]
  /\ seen = [p \in Commands |-> <<>>]
  /\ result = [p \in Commands |-> "none"]
  /\ lock = Free /\ moves = 0 /\ webUsed = FALSE /\ harm = {}

Read(p) ==
  /\ pc[p] = "begin"
  /\ UseLock => lock = Free
  /\ lock' = IF UseLock THEN p ELSE lock
  /\ seen' = [seen EXCEPT ![p] = cart]
  /\ pc' = [pc EXCEPT ![p] = "write"]
  /\ moves' = 0
  /\ UNCHANGED <<cart, start, op, result, webUsed, harm>>

Finish(p, response) ==
  /\ result' = [result EXCEPT ![p] = IF Succeeds(op[p], seen[p], response) THEN "ok" ELSE "failed"]
  /\ pc' = [pc EXCEPT ![p] = "done"]
  /\ seen' = [seen EXCEPT ![p] = <<>>]
  /\ lock' = IF UseLock THEN Free ELSE lock

Change(p, new) ==
  /\ cart' = new
  /\ harm' = IF \E s \in Skus \ {op[p].sku} : Qty(new, s) # Qty(cart, s) THEN harm \cup {p} ELSE harm

Write(p) ==
  /\ pc[p] = "write"
  /\ Change(p, Written(op[p], seen[p], cart))
  /\ Finish(p, Written(op[p], seen[p], cart))
  /\ UNCHANGED <<start, op, moves, webUsed>>

\* The store can process a request whose response never arrives.
WriteLost(p) ==
  /\ pc[p] = "write"
  /\ Change(p, Written(op[p], seen[p], cart)) \/ Change(p, cart)
  /\ pc' = [pc EXCEPT ![p] = "reread"]
  /\ UNCHANGED <<start, op, seen, result, lock, moves, webUsed>>

\* The command reads the cart again. It does not send the change again.
Reread(p) ==
  /\ pc[p] = "reread"
  /\ Finish(p, cart)
  /\ UNCHANGED <<cart, start, op, moves, webUsed, harm>>

Website ==
  /\ moves < WebMoves
  /\ \E p \in Commands : pc[p] # "done"
  /\ \/ \E i \in DOMAIN cart, q \in 0..MaxQty : cart' = Update(cart, i, q)
     \/ \E s \in Skus, q \in 1..MaxQty : ~Has(cart, s) /\ cart' = Post(cart, s, q)
  /\ cart' # cart
  /\ moves' = moves + 1 /\ webUsed' = TRUE /\ start' = <<>>
  /\ UNCHANGED <<op, pc, seen, result, lock, harm>>

Finished == (\A p \in Commands : pc[p] = "done") /\ UNCHANGED vars

Next == Finished \/ Website \/ \E p \in Commands : Read(p) \/ Write(p) \/ WriteLost(p) \/ Reread(p)
Spec == Init /\ [][Next]_vars /\ WF_vars(\E p \in Commands : Read(p) \/ Write(p) \/ Reread(p))

-----------------------------------------------------------------------------
\* A command that only adds never changes another product.
AddsAreSafe == \A p \in harm : op[p].kind = "set"

\* A command that changed another product never reports success.
NoSilentHarm == \A p \in harm : result[p] # "ok"

\* Without website changes, no command changes another product.
AloneIsSafe == ~webUsed => harm = {}

RECURSIVE Added(_, _)
Added(ps, s) ==
  IF ps = {} THEN 0
  ELSE LET p == CHOOSE x \in ps : TRUE
       IN (IF op[p].sku = s THEN op[p].n ELSE 0) + Added(ps \ {p}, s)

\* Parallel adds that report success all count, once each.
AddsAddUp ==
  (/\ ~webUsed
   /\ \A p \in Commands : result[p] = "ok" /\ op[p].kind = "add")
  => \A s \in Skus : Qty(cart, s) = Qty(start, s) + Added(Commands, s)

\* Every command ends. No command waits for a lock forever.
AllFinish == <>(\A p \in Commands : pc[p] = "done")
=============================================================================
