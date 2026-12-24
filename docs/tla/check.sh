#!/bin/sh
# Checks the lock design with TLC, and then that every broken variant is caught.
# Needs `tlc` on the path (the TLA+ tools, with Java). Takes about 10 minutes.
set -u
cd "$(dirname "$0")" || exit 1
work=$(mktemp -d) || exit 1
trap 'rm -rf "$work"' EXIT
failed=0

# check <variant> <rows> <workers> <invariant to leave out, or -> <what TLC must print>
check() {
    sed -e "s/Variant = \"right\"/Variant = \"$1\"/" \
        -e "s/Rows = {r1, r2, r3}/Rows = {$2}/" \
        -e "/^    $4\$/d" SharedLedger.cfg > "$work/$1.cfg"
    tlc -workers "$3" -noGenerateSpecTE -metadir "$work/$1" -config "$work/$1.cfg" \
        SharedLedger.tla > "$work/$1.log" 2>&1
    if grep -q "$5" "$work/$1.log"; then
        echo "ok     $1: $5"
    else
        echo "WRONG  $1: expected \"$5\""
        tail -n 20 "$work/$1.log"
        failed=1
    fi
}

# The design, with the sizes of SharedLedger.cfg.
check right "r1, r2, r3" auto - "No error has been found"

# Two rows are enough to catch most variants. With one worker, TLC always reports the same
# invariant first.
check id_first "r1, r2" 1 - "Invariant WaitingHoldsNothing is violated"
check state_in_two_periods "r1, r2" 1 - "Invariant HeldIsDisputed is violated"
check check_then_insert "r1, r2" 1 - "Invariant DepositHasMoney is violated"
check balances_one_by_one "r1, r2" 1 - "Invariant FitsOneAtATime is violated"
# Its claims take the ID part first, so without this line TLC would stop before the deadlock.
check opposite_order "r1, r2" 1 WaitingHoldsNothing "Deadlock reached"
# Needs a third row: one that sees the used ID, and one after it that misses the deposit.
check id_released_early "r1, r2, r3" auto - "Invariant FitsOneAtATime is violated"

exit "$failed"
