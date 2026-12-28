------------------------------- MODULE Store -------------------------------
(* What the store does with a write, and what one command of lib/treichel.sh writes.
   Cart.tla explores these rules. Live.tla compares them with the real store.
   A cart is a sequence of [sku, qty], in the order of the website. *)
EXTENDS Integers, Sequences

CONSTANTS
  Limit(_),   \* the largest quantity of a SKU. The store has a general limit and a limited stock
  RaiseBySku, \* increases use Post. FALSE is the first version, which used Update
  CheckAll    \* a decrease compares the whole cart. FALSE compares only its own SKU

Has(c, s) == \E i \in DOMAIN c : c[i].sku = s
Pos(c, s) == CHOOSE i \in DOMAIN c : c[i].sku = s
Qty(c, s) == IF Has(c, s) THEN c[Pos(c, s)].qty ELSE 0
Min(a, b) == IF a < b THEN a ELSE b
Max(a, b) == IF a > b THEN a ELSE b

\* POST /items names a SKU. It adds the line, or keeps the larger quantity.
Post(c, s, q) ==
  LET n == Min(q, Limit(s)) IN
  IF Has(c, s) THEN [c EXCEPT ![Pos(c, s)].qty = Max(@, n)] ELSE Append(c, [sku |-> s, qty |-> n])

\* POST /items/update names a line number. It changes whatever product is on that line.
Update(c, i, q) ==
  IF i \notin DOMAIN c THEN c
  ELSE IF q = 0 THEN SubSeq(c, 1, i - 1) \o SubSeq(c, i + 1, Len(c))
  ELSE [c EXCEPT ![i].qty = Min(q, Limit(c[i].sku))]

\* A command o has [kind, sku, n]. It read the cart "seen", and the cart is "now" when it writes.
Want(o, seen) == IF o.kind = "add" THEN Qty(seen, o.sku) + o.n ELSE o.n
Raises(o, seen) == Want(o, seen) > Qty(seen, o.sku)
Lowers(o, seen) == Want(o, seen) < Qty(seen, o.sku)

Written(o, seen, now) ==
  IF Raises(o, seen) /\ (RaiseBySku \/ ~Has(seen, o.sku)) THEN Post(now, o.sku, Want(o, seen))
  ELSE IF Raises(o, seen) \/ Lowers(o, seen) THEN Update(now, Pos(seen, o.sku), Want(o, seen))
  ELSE now

Succeeds(o, seen, response) ==
  /\ Qty(response, o.sku) = Want(o, seen)
  /\ Lowers(o, seen) /\ CheckAll => response = Update(seen, Pos(seen, o.sku), Want(o, seen))
=============================================================================
