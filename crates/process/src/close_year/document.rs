//! Private, append-only interview evidence, independent of the close Run.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use aggountant_domain::year_document::interview::{
    equity_row, is_loan_receivable_account, is_other_expense_account, sort_notes, Answer, Answers,
    Auditor, EquityBooks, EquityMovement, EquityPeriod, InterviewContext, InterviewIssue,
    LargestExpense, LoanActivity, Note, OpeningCandidate, People, Question, Rules,
};
use aggountant_domain::{DocumentPoint, DocumentPointStatus};
use aggountant_model::Instant;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::*;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentUpdate {
    pub year: i32,
    pub revision: u64,
    pub binding: String,
    pub context: DocumentUpdateContext,
    pub answer: Answer,
    pub respondent: String,
    pub source: String,
    pub source_date: Date,
    pub evidence: String,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DocumentUpdateContext {
    Input { close: CloseYearInput },
    Run { run_id: String },
}

#[derive(Debug, Serialize)]
pub struct DocumentUpdated {
    pub year: i32,
    pub revision: u64,
    pub key: Question,
    pub dry_run: bool,
    pub notes: Vec<Note>,
    pub next_action: &'static str,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct YearFile {
    schema_version: u32,
    start: Date,
    end: Date,
    answers: Vec<Revision>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    revision: u64,
    answer: Answer,
    respondent: String,
    source: String,
    source_date: Date,
    evidence: String,
    recorded_at: Instant,
    supersedes: Option<u64>,
    reason: Option<String>,
    dependencies: Value,
    shown_binding: String,
}

impl Revision {
    fn same_request(&self, input: &DocumentUpdate) -> bool {
        self.revision.checked_sub(1) == Some(input.revision)
            && self.shown_binding == input.binding
            && self.answer == input.answer
            && self.respondent == input.respondent
            && self.source == input.source
            && self.source_date == input.source_date
            && self.evidence == input.evidence
            && self.reason == input.reason
    }
}

impl YearFile {
    fn revision(&self) -> u64 {
        self.answers.len() as u64
    }

    fn latest(&self, q: Question) -> Option<&Revision> {
        self.answers.iter().rev().find(|r| r.answer.key() == q)
    }

    fn read(path: &Path, start: Date, end: Date) -> Result<Self, ProcessError> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self {
                    schema_version: 1,
                    start,
                    end,
                    answers: Vec::new(),
                })
            }
            Err(e) => return Err(store(e)),
        };
        if file.metadata().map_err(store)?.permissions().mode() & 0o077 != 0 {
            return Err(ProcessError::Store(
                "document-input.json must be private (mode 0600)".into(),
            ));
        }
        let file: Self = serde_json::from_reader(file).map_err(|_| {
            ProcessError::Store(
                "cannot read document-input.json; restore the private interview file from backup"
                    .into(),
            )
        })?;
        if file.schema_version != 1 {
            return Err(ProcessError::DocumentUnsupported(
                "unsupported document-input.json schema version".into(),
            ));
        }
        if file.start != start || file.end != end {
            return Err(ProcessError::DocumentStale(
                "the fiscal interval has changed; preserve the old interview before starting again"
                    .into(),
            ));
        }
        let mut known = BTreeMap::new();
        for (index, r) in file.answers.iter().enumerate() {
            if r.revision != (index + 1) as u64
                || r.supersedes != known.insert(r.answer.key(), r.revision)
            {
                return Err(ProcessError::Store(
                    "invalid interview revision chain; restore document-input.json from backup"
                        .into(),
                ));
            }
        }
        Ok(file)
    }

    fn active(&self, ctx: &InterviewContext<'_>) -> Result<Answers, ProcessError> {
        let mut active = BTreeMap::new();
        for q in Question::ORDER {
            if let Some(r) = self.latest(q) {
                if ctx.applies(q, &active).map_err(map_document_domain)?
                    && r.dependencies
                        == ctx.dependencies(q, &active).map_err(map_document_domain)?
                {
                    active.insert(q, r.answer.clone());
                }
            }
        }
        Ok(active)
    }
}

fn path_for(home: &Path, year: i32) -> PathBuf {
    home.join("archive")
        .join(year.to_string())
        .join("document-input.json")
}

fn store(e: io::Error) -> ProcessError {
    ProcessError::Store(format!("year-end interview storage: {e}"))
}

fn digest(value: &impl Serialize) -> Result<String, ProcessError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|_| ProcessError::Store("cannot encode interview context".into()))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

fn sync_dir(dir: &Path) -> Result<(), ProcessError> {
    File::open(dir).and_then(|d| d.sync_all()).map_err(store)
}

fn lock(path: &Path) -> Result<File, ProcessError> {
    let dir = path.parent().expect("interview year folder");
    let archive = dir.parent().expect("archive folder");
    DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(dir)
        .map_err(store)?;
    sync_dir(archive.parent().expect("home folder"))?;
    sync_dir(archive)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(".document-input.lock"))
        .map_err(store)?;
    // Never unlink the lock: a waiter may already hold its inode open.
    file.lock().map_err(store)?;
    Ok(file)
}

fn publish(path: &Path, file: &YearFile) -> Result<(), ProcessError> {
    let dir = path.parent().expect("interview year folder");
    let tmp = dir.join(".document-input.tmp");
    match fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(store(e)),
    }
    let mut staged = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(store)?;
    serde_json::to_writer_pretty(&mut staged, file)
        .map_err(|_| ProcessError::Store("cannot write the private interview file".into()))?;
    staged.write_all(b"\n").map_err(store)?;
    staged.sync_all().map_err(store)?;
    fs::rename(&tmp, path).map_err(store)?;
    sync_dir(dir)
}

fn map_issue(i: InterviewIssue) -> ProcessError {
    let message = format!("{}: {}", i.key.key(), i.message);
    if i.unsupported {
        ProcessError::DocumentUnsupported(message)
    } else {
        ProcessError::DocumentAnswer(message)
    }
}

pub(super) struct Projection {
    document: YearDocument,
    statements: Option<Statements>,
    blockers: Vec<String>,
    warnings: Vec<CloseYearWarning>,
    run: Option<String>,
    equity: Option<EquityBooks>,
    loan_activity: Option<LoanActivity>,
    depreciation: Vec<DepreciationLine>,
    largest_expense: Option<LargestExpense>,
    start: Date,
    end: Date,
    today: Date,
    /// Raw evidence used to recompute the interview analysis when an answer
    /// identifies the opening vouchers.
    data: Option<aggountant_ledger::FiscalYearData>,
    input: CloseYearInput,
    previous_equity: Option<EquityPeriod>,
    covered: BTreeSet<String>,
    explicit_openings: BTreeSet<u64>,
    canceled: BTreeSet<u64>,
    voucher_numbers: Vec<u64>,
    opening_candidates: Vec<OpeningCandidate>,
    books_mark_opening: bool,
    books_fingerprint: String,
    vat_filed: Vec<(PeriodId, bool)>,
}

impl Projection {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        document: YearDocument,
        statements: Option<Statements>,
        blockers: Vec<String>,
        warnings: Vec<CloseYearWarning>,
        run: Option<String>,
        ledger: &Ledger,
        input: &CloseYearInput,
        depreciation: Vec<DepreciationLine>,
        clock: &dyn Clock,
    ) -> Result<Self, ProcessError> {
        let fiscal = ledger.fiscal_year(document.year)?;
        let mut data = None;
        let mut previous_equity = None;
        let mut covered = BTreeSet::new();
        let mut explicit_openings = BTreeSet::new();
        let canceled = BTreeSet::new();
        let mut voucher_numbers = Vec::new();
        let mut opening_candidates = Vec::new();
        let mut books_mark_opening = false;
        let mut books_fingerprint = digest(&("no-statements", &input))?;
        let vat_filed: Vec<(PeriodId, bool)> = ledger
            .year_close_periods(document.year)?
            .into_iter()
            .map(|period| Ok((period.clone(), ledger.period_view(&period)?.vat_filed)))
            .collect::<Result<_, ProcessError>>()?;
        if statements.is_some() {
            let year_data = ledger.fiscal_year_data(document.year)?;
            for attribution in ledger.adjustment_attributions_for_year(document.year)? {
                covered.insert(
                    ledger
                        .voucher(attribution.voucher_number)?
                        .provenance
                        .natural_key,
                );
            }
            voucher_numbers = year_data.vouchers.iter().map(|v| v.number()).collect();
            opening_candidates = year_data
                .vouchers
                .iter()
                .filter(|v| {
                    v.postings()
                        .iter()
                        .any(|p| equity_row(p.account.as_str()).is_some())
                })
                .map(|v| OpeningCandidate {
                    number: v.number(),
                    date: v.posting_date(),
                    description: v.description().to_string(),
                })
                .collect();
            explicit_openings = year_data
                .vouchers
                .iter()
                .filter(|v| v.is_opening_balance())
                .map(|v| v.number())
                .collect();
            books_mark_opening =
                !explicit_openings.is_empty() || year_data.opening_balance.is_some();
            books_fingerprint = digest(&(
                year_data
                    .vouchers
                    .iter()
                    .map(|v| (v.number(), v.is_opening_balance(), v.postings()))
                    .collect::<Vec<_>>(),
                year_data.opening_balance.as_ref().map(|o| o.postings()),
                input,
            ))?;
            // The previous year's own movements, when it is sealed in these books.
            let calendar = ledger.fiscal_calendar()?;
            if let Some(year) = document
                .comparison
                .previous_year
                .filter(|year| calendar.year(*year).is_ok())
            {
                if ledger.fiscal_year_view(year)?.state
                    == aggountant_ledger::FiscalYearState::Sealed
                {
                    let prev = ledger.fiscal_year_data(year)?;
                    previous_equity = Some(equity_period(&prev));
                }
            }
            data = Some(year_data);
        }
        let mut projection = Self {
            document,
            statements,
            blockers,
            warnings,
            run,
            equity: None,
            loan_activity: None,
            depreciation,
            largest_expense: None,
            start: fiscal.start(),
            end: fiscal.end(),
            today: clock_today(clock)?,
            data,
            input: input.clone(),
            previous_equity,
            covered,
            explicit_openings: explicit_openings.clone(),
            canceled,
            voucher_numbers,
            opening_candidates,
            books_mark_opening,
            books_fingerprint,
            vat_filed,
        };
        projection.rebuild_analysis(&explicit_openings)?;
        Ok(projection)
    }

    fn selected_openings(&self, active: &Answers) -> BTreeSet<u64> {
        let mut selected = self.explicit_openings.clone();
        if !self.books_mark_opening {
            if let Some(Answer::OpeningBalances(chosen)) = active.get(&Question::OpeningBalances) {
                selected.extend(chosen.vouchers.iter().copied());
            }
        }
        selected
    }

    fn rebuild_analysis(&mut self, opening_candidates: &BTreeSet<u64>) -> Result<(), ProcessError> {
        let Some(data) = &self.data else {
            self.equity = None;
            self.loan_activity = None;
            self.largest_expense = None;
            return Ok(());
        };
        let canceled = reversal_canceled(&data.vouchers, opening_candidates);
        let selected_openings: BTreeSet<u64> =
            opening_candidates.difference(&canceled).copied().collect();
        self.canceled = canceled;
        let statements_ref = self.statements.as_ref();
        let loan = |id: &AccountId| is_loan_receivable_account(id.as_str());
        let pending = |c: &&CorrectionInput| {
            !self.covered.contains(&correction_natural_key(
                self.document.year,
                &c.correction_id,
            ))
        };
        let by_row = |postings: &[aggountant_model::Posting]| {
            let mut rows = BTreeMap::<String, Decimal>::new();
            for p in postings {
                if let Some(row) = equity_row(p.account.as_str()) {
                    *rows.entry(row.into()).or_default() -= p.signed_amount();
                }
            }
            rows
        };
        let base_opening = data.opening_balance.as_ref().map(|o| by_row(o.postings()));
        let carried = statements_ref.and_then(previous_carried_equity);
        let opening_vouchers: Vec<&aggountant_model::VoucherBody> = data
            .vouchers
            .iter()
            .filter(|v| selected_openings.contains(&v.number()))
            .collect();
        let mut opening_voucher_equity = BTreeMap::<String, Decimal>::new();
        for voucher in &opening_vouchers {
            for (row, amount) in by_row(voucher.postings()) {
                if !amount.is_zero() {
                    *opening_voucher_equity.entry(row).or_default() += amount;
                }
            }
        }
        let mut current = EquityPeriod {
            opening: if opening_vouchers.is_empty() {
                base_opening.clone()
            } else {
                base_opening.clone().or(carried.clone())
            },
            movements: Vec::new(),
        };
        if !opening_vouchers.is_empty() {
            let start = current.opening.clone().unwrap_or_default();
            let mut rows: BTreeSet<String> = start.keys().cloned().collect();
            rows.extend(opening_voucher_equity.keys().cloned());
            let cutover_date = opening_vouchers
                .iter()
                .map(|v| v.posting_date())
                .min()
                .unwrap_or(self.end);
            for row_id in rows {
                let before = start.get(&row_id).copied().unwrap_or_default();
                let at_move = opening_voucher_equity
                    .get(&row_id)
                    .copied()
                    .unwrap_or_default();
                let diff = at_move - before;
                if !diff.is_zero() {
                    current.movements.push(EquityMovement {
                        id: format!("before-move:{row_id}"),
                        date: cutover_date,
                        row_id,
                        amount: diff,
                        description: "Avaavat saldot".to_string(),
                        before_move: true,
                    });
                }
            }
        }
        let end = self.end;
        for c in self.input.corrections.iter().filter(pending) {
            current.movements.extend(planned_equity(
                &format!("correction:{}", c.correction_id),
                end,
                &c.description,
                (&c.debit_account, &c.credit_account, &c.amount),
            ));
        }
        for a in self.input.accruals.iter().filter(|a| {
            !self
                .covered
                .contains(&accrual_natural_key(self.document.year, &a.accrual_id))
        }) {
            current.movements.extend(planned_equity(
                &format!("accrual:{}", a.accrual_id),
                end,
                &a.description,
                (&a.debit_account, &a.credit_account, &a.amount),
            ));
        }
        for voucher in &data.vouchers {
            if self.canceled.contains(&voucher.number())
                || selected_openings.contains(&voucher.number())
            {
                continue;
            }
            for (row_id, amount) in by_row(voucher.postings()) {
                if !amount.is_zero() {
                    current.movements.push(EquityMovement {
                        id: format!("{}:{row_id}", voucher.number()),
                        date: voucher.posting_date(),
                        row_id,
                        amount,
                        description: voucher.description().to_owned(),
                        before_move: false,
                    });
                }
            }
        }
        let equity = EquityBooks {
            current,
            previous: self.previous_equity.clone(),
        };
        let largest_expense = data
            .vouchers
            .iter()
            .filter(|v| {
                !self.canceled.contains(&v.number()) && !selected_openings.contains(&v.number())
            })
            .flat_map(|v| v.postings().iter().map(move |p| (v, p)))
            .filter(|(_, p)| p.side == Side::Debit && is_other_expense_account(p.account.as_str()))
            .max_by_key(|(v, p)| (p.amount.amount(), std::cmp::Reverse(v.number())))
            .map(|(v, p)| LargestExpense {
                amount: p.amount.amount(),
                date: v.document_date(),
                description: v.description().to_owned(),
            });
        let previous_row = |key: &str| -> Decimal {
            statements_ref
                .and_then(|s| s.comparison.as_ref())
                .and_then(|c| c.figures())
                .and_then(|figures| {
                    figures
                        .balance
                        .iter()
                        .find(|row| row.row_id == key)
                        .and_then(|row| row.amount.parse::<Decimal>().ok())
                })
                .unwrap_or_default()
        };
        let opening = if self.document.comparison.kind
            == aggountant_domain::DocumentComparisonKind::FirstFiscalYear
        {
            Decimal::ZERO
        } else {
            previous_row("BS-A-BII4")
        };
        let mut opening_voucher_loan = Decimal::ZERO;
        for voucher in &opening_vouchers {
            for posting in voucher.postings().iter().filter(|p| loan(&p.account)) {
                opening_voucher_loan += posting.signed_amount();
            }
        }
        let before_move = !opening_vouchers.is_empty();
        let pre_move = if before_move {
            opening_voucher_loan - opening
        } else {
            Decimal::ZERO
        };
        let mut movements = Vec::new();
        let (mut debit, mut credit) = (Decimal::ZERO, Decimal::ZERO);
        for voucher in &data.vouchers {
            if self.canceled.contains(&voucher.number())
                || selected_openings.contains(&voucher.number())
            {
                continue;
            }
            let (mut voucher_debit, mut voucher_credit) = (Decimal::ZERO, Decimal::ZERO);
            for posting in voucher.postings().iter().filter(|p| loan(&p.account)) {
                movements.push((voucher.number(), posting));
                match posting.side {
                    Side::Debit => voucher_debit += posting.amount.amount(),
                    Side::Credit => voucher_credit += posting.amount.amount(),
                }
            }
            // A move between two loan-receivable accounts is a reclassification,
            // not a new advance and repayment.
            let internal = voucher_debit.min(voucher_credit);
            debit += voucher_debit - internal;
            credit += voucher_credit - internal;
        }
        let corrections: Vec<_> = self
            .input
            .corrections
            .iter()
            .filter(pending)
            .filter(|c| loan(&c.debit_account) || loan(&c.credit_account))
            .collect();
        let accruals: Vec<_> = self
            .input
            .accruals
            .iter()
            .filter(|a| {
                !self
                    .covered
                    .contains(&accrual_natural_key(self.document.year, &a.accrual_id))
            })
            .filter(|a| loan(&a.debit_account) || loan(&a.credit_account))
            .collect();
        for (dr, cr, amount) in corrections
            .iter()
            .map(|c| (&c.debit_account, &c.credit_account, &c.amount))
            .chain(
                accruals
                    .iter()
                    .map(|a| (&a.debit_account, &a.credit_account, &a.amount)),
            )
        {
            match (loan(dr), loan(cr)) {
                (true, true) => {}
                (true, false) => debit += amount.amount(),
                (false, true) => credit += amount.amount(),
                (false, false) => {}
            }
        }
        let loan_activity = LoanActivity {
            opening: opening.to_string(),
            debit: debit.to_string(),
            credit: credit.to_string(),
            pre_move: pre_move.to_string(),
            before_move,
            fingerprint: digest(&(
                &self.voucher_numbers,
                selected_openings,
                &self.canceled,
                movements,
                corrections,
                accruals,
            ))?,
        };
        self.equity = Some(equity);
        self.loan_activity = Some(loan_activity);
        self.largest_expense = largest_expense;
        if !self.vat_filed.is_empty() {
            let first = super::first_program_date_from(data, Some(opening_candidates));
            let mut earlier = Vec::new();
            let mut unfiled = Vec::new();
            for (period, filed) in &self.vat_filed {
                if !*filed {
                    if first.is_some_and(|first| period.last_date() < first) {
                        earlier.push(period.clone());
                    } else {
                        unfiled.push(period.clone());
                    }
                }
            }
            self.warnings
                .retain(|warning| warning.code != super::WARNING_VAT_UNFILED);
            if !earlier.is_empty() || !unfiled.is_empty() {
                self.warnings
                    .push(super::vat_unfiled_warning(&earlier, &unfiled));
            }
        }
        Ok(())
    }

    fn context(&self) -> InterviewContext<'_> {
        InterviewContext {
            doc: &self.document,
            statements: self.statements.as_ref(),
            start: self.start,
            end: self.end,
            today: self.today,
            equity: self.equity.as_ref(),
            loan_activity: self.loan_activity.as_ref(),
            depreciation: &self.depreciation,
            largest_expense: self.largest_expense.as_ref(),
            voucher_numbers: &self.voucher_numbers,
            opening_candidates: &self.opening_candidates,
            books_mark_opening: self.books_mark_opening,
        }
    }

    fn binding(&self, revision: u64) -> Result<String, ProcessError> {
        digest(&(
            revision,
            self.start,
            self.end,
            &self.run,
            self.statements.as_ref().map(Statements::statements_hash),
            &self.books_fingerprint,
            &self.depreciation,
            self.today,
        ))
    }

    /// Read the year file and settle the active answers, including an answer
    /// that identifies the opening vouchers, before the draft is shown or an
    /// answer is recorded.
    fn with_active(&mut self, home: &Path) -> Result<(YearFile, Answers, String), ProcessError> {
        let path = path_for(home, self.document.year);
        let file = YearFile::read(&path, self.start, self.end)?;
        let mut active = BTreeMap::new();
        for _ in 0..4 {
            let selected = {
                let ctx = self.context();
                active = file.active(&ctx)?;
                self.selected_openings(&active)
            };
            self.rebuild_analysis(&selected)?;
            let settled = {
                let ctx = self.context();
                file.active(&ctx)?
            };
            if settled == active {
                break;
            }
            active = settled;
        }
        let revision = file.revision();
        let binding = self.binding(revision)?;
        Ok((file, active, binding))
    }

    pub(super) fn show(mut self, home: &Path) -> Result<CloseYearDocument, ProcessError> {
        let (file, active, binding) = self.with_active(home)?;
        let revision = file.revision();
        let context = self.context();
        let mut points = Vec::new();
        let mut notes = Vec::new();
        let mut identity = None;
        let mut people = Vec::new();
        let rules = match context.rules(&active) {
            Ok(rules) => rules,
            Err(issue) => {
                points.push(settle_first(
                    "size-class",
                    "Millä säännöillä tilinpäätös tehdään?",
                    &issue.message,
                ));
                None
            }
        };
        match context.derived_notes(&active) {
            Ok(derived) => notes = derived,
            Err(issue) if issue.key == Question::EquityMovements => points.push(settle_first(
                "equity-mismatch",
                "Miksi oma pääoma ei täsmää edelliseen tilinpäätökseen?",
                &issue.message,
            )),
            // The size class already has its point.
            Err(_) => {}
        }
        for q in Question::ORDER {
            if !context.applies(q, &active).map_err(map_document_domain)? {
                continue;
            }
            let question = |last: Option<&Answer>| {
                context.point(q, &active, last).map_err(map_document_domain)
            };
            let Some(answer) = active.get(&q) else {
                points.push(question(file.latest(q).map(|r| &r.answer))?);
                continue;
            };
            match context.notes(answer, &active) {
                Ok(published) => {
                    match answer {
                        Answer::Company(c) => {
                            identity =
                                Some([c.name.clone(), c.business_id.clone(), c.domicile.clone()]);
                        }
                        Answer::People(p) => people = office_facts(p),
                        _ => {}
                    }
                    for note in published {
                        if !notes.iter().any(|n| n.id == note.id) {
                            notes.push(note);
                        }
                    }
                }
                // The size class and the equity mismatch have points of their own.
                Err(issue) if issue.key != q && !points.is_empty() => {}
                Err(issue) => {
                    let mut point = question(None)?;
                    point.detail = format!("{} {}", issue.message, point.detail);
                    points.push(point);
                }
            }
        }
        sort_notes(&mut notes);
        let proposal = notes
            .iter()
            .find(|n| n.id == "proposal")
            // The summary needs the proposal itself, not the free equity before it.
            .map(|n| match n.text.find("Hallitus ehdottaa") {
                Some(start) => n.text[start..].to_owned(),
                None => n.text.clone(),
            });
        self.document.points.retain(|p| {
            // The interview asks for officeholders, the due-date check and one
            // rare case; the raw points are replaced by their questions.
            !matches!(
                p.key.as_str(),
                "company-details" | "notes" | "board-proposal" | "signers" | "maturity-check"
            )
        });
        let answered = points.is_empty() && rules.is_some();
        points.append(&mut self.document.points);
        if let Some(date) = points.iter_mut().find(|p| p.key == "place-and-date") {
            if let Ok(deadline) = self.end.inner().checked_add(jiff::Span::new().months(4)) {
                let deadline_fi = format!(
                    "{}.{}.{}",
                    deadline.day(),
                    deadline.month(),
                    deadline.year()
                );
                let status = if self.today.inner() > deadline {
                    " Määräaika on jo kulunut. Merkitse silti oikea päivä, älä päivää taaksepäin."
                } else {
                    ""
                };
                date.title = "Milloin ja missä tilinpäätös allekirjoitetaan?".into();
                date.detail = format!("Allekirjoitus tehdään viimeisenä, viimeistään {deadline_fi} (KPL 3:6).{status}");
            }
        }
        for (i, p) in points.iter_mut().enumerate() {
            p.number = (i + 1) as u32;
        }
        self.document.points = points;
        self.document.notes = notes;
        self.document.people = people;
        self.document.notes_available = answered;
        self.document.notes_message = if answered {
            "Kysymyksiin on vastattu. Tämä on yhä luonnos, ei hyväksytty tilinpäätös."
        } else {
            "Tässä ovat liitetiedot, jotka on saatu kirjanpidosta ja vastauksistasi. Avoimet kysymykset ovat luonnoksen alussa."
        }
        .into();
        self.document.company_identity = identity;
        self.document.rules = rules;
        if let Some(proposal) = proposal {
            if let Some(p) = self
                .document
                .summary
                .as_mut()
                .and_then(|s| s.three.iter_mut().find(|p| p.title == "Ehdotus"))
            {
                p.text = proposal;
            }
        }
        if rules == Some(Rules::Micro) {
            if let Some(s) = &self.statements {
                self.document.apply_micro(s).map_err(map_document_domain)?;
            }
        }
        let comparison_missing = self.document.comparison.kind
            == aggountant_domain::year_document::DocumentComparisonKind::Missing;
        Ok(document_view(
            self.document,
            self.blockers,
            self.warnings,
            comparison_missing,
            self.run,
            revision,
            binding,
        ))
    }
}

/// Equity carried into this year from the previous statements: the previous
/// balance sheet's components plus the previous year's result in retained
/// earnings.
fn previous_carried_equity(statements: &Statements) -> Option<BTreeMap<String, Decimal>> {
    let figures = statements.comparison.as_ref()?.figures()?;
    let mut rows = BTreeMap::new();
    for row in &figures.balance {
        if row.row_id.starts_with("BS-LA")
            && row.row_id != "BS-LA"
            && row.row_id != "BS-LAVI"
            && row
                .presentation
                .as_ref()
                .is_none_or(|presentation| !presentation.subtotal)
        {
            if let Ok(amount) = row.amount.parse::<Decimal>() {
                rows.insert(row.row_id.clone(), amount);
            }
        }
    }
    let result = figures
        .balance
        .iter()
        .find(|row| row.row_id == "BS-LAVI")
        .and_then(|row| row.amount.parse::<Decimal>().ok())
        .or_else(|| figures.result.parse::<Decimal>().ok())
        .unwrap_or_default();
    *rows.entry("BS-LAV".to_string()).or_default() += result;
    Some(rows)
}

/// Voucher numbers that are exact reversals of one another: both cancel out and
/// are neither events nor opening balances in the interview.
pub(super) fn reversal_canceled(
    vouchers: &[aggountant_model::VoucherBody],
    opening_candidates: &BTreeSet<u64>,
) -> BTreeSet<u64> {
    type Leg = (String, u8, String, Option<String>);
    fn legs(voucher: &aggountant_model::VoucherBody, opposite: bool) -> Vec<Leg> {
        let mut out: Vec<Leg> = voucher
            .postings()
            .iter()
            .map(|p| {
                let debit = p.side == Side::Debit;
                (
                    p.account.as_str().to_string(),
                    u8::from(debit != opposite),
                    p.amount.amount().normalize().to_string(),
                    p.vat_code.as_ref().map(|c| c.as_str().to_string()),
                )
            })
            .collect();
        out.sort();
        out
    }
    let mut waiting: BTreeMap<Vec<Leg>, Vec<u64>> = BTreeMap::new();
    let mut canceled = BTreeSet::new();
    for voucher in vouchers {
        let key = legs(voucher, false);
        if let Some(list) = waiting.get_mut(&key) {
            // Only a voucher that is itself an opening candidate, or the exact
            // reversal of one, is cancelled here. Two ordinary opposite
            // movements (a loan paid out and repaid) remain events.
            let pair = list.iter().position(|prior| {
                opening_candidates.contains(prior) || opening_candidates.contains(&voucher.number())
            });
            if let Some(index) = pair {
                let prior = list.remove(index);
                canceled.insert(prior);
                canceled.insert(voucher.number());
                continue;
            }
        }
        if opening_candidates.contains(&voucher.number()) {
            waiting
                .entry(legs(voucher, true))
                .or_default()
                .push(voucher.number());
        }
    }
    canceled
}

fn read_back(
    ctx: &InterviewContext<'_>,
    answer: &Answer,
    active: &Answers,
) -> Result<Vec<Note>, ProcessError> {
    let mut notes = ctx.notes(answer, active).map_err(map_issue)?;
    if answer.key() == Question::Staff {
        // The headcount can settle the size class as well as its own note.
        notes.extend(ctx.framework_note(active).map_err(map_issue)?);
        sort_notes(&mut notes);
    }
    Ok(notes)
}

/// The period's opening equity and every voucher's net change by component.
fn equity_period(data: &aggountant_ledger::FiscalYearData) -> EquityPeriod {
    // Equity grows on the credit side.
    let by_row = |postings: &[aggountant_model::Posting]| {
        let mut rows = BTreeMap::<String, Decimal>::new();
        for p in postings {
            if let Some(row) = equity_row(p.account.as_str()) {
                *rows.entry(row.into()).or_default() -= p.signed_amount();
            }
        }
        rows
    };
    EquityPeriod {
        opening: data.opening_balance.as_ref().map(|o| by_row(o.postings())),
        movements: data
            .vouchers
            .iter()
            .flat_map(|v| {
                by_row(v.postings())
                    .into_iter()
                    .filter(|(_, amount)| !amount.is_zero())
                    .map(|(row_id, amount)| EquityMovement {
                        id: format!("{}:{row_id}", v.number()),
                        date: v.posting_date(),
                        row_id,
                        amount,
                        description: v.description().to_owned(),
                        before_move: false,
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
    }
}

fn planned_equity(
    id: &str,
    date: Date,
    description: &str,
    (debit, credit, amount): (&AccountId, &AccountId, &Money),
) -> Vec<EquityMovement> {
    let (from, to) = (equity_row(debit.as_str()), equity_row(credit.as_str()));
    if from == to {
        return Vec::new();
    }
    [(from, -amount.amount()), (to, amount.amount())]
        .into_iter()
        .filter_map(|(row, amount)| {
            Some(EquityMovement {
                id: format!("{id}:{}", row?),
                date,
                row_id: row?.into(),
                amount,
                description: description.to_owned(),
                before_move: false,
            })
        })
        .collect()
}

/// Something the owner cannot answer: the books or the figures come first.
fn settle_first(key: &str, title: &str, detail: &str) -> DocumentPoint {
    DocumentPoint {
        number: 0,
        key: key.into(),
        status: DocumentPointStatus::Tee,
        title: title.into(),
        detail: detail.into(),
        interview: None,
    }
}

/// Who holds each office now, for the draft's facts.
fn office_facts(p: &People) -> Vec<[String; 2]> {
    let names = |people: &[aggountant_domain::year_document::interview::Person]| {
        let now: Vec<String> = people
            .iter()
            .filter(|p| p.until.is_none())
            .map(|p| p.name.clone())
            .collect();
        aggountant_domain::join_fi(&now)
    };
    let auditor = match &p.auditor {
        Auditor::None => "Ei valittu".to_owned(),
        Auditor::Firm { name } => name.clone(),
        Auditor::Individual { name, deputy } => format!("{name}, varalla {deputy}"),
    };
    [
        ("Hallitus", names(&p.board)),
        ("Varajäsen", names(&p.deputies)),
        ("Toimitusjohtaja", names(&p.managing_directors)),
        ("Tilintarkastaja", auditor),
    ]
    .into_iter()
    .filter(|(_, names)| !names.is_empty())
    .map(|(office, names)| [office.to_owned(), names])
    .collect()
}

impl ProcessEngine {
    pub fn document_update(
        &self,
        input: DocumentUpdate,
        dry_run: bool,
    ) -> Result<DocumentUpdated, ProcessError> {
        let path = path_for(&self.home, input.year);
        let key = input.answer.key();
        let nonempty = |s: &str| !s.is_empty() && s.trim() == s && s.len() <= 128 * 1024;
        let today = clock_today(self.clock.as_ref())?;
        if !(1000..=9999).contains(&input.year)
            || !nonempty(&input.respondent)
            || !nonempty(&input.source)
            || !nonempty(&input.evidence)
            || input.source_date > today
            || input.reason.as_deref().is_some_and(|s| !nonempty(s))
        {
            return Err(ProcessError::DocumentAnswer(format!("{}: anna vastaaja, päivätty lähde ja säilytettävä ote tai todiste; lähteen päivä ei saa olla tulevaisuudessa", key.key())));
        }
        // Check the year before creating a directory, and serialize the entire
        // read/check/append/publish transaction against other document writers.
        Ledger::open(&self.home)?.fiscal_year(input.year)?;
        let _lock = if dry_run { None } else { Some(lock(&path)?) };
        let mut projection = match &input.context {
            DocumentUpdateContext::Input { close } if close.year == input.year => {
                self.document_input_projection(close, &PolicySet::default(), self.clock.as_ref())?
            }
            DocumentUpdateContext::Run { run_id } => self.document_run_projection(run_id)?,
            DocumentUpdateContext::Input { .. } => {
                return Err(ProcessError::DocumentStale(
                    "use the same year as the draft".into(),
                ))
            }
        };
        if projection.document.year != input.year
            || projection
                .blockers
                .iter()
                .any(|b| b.starts_with("statements-stale:"))
        {
            return Err(ProcessError::DocumentStale(
                "use a fresh draft for this fiscal year".into(),
            ));
        }
        let (mut file, mut active, _current_binding) = projection.with_active(&self.home)?;
        let ctx = projection.context();
        let next_action = "Read the note text back to the owner, then show a fresh draft using the same input or run.";
        if let Some(last) = file.latest(key) {
            if last.same_request(&input)
                && input.binding == projection.binding(input.revision)?
                && active.get(&key) == Some(&last.answer)
            {
                let notes = read_back(&ctx, &last.answer, &active)?;
                if !dry_run {
                    sync_dir(path.parent().expect("interview year folder"))?;
                }
                return Ok(DocumentUpdated {
                    year: input.year,
                    revision: last.revision,
                    key,
                    dry_run,
                    notes,
                    next_action,
                });
            }
        }
        if input.revision != file.revision()
            || input.binding != projection.binding(file.revision())?
        {
            return Err(ProcessError::DocumentStale(format!(
                "{}: show the draft again before recording the answer",
                key.key()
            )));
        }
        if !ctx.applies(key, &active).map_err(map_document_domain)? {
            return Err(ProcessError::DocumentAnswer(format!(
                "{}: the question does not apply to this draft",
                key.key()
            )));
        }
        let supersedes = file.latest(key).map(|r| r.revision);
        if supersedes.is_some() && input.reason.is_none() {
            return Err(ProcessError::DocumentAnswer(format!(
                "{}: give the reason for the new answer",
                key.key()
            )));
        }
        let dependencies = ctx
            .dependencies(key, &active)
            .map_err(map_document_domain)?;
        active.insert(key, input.answer.clone());
        let notes = read_back(&ctx, &input.answer, &active)?;
        let recorded_at = i64::try_from(self.clock.now_epoch_secs())
            .ok()
            .and_then(|s| Instant::from_unix(s, 0))
            .ok_or_else(|| ProcessError::Store("the interview clock is out of range".into()))?;
        let revision = file.revision() + 1;
        file.answers.push(Revision {
            revision,
            answer: input.answer,
            respondent: input.respondent,
            source: input.source,
            source_date: input.source_date,
            evidence: input.evidence,
            recorded_at,
            reason: input.reason,
            supersedes,
            dependencies,
            shown_binding: input.binding,
        });
        if !dry_run {
            publish(&path, &file)?;
        }
        Ok(DocumentUpdated {
            year: input.year,
            revision,
            key,
            dry_run,
            notes,
            next_action,
        })
    }
}
