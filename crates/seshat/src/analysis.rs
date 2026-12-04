// Syntax facts for one source file, gathered in a single traversal: function
// scopes and complexity, type-safety escapes, coverage targets and hints, and
// mutation operator sites.
use oxc_allocator::{Allocator, Vec as ArenaVec};
use oxc_ast::{
    AstKind,
    ast::{
        AccessorPropertyType, ArrowFunctionBody, BinaryExpression, ClassType, Comment, Declaration,
        ExportDefaultDeclarationKind, Expression, FormalParameters, FunctionBody, FunctionType,
        JSXAttributeItem, JSXAttributeValue, JSXChild, MethodDefinitionKind, Program,
        PropertyDefinitionType, PropertyKind, Statement, TSType, TSTypeName, VariableDeclaration,
        VariableDeclarationKind,
    },
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType, Span};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn initialized_function(expression: &Expression<'_>) -> Option<u32> {
    match expression.without_parentheses() {
        Expression::ArrowFunctionExpression(function) => Some(function.span.start),
        Expression::FunctionExpression(function) => Some(function.span.start),
        _ => None,
    }
}

// JavaScript whitespace differs from Rust's Unicode set.
fn javascript_whitespace(character: char) -> bool {
    matches!(character, '\u{0009}'..='\u{000d}' | ' ' | '\u{00a0}' | '\u{1680}'
        | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}'
        | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

#[derive(Debug)]
pub struct Scope {
    pub name: String,
    pub span: Span,
    pub body: Span,
    pub complexity: u32,
    pub cognitive_complexity: u32,
    pub implicit: bool,
    pub empty: bool,
    pub extreme_skip: Option<&'static str>,
    pub returns_value: bool,
    pub type_safety: TypeSafety,
    pub coverage_suppressions: u32,
    pub coverage_suppressed: bool,
    pub coverage_partial_suppression: bool,
}

impl Scope {
    // Counts start at their base values; later passes add to them.
    fn new(name: String, span: Span, body: Span) -> Self {
        Self {
            name,
            span,
            body,
            complexity: 1,
            cognitive_complexity: 0,
            implicit: false,
            empty: false,
            extreme_skip: None,
            returns_value: false,
            type_safety: TypeSafety::default(),
            coverage_suppressions: 0,
            coverage_suppressed: false,
            coverage_partial_suppression: false,
        }
    }

    // Static blocks and field initializers run without a function of their own.
    fn implicit(name: String, span: Span) -> Self {
        Self {
            implicit: true,
            extreme_skip: Some("implicit-scope"),
            ..Self::new(name, span, span)
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum CoverageStatementKind {
    Statement,
    Initializer { hoisted: bool },
    ConciseReturn,
}

pub struct CoverageStatement {
    pub span: Span,
    // Source maps may omit an initializer's enclosing parentheses.
    pub unwrapped: Span,
    pub kind: CoverageStatementKind,
}

pub struct BranchSite {
    pub kind: &'static str,
    pub span: Span,
    pub outcomes: Vec<Option<Span>>,
}

// One outcome of a branch site, identified by the site's kind and start.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct IgnoredOutcome {
    kind: &'static str,
    start: u32,
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MutationOperator {
    Comparison,
    Logical,
    Arithmetic,
    Boolean,
    Statement,
    Optional,
}

pub fn default_mutation_operators() -> Vec<MutationOperator> {
    vec![
        MutationOperator::Comparison,
        MutationOperator::Logical,
        MutationOperator::Arithmetic,
        MutationOperator::Boolean,
        MutationOperator::Statement,
        MutationOperator::Optional,
    ]
}

enum OperatorExpression {
    Binary { left: Span, right: Span },
    BooleanLiteral,
    LogicalNot,
    Optional { after: u32 },
    Statement,
}

pub struct OperatorSite {
    pub kind: MutationOperator,
    pub span: Span,
    expression: OperatorExpression,
    pub offset: usize,
    pub original: &'static str,
    pub replacements: &'static [&'static str],
    pub first_id: usize,
}

pub struct OperatorSiteCounts {
    pub kind: MutationOperator,
    pub eligible: usize,
    pub excluded: usize,
}

// A project's statement that one operator mutant cannot change behaviour.
// Seshat checks where it points, not whether the claim is true.
pub struct EquivalentDeclaration {
    pub start: u32,
    pub end: u32,
    pub offset: usize,
    pub original: &'static str,
    pub replacement: &'static str,
    pub reason: String,
    // None when the mutant's operator family is disabled.
    pub local_id: Option<usize>,
}

#[derive(Default)]
pub struct Analysis {
    pub scopes: Vec<Scope>,
    pub branches: Vec<BranchSite>,
    pub branch_end_ranges: Vec<Span>,
    pub operators: Vec<OperatorSite>,
    pub operator_sites: BTreeMap<&'static str, OperatorSiteCounts>,
    pub equivalences: Vec<EquivalentDeclaration>,
    equivalence_error: Option<String>,
    operator_facts: OperatorFacts,
    expression_statements: BTreeSet<u32>,
    switching_reference_sites: BTreeSet<u32>,
    switching_chain_references: BTreeSet<u32>,
    pub parameter_values: Vec<Span>,
    pub statement_starts: std::collections::BTreeSet<u32>,
    throws: Vec<Span>,
    caught_blocks: Vec<Span>,
    switching_start: Option<u32>,
    extreme: ExtremeFacts,
    unowned_type_safety: TypeSafety,
    suppressions: Vec<Value>,
    type_safety_facts: TypeSafetyFacts,
    coverage_facts: CoverageFacts,
    complexity_facts: ComplexityFacts,
    coverage_suppressions: Vec<Value>,
    pub coverage_ignored_file: bool,
    coverage_ignored_ranges: Vec<Span>,
    coverage_ignored_outcomes: BTreeSet<IgnoredOutcome>,
    pub coverage_hint_errors: Vec<String>,
    pub coverage_statements: Vec<CoverageStatement>,
    cognitive: CognitiveTraversal,
    recursion: RecursionFacts,
}

// Statements that carry their own coverage statement counter.
fn counted_statement(node: AstKind<'_>) -> bool {
    matches!(
        node,
        AstKind::IfStatement(_)
            | AstKind::ForStatement(_)
            | AstKind::ForInStatement(_)
            | AstKind::ForOfStatement(_)
            | AstKind::WhileStatement(_)
            | AstKind::DoWhileStatement(_)
            | AstKind::SwitchStatement(_)
            | AstKind::ReturnStatement(_)
            | AstKind::ThrowStatement(_)
            | AstKind::TryStatement(_)
            | AstKind::BreakStatement(_)
            | AstKind::ContinueStatement(_)
            | AstKind::ExpressionStatement(_)
            | AstKind::LabeledStatement(_)
            | AstKind::DebuggerStatement(_)
    )
}

fn lexical_boundary(node: AstKind<'_>) -> bool {
    matches!(
        node,
        AstKind::Program(_)
            | AstKind::BlockStatement(_)
            | AstKind::StaticBlock(_)
            | AstKind::FunctionBody(_)
            | AstKind::ForStatement(_)
            | AstKind::ForInStatement(_)
            | AstKind::ForOfStatement(_)
            | AstKind::CatchClause(_)
            | AstKind::SwitchStatement(_)
            | AstKind::Class(_)
            | AstKind::TSModuleBlock(_)
    )
}

pub fn supports_line_positions(source: &str) -> bool {
    !source.contains(['\u{2028}', '\u{2029}']) && !source.replace("\r\n", "").contains('\r')
}

impl Analysis {
    pub fn owner(&self, byte: u32) -> Option<usize> {
        // ponytail: linear interval search for the bounded fixture; index intervals for large corpora.
        self.scopes
            .iter()
            .enumerate()
            .filter(|(_, s)| s.span.start <= byte && byte < s.span.end)
            .min_by_key(|(_, s)| (s.span.end - s.span.start, s.implicit))
            .map(|(i, _)| i)
    }

    pub fn statement_owner(&self, byte: u32) -> Option<usize> {
        self.scopes
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.body.start <= byte && byte < s.body.end
                    || self.parameter_values.iter().any(|p| {
                        s.span.start <= p.start
                            && p.end <= s.body.start
                            && p.start <= byte
                            && byte < p.end
                    })
            })
            .min_by_key(|(_, s)| (s.span.end - s.span.start, s.implicit))
            .map(|(i, _)| i)
    }

    pub fn json(&self) -> Value {
        json!({"scopes": self.scopes.iter().map(|s| json!({"name":s.name,"start":s.span.start,"end":s.span.end,"complexity":s.complexity,"cognitiveComplexity":s.cognitive_complexity,"implicit":s.implicit,"empty":s.empty,"typeSafety":s.type_safety,"coverageSuppressions":s.coverage_suppressions})).collect::<Vec<_>>(),
            "typeSafety":self.type_safety(),
            "coverageSuppressions":self.coverage_suppressions(),
            "mutants": self.operators.iter().flat_map(|c| c.replacements.iter().enumerate().map(move |(i, op)| json!({"id":c.first_id+i,"kind":c.kind,"offset":c.offset,"original":c.original,"replacement":op}))).collect::<Vec<_>>()})
    }
}
