//! One consistent, decoded read of the sealed books for a computation.
//!
//! A computation that needs many vouchers reads the fiscal store once here and
//! takes every body, identity, period row and VAT filing from that one value.
//! `Ledger::verified_snapshot` additionally verifies the whole hash chain and
//! reuses the bodies that verification already decoded; `Ledger::snapshot`
//! decodes the same rows for the read paths that locally decode a voucher
//! without walking the chain, preserving their existing refusal semantics.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use aggountant_model::{Date, FiscalCalendar, Hash, Instant, PeriodId, VoucherBody};

use crate::period::{
    ManualVatFilingEvidence, PeriodState, PeriodView, VatFilingReceipt, VatFilingRecord,
};
use crate::store::{
    FiscalSnapshot, FiscalYearRow, PeriodRow, StoredAttribution, StoredPeriodTransition,
    StoredVoucher,
};
use crate::voucher_read::{VoucherProvenanceView, VoucherView};
use crate::LedgerError;

/// Process-local counts of the ledger's expensive read operations, for tests
/// that assert a computation's read work does not grow with ledger size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadOperationCounts {
    pub snapshot_reads: u64,
    pub chain_verifications: u64,
    pub voucher_decodes: u64,
}

thread_local! {
    static READ_COUNTS: Cell<ReadOperationCounts> = const {
        Cell::new(ReadOperationCounts {
            snapshot_reads: 0,
            chain_verifications: 0,
            voucher_decodes: 0,
        })
    };
}

/// The current thread's read-operation counts. Not part of the bookkeeping
/// contract: intended for tests that count operations instead of time.
#[doc(hidden)]
pub fn read_operation_counts() -> ReadOperationCounts {
    READ_COUNTS.with(Cell::get)
}

/// Zero this thread's read-operation counts.
#[doc(hidden)]
pub fn reset_read_operation_counts() {
    READ_COUNTS.with(|counts| counts.set(ReadOperationCounts::default()));
}

pub(crate) fn record_snapshot_read() {
    READ_COUNTS.with(|counts| {
        let mut value = counts.get();
        value.snapshot_reads += 1;
        counts.set(value);
    });
}

pub(crate) fn record_chain_verification() {
    READ_COUNTS.with(|counts| {
        let mut value = counts.get();
        value.chain_verifications += 1;
        counts.set(value);
    });
}

pub(crate) fn record_voucher_decode() {
    READ_COUNTS.with(|counts| {
        let mut value = counts.get();
        value.voucher_decodes += 1;
        counts.set(value);
    });
}

struct SnapshotVoucher {
    stored: StoredVoucher,
    body: VoucherBody,
}

/// One consistent read of the fiscal store with every voucher decoded once.
pub struct BookSnapshot {
    vouchers: Vec<SnapshotVoucher>,
    by_number: BTreeMap<u64, usize>,
    calendar: FiscalCalendar,
    head_number: u64,
    head_hash: Hash,
    periods: Vec<PeriodRow>,
    period_transitions: Vec<StoredPeriodTransition>,
    fiscal_years: Vec<FiscalYearRow>,
    attributions: Vec<StoredAttribution>,
}

impl BookSnapshot {
    pub(crate) fn new(snapshot: FiscalSnapshot, bodies: Vec<VoucherBody>) -> Self {
        assert_eq!(
            snapshot.vouchers.len(),
            bodies.len(),
            "one decoded body per stored voucher"
        );
        let mut vouchers = Vec::with_capacity(bodies.len());
        let mut by_number = BTreeMap::new();
        for (stored, body) in snapshot.vouchers.into_iter().zip(bodies) {
            let index = vouchers.len();
            by_number.insert(stored.number, index);
            vouchers.push(SnapshotVoucher { stored, body });
        }
        Self {
            vouchers,
            by_number,
            calendar: snapshot.calendar,
            head_number: snapshot.head_number,
            head_hash: snapshot.head_hash,
            periods: snapshot.periods,
            period_transitions: snapshot.period_transitions,
            fiscal_years: snapshot.fiscal_years,
            attributions: snapshot.attributions,
        }
    }

    /// The verified chain head the snapshot was read at.
    pub fn chain_head_number(&self) -> u64 {
        self.head_number
    }

    /// The verified chain head hash, lowercase hex.
    pub fn chain_head_hash(&self) -> String {
        self.head_hash.to_hex()
    }

    pub fn calendar(&self) -> &FiscalCalendar {
        &self.calendar
    }

    fn view(entry: &SnapshotVoucher) -> VoucherView {
        VoucherView {
            number: entry.stored.number,
            voucher_hash: entry.stored.hash.to_hex(),
            body: entry.body.clone(),
            provenance: VoucherProvenanceView {
                actor: entry.stored.provenance.actor.clone(),
                natural_key: entry.stored.provenance.natural_key.clone(),
                request_hash: entry.stored.provenance.request_hash.clone(),
                source_fingerprint: entry.stored.provenance.source_fingerprint.clone(),
                policy_set: entry.stored.provenance.policy_set.clone(),
                software_version: entry.stored.provenance.software_version.clone(),
                chart_version: entry.stored.provenance.chart_version.clone(),
                sealed_at: entry.stored.provenance.sealed_at.clone(),
                sent_hash: entry.stored.provenance.sent_hash.clone(),
            },
        }
    }

    /// The local record checks `decode_view` makes without re-decoding the body:
    /// the stored hash binds the stored `prev_hash` and canonical bytes, and the
    /// body's number and chart version agree with the relational row.
    fn local_check(entry: &SnapshotVoucher) -> Result<(), LedgerError> {
        let stored = &entry.stored;
        let recomputed = aggountant_wire::chain_hash(&stored.prev_hash, &stored.canonical);
        if recomputed != stored.hash {
            return Err(LedgerError::VoucherReadCorrupt(format!(
                "voucher {} hash does not bind its stored prev_hash and canonical body",
                stored.number
            )));
        }
        if entry.body.number() != stored.number {
            return Err(LedgerError::VoucherReadCorrupt(format!(
                "row number {} holds a canonical body numbered {}",
                stored.number,
                entry.body.number()
            )));
        }
        if entry.body.chart_version() != stored.chart_version {
            return Err(LedgerError::VoucherReadCorrupt(format!(
                "voucher {} chart_version column disagrees with its canonical body",
                stored.number
            )));
        }
        if stored.provenance.chart_version != stored.chart_version {
            return Err(LedgerError::VoucherReadCorrupt(format!(
                "voucher {} stored provenance chart_version disagrees with its row",
                stored.number
            )));
        }
        if stored.provenance.sealed_at != stored.sealed_at {
            return Err(LedgerError::VoucherReadCorrupt(format!(
                "voucher {} stored provenance sealed_at disagrees with its row",
                stored.number
            )));
        }
        Ok(())
    }

    fn find(&self, number: u64) -> Result<&SnapshotVoucher, LedgerError> {
        if number == 0 {
            return Err(LedgerError::InvalidVoucherRead(
                "voucher number must be a positive integer, got 0".into(),
            ));
        }
        self.by_number
            .get(&number)
            .map(|&index| &self.vouchers[index])
            .ok_or_else(|| {
                LedgerError::VoucherNotFound(format!(
                    "no sealed voucher exists with number {number}"
                ))
            })
    }

    /// The decoded view of one voucher in this snapshot, checked against its row.
    pub fn voucher(&self, number: u64) -> Result<VoucherView, LedgerError> {
        let entry = self.find(number)?;
        Self::local_check(entry)?;
        Ok(Self::view(entry))
    }

    /// The stable journal voucher ID when this snapshot was loaded from the
    /// gated journal store (R2 report bridge). Legacy snapshots return `None`.
    pub fn journal_voucher_id(&self, number: u64) -> Option<String> {
        let index = *self.by_number.get(&number)?;
        let entry = &self.vouchers[index];
        let value: serde_json::Value = serde_json::from_slice(&entry.stored.canonical).ok()?;
        if value.get("record_type").and_then(|v| v.as_str())
            == Some(aggountant_model::RECORD_TYPE_VOUCHER_V2)
        {
            value.get("id").and_then(|v| v.as_str()).map(str::to_owned)
        } else {
            None
        }
    }

    /// The decoded body of one voucher in this snapshot.
    pub fn voucher_body(&self, number: u64) -> Option<&VoucherBody> {
        self.by_number
            .get(&number)
            .map(|&index| &self.vouchers[index].body)
    }

    /// One voucher's sealed hash and source fingerprint: what a filing proposal
    /// binds about it, checked against its row.
    pub fn voucher_source(&self, number: u64) -> Result<(String, Option<String>), LedgerError> {
        let entry = self.find(number)?;
        Self::local_check(entry)?;
        Ok((
            entry.stored.hash.to_hex(),
            entry.stored.provenance.source_fingerprint.clone(),
        ))
    }

    /// The authoritative period row as a view, with an unseen period `Open`.
    pub fn period_view(&self, period: &PeriodId) -> PeriodView {
        let period_id = period.to_string();
        match self.periods.iter().find(|row| row.period_id == period_id) {
            Some(row) => PeriodView {
                period: row.period_id.clone(),
                state: row.state,
                owning_run_id: row.owning_run_id.clone(),
                vat_filed: row.vat_filed,
                head_transition_seq: row.head_seq,
                head_transition_hash: row.head_hash.to_hex(),
            },
            None => PeriodView {
                period: period_id,
                state: PeriodState::Open,
                owning_run_id: None,
                vat_filed: false,
                head_transition_seq: 0,
                head_transition_hash: Hash::zero().to_hex(),
            },
        }
    }

    /// Every VAT filing recorded for the period, oldest first.
    pub fn vat_filings(&self, period: &PeriodId) -> Vec<VatFilingRecord> {
        let period_id = period.to_string();
        self.period_transitions
            .iter()
            .filter(|t| {
                t.period_id == period_id && t.from_state == "Sealed" && t.to_state == "Sealed"
            })
            .enumerate()
            .map(|(index, t)| VatFilingRecord {
                filing: index as u32 + 1,
                recorded_at: t.ts.clone(),
                run_id: t.owning_run_id.clone(),
                sent_hash: t.sent_hash.clone(),
                receipt: t
                    .receipt_unique_identifier
                    .clone()
                    .zip(t.receipt_accepted_timestamp.clone())
                    .map(|(unique_identifier, accepted_timestamp)| VatFilingReceipt {
                        unique_identifier,
                        accepted_timestamp,
                    }),
                manual: t
                    .manual_channel
                    .clone()
                    .zip(t.manual_evidence_ref.clone())
                    .map(|(channel, evidence_ref)| ManualVatFilingEvidence {
                        channel,
                        evidence_ref,
                        remote_status_evidence_ref: t.remote_status_evidence_ref.clone(),
                    }),
            })
            .collect()
    }

    /// The vouchers whose `posting_date` maps to `period`, in number order.
    pub fn period_vouchers(&self, period: &PeriodId) -> Vec<VoucherBody> {
        self.vouchers
            .iter()
            .filter(|voucher| period.contains(voucher.body.posting_date()))
            .map(|voucher| voucher.body.clone())
            .collect()
    }

    /// The vouchers whose VAT belongs to `period`'s return, in number order.
    pub fn vat_period_vouchers(&self, period: &PeriodId) -> Vec<VoucherBody> {
        self.vouchers
            .iter()
            .filter(|voucher| voucher.body.in_vat_period(period))
            .map(|voucher| voucher.body.clone())
            .collect()
    }

    /// Vouchers sealed as corrections to `period`'s VAT return after `cutoff`.
    pub fn vat_corrections_sealed_after(
        &self,
        period: &PeriodId,
        cutoff: Instant,
    ) -> Result<Vec<u64>, LedgerError> {
        let mut numbers = Vec::new();
        for voucher in &self.vouchers {
            if voucher.body.corrects_vat_period() != Some(period) {
                continue;
            }
            let sealed_at = Instant::parse(&voucher.stored.sealed_at).map_err(|_| {
                LedgerError::Store(format!(
                    "unreadable seal timestamp {:?}",
                    voucher.stored.sealed_at
                ))
            })?;
            if sealed_at > cutoff {
                numbers.push(voucher.stored.number);
            }
        }
        Ok(numbers)
    }

    /// The sealed vouchers whose statement year is `year`, in number order.
    pub fn year_vouchers(&self, year: i32) -> Result<Vec<VoucherBody>, LedgerError> {
        let effective_of: BTreeMap<u64, i32> = self
            .attributions
            .iter()
            .map(|a| (a.voucher_number, a.effective_year))
            .collect();
        let mut vouchers = Vec::new();
        for voucher in &self.vouchers {
            let posting_year = self.calendar.year_of(voucher.body.posting_date())?.year();
            let statement_year = effective_of
                .get(&voucher.stored.number)
                .copied()
                .unwrap_or(posting_year);
            if statement_year == year {
                vouchers.push(voucher.body.clone());
            }
        }
        Ok(vouchers)
    }

    /// Canonical close coverage for fiscal year `year`, from this snapshot's
    /// calendar and period rows.
    pub fn year_close_periods(&self, year: i32) -> Result<Vec<PeriodId>, LedgerError> {
        year_close_periods_from(&self.calendar, &self.periods, year)
    }

    /// The natural keys of vouchers attributed to statement year `year`, and the
    /// `(number, natural key)` rows sealed under `prefix` with no attribution.
    /// Each attributed voucher passes the same local record check `voucher(number)`
    /// makes, so a corrupt attributed voucher refuses here instead of being
    /// silently left out of the year's plan.
    pub fn close_year_voucher_keys(
        &self,
        year: i32,
        prefix: &str,
    ) -> Result<crate::CloseYearVoucherKeys, LedgerError> {
        let mut attributed_keys = BTreeSet::new();
        for attribution in self
            .attributions
            .iter()
            .filter(|attribution| attribution.effective_year == year)
        {
            let view = self.voucher(attribution.voucher_number)?;
            attributed_keys.insert(view.provenance.natural_key);
        }
        let attributed: BTreeSet<u64> = self
            .attributions
            .iter()
            .map(|attribution| attribution.voucher_number)
            .collect();
        let unattributed = self
            .vouchers
            .iter()
            .filter(|voucher| {
                voucher.stored.provenance.natural_key.starts_with(prefix)
                    && !attributed.contains(&voucher.stored.number)
            })
            .map(|voucher| {
                (
                    voucher.stored.number,
                    voucher.stored.provenance.natural_key.clone(),
                )
            })
            .collect();
        Ok(crate::CloseYearVoucherKeys {
            attributed: attributed_keys,
            unattributed,
        })
    }

    /// Every stored voucher paired with its decoded body, in number order.
    pub(crate) fn voucher_entries(&self) -> impl Iterator<Item = (&StoredVoucher, &VoucherBody)> {
        self.vouchers
            .iter()
            .map(|voucher| (&voucher.stored, &voucher.body))
    }

    pub(crate) fn periods(&self) -> &[PeriodRow] {
        &self.periods
    }

    pub(crate) fn fiscal_years(&self) -> &[FiscalYearRow] {
        &self.fiscal_years
    }

    pub(crate) fn attributions(&self) -> &[StoredAttribution] {
        &self.attributions
    }
}

/// Canonical close coverage for fiscal year `year` over a calendar and its
/// authoritative period rows. A calendar year keeps its existing rule: an active
/// monthly row selects all twelve months; otherwise retained legacy years use
/// four quarters. Reopened `Open` remnants do not select a mode, so a year can
/// deliberately switch only after all old coverage has been reopened. A fiscal
/// year that is not a calendar year is closed by its months only; active quarter
/// coverage inside it is refused rather than mapped.
pub(crate) fn year_close_periods_from(
    calendar: &FiscalCalendar,
    periods: &[PeriodRow],
    year: i32,
) -> Result<Vec<PeriodId>, LedgerError> {
    let fiscal_year = calendar.year(year)?;
    let mut uses_months = false;
    for row in periods {
        let period = PeriodId::parse(&row.period_id).map_err(|error| {
            LedgerError::Store(format!(
                "invalid period_id {:?} in fiscal store: {error}",
                row.period_id
            ))
        })?;
        let active = row.state != PeriodState::Open || row.vat_filed;
        if !active {
            continue;
        }
        if fiscal_year.is_calendar_year() {
            if period.year() == year && period.is_month() {
                uses_months = true;
                break;
            }
        } else if !period.is_month() {
            let (first, last) = period.month_bounds();
            let overlaps = (first..=last).any(|month| {
                Date::from_ymd(period.year(), month.into(), 1)
                    .is_ok_and(|day| fiscal_year.contains(day))
            });
            if overlaps {
                return Err(LedgerError::PeriodTransitionConflict(format!(
                    "fiscal year {year} ({}..{}) is closed by month, but quarter {period} \
                     inside it is {}",
                    fiscal_year.start(),
                    fiscal_year.end(),
                    row.state.as_str()
                )));
            }
        }
    }
    if !fiscal_year.is_calendar_year() {
        return Ok(fiscal_year.month_periods()?);
    }
    if uses_months {
        (1..=12)
            .map(|month| PeriodId::new_month(year, month).map_err(LedgerError::from))
            .collect()
    } else {
        (1..=4)
            .map(|quarter| PeriodId::new(year, quarter).map_err(LedgerError::from))
            .collect()
    }
}
