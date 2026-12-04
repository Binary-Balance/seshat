use crate::{
    analysis::{
        Analysis, EquivalentDeclaration, Scope, TypeSafety, coverage_suppression_report,
        file_type_safety, supports_line_positions,
    },
    assessment,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverageStatus {
    Measured,
    PartiallySuppressed,
    Suppressed,
    NotApplicable,
    // Implicit scopes such as class field initializers report complexity only.
    ComplexityOnly,
    Unknown,
}

impl CoverageStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::PartiallySuppressed => "partially-suppressed",
            Self::Suppressed => "suppressed",
            Self::NotApplicable => "not-applicable",
            Self::ComplexityOnly => "complexity-only",
            Self::Unknown => "unknown",
        }
    }
}

pub struct FunctionCoverage {
    pub name: String,
    start: u32,
    pub complexity: u32,
    pub cognitive_complexity: u32,
    status: CoverageStatus,
    pub type_safety: TypeSafety,
    /// Set by collection, per setup.
    pub inferred_any: Option<Vec<InferredAny>>,
    pub coverage_suppressions: u32,
    pub covered: usize,
    pub total: usize,
    pub coverage: Option<f64>,
    pub branch_covered: usize,
    pub branch_total: usize,
    pub branch_coverage: Option<f64>,
    /// Present exactly for measured functions.
    crap: Option<f64>,
    // Set only when mutation runs; absent otherwise.
    pub pseudo_test: Option<assessment::PseudoTest>,
}

impl FunctionCoverage {
    pub fn status(&self) -> CoverageStatus {
        self.status
    }

    pub fn crap(&self) -> Option<f64> {
        self.crap
    }

    /// What CRAP was computed from; absent for unmeasured functions.
    pub fn coverage_basis(&self) -> Option<&'static str> {
        (self.status == CoverageStatus::Measured).then_some(if self.branch_total > 0 {
            "branch"
        } else {
            "statement"
        })
    }

    fn json(&self) -> Value {
        let mut row = json!({"name":self.name,"start":self.start,"complexity":self.complexity,
            "cognitiveComplexity":self.cognitive_complexity,"status":self.status.label(),
            "typeSafety":with_inferred_any(json!(self.type_safety), &self.inferred_any),
            "coverageSuppressions":self.coverage_suppressions,
            "covered":self.covered,"total":self.total,"coverage":self.coverage,
            "branchCovered":self.branch_covered,"branchTotal":self.branch_total,
            "branchCoverage":self.branch_coverage,
            "coverageBasis":self.coverage_basis(),
            "crap":self.crap});
        if let Some(test) = self.pseudo_test {
            row["pseudoTested"] = json!(match test {
                assessment::PseudoTest::PseudoTested => Some(true),
                assessment::PseudoTest::Checked => Some(false),
                _ => None,
            });
            row["pseudoTestStatus"] = json!(test.label());
            row["pseudoTestReason"] = json!(match test {
                assessment::PseudoTest::NotApplicable(reason) => Some(reason),
                _ => None,
            });
        }
        row
    }
}

/// One setup's inferred-any findings for a function, or outside function rows.
#[derive(Clone)]
pub struct InferredAny {
    pub setup: String,
    pub findings: InferredAnyFindings,
}

#[derive(Clone)]
pub enum InferredAnyFindings {
    /// The checker's locations of inferred `any`.
    Known(Vec<Value>),
    /// The compiler helper's state for the source instead, such as `not-in-program`.
    Unavailable(String),
}

impl InferredAny {
    pub fn state(&self) -> &str {
        match &self.findings {
            InferredAnyFindings::Known(_) => "known",
            InferredAnyFindings::Unavailable(state) => state,
        }
    }

    pub fn count(&self) -> Option<usize> {
        match &self.findings {
            InferredAnyFindings::Known(locations) => Some(locations.len()),
            InferredAnyFindings::Unavailable(_) => None,
        }
    }

    pub fn json(&self) -> Value {
        let locations = match &self.findings {
            InferredAnyFindings::Known(locations) => Some(locations),
            InferredAnyFindings::Unavailable(_) => None,
        };
        json!({"setup":self.setup,"state":self.state(),"count":self.count(),"locations":locations})
    }
}

// Analysis's findings, with each setup's inferred any once collection adds it.
fn with_inferred_any(mut findings: Value, inferred_any: &Option<Vec<InferredAny>>) -> Value {
    if let Some(rows) = inferred_any {
        findings["inferredAny"] = rows.iter().map(InferredAny::json).collect();
    }
    findings
}

/// A source's type-safety findings outside function rows.
pub struct SourceTypeSafety {
    pub unowned: TypeSafety,
    suppressions: Vec<Value>,
    /// Set by collection, per setup.
    pub inferred_any: Option<Vec<InferredAny>>,
}

// One source's attributed coverage. `json` is its only report form.
pub struct CoverageResult {
    pub complete: bool,
    pub functions: Vec<FunctionCoverage>,
    pub problems: Vec<String>,
    pub type_safety: SourceTypeSafety,
    pub coverage_suppressions: Vec<Value>,
    pub equivalent_declarations: Vec<DeclarationRow>,
}

// One equivalence declaration, whose status mutation may resolve.
pub struct DeclarationRow {
    pub declaration: EquivalentDeclaration,
    resolved: Option<assessment::DeclarationStatus>,
}

impl DeclarationRow {
    pub fn status(&self) -> &'static str {
        self.declaration.status(self.resolved)
    }
}

impl CoverageResult {
    /// Records what operator mutant `local_id`'s verdict says about its declaration.
    pub fn resolve_declaration(&mut self, local_id: usize, status: assessment::DeclarationStatus) {
        for declaration in &mut self.equivalent_declarations {
            if declaration.declaration.local_id == Some(local_id) {
                declaration.resolved = Some(status);
            }
        }
    }

    pub fn json(&self) -> Value {
        let declarations: Vec<_> = self
            .equivalent_declarations
            .iter()
            .map(|row| row.declaration.json(row.resolved))
            .collect();
        let type_safety = &self.type_safety;
        let file = with_inferred_any(
            file_type_safety(&type_safety.unowned, &type_safety.suppressions),
            &type_safety.inferred_any,
        );
        json!({"complete":self.complete,
            "functions":self.functions.iter().map(FunctionCoverage::json).collect::<Vec<_>>(),
            "problems":self.problems,
            "typeSafety":file,
            "coverageSuppressions":coverage_suppression_report(&self.coverage_suppressions),
            "equivalentDeclarations":declarations})
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct BranchKey {
    kind: String,
    span: (u32, u32),
    outcomes: Vec<Option<(u32, u32)>>,
}

struct Coverage {
    statements: BTreeMap<(u32, u32), bool>,
    branches: BTreeMap<BranchKey, Vec<bool>>,
}

#[derive(Default)]
struct BranchCoverage {
    map: BTreeMap<BranchKey, Vec<bool>>,
    unreliable: BTreeSet<usize>,
    problems: Vec<String>,
}

impl BranchCoverage {
    fn invalidate(&mut self, analysis: &Analysis, owner: Option<usize>, problem: String) {
        if let Some(owner) = owner {
            self.unreliable.insert(owner);
        } else {
            self.unreliable.extend(0..analysis.scopes.len());
        }
        self.problems.push(problem);
    }
}

fn byte_position(source: &str, position: &Value, open_end: bool) -> Result<u32, String> {
    let line = position["line"].as_u64().ok_or("missing line")? as usize;
    if line == 0 {
        return Err("coverage lines are one-based".into());
    }
    let mut start = 0;
    for _ in 1..line {
        start += source[start..].find('\n').ok_or("line outside source")? + 1;
    }
    let text = source[start..]
        .split('\n')
        .next()
        .unwrap()
        .trim_end_matches('\r');
    // Istanbul source-map tools use Infinity for an open line end; JSON encodes it as null.
    // A missing column, or null at a start position, is still invalid.
    if open_end && position.get("column") == Some(&Value::Null) {
        return Ok((start + text.len()) as u32);
    }
    let column = position
        .get("column")
        .ok_or("missing column")?
        .as_u64()
        .ok_or("invalid column: expected a non-negative integer")? as usize;
    let mut units = 0;
    for (offset, ch) in text.char_indices() {
        if units == column {
            return Ok((start + offset) as u32);
        }
        units += ch.len_utf16();
        if units > column {
            return Err("column splits a Unicode scalar".into());
        }
    }
    if units == column {
        Ok((start + text.len()) as u32)
    } else {
        Err("column outside source".into())
    }
}

fn same_line_trivia(mut text: &str) -> bool {
    if text.contains(['\r', '\n']) {
        return false;
    }
    loop {
        text = text.trim_start_matches([';', ' ', '\t']);
        if text.is_empty() || text.starts_with("//") {
            return true;
        }
        let Some(comment) = text.strip_prefix("/*") else {
            return false;
        };
        let Some(end) = comment.find("*/") else {
            return false;
        };
        text = &comment[end + 2..];
    }
}

fn span_matches(
    analysis: &Analysis,
    source: &str,
    mapped: (u32, u32),
    expected: oxc_span::Span,
    extension_end: Option<u32>,
) -> bool {
    // AST ranges cover punctuation, whitespace and empty JSX containers.
    // Combining adjacent ranges handles enclosing expressions.
    let closing_end = analysis
        .branch_end_ranges
        .iter()
        .fold(expected.end, |end, range| {
            if range.start <= end && end < range.end {
                range.end
            } else {
                end
            }
        });
    let end = closing_end.max(extension_end.unwrap_or(expected.end));
    mapped.0 == expected.start
        && mapped.1 >= expected.end
        && (mapped.1 <= end || same_line_trivia(&source[end as usize..mapped.1 as usize]))
}

fn branch_span(source: &str, location: &Value) -> Result<(u32, u32), String> {
    let start = byte_position(source, &location["start"], false)?;
    let end = byte_position(source, &location["end"], true)?;
    if start >= end {
        return Err("empty or reversed branch span".into());
    }
    Ok((start, end))
}

fn decode_branch(
    analysis: &Analysis,
    source: &str,
    branch: &Value,
    counter: Option<&Value>,
) -> Result<(BranchKey, Vec<bool>), String> {
    let kind = branch["type"].as_str().ok_or("missing branch kind")?;
    let span = branch_span(source, &branch["loc"])?;
    // Source maps may extend a default's end through its type annotation
    // and closing parameter delimiters. Stop before the next executable
    // parameter value, including computed keys and decorators.
    let parameter_end = analysis.owner(span.0).and_then(|i| {
        let scope = &analysis.scopes[i];
        if kind != "default-arg" || span.0 >= scope.body.start {
            return None;
        }
        let site_end = analysis
            .branches
            .iter()
            .find(|site| site.kind == kind && site.span.start == span.0)?
            .span
            .end;
        Some(
            analysis
                .parameter_values
                .iter()
                .filter(|value| {
                    site_end <= value.start
                        && value.start < scope.body.start
                        // Creating a function-valued default belongs to the
                        // containing function; its body has its own scope.
                        && analysis.statement_owner(value.start) == Some(i)
                })
                .map(|value| value.start)
                .min()
                .unwrap_or(scope.body.start),
        )
    });
    let Some(site) = analysis.branches.iter().find(|site| {
        site.kind == kind && span_matches(analysis, source, span, site.span, parameter_end)
    }) else {
        return Err(format!(
            "coverage is not mapped to a {kind} branch: {}..{}",
            span.0, span.1
        ));
    };
    if analysis.coverage_ignored(site.span.start) {
        return Err("coverage retains an ignored branch".into());
    }
    let expected_outcomes: Vec<_> = site
        .outcomes
        .iter()
        .enumerate()
        .filter(|(index, _)| !analysis.coverage_outcome_ignored(site, *index))
        .map(|(_, outcome)| outcome)
        .collect();
    let outcomes = branch["locations"]
        .as_array()
        .ok_or("missing branch locations")?;
    let hits = counter
        .and_then(Value::as_array)
        .ok_or("invalid branch counters")?;
    if outcomes.len() != hits.len()
        || outcomes.len() != expected_outcomes.len()
        || outcomes.is_empty()
    {
        return Err("branch outcome/counter mismatch".into());
    }
    let mut covered = Vec::new();
    for ((location, hits), expected) in outcomes.iter().zip(hits).zip(&expected_outcomes) {
        match expected {
            Some(expected) => {
                let mapped = branch_span(source, location)?;
                if !span_matches(analysis, source, mapped, *expected, parameter_end) {
                    return Err(format!(
                        "coverage is not mapped to a {kind} outcome: {}..{}",
                        mapped.0, mapped.1
                    ));
                }
            }
            None => {
                // The instrumenter serializes the absent else as empty
                // positions. Only this AST-proven implicit outcome permits it.
                if *location != json!({"start":{},"end":{}}) {
                    return Err("invalid implicit else location".into());
                }
            }
        }
        covered.push(hits.as_u64().ok_or("invalid branch count")? > 0);
    }
    let key = BranchKey {
        kind: kind.into(),
        span: (site.span.start, site.span.end),
        outcomes: expected_outcomes
            .iter()
            .map(|span| span.map(|s| (s.start, s.end)))
            .collect(),
    };
    Ok((key, covered))
}

fn decode_branches(analysis: &Analysis, source: &str, file: &Value) -> BranchCoverage {
    let mut result = BranchCoverage::default();
    let decode = || -> Result<_, String> {
        let locations = file["branchMap"].as_object().ok_or("missing branchMap")?;
        let counters = file["b"].as_object().ok_or("missing branch counters")?;
        if !locations.keys().eq(counters.keys()) {
            return Err("branch/counter mismatch".into());
        }
        Ok((locations, counters))
    };
    let (locations, counters) = match decode() {
        Ok(maps) => maps,
        Err(error) => {
            result.invalidate(analysis, None, error);
            return result;
        }
    };
    for (id, branch) in locations {
        // Main and outcome locations must agree on the affected owner. A
        // conflicting map cannot establish whose branch evidence was lost.
        let owner = || {
            branch_span(source, &branch["loc"]).ok().and_then(|span| {
                let site = analysis
                    .branches
                    .iter()
                    .find(|site| site.span.start == span.0)?;
                analysis.owner(span.0).filter(|&i| {
                    let scope = &analysis.scopes[i];
                    span.1 <= scope.span.end
                        && branch["locations"].as_array().is_some_and(|locations| {
                            locations.iter().enumerate().all(|(index, location)| {
                                if *location == json!({"start":{},"end":{}}) {
                                    return true;
                                }
                                branch_span(source, location).is_ok_and(|outcome| {
                                    scope.span.start <= outcome.0
                                        && outcome.1 <= scope.span.end
                                        && (analysis.owner(outcome.0) == Some(i)
                                        // Creating a function-valued outcome
                                        // belongs to the containing branch.
                                        || site.outcomes.iter().enumerate()
                                            .filter(|(index, _)| !analysis.coverage_outcome_ignored(site, *index))
                                            .nth(index).and_then(|(_, span)| *span)
                                            .is_some_and(|span| span.start == outcome.0))
                                })
                            })
                        })
                })
            })
        };
        match decode_branch(analysis, source, branch, counters.get(id)) {
            Err(error) => result.invalidate(analysis, owner(), error),
            Ok((key, covered)) => {
                if result.map.insert(key, covered).is_some() {
                    result.invalidate(analysis, owner(), "duplicate branch mapping".into());
                }
            }
        }
    }
    for site in &analysis.branches {
        if let Some(owner) = analysis.owner(site.span.start)
            && analysis.scopes[owner].coverage_partial_suppression
            && !analysis.scopes[owner].coverage_suppressed
            && !analysis.coverage_ignored(site.span.start)
            && (0..site.outcomes.len()).any(|index| !analysis.coverage_outcome_ignored(site, index))
            && !result
                .map
                .keys()
                .any(|key| key.kind == site.kind && key.span.0 == site.span.start)
        {
            result.invalidate(
                analysis,
                Some(owner),
                format!("missing retained branch at {}", site.span.start),
            );
        }
    }
    result
}

fn function_suppression_conflicts(
    analysis: &Analysis,
    source: &str,
    file: &Value,
) -> Result<BTreeSet<usize>, String> {
    if file.get("fnMap").is_none() && file.get("f").is_none() {
        return Ok(BTreeSet::new());
    }
    let locations = file["fnMap"].as_object().ok_or("invalid function map")?;
    let counters = file["f"].as_object().ok_or("invalid function counters")?;
    if !locations.keys().eq(counters.keys()) {
        return Err("function/counter mismatch".into());
    }
    let mut conflicts = BTreeSet::new();
    for (id, function) in locations {
        counters[id].as_u64().ok_or("invalid function count")?;
        let start = byte_position(source, &function["loc"]["start"], false)?;
        let owner = analysis
            .owner(start)
            .ok_or("function record outside analyzed scopes")?;
        // A record proves instrumentation exists even when its invocation count is zero.
        if analysis.scopes[owner].coverage_suppressed && !analysis.scopes[owner].implicit {
            conflicts.insert(owner);
        }
    }
    Ok(conflicts)
}

fn decode_statements(
    analysis: &Analysis,
    path: &str,
    source: &str,
    supported_positions: bool,
    file: &Value,
) -> Result<BTreeMap<(u32, u32), bool>, String> {
    // Shifted lines can land on valid statements and silently inflate coverage.
    if !supported_positions {
        return Err("unsupported source line separator: coverage requires LF or CRLF".into());
    }
    if file["path"].as_str() != Some(path) {
        return Err("coverage path mismatch".into());
    }
    let locations = file["statementMap"]
        .as_object()
        .ok_or("missing statementMap")?;
    let counters = file["s"].as_object().ok_or("missing statement counters")?;
    if locations.len() != counters.len() {
        return Err("statement/counter mismatch".into());
    }
    let mut map = BTreeMap::new();
    let mut retained_statements = BTreeSet::new();
    for (id, loc) in locations {
        let start = byte_position(source, &loc["start"], false)?;
        let mut end = byte_position(source, &loc["end"], true)?;
        if let Some(i) = analysis.statement_owner(start) {
            let scope_end = analysis.scopes[i].span.end;
            // Vitest can map an arrow/field to an open line end, including
            // a semicolon or trailing comments outside its AST range.
            // Never shorten a range over another expression, function, or line.
            if end > scope_end && same_line_trivia(&source[scope_end as usize..end as usize]) {
                end = scope_end;
            }
        }
        if start >= end {
            return Err("empty or reversed statement span".into());
        }
        if analysis.coverage_statement_ignored(start) {
            return Err(format!("coverage retains an ignored statement at {start}"));
        }
        if let Some(owner) = analysis.statement_owner(start)
            && analysis.scopes[owner].coverage_partial_suppression
            && !analysis.scopes[owner].coverage_suppressed
            && !analysis.scopes[owner].implicit
        {
            let Some((index, _)) =
                analysis
                    .coverage_statements
                    .iter()
                    .enumerate()
                    .find(|(_, statement)| {
                        span_matches(analysis, source, (start, end), statement.span, None)
                            || span_matches(
                                analysis,
                                source,
                                (start, end),
                                statement.unwrapped,
                                None,
                            )
                    })
            else {
                return Err(format!("invalid retained statement span: {start}..{end}"));
            };
            // Source-map trivia adjustments do not create another counter target.
            if !retained_statements.insert(index) {
                return Err("duplicate retained statement mapping".into());
            }
        }
        let hits = counters
            .get(id)
            .and_then(Value::as_u64)
            .ok_or("invalid statement count")?;
        if map.insert((start, end), hits > 0).is_some() {
            return Err("duplicate statement span".into());
        }
    }
    for statement in &analysis.coverage_statements {
        if let Some(owner) = analysis.statement_owner(statement.span.start)
            && analysis.scopes[owner].coverage_partial_suppression
            && !analysis.scopes[owner].coverage_suppressed
            && !analysis.coverage_statement_ignored(statement.span.start)
            && !map.keys().any(|&(start, _)| {
                start == statement.span.start || start == statement.unwrapped.start
            })
        {
            return Err(format!(
                "missing retained statement at {}",
                statement.span.start
            ));
        }
    }
    Ok(map)
}

// Coverage merged across one source's reports, with the problems found so far
// and the functions whose evidence they made unreliable.
struct Attribution {
    merged: Option<Coverage>,
    problems: Vec<String>,
    statements_reliable: bool,
    unreliable_branches: BTreeSet<usize>,
    unreliable_suppressions: BTreeSet<usize>,
}

impl Attribution {
    fn check_suppressions(&mut self, analysis: &Analysis, source: &str, file: &Value) {
        if !analysis.scopes.iter().any(|scope| {
            (scope.coverage_suppressed || scope.coverage_partial_suppression) && !scope.implicit
        }) {
            return;
        }
        match function_suppression_conflicts(analysis, source, file) {
            Ok(conflicts) => self.unreliable_suppressions.extend(conflicts),
            Err(error) => {
                self.problems.push(error);
                self.unreliable_suppressions.extend(
                    analysis
                        .scopes
                        .iter()
                        .enumerate()
                        .filter(|(_, scope)| scope.coverage_suppressed)
                        .map(|(i, _)| i),
                );
            }
        }
    }

    fn merge(&mut self, analysis: &Analysis, map: Coverage) {
        let Some(previous) = self.merged.as_mut() else {
            self.merged = Some(map);
            return;
        };
        if !previous.statements.keys().eq(map.statements.keys()) {
            self.statements_reliable = false;
            self.problems.push("incompatible statement mappings".into());
        } else {
            for (key, covered) in map.statements {
                *previous.statements.get_mut(&key).unwrap() |= covered;
            }
        }
        if !previous.branches.keys().eq(map.branches.keys()) {
            self.problems.push("incompatible branch mappings".into());
            // Missing sites affect only their source owner. Compatible
            // functions and statement hits can still be combined.
            for key in previous.branches.keys().chain(map.branches.keys()) {
                if previous.branches.contains_key(key) != map.branches.contains_key(key) {
                    if let Some(i) = analysis.owner(key.span.0) {
                        self.unreliable_branches.insert(i);
                    } else {
                        self.unreliable_branches.extend(0..analysis.scopes.len());
                    }
                }
            }
        }
        for (key, outcomes) in map.branches {
            let prior = previous
                .branches
                .entry(key)
                .or_insert(vec![false; outcomes.len()]);
            for (previous, covered) in prior.iter_mut().zip(outcomes) {
                *previous |= covered;
            }
        }
    }

    // Assigns merged counters to their functions, reporting counters that
    // escape their function and suppressed functions that still have some.
    fn by_function(&mut self, analysis: &Analysis) -> (Vec<Vec<bool>>, Vec<Vec<bool>>) {
        let mut statements = vec![Vec::new(); analysis.scopes.len()];
        let mut branches = vec![Vec::new(); analysis.scopes.len()];
        if let Some(map) = self.merged.as_ref() {
            for (&(start, end), &hit) in &map.statements {
                if let Some(i) = analysis.statement_owner(start) {
                    if end > analysis.scopes[i].span.end {
                        self.statements_reliable = false;
                        self.problems
                            .push(format!("statement escapes owning scope: {start}..{end}"));
                    } else if !analysis.scopes[i].implicit
                        && !analysis.statement_starts.contains(&start)
                    {
                        self.statements_reliable = false;
                        self.problems.push(format!(
                            "coverage is not mapped to an executable statement start: {start}"
                        ));
                    } else {
                        statements[i].push(hit);
                    }
                }
            }
            for (key, outcomes) in &map.branches {
                if let Some(i) = analysis.owner(key.span.0) {
                    if key.span.1 > analysis.scopes[i].span.end {
                        self.unreliable_branches.insert(i);
                        self.problems.push(format!(
                            "branch escapes owning scope: {}..{}",
                            key.span.0, key.span.1
                        ));
                    } else {
                        branches[i].extend(outcomes);
                    }
                }
            }
        }
        for (index, scope) in analysis.scopes.iter().enumerate() {
            if scope.coverage_suppressed
                && !scope.implicit
                && (!statements[index].is_empty()
                    || !branches[index].is_empty()
                    || self.unreliable_suppressions.contains(&index))
            {
                self.problems.push(format!(
                    "whole-function coverage suppression still has counters: {}",
                    scope.name
                ));
            }
        }
        (statements, branches)
    }

    fn status(
        &self,
        index: usize,
        scope: &Scope,
        total: usize,
        branch_total: usize,
    ) -> CoverageStatus {
        if scope.implicit {
            CoverageStatus::ComplexityOnly
        } else if scope.coverage_suppressed {
            if self.statements_reliable
                && total == 0
                && branch_total == 0
                && !self.unreliable_branches.contains(&index)
                && !self.unreliable_suppressions.contains(&index)
            {
                CoverageStatus::Suppressed
            } else {
                CoverageStatus::Unknown
            }
        } else if scope.empty {
            CoverageStatus::NotApplicable
        } else if !self.statements_reliable || self.unreliable_branches.contains(&index) {
            CoverageStatus::Unknown
        } else if scope.coverage_partial_suppression {
            CoverageStatus::PartiallySuppressed
        } else if total == 0 {
            CoverageStatus::Unknown
        } else {
            CoverageStatus::Measured
        }
    }
}

fn function_row(
    scope: &Scope,
    status: CoverageStatus,
    statements: &[bool],
    branches: &[bool],
    statements_reliable: bool,
) -> FunctionCoverage {
    let total = statements.len();
    let covered = statements.iter().filter(|&&hit| hit).count();
    let branch_total = branches.len();
    let branch_covered = branches.iter().filter(|&&hit| hit).count();
    let coverage = (statements_reliable
        && !scope.coverage_suppressed
        && !scope.implicit
        && !scope.empty
        && total > 0)
        .then(|| covered as f64 / total as f64);
    let branch_coverage = (matches!(
        status,
        CoverageStatus::Measured | CoverageStatus::PartiallySuppressed
    ) && branch_total > 0)
        .then(|| branch_covered as f64 / branch_total as f64);
    let crap = (status == CoverageStatus::Measured).then(|| {
        let (covered, total) = if branch_total > 0 {
            (branch_covered, branch_total)
        } else {
            (covered, total)
        };
        // Measured functions have statements, and every scope's complexity is at least 1.
        assessment::score(scope.complexity, covered, total)
            .expect("a measured function has a CRAP score")
    });
    FunctionCoverage {
        name: scope.name.clone(),
        start: scope.span.start,
        complexity: scope.complexity,
        cognitive_complexity: scope.cognitive_complexity,
        status,
        type_safety: scope.type_safety,
        inferred_any: None,
        coverage_suppressions: scope.coverage_suppressions,
        covered,
        total,
        coverage,
        branch_covered,
        branch_total,
        branch_coverage,
        crap,
        pseudo_test: None,
    }
}

pub fn attribute<'a>(
    analysis: &Analysis,
    path: &str,
    source: &str,
    reports: impl IntoIterator<Item = &'a Value>,
) -> CoverageResult {
    let mut attribution = Attribution {
        merged: None,
        problems: analysis.coverage_hint_errors.clone(),
        statements_reliable: analysis.coverage_hint_errors.is_empty(),
        unreliable_branches: BTreeSet::new(),
        unreliable_suppressions: BTreeSet::new(),
    };
    let mut report_count = 0;
    let supported_positions = supports_line_positions(source);
    for report in reports {
        report_count += 1;
        let Some(file) = report.get(path) else {
            // Istanbul omits the entire entry when a file-level hint disables instrumentation.
            if analysis.coverage_ignored_file && supported_positions {
                continue;
            }
            attribution
                .problems
                .push(format!("missing source coverage: {path}"));
            attribution.statements_reliable = false;
            continue;
        };
        let decoded = decode_statements(analysis, path, source, supported_positions, file);
        let statements = match decoded {
            Ok(statements) => statements,
            Err(e) => {
                attribution.statements_reliable = false;
                attribution.problems.push(e);
                continue;
            }
        };
        attribution.check_suppressions(analysis, source, file);
        let branches = decode_branches(analysis, source, file);
        attribution.unreliable_branches.extend(branches.unreliable);
        attribution.problems.extend(branches.problems);
        let map = Coverage {
            statements,
            branches: branches.map,
        };
        attribution.merge(analysis, map);
    }
    if report_count == 0 {
        attribution.problems.push("no coverage reports".into());
    }
    let (statements, branches) = attribution.by_function(analysis);
    let mut complete = attribution.problems.is_empty();
    let mut rows = Vec::new();
    for (index, scope) in analysis.scopes.iter().enumerate() {
        let (statements, branches) = (&statements[index], &branches[index]);
        let status = attribution.status(index, scope, statements.len(), branches.len());
        // A suppressed function is unknown only alongside a problem, which
        // already leaves the result incomplete.
        if status == CoverageStatus::Unknown && !scope.coverage_suppressed {
            complete = false;
            // Unreliable evidence is already explained, and without any report,
            // "no coverage reports" already explains every function.
            if attribution.statements_reliable
                && !attribution.unreliable_branches.contains(&index)
                && report_count > 0
            {
                attribution.problems.push(format!(
                    "no statement coverage for function {} at {}",
                    scope.name, scope.span.start
                ));
            }
        }
        rows.push(function_row(
            scope,
            status,
            statements,
            branches,
            attribution.statements_reliable,
        ));
    }
    CoverageResult {
        complete,
        functions: rows,
        problems: attribution.problems,
        type_safety: SourceTypeSafety {
            unowned: analysis.unowned_type_safety,
            suppressions: analysis.suppressions.clone(),
            inferred_any: None,
        },
        coverage_suppressions: analysis.coverage_suppressions.clone(),
        equivalent_declarations: analysis
            .equivalences
            .iter()
            .map(|declaration| DeclarationRow {
                declaration: declaration.clone(),
                resolved: None,
            })
            .collect(),
    }
}

// Typed rows for report tests.
#[cfg(test)]
impl FunctionCoverage {
    /// A row with no coverage counts. Only a measured row has a CRAP score.
    pub fn example(name: &str, status: CoverageStatus, crap: Option<f64>) -> Self {
        assert_eq!(status == CoverageStatus::Measured, crap.is_some());
        Self {
            name: name.into(),
            start: 0,
            complexity: 1,
            cognitive_complexity: 0,
            status,
            type_safety: TypeSafety::default(),
            inferred_any: None,
            coverage_suppressions: 0,
            covered: 0,
            total: 0,
            coverage: None,
            branch_covered: 0,
            branch_total: 0,
            branch_coverage: None,
            crap,
            pseudo_test: None,
        }
    }
}

#[cfg(test)]
impl CoverageResult {
    /// A complete result with these rows and no file-level findings.
    pub fn example(functions: Vec<FunctionCoverage>) -> Self {
        Self {
            complete: true,
            functions,
            problems: Vec::new(),
            type_safety: SourceTypeSafety {
                unowned: TypeSafety::default(),
                suppressions: Vec::new(),
                inferred_any: None,
            },
            coverage_suppressions: Vec::new(),
            equivalent_declarations: Vec::new(),
        }
    }

    pub fn declare(&mut self, declaration: EquivalentDeclaration) {
        self.equivalent_declarations.push(DeclarationRow {
            declaration,
            resolved: None,
        });
    }
}

#[cfg(test)]
mod tests;
