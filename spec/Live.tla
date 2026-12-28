-------------------------------- MODULE Live --------------------------------
(* Compares the model with the real store. live.sh records real requests and real commands
   in LiveData.tla, and TLC evaluates the assumptions below. *)
EXTENDS Store, LiveData, FiniteSets, TLC

\* Prints the record that breaks a rule.
Holds(name, ok, record) == ok \/ (PrintT(<<"MISMATCH", name, record>>) /\ FALSE)

\* Each request changes the cart exactly as Post and Update say.
ASSUME \A i \in DOMAIN Requests : LET r == Requests[i] IN
  Holds("request", r.after = (IF r.call = "post" THEN Post(r.before, r.sku, r.n) ELSE Update(r.before, r.line, r.n)), r)

\* Each command writes what Written says, and reports success exactly when Succeeds says so.
ASSUME \A i \in DOMAIN Runs : LET r == Runs[i] IN
  /\ Holds("write", r.after = Written(r.op, r.seen, r.now), r)
  /\ Holds("verdict", r.ok = Succeeds(r.op, r.seen, r.after), r)

\* A command that changed another product did not report success. An add never does that.
ASSUME \A i \in DOMAIN Runs : LET r == Runs[i] IN
  Holds("harm", (\E j \in DOMAIN r.now : r.now[j].sku # r.op.sku /\ Qty(r.after, r.now[j].sku) # r.now[j].qty)
    => ~r.ok /\ r.op.kind = "set", r)

RECURSIVE Sum(_, _)
Sum(adds, s) == IF adds = <<>> THEN 0 ELSE (IF Head(adds).sku = s THEN Head(adds).n ELSE 0) + Sum(Tail(adds), s)

\* Commands that ran at the same time all count, once each.
ASSUME \A i \in DOMAIN Parallel : LET r == Parallel[i] IN
  Holds("parallel", \A s \in {r.adds[j].sku : j \in DOMAIN r.adds} : Qty(r.after, s) = Qty(r.before, s) + Sum(r.adds, s), r)

ASSUME PrintT(<<"CHECKED", Len(Requests), "requests", Len(Runs), "commands",
  Cardinality({i \in DOMAIN Runs : Runs[i].seen # Runs[i].now}), "website races",
  Cardinality({i \in DOMAIN Runs : Runs[i].lost}), "lost answers",
  Cardinality({i \in DOMAIN Runs : ~Runs[i].ok}), "reported failures">>)
=============================================================================
