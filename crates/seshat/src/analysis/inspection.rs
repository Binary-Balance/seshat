// The syntax-tree traversal, function scopes and the inspection entry points.
use super::complexity::{CognitiveContext, PendingInitializer};
use super::coverage_hints::{
    CoverageExpressionTarget, CoverageTarget, coverage_hint, coverage_runtime_expression,
};
use super::mutation::equivalent_declarations;
use super::{
    Analysis, MutationOperator, OperatorExpression, OperatorSite, Scope, counted_statement,
    default_mutation_operators, lexical_boundary, supports_line_positions,
};
use oxc_allocator::{Allocator, Vec as ArenaVec};
use oxc_ast::{
    AstKind,
    ast::{
        ArrowFunctionBody, Expression, FormalParameters, FunctionBody, MethodDefinitionKind,
        PropertyKind, Statement, TSType,
    },
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType, Span};
use std::collections::{BTreeMap, BTreeSet};

fn empty_body(body: &FunctionBody<'_>) -> bool {
    body.statements.is_empty() && body.directives.is_empty()
}

// Facts that decide a function's extreme mutation: whether it is skipped,
// and whether its replacement body must still return a value.
#[derive(Default)]
pub(super) struct ExtremeFacts {
    void_functions: BTreeSet<u32>,
    excluded_methods: BTreeMap<u32, &'static str>,
    return_values: Vec<Span>,
}

impl ExtremeFacts {
    fn record(&mut self, node: AstKind<'_>) {
        match node {
            AstKind::Function(function) => {
                if function.return_type.as_ref().is_some_and(|annotation| {
                    matches!(annotation.type_annotation, TSType::TSVoidKeyword(_))
                }) {
                    self.void_functions.insert(function.span.start);
                }
            }
            AstKind::ArrowFunctionExpression(function) => {
                if function.return_type.as_ref().is_some_and(|annotation| {
                    matches!(annotation.type_annotation, TSType::TSVoidKeyword(_))
                }) {
                    self.void_functions.insert(function.span.start);
                }
            }
            AstKind::MethodDefinition(method) => {
                let reason = match method.kind {
                    MethodDefinitionKind::Constructor => Some("constructor"),
                    MethodDefinitionKind::Get | MethodDefinitionKind::Set => Some("accessor"),
                    MethodDefinitionKind::Method => None,
                };
                if let Some(reason) = reason {
                    self.excluded_methods
                        .insert(method.value.span.start, reason);
                }
            }
            AstKind::ObjectProperty(property) if property.kind != PropertyKind::Init => {
                self.excluded_methods
                    .insert(property.value.span().start, "accessor");
            }
            AstKind::ReturnStatement(statement) => {
                if let Some(argument) = &statement.argument {
                    let returns_void = matches!(argument.without_parentheses(), Expression::UnaryExpression(unary) if unary.operator.as_str() == "void");
                    if !returns_void {
                        self.return_values.push(statement.span);
                    }
                }
            }
            _ => {}
        }
    }
}

// Plain bindings do not execute user code. Other parameter forms may evaluate
// expressions, invoke getters/iterators or emit constructor property assignments.
fn plain_parameters(params: &FormalParameters<'_>) -> bool {
    params.rest.is_none()
        && params.items.iter().all(|p| {
            p.pattern.is_binding_identifier()
                && p.initializer.is_none()
                && p.decorators.is_empty()
                && !p.has_modifier()
        })
}

impl<'a> Visit<'a> for Analysis {
    fn visit_statements(&mut self, statements: &ArenaVec<'a, Statement<'a>>) {
        for statement in statements {
            if let Statement::ExpressionStatement(statement) = statement {
                self.expression_statements.insert(statement.span.start);
            }
        }
        walk::walk_statements(self, statements);
    }

    fn visit_statement(&mut self, statement: &Statement<'a>) {
        self.coverage_facts
            .targets
            .entry(statement.span().start)
            .or_insert(CoverageTarget {
                span: statement.span(),
                is_expression: false,
            });
        walk::walk_statement(self, statement);
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        self.coverage_facts
            .expression_targets
            .entry(expression.span().start)
            .or_insert(CoverageExpressionTarget {
                source: expression.without_parentheses().span(),
                runtime: coverage_runtime_expression(expression).span(),
            });
        self.coverage_facts
            .targets
            .entry(expression.span().start)
            .or_insert(CoverageTarget {
                span: expression.span(),
                is_expression: true,
            });
        let boolean = match expression {
            Expression::BooleanLiteral(literal) => Some((
                OperatorExpression::BooleanLiteral,
                if literal.value { "true" } else { "false" },
                if literal.value {
                    &["false"][..]
                } else {
                    &["true"][..]
                },
            )),
            Expression::UnaryExpression(unary) if unary.operator.as_str() == "!" => {
                Some((OperatorExpression::LogicalNot, "!", &[""][..]))
            }
            _ => None,
        };
        if let Some((shape, original, replacements)) = boolean {
            self.operators.push(OperatorSite {
                kind: MutationOperator::Boolean,
                span: expression.span(),
                expression: shape,
                offset: expression.span().start as usize,
                original,
                replacements,
                first_id: 0,
            });
        }
        walk::walk_expression(self, expression);
    }

    fn visit_ts_type(&mut self, annotation: &TSType<'a>) {
        self.operator_facts.non_runtime.push(annotation.span());
        walk::walk_ts_type(self, annotation);
    }

    fn enter_node(&mut self, node: AstKind<'a>) {
        self.cognitive.stack.push(self.cognitive.context);
        self.record_non_runtime(node);
        self.record_statement_site(node);
        self.record_statement_exclusions(node);
        self.record_optional_site(node);
        self.record_switching_references(node);
        self.selector_bindings.enter(
            node,
            self.recursion.lexical_scopes.len() == 1,
            &self.operator_facts,
        );
        // Restores the owner before recursion facts record calls with it, and
        // before record_scope makes a function the owner of its own body.
        self.cognitive.enter(node);
        self.recursion.enter(node, self.cognitive.context.owner);
        // Before record_scope reads void_functions for this same arrow function.
        self.extreme.record(node);
        self.type_safety_facts.record_suppression_target(node);
        self.coverage_facts.record_method_functions(node);
        self.coverage_facts.record_hoistable_declarations(node);
        self.coverage_facts.record_targets(node);
        self.type_safety_facts.record_escapes(node);
        self.record_branch_end_ranges(node);
        self.coverage_facts.record_if_arms(node);
        self.record_branch_site(node);
        self.record_load_failure_sites(node);
        self.record_scope(node);
        self.cognitive_node(node);
        self.record_statement_starts(node);
        self.record_coverage_statement(node);
        self.complexity_facts.record(node);
        self.record_operator_site(node);
    }

    fn leave_node(&mut self, node: AstKind<'a>) {
        self.selector_bindings.leave(node);
        if lexical_boundary(node) {
            self.recursion.lexical_scopes.pop();
        }
        self.cognitive.context = self.cognitive.stack.pop().unwrap();
    }
}

// This file's share of the recording for `enter_node`, in its call order.
impl Analysis {
    fn record_load_failure_sites(&mut self, node: AstKind<'_>) {
        if let AstKind::ThrowStatement(statement) = node {
            // Error identity and instanceof Error are checked in the test process.
            if matches!(
                &statement.argument,
                oxc_ast::ast::Expression::NewExpression(_)
            ) {
                self.throws.push(statement.argument.span());
            }
        }
        if let AstKind::TryStatement(statement) = node
            && statement.handler.is_some()
        {
            self.caught_blocks.push(statement.block.span);
        }
    }

    fn record_scope(&mut self, node: AstKind<'_>) {
        let field = match node {
            AstKind::PropertyDefinition(p) => p.value.as_ref().map(|value| (p.span, value)),
            AstKind::AccessorProperty(p) => p.value.as_ref().map(|value| (p.span, value)),
            _ => None,
        };
        let scope = match node {
            AstKind::Function(f) => f.body.as_ref().map(|b| Scope {
                // Only claim emptiness where parameter evaluation cannot hide work.
                empty: empty_body(b) && plain_parameters(&f.params),
                extreme_skip: self
                    .extreme
                    .excluded_methods
                    .get(&f.span.start)
                    .copied()
                    .or(if f.generator {
                        Some("generator")
                    } else if empty_body(b) {
                        Some("empty")
                    } else {
                        None
                    }),
                ..Scope::new(
                    f.id.as_ref()
                        .map(|id| id.name.to_string())
                        .unwrap_or_else(|| format!("function@{}", f.span.start)),
                    f.span,
                    b.span,
                )
            }),
            AstKind::ArrowFunctionExpression(f) => {
                let empty = matches!(&f.body, ArrowFunctionBody::FunctionBody(b) if empty_body(b));
                Some(Scope {
                    empty: empty && plain_parameters(&f.params),
                    extreme_skip: empty.then_some("empty"),
                    returns_value: !matches!(f.body, ArrowFunctionBody::FunctionBody(_))
                        && !self.extreme.void_functions.contains(&f.span.start)
                        && !f.body.as_expression().is_some_and(|expression| matches!(expression.without_parentheses(), Expression::UnaryExpression(unary) if unary.operator.as_str() == "void")),
                    ..Scope::new(format!("arrow@{}", f.span.start), f.span, f.body.span())
                })
            }
            AstKind::StaticBlock(b) => {
                Some(Scope::implicit(format!("static@{}", b.span.start), b.span))
            }
            _ => field.map(|(span, value)| {
                Scope::implicit(format!("field@{}", span.start), value.span())
            }),
        };
        if let Some(scope) = scope {
            if field.is_some() {
                // Computed keys and decorators execute in the enclosing scope.
                self.cognitive.initializers.push(PendingInitializer {
                    span: scope.span,
                    scope: self.scopes.len(),
                });
            } else {
                self.cognitive.context = CognitiveContext {
                    owner: Some(self.scopes.len()),
                    depth: 0,
                };
            }
            self.scopes.push(scope);
        }
    }

    fn record_statement_starts(&mut self, node: AstKind<'_>) {
        if counted_statement(node) || matches!(node, AstKind::VariableDeclaration(_)) {
            self.statement_starts.insert(node.span().start);
        }
        match node {
            AstKind::VariableDeclarator(v) => {
                self.statement_starts.insert(v.span.start);
                if let Some(value) = &v.init {
                    self.statement_starts.insert(value.span().start);
                    // Source maps may omit the initializer's parentheses.
                    self.statement_starts
                        .insert(value.without_parentheses().span().start);
                }
            }
            AstKind::FormalParameter(p) => {
                if let Some(v) = &p.initializer {
                    self.parameter_values.push(v.span());
                    self.statement_starts.insert(v.span().start);
                }
            }
            AstKind::AssignmentPattern(p) => {
                self.parameter_values.push(p.right.span());
                self.statement_starts.insert(p.right.span().start);
            }
            AstKind::BindingProperty(p) if p.computed => {
                self.parameter_values.push(p.key.span());
            }
            AstKind::Decorator(decorator) => {
                self.parameter_values.push(decorator.expression.span());
            }
            AstKind::ArrowFunctionExpression(f)
                if !matches!(f.body, ArrowFunctionBody::FunctionBody(_)) =>
            {
                self.statement_starts.insert(f.body.span().start);
                // Source-map tooling can omit parentheses around a concise return.
                // Recognise its AST expression, not arbitrary interior coordinates.
                if let Some(expression) = f.body.as_expression() {
                    self.statement_starts
                        .insert(expression.without_parentheses().span().start);
                }
            }
            _ => {}
        }
    }
}

impl Analysis {
    pub fn load_failure_sites(&self, source: &str) -> Vec<[usize; 4]> {
        // The bounded observer verifies LF/CRLF positions; reject other JS line separators.
        if !supports_line_positions(source) {
            return Vec::new();
        }
        let position = |byte: u32| {
            let prefix = &source[..byte as usize];
            let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
            let column = prefix.rsplit('\n').next().unwrap().encode_utf16().count() + 1;
            (line, column)
        };
        self.throws
            .iter()
            .filter(|span| {
                !self.caught_blocks.iter().any(|block| {
                    block.start <= span.start
                        && span.end <= block.end
                        // A function declared inside this block may be called elsewhere.
                        // Static blocks and fields do not create function boundaries.
                        && !self.scopes.iter().any(|scope| {
                            !scope.implicit
                                && block.start <= scope.span.start
                                && scope.span.start <= span.start
                                && span.end <= scope.span.end
                                && scope.span.end <= block.end
                        })
                })
            })
            .map(|span| {
                let (line, column) = position(span.start);
                let (end_line, end_column) = position(span.end);
                [line, column, end_line, end_column]
            })
            .collect()
    }

    pub fn inspect(path: &str, source: &str) -> Result<Self, String> {
        Self::inspect_with_operators(path, source, &default_mutation_operators())
    }

    pub fn inspect_with_operators(
        path: &str,
        source: &str,
        enabled: &[MutationOperator],
    ) -> Result<Self, String> {
        let allocator = Allocator::default();
        let source_type = SourceType::from_path(path).map_err(|e| e.to_string())?;
        let parsed = Parser::new(&allocator, source, source_type).parse();
        if parsed.panicked || !parsed.diagnostics.is_empty() {
            return Err(format!("parse error: {:?}", parsed.diagnostics));
        }
        let mut result = Self {
            // The program body excludes hashbangs and directive prologues. Helpers must
            // follow both, or preparation can break syntax and disable strict mode.
            switching_start: (source_type.is_typescript()
                && !source_type.is_typescript_definition())
            .then(|| {
                parsed
                    .program
                    .body
                    .first()
                    .map_or(source.len() as u32, |statement| statement.span().start)
            }),
            ..Self::default()
        };
        result.visit_program(&parsed.program);
        for span in std::mem::take(&mut result.extreme.return_values) {
            if let Some(index) = result.owner(span.start) {
                let scope = &mut result.scopes[index];
                if !result.extreme.void_functions.contains(&scope.span.start) {
                    scope.returns_value = true;
                }
            }
        }
        for site in std::mem::take(&mut result.type_safety_facts.escapes) {
            result.count_escape(result.owner(site.span.start), site.escape);
        }
        let mut last_coverage_hints = BTreeMap::new();
        for comment in &parsed.program.comments {
            let span = comment.content_span();
            if let Some(("istanbul", kind)) =
                coverage_hint(&source[span.start as usize..span.end as usize])
            {
                if kind == "file" {
                    result.coverage_ignored_file = true;
                } else if let Some(target) = result.coverage_comment_target(
                    source,
                    &parsed.program.comments,
                    comment.attached_to,
                    comment.span.end,
                ) {
                    // Erased wrappers merge their leading comments onto one runtime node.
                    let target = result.coverage_runtime_target(target);
                    last_coverage_hints.insert(target, comment.span.start);
                }
            }
        }
        for comment in &parsed.program.comments {
            result.apply_coverage_hint(
                source,
                &parsed.program.comments,
                comment,
                &last_coverage_hints,
            );
            result.record_typescript_directive(source, &parsed.program, comment);
        }
        result.cognitive_recursion();
        result.branch_end_ranges.sort_by_key(|range| range.start);
        for span in std::mem::take(&mut result.complexity_facts.decisions) {
            if let Some(i) = result.owner(span.start) {
                result.scopes[i].complexity += 1;
            }
        }
        result.retain_eligible_operators(source_type, enabled);
        result.number_operators(source, enabled)?;
        // Mutated sources orphan their declarations, so only callers assessing
        // the original source reject them; see `inspect_declared`.
        match equivalent_declarations(source, &parsed.program.comments, &result.operators, enabled)
        {
            Ok(declarations) => result.equivalences = declarations,
            Err(error) => result.equivalence_error = Some(error),
        }
        result.operators.retain(|site| enabled.contains(&site.kind));
        Ok(result)
    }

    // Inspects an original source, rejecting invalid equivalence declarations.
    pub fn inspect_declared(
        path: &str,
        source: &str,
        enabled: &[MutationOperator],
    ) -> Result<Self, String> {
        let analysis = Self::inspect_with_operators(path, source, enabled)?;
        match analysis.equivalence_error {
            Some(error) => Err(error),
            None => Ok(analysis),
        }
    }
}
