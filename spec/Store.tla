------------------------------- MODULE Store -------------------------------
(* What the store of Treichel does with a write, and what one change of src/carts.rs writes.
   A cart is a sequence of [sku, qty], in the order of the website. *)
EXTENDS Integers, Sequences

CONSTANTS
  Limit(_),   \* the largest quantity of a SKU. The store has a general limit and a limited stock
  RaiseBySku, \* increases use Post. FALSE is a weaker design that uses Update
  CheckAll    \* the check compares every product. FALSE compares only the changed one

Has(c, s) == \E i \in DOMAIN c : c[i].sku = s
Pos(c, s) == CHOOSE i \in DOMAIN c : c[i].sku = s
Qty(c, s) == IF Has(c, s) THEN c[Pos(c, s)].qty ELSE 0
Skus(c) == {c[i].sku : i \in DOMAIN c}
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

\* A command o has [sku, n]: the product and its approved quantity.
\* It read the cart "seen", and the cart is "now" when it writes.
Raises(o, seen) == o.n > Qty(seen, o.sku)
Lowers(o, seen) == o.n < Qty(seen, o.sku)

Written(o, seen, now) ==
  IF Raises(o, seen) /\ (RaiseBySku \/ ~Has(seen, o.sku)) THEN Post(now, o.sku, o.n)
  ELSE IF Raises(o, seen) \/ Lowers(o, seen) THEN Update(now, Pos(seen, o.sku), o.n)
  ELSE now

\* The check in src/fill.rs, after it read the cart again.
Succeeds(o, seen, after) ==
  /\ Qty(after, o.sku) = o.n
  /\ CheckAll => \A s \in (Skus(seen) \cup Skus(after)) \ {o.sku} : Qty(after, s) = Qty(seen, s)
=============================================================================
