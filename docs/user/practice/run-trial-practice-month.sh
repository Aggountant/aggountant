#!/usr/bin/env bash
# Runs the trial-home practice month of the editable voucher model against an
# aggountant binary in a throwaway trial home, as an agent would, and checks
# the figures and the four outputs (daybook, monthly report, VAT preview,
# hledger export) after every kind of change. It prints each case's command
# and message so its output reads as the trial's walkthrough.
#
# Usage: run-trial-practice-month.sh [path-to-aggountant] (default: aggountant on PATH)
# The throwaway home is created under $TMPDIR and removed on exit.
set -euo pipefail

bin="${1:-aggountant}"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/aggountant-trial-practice.XXXXXX")"
[[ -n "${KEEP_TRIAL_HOME:-}" ]] || trap 'rm -rf "$work"' EXIT
home="$work/trial"
ag() { "$bin" --home "$home" "$@"; }
agj() { "$bin" --home "$home" --json "$@"; }
fail() { echo "trial-practice-month: $*" >&2; exit 1; }
expect() { [[ "$2" == "$3" ]] || fail "$1: expected '$3', got '$2'"; }
case_header() { printf '\n=== %s ===\n' "$1"; }
print_cmd() { printf '\n$ aggountant --home "$TRIAL" %s\n' "$*"; }
show_cmd() { print_cmd "$*"; ag "$@"; }

statement="$here/tiliote-2026-03.xml"
invoice="$here/lasku-pilvipalvelu-2026-03.txt"
receipt="$here/kuitti-toimistotarvike-2026-03.txt"

snapshot_of() { agj voucher show "$1" | jq -c '{id:.entry.id,version:.entry.version,content_hash:.entry.content_hash}'; }

record_receipt() {
  local json="$1" name="$2" hash replayed
  hash="$(agj capture-receipt record --dry-run <<<"$json" | jq -er '.preparation_hash')"
  print_cmd "capture-receipt record --approved-preparation-hash <preparation_hash> < $name"
  ag capture-receipt record --approved-preparation-hash "$hash" <<<"$json"
  replayed="$(agj capture-receipt record --approved-preparation-hash "$hash" <<<"$json" | jq '.replayed')"
  expect "receipt replay" "$replayed" true
}

run_change_dry() {
  local file="$1"
  print_cmd "voucher change --dry-run < $(basename "$file")"
  DRY_OUT="$(ag voucher change --dry-run < "$file")"
  printf '%s\n' "$DRY_OUT"
}

change_apply() {
  local file="$1" hash out
  hash="$(agj voucher change --dry-run < "$file" | jq -er '.change_hash')"
  print_cmd "voucher change --approved-change-hash <change_hash> < $(basename "$file")"
  out="$(ag voucher change --approved-change-hash "$hash" < "$file")"
  printf '%s\n' "$out"
  LAST_CS="$(sed -n 's/.*in changeset \([0-9][0-9]*\).*/\1/p' <<<"$out" | head -1)"
  [[ -n "$LAST_CS" ]] || fail "could not read changeset from apply output: $out"
}

# Every output must show each live voucher once with its own immutable number.
check_outputs() {
  local expected="$1" live report journal n count
  live="$(agj voucher list --posting-from 2026-03-01 --posting-to 2026-03-31)"
  expect "live voucher count" "$(jq -r '.count' <<<"$live")" "$expected"
  expect "voucher verify" "$(agj voucher verify | jq -r '.ok')" true

  report="$(agj report statements --period 2026-03 --company "Esimerkki Oy")"
  expect "report source count" "$(jq -r '.report.sources | length' <<<"$report")" "$expected"
  expect "report balanced" "$(jq -r '.report.sections.balance.balanced' <<<"$report")" true

  journal="$(agj export journal --period 2026-03)"
  count="$(jq -r '.content' <<<"$journal" | grep -cE '^2026-03-[0-9]{2} \* \(' || true)"
  expect "hledger transaction count" "$count" "$expected"

  for n in $(jq -r '.vouchers[].number' <<<"$live"); do
    count="$(jq -r '.report.sources' <<<"$report" | jq --argjson n "$n" '[.[] | select(.voucher_number == $n)] | length')"
    expect "report shows voucher #$n once" "$count" 1
    count="$(jq -r '.content' <<<"$journal" | grep -cE "^2026-03-[0-9]{2} \* \($n\)" || true)"
    expect "hledger shows voucher #$n once" "$count" 1
  done
  agj file-vat preview --period 2026-03 | jq -e '{period, fileable, purchase_vat, net_vat} | .period == "2026-03"' >/dev/null
}

# 1. A trial home.
case_header "1. A trial home"
print_cmd "init --trial"
ag init --trial

# 2. The month: two receipts (one with the wrong account, one first booked
#    without VAT), a duplicate invoice, the payroll summary and the statement.
case_header "2. A realistic month"
print_cmd "artifact attach --file lasku-pilvipalvelu-2026-03.txt"
ref="$(agj artifact attach --file "$invoice" | jq -er '.attachment_ref')"
invoice_json="$(jq -n --arg ref "$ref" '{
  natural_key: "receipt:pilvipalvelu-2026-0311",
  actor: "agent",
  source: {amount: {amount: "124.00", currency: "EUR"}, document_date: "2026-03-11",
           description: "Pilvipalvelu Oy, palvelinvuokra maaliskuu 2026", attachment_ref: $ref},
  proposal: {posting_date: "2026-03-11", net_account: "7700", contra_account: "2700",
             vat: {type: "domestic-input", rate_class: "domestic-standard"}}
}')"
record_receipt "$invoice_json" "lasku-pilvipalvelu-2026-03.json"

print_cmd "artifact attach --file kuitti-toimistotarvike-2026-03.txt"
ref="$(agj artifact attach --file "$receipt" | jq -er '.attachment_ref')"
receipt_json="$(jq -n --arg ref "$ref" '{
  natural_key: "receipt:toimistotarvike-2026-03-22",
  actor: "agent",
  source: {amount: {amount: "31.00", currency: "EUR"}, document_date: "2026-03-22",
           description: "Toimistotarvike Oy, tulostinpaperi ja kirjekuoret", attachment_ref: $ref},
  proposal: {posting_date: "2026-03-22", net_account: "7700", contra_account: "2740",
             vat: {type: "no-vat"}}
}')"
record_receipt "$receipt_json" "kuitti-toimistotarvike-2026-03.json"

duplicate_json="$(jq '.natural_key = "receipt:pilvipalvelu-2026-0311-duplicate"' <<<"$invoice_json")"
record_receipt "$duplicate_json" "duplicate-invoice.json"

cat > "$work/payroll.json" <<'JSON'
{"natural_key":"payroll-summary-2026-03","actor":"agent","draft":{
  "document_date":"2026-03-31","posting_date":"2026-03-31",
  "description":"Palkkasumma maaliskuu 2026",
  "postings":[
    {"account":"5100","amount":{"amount":"3000.00","currency":"EUR"},"side":"debit"},
    {"account":"2790","amount":{"amount":"3000.00","currency":"EUR"},"side":"credit"}
  ]}}
JSON
print_cmd "voucher seal < payroll.json"
ag voucher seal < "$work/payroll.json"

assignments='{
  "actor": "agent",
  "assignments": [
    {"bank_ref": "ESIM-2026-0314-001", "bank_account": "1910",
     "contra_postings": [{"account": "2700", "amount": {"amount": "124.00", "currency": "EUR"}}]},
    {"bank_ref": "ESIM-2026-0320-002", "bank_account": "1910",
     "contra_postings": [{"account": "2000", "amount": {"amount": "2500.00", "currency": "EUR"}}]}
  ]
}'
hash="$(agj import camt seal --file "$statement" --dry-run <<<"$assignments" | jq -er '.preparation_hash')"
print_cmd "import camt seal --file tiliote-2026-03.xml --approved-preparation-hash <preparation_hash> < assignments.json"
ag import camt seal --file "$statement" --approved-preparation-hash "$hash" <<<"$assignments"
agj import camt seal --file "$statement" --approved-preparation-hash "$hash" <<<"$assignments" >/dev/null
check_outputs 6

# 3. Reading the books.
case_header "3. Reading the books"
show_cmd voucher show 1
show_cmd voucher numbers
show_cmd voucher verify

# 4. Wrong account: edit voucher 1, keep its VAT expansion. The dry run shows
#    before/after and that VAT and result do not move.
case_header "4. Wrong account: edit voucher #1"
snap="$(snapshot_of 1)"
draft="$(agj voucher show 1 | jq -c '.draft | .postings[0].account = "7690" | .vat_expansion.net_account = "7690"')"
jq -n --argjson snap "$snap" --argjson draft "$draft" '{
  action: "edit", reason: "wrong expense account", actor: "agent",
  voucher: $snap, draft: $draft
}' > "$work/edit-account.json"
run_change_dry "$work/edit-account.json"
grep -q 'VAT return 2026-03: unchanged' <<<"$DRY_OUT" || fail "account edit preview lacks unchanged VAT"
change_apply "$work/edit-account.json"
edit_account_cs="$LAST_CS"
show_cmd voucher history 1
check_outputs 6

# A change based on the old view is refused with what is current.
jq '.reason = "stale view" | .request_id = "stale-edit-account"' "$work/edit-account.json" > "$work/stale.json"
print_cmd "voucher change --dry-run < stale.json"
set +e
stale_out="$(agj voucher change --dry-run < "$work/stale.json" 2>&1)"
stale_rc=$?
set -e
[[ $stale_rc -eq 1 ]] || fail "stale snapshot was accepted"
glob_out="$(ag voucher change --dry-run < "$work/stale.json" 2>&1 || true)"
printf '%s\n' "$glob_out"
grep -q 'STALE_BASE_VERSION' <<<"$stale_out" || fail "stale refusal lacks STALE_BASE_VERSION"
grep -q 'current live snapshot is #1' <<<"$stale_out" || fail "stale refusal does not name what is current"

# 5. Wrong VAT: edit voucher 2 through a receipt proposal so the Domain expands
#    the VAT treatment again.
case_header "5. Wrong VAT: edit voucher #2"
snap="$(snapshot_of 2)"
receipt_vat="$(jq '.proposal.vat = {type: "domestic-input", rate_class: "domestic-standard"}' <<<"$receipt_json")"
jq -n --argjson snap "$snap" --argjson receipt "$receipt_vat" '{
  action: "edit", reason: "wrong VAT treatment", actor: "agent",
  voucher: $snap, receipt: $receipt
}' > "$work/edit-vat.json"
run_change_dry "$work/edit-vat.json"
grep -q 'purchase 50.40 -> 56.70' <<<"$DRY_OUT" || fail "VAT edit preview lacks the purchase change"
change_apply "$work/edit-vat.json"
edit_vat_cs="$LAST_CS"
show_cmd voucher history 2
check_outputs 6

# 6. Duplicate invoice: void voucher 3.
case_header "6. Duplicate invoice: void voucher #3"
snap="$(snapshot_of 3)"
jq -n --argjson snap "$snap" '{
  action: "void", reason: "duplicate invoice", actor: "agent", voucher: $snap
}' > "$work/void-3.json"
run_change_dry "$work/void-3.json"
grep -q 'result of month 2026-03: -3222.30 -> -3123.50' <<<"$DRY_OUT" || fail "void preview lacks the month result change"
change_apply "$work/void-3.json"
void_cs="$LAST_CS"
show_cmd voucher numbers
show_cmd voucher show 3
check_outputs 5

# 7. Payroll summary split by person, then the two parts merged back.
case_header "7. Payroll split by person, then merged back"
snap="$(snapshot_of 4)"
jq -n --argjson snap "$snap" '{
  action: "split", reason: "split payroll by person", actor: "agent",
  voucher: $snap, continuing_index: 0,
  drafts: [
    {document_date:"2026-03-31", posting_date:"2026-03-31",
     description:"Palkka: Maija Meikäläinen",
     postings:[
       {account:"5100", amount:{amount:"1800.00", currency:"EUR"}, side:"debit"},
       {account:"2790", amount:{amount:"1800.00", currency:"EUR"}, side:"credit"}
     ]},
    {document_date:"2026-03-31", posting_date:"2026-03-31",
     description:"Palkka: Pekka Malli",
     postings:[
       {account:"5100", amount:{amount:"1200.00", currency:"EUR"}, side:"debit"},
       {account:"2790", amount:{amount:"1200.00", currency:"EUR"}, side:"credit"}
     ]}
  ]
}' > "$work/split.json"
run_change_dry "$work/split.json"
change_apply "$work/split.json"
split_cs="$LAST_CS"
expect "split continuing description" "$(agj voucher show 4 | jq -r '.entry.body.body.description')" "Palkka: Maija Meikäläinen"
new_part="$(agj voucher numbers | jq -r '.numbers | map(select(.live)) | map(.number) | max')"
check_outputs 6

s4="$(snapshot_of 4)"
s_new="$(snapshot_of "$new_part")"
jq -n --argjson s4 "$s4" --argjson snew "$s_new" '{
  action: "merge", reason: "merge payroll back", actor: "agent",
  vouchers: [$s4, $snew], survivor: $s4,
  draft: {document_date:"2026-03-31", posting_date:"2026-03-31",
    description:"Palkkasumma maaliskuu 2026",
    postings:[
      {account:"5100", amount:{amount:"3000.00", currency:"EUR"}, side:"debit"},
      {account:"2790", amount:{amount:"3000.00", currency:"EUR"}, side:"credit"}
    ]}
}' > "$work/merge.json"
run_change_dry "$work/merge.json"
change_apply "$work/merge.json"
merge_cs="$LAST_CS"
check_outputs 5
show_cmd voucher changes "$merge_cs"

# 8. Undo each change, newest first. Each undo is a new changeset; nothing
#    disappears, and the number register keeps every retired number.
case_header "8. Undo each change"
undo_change() {
  local target="$1" reason="$2" file
  file="$work/undo-$target.json"
  jq -n --argjson target "$target" --arg reason "$reason" '{
    action: "undo", reason: $reason, actor: "agent", changeset: $target
  }' > "$file"
  change_apply "$file"
}
undo_change "$merge_cs" "undo payroll merge"
check_outputs 6
undo_change "$split_cs" "undo payroll split"
check_outputs 5
undo_change "$void_cs" "undo duplicate void"
check_outputs 6
undo_change "$edit_vat_cs" "undo wrong VAT edit"
check_outputs 6
undo_change "$edit_account_cs" "undo wrong account edit"
check_outputs 6
show_cmd voucher numbers

# 9. Make the intended corrections again under fresh request ids; the exact
#    earlier request ids stay bound to their first result.
case_header "9. Make the intended corrections again"
snap="$(snapshot_of 1)"
draft="$(agj voucher show 1 | jq -c '.draft | .postings[0].account = "7690" | .vat_expansion.net_account = "7690"')"
jq -n --argjson snap "$snap" --argjson draft "$draft" '{
  action: "edit", reason: "wrong expense account", actor: "agent",
  voucher: $snap, draft: $draft, request_id: "final-edit-account"
}' > "$work/edit-account-final.json"
change_apply "$work/edit-account-final.json"
check_outputs 6
snap="$(snapshot_of 2)"
jq -n --argjson snap "$snap" --argjson receipt "$receipt_vat" '{
  action: "edit", reason: "wrong VAT treatment", actor: "agent",
  voucher: $snap, receipt: $receipt, request_id: "final-edit-vat"
}' > "$work/edit-vat-final.json"
change_apply "$work/edit-vat-final.json"
check_outputs 6
snap="$(snapshot_of 3)"
jq -n --argjson snap "$snap" '{
  action: "void", reason: "duplicate invoice", actor: "agent",
  voucher: $snap, request_id: "final-void-duplicate"
}' > "$work/void-3-final.json"
change_apply "$work/void-3-final.json"
check_outputs 5

# Final month figures: the same month as the ordinary practice tutorial.
case_header "10. The month still reads correctly"
show_cmd voucher history 2
show_cmd voucher changes --limit 3
show_cmd voucher numbers
show_cmd voucher verify
report="$(agj report statements --period 2026-03 --company "Esimerkki Oy")"
expect "month result" "$(jq -r '.report.sections.month_income.result' <<<"$report")" "-3123.50"
expect "assets total" "$(jq -r '.report.sections.balance.assets_total' <<<"$report")" "2407.50"
expect "equity and liabilities total" "$(jq -r '.report.sections.balance.equity_liabilities_total' <<<"$report")" "2407.50"
expect "bank account" "$(jq -r '[.. | objects | select(.account == "1910") | .amount][0]' <<<"$report")" "2376.00"
expect "trade payables cleared" "$(jq -r '[.. | objects | select(.account == "2700") | .amount | tonumber][0] == 0' <<<"$report")" "true"
vat="$(agj file-vat preview --period 2026-03)"
expect "VAT field 307" "$(jq -r '.return_fields[] | select(.code == "307") | .amount.amount' <<<"$vat")" "31.50"
expect "VAT field 308" "$(jq -r '.return_fields[] | select(.code == "308") | .amount.amount' <<<"$vat")" "-31.50"
expect "VAT payment" "$(jq -r '.net_vat' <<<"$vat")" "-31.50"

# The number register explains every retired number and keeps numbers unique.
numbers="$(agj voucher numbers)"
expect "unique numbers" "$(jq -r '[.numbers[].number] | (length == (unique | length))' <<<"$numbers")" true
expect "number 3 retired" "$(jq -r '.numbers[] | select(.number == 3) | .live' <<<"$numbers")" false
expect "number 3 reason" "$(jq -r '.numbers[] | select(.number == 3) | .history[] | select(.kind == "voucher.retire") | .reason' <<<"$numbers" | tail -1)" "duplicate invoice"

# 11. Close the month; a late change is refused and nothing changes.
case_header "11. Close the month; a late change is refused"
print_cmd "run start close-period --period 2026-03"
run_id="$(agj run start close-period --period 2026-03 | jq -er '.run_id')"
print_cmd "run answer --run-id <run_id> --gate ApproveClose --answer approve"
ag run answer --run-id "$run_id" --gate ApproveClose --answer approve >/dev/null
expect "period sealed" "$(agj period show --period 2026-03 | jq -r '.state')" "sealed"
late="$(snapshot_of 2)"
late_draft="$(agj voucher show 2 | jq -c '.draft | .description = "late change"')"
jq -n --argjson snap "$late" --argjson draft "$late_draft" '{
  action: "edit", reason: "late change", actor: "agent", voucher: $snap, draft: $draft
}' > "$work/late.json"
print_cmd "voucher change --dry-run < late.json"
set +e
late_out="$(ag voucher change --dry-run < "$work/late.json" 2>&1)"
late_rc=$?
set -e
printf '%s\n' "$late_out"
[[ $late_rc -eq 1 ]] || fail "change to a sealed month was accepted"
grep -q 'PERIOD_SEALED' <<<"$late_out" || fail "sealed-month refusal lacks PERIOD_SEALED"
check_outputs 5

# 12. A command outside the trial model is refused by name and sends nothing.
case_header "12. A command outside the trial model is refused"
print_cmd "file-vat start <<< '{}'"
set +e
refused="$(agj file-vat start <<< '{}' 2>&1)"
refused_rc=$?
set -e
printf '%s\n' "$refused"
[[ $refused_rc -eq 1 ]] || fail "file-vat start ran on a trial home"
grep -q 'TRIAL_UNSUPPORTED' <<<"$refused" || fail "authority refusal lacks TRIAL_UNSUPPORTED"

echo "trial-practice-month: ok"
