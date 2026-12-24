---------------------------- MODULE SharedLedger ----------------------------
(***************************************************************************)
(* The locks of the shared ledger (D26). A few rows and one balances       *)
(* report run at the same time. Every row is split into its single reads   *)
(* and writes, so only the locks can make it whole.                        *)
(*                                                                         *)
(* Variant "right" is the design. Every other variant breaks it in one     *)
(* way, and must fail. `check.sh` runs them all.                           *)
(*                                                                         *)
(* Not in the model: time, fairness, overflow, and the text of a row.      *)
(***************************************************************************)
EXTENDS Integers, FiniteSets, TLC

CONSTANTS Rows,        \* the rows that run at the same time
          Report,      \* the balances report
          Nobody,      \* the holder of a free lock
          NumClients, NumIds, NumParts,
          Variant

Clients == 1..NumClients
Ids == 1..NumIds
Parts == 0..(NumParts - 1)
PartOf(id) == id % NumParts
\* Every ID has its own amount, so that two deposits cannot be mixed up.
Amount(id) == id
Ops == Rows \cup {Report}

Payments == {"deposit", "withdrawal"}
Claims == {"dispute", "resolve", "chargeback"}
AllRows == [kind : Payments \cup Claims, client : Clients, id : Ids]
IsPayment(row) == row.kind \in Payments

NoAccount == [exists |-> FALSE, available |-> 0, held |-> 0, locked |-> FALSE]
Free == [kind |-> "free", client |-> 0, state |-> "none"]
Used == [kind |-> "used", client |-> 0, state |-> "none"]
Deposit(client, state) == [kind |-> "deposit", client |-> client, state |-> state]

VARIABLES accounts,   \* one slot for each client
          records,    \* what we know about each ID
          withdrawn,  \* only for the invariants: the accepted withdrawals of each client
          acctLock, partLock,
          row,        \* the row of each process
          pc,
          seen,       \* the state that a claim has read, and later the new one
          result,     \* the answer of each row
          report,     \* the accounts that the report has copied
          reach,      \* the last account that the report has locked
          before,     \* the operations that were done when this one started
          first       \* the ledger at the start

ledger == <<accounts, records, withdrawn>>
locks == <<acctLock, partLock>>
vars == <<ledger, locks, row, pc, seen, result, report, reach, before, first>>

-----------------------------------------------------------------------------
(* The money rules. The rows below and the one-at-a-time order both use    *)
(* them, because the model is about the locks and not about these rules.   *)

\* R1, R2, R9. The account exists afterwards in every case (R11).
Pay(account, kind, amount) ==
    LET a == [account EXCEPT !.exists = TRUE] IN
    IF a.locked THEN [account |-> a, result |-> "locked"]
    ELSE IF kind = "deposit"
        THEN [account |-> [a EXCEPT !.available = @ + amount], result |-> "ok"]
    ELSE IF a.available < amount THEN [account |-> a, result |-> "funds"]
    ELSE [account |-> [a EXCEPT !.available = @ - amount], result |-> "ok"]

\* R3, R4, R5, R8.
Step(account, state, step, amount) ==
    LET same(reason) == [account |-> account, state |-> state, result |-> reason] IN
    CASE state = "normal" /\ step = "dispute" ->
            [account |-> [account EXCEPT !.available = @ - amount, !.held = @ + amount],
             state |-> "disputed", result |-> "ok"]
      [] state = "normal" /\ step # "dispute" -> same("not_disputed")
      [] state = "disputed" /\ step = "dispute" -> same("already_disputed")
      [] state = "disputed" /\ step = "resolve" ->
            [account |-> [account EXCEPT !.available = @ + amount, !.held = @ - amount],
             state |-> "normal", result |-> "ok"]
      [] state = "disputed" /\ step = "chargeback" ->
            [account |-> [account EXCEPT !.held = @ - amount, !.locked = TRUE],
             state |-> "charged_back", result |-> "ok"]
      [] OTHER -> same("charged_back")

\* One whole row on a ledger, with the checks in the order of the design.
OneAtATime(l, r) ==
    LET c == r.client
        t == r.id
        record == l.records[t]
        with(newAccount, newRecord, answer) ==
            [accounts |-> [l.accounts EXCEPT ![c] = newAccount],
             records |-> [l.records EXCEPT ![t] = newRecord], result |-> answer]
        ignored(reason) == [accounts |-> l.accounts, records |-> l.records, result |-> reason]
    IN  IF IsPayment(r) THEN
            IF record # Free THEN ignored("repeated")
            ELSE LET paid == Pay(l.accounts[c], r.kind, Amount(t))
                     stored == r.kind = "deposit" /\ paid.result = "ok"
                 IN  with(paid.account, IF stored THEN Deposit(c, "normal") ELSE Used, paid.result)
        ELSE IF record.kind # "deposit" THEN ignored("not_deposit")
        ELSE IF record.client # c THEN ignored("other_client")
        ELSE LET moved == Step(l.accounts[c], record.state, r.kind, Amount(t))
             IN  with(moved.account, Deposit(c, moved.state), moved.result)

-----------------------------------------------------------------------------
EmptyLedger == [accounts |-> [c \in Clients |-> NoAccount], records |-> [t \in Ids |-> Free]]

\* Client 1 has a disputed deposit. Three rows alone could not get there and still race.
DisputedLedger ==
    [accounts |-> [EmptyLedger.accounts EXCEPT
                      ![1] = [exists |-> TRUE, available |-> 0, held |-> Amount(1), locked |-> FALSE]],
     records |-> [EmptyLedger.records EXCEPT ![1] = Deposit(1, "disputed")]]

Init ==
    /\ first \in {EmptyLedger, DisputedLedger}
    /\ accounts = first.accounts
    /\ records = first.records
    /\ withdrawn = [c \in Clients |-> 0]
    /\ acctLock = [c \in Clients |-> Nobody]
    /\ partLock = [p \in Parts |-> Nobody]
    /\ row \in [Rows -> AllRows]
    /\ pc = [o \in Ops |-> "start"]
    /\ seen = [p \in Rows |-> "none"]
    /\ result = [p \in Rows |-> "none"]
    /\ report = [c \in Clients |-> NoAccount]
    /\ reach = 0
    /\ before = [o \in Ops |-> {}]

-----------------------------------------------------------------------------
Goto(o, to) == pc' = [pc EXCEPT ![o] = to]
Answer(p, text) == result' = [result EXCEPT ![p] = text]

\* The design takes the account first. Two variants do not.
AccountFirst(p) ==
    CASE Variant = "id_first" -> FALSE
      [] Variant = "opposite_order" -> IsPayment(row[p])
      [] OTHER -> TRUE

TakeAccount(p) ==
    /\ acctLock[row[p].client] = Nobody
    /\ acctLock' = [acctLock EXCEPT ![row[p].client] = p]
    /\ UNCHANGED partLock

TakePart(p) ==
    /\ partLock[PartOf(row[p].id)] = Nobody
    /\ partLock' = [partLock EXCEPT ![PartOf(row[p].id)] = p]
    /\ UNCHANGED acctLock

ReleasePart(p) ==
    /\ partLock' = [part \in Parts |-> IF partLock[part] = p THEN Nobody ELSE partLock[part]]
    /\ UNCHANGED acctLock

Release(o) ==
    /\ acctLock' = [c \in Clients |-> IF acctLock[c] = o THEN Nobody ELSE acctLock[c]]
    /\ partLock' = [part \in Parts |-> IF partLock[part] = o THEN Nobody ELSE partLock[part]]

Start(o) ==
    /\ pc[o] = "start"
    /\ Goto(o, IF o = Report THEN "lock" ELSE "lock1")
    /\ before' = [before EXCEPT ![o] = {x \in Ops : pc[x] = "done"}]
    /\ UNCHANGED <<ledger, locks, row, seen, result, report, reach, first>>

\* The first or the second lock of a row.
Lock(p, from, to, isFirst) ==
    /\ pc[p] = from
    /\ IF AccountFirst(p) = isFirst THEN TakeAccount(p) ELSE TakePart(p)
    /\ Goto(p, to)
    /\ UNCHANGED <<ledger, row, seen, result, report, reach, before, first>>

\* Only for the variants that let a lock go too early.
LockPartAgain(p, from, to) ==
    /\ pc[p] = from
    /\ TakePart(p)
    /\ Goto(p, to)
    /\ UNCHANGED <<ledger, row, seen, result, report, reach, before, first>>

Unlock(o) ==
    /\ pc[o] = "unlock"
    /\ Release(o)
    /\ Goto(o, "done")
    /\ UNCHANGED <<ledger, row, seen, result, report, reach, before, first>>

(* A deposit or withdrawal: use the ID, change the account, store the deposit. *)

UseId(p) ==
    LET t == row[p].id IN
    /\ pc[p] = "check"
    /\ IsPayment(row[p])
    /\ IF records[t] # Free THEN
            /\ Answer(p, "repeated")
            /\ Goto(p, "unlock")
            /\ UNCHANGED <<records, locks>>
       ELSE IF Variant = "check_then_insert" THEN
            /\ ReleasePart(p)
            /\ Goto(p, "insert_lock")
            /\ UNCHANGED <<records, result>>
       ELSE
            /\ records' = [records EXCEPT ![t] = Used]
            /\ Goto(p, "account")
            /\ IF Variant = "id_released_early" THEN ReleasePart(p) ELSE UNCHANGED locks
            /\ UNCHANGED result
    /\ UNCHANGED <<accounts, withdrawn, row, seen, report, reach, before, first>>

InsertId(p) ==
    /\ pc[p] = "insert"
    /\ records' = [records EXCEPT ![row[p].id] = Used]
    /\ Goto(p, "account")
    /\ UNCHANGED <<accounts, withdrawn, locks, row, seen, result, report, reach, before, first>>

PayAccount(p) ==
    LET c == row[p].client
        amount == Amount(row[p].id)
        paid == Pay(accounts[c], row[p].kind, amount)
        accepted == paid.result = "ok"
    IN  /\ pc[p] = "account"
        /\ IsPayment(row[p])
        /\ accounts' = [accounts EXCEPT ![c] = paid.account]
        /\ withdrawn' = IF row[p].kind = "withdrawal" /\ accepted
                            THEN [withdrawn EXCEPT ![c] = @ + amount] ELSE withdrawn
        /\ IF row[p].kind = "deposit" /\ accepted THEN
                /\ Goto(p, IF Variant = "id_released_early" THEN "store_lock" ELSE "store")
                /\ UNCHANGED result
           ELSE /\ Answer(p, paid.result)
                /\ Goto(p, "unlock")
        /\ UNCHANGED <<records, locks, row, seen, report, reach, before, first>>

StoreDeposit(p) ==
    /\ pc[p] = "store"
    /\ IsPayment(row[p])
    /\ records' = [records EXCEPT ![row[p].id] = Deposit(row[p].client, "normal")]
    /\ Answer(p, "ok")
    /\ Goto(p, "unlock")
    /\ UNCHANGED <<accounts, withdrawn, locks, row, seen, report, reach, before, first>>

(* A claim: read the deposit, move the money, store the new state. *)

ReadDeposit(p) ==
    LET record == records[row[p].id] IN
    /\ pc[p] = "check"
    /\ ~IsPayment(row[p])
    /\ IF record.kind # "deposit" THEN
            /\ Answer(p, "not_deposit")
            /\ Goto(p, "unlock")
            /\ UNCHANGED <<seen, locks>>
       ELSE IF record.client # row[p].client THEN
            /\ Answer(p, "other_client")
            /\ Goto(p, "unlock")
            /\ UNCHANGED <<seen, locks>>
       ELSE
            /\ seen' = [seen EXCEPT ![p] = record.state]
            /\ UNCHANGED result
            /\ IF Variant = "state_in_two_periods"
                   THEN Release(p) /\ Goto(p, "relock1")
                   ELSE UNCHANGED locks /\ Goto(p, "account")
    /\ UNCHANGED <<ledger, row, report, reach, before, first>>

MoveMoney(p) ==
    LET c == row[p].client
        moved == Step(accounts[c], seen[p], row[p].kind, Amount(row[p].id))
    IN  /\ pc[p] = "account"
        /\ ~IsPayment(row[p])
        /\ accounts' = [accounts EXCEPT ![c] = moved.account]
        /\ seen' = [seen EXCEPT ![p] = moved.state]
        /\ IF moved.result = "ok"
               THEN Goto(p, "store") /\ UNCHANGED result
               ELSE Answer(p, moved.result) /\ Goto(p, "unlock")
        /\ UNCHANGED <<records, withdrawn, locks, row, report, reach, before, first>>

StoreState(p) ==
    /\ pc[p] = "store"
    /\ ~IsPayment(row[p])
    /\ records' = [records EXCEPT ![row[p].id] = Deposit(row[p].client, seen[p])]
    /\ Answer(p, "ok")
    /\ Goto(p, "unlock")
    /\ UNCHANGED <<accounts, withdrawn, locks, row, seen, report, reach, before, first>>

(* The report: every account in rising order, then one copy of them all. *)

ReportLock ==
    LET c == reach + 1 IN
    /\ pc[Report] = "lock"
    /\ acctLock[c] = Nobody
    /\ acctLock' = [acctLock EXCEPT ![c] = Report]
    /\ reach' = c
    /\ IF Variant = "balances_one_by_one" THEN Goto(Report, "copy_one")
       ELSE IF c = NumClients THEN Goto(Report, "copy")
       ELSE UNCHANGED pc
    /\ UNCHANGED <<ledger, partLock, row, seen, result, report, before, first>>

ReportCopy ==
    /\ pc[Report] = "copy"
    /\ report' = accounts
    /\ Goto(Report, "unlock")
    /\ UNCHANGED <<ledger, locks, row, seen, result, reach, before, first>>

ReportCopyOne ==
    /\ pc[Report] = "copy_one"
    /\ report' = [report EXCEPT ![reach] = accounts[reach]]
    /\ acctLock' = [acctLock EXCEPT ![reach] = Nobody]
    /\ Goto(Report, IF reach = NumClients THEN "done" ELSE "lock")
    /\ UNCHANGED <<ledger, partLock, row, seen, result, reach, before, first>>

AllDone == \A o \in Ops : pc[o] = "done"

\* Without this step, the end would look like a deadlock.
Finished == AllDone /\ UNCHANGED vars

Next ==
    \/ \E o \in Ops : Start(o) \/ Unlock(o)
    \/ \E p \in Rows :
        \/ Lock(p, "lock1", "lock2", TRUE) \/ Lock(p, "lock2", "check", FALSE)
        \/ Lock(p, "relock1", "relock2", TRUE) \/ Lock(p, "relock2", "account", FALSE)
        \/ LockPartAgain(p, "insert_lock", "insert") \/ LockPartAgain(p, "store_lock", "store")
        \/ UseId(p) \/ InsertId(p) \/ PayAccount(p) \/ StoreDeposit(p)
        \/ ReadDeposit(p) \/ MoveMoney(p) \/ StoreState(p)
    \/ ReportLock \/ ReportCopy \/ ReportCopyOne
    \/ Finished

-----------------------------------------------------------------------------
RECURSIVE Sum(_)
Sum(ids) == IF ids = {} THEN 0
            ELSE LET t == CHOOSE t \in ids : TRUE IN Amount(t) + Sum(ids \ {t})

DepositsOf(c, states) ==
    {t \in Ids : records[t].kind = "deposit" /\ records[t].client = c /\ records[t].state \in states}

\* I2, for every account that nobody is changing.
HeldIsDisputed ==
    \A c \in Clients : acctLock[c] = Nobody => accounts[c].held = Sum(DepositsOf(c, {"disputed"}))

\* I3: a stored deposit and its money agree.
DepositHasMoney ==
    \A c \in Clients : acctLock[c] = Nobody =>
        accounts[c].available + accounts[c].held
            = Sum(DepositsOf(c, {"normal", "disputed"})) - withdrawn[c]

\* A row that waits for a busy account holds no ID part, so a busy client stops only itself.
WaitsForAccount(p) ==
    \/ pc[p] \in {"lock1", "relock1"} /\ AccountFirst(p)
    \/ pc[p] \in {"lock2", "relock2"} /\ ~AccountFirst(p)

WaitingHoldsNothing ==
    \A p \in Rows : WaitsForAccount(p) /\ acctLock[row[p].client] # Nobody
        => \A part \in Parts : partLock[part] # p

\* L1 and L2: all answers, the report and the final ledger are those of some order of the
\* operations one at a time. An operation that was done before another started comes first.
Orders ==
    LET n == Cardinality(Ops) IN
    {order \in [1..n -> Ops] : \A i, j \in 1..n : i # j => order[i] # order[j]}

RECURSIVE Fits(_, _, _)
Fits(order, i, l) ==
    IF i > Cardinality(Ops) THEN l.accounts = accounts /\ l.records = records
    ELSE IF order[i] = Report THEN report = l.accounts /\ Fits(order, i + 1, l)
    ELSE LET out == OneAtATime(l, row[order[i]])
         IN  /\ out.result = result[order[i]]
             /\ Fits(order, i + 1, [accounts |-> out.accounts, records |-> out.records])

FitsOneAtATime ==
    AllDone => \E order \in Orders :
        /\ \A i, j \in DOMAIN order : order[i] \in before[order[j]] => i < j
        /\ Fits(order, 1, first)

RowSymmetry == Permutations(Rows)
=============================================================================
