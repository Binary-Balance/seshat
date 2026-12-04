// Where Istanbul places counters, and how coverage hints apply to them.
use super::{
    Analysis, BranchSite, CoverageStatement, CoverageStatementKind, IgnoredOutcome,
    counted_statement, initialized_function, javascript_whitespace,
};
use oxc_ast::{
    AstKind,
    ast::{
        ClassType, Comment, Declaration, Expression, JSXAttributeItem, JSXAttributeValue, JSXChild,
        PropertyKind, Statement, VariableDeclaration,
    },
};
use oxc_span::{GetSpan, Span};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn counter_needs_hoisting(expression: &Expression<'_>) -> bool {
    matches!(
        expression.without_parentheses(),
        Expression::FunctionExpression(_)
            | Expression::ArrowFunctionExpression(_)
            | Expression::ClassExpression(_)
    )
}

pub(super) fn coverage_hint(content: &str) -> Option<(&str, &str)> {
    let (provider, rest) = content
        .trim_start_matches(javascript_whitespace)
        .split_once(javascript_whitespace)?;
    if !matches!(provider, "istanbul" | "c8" | "v8") {
        return None;
    }
    let rest = rest.trim_start_matches(javascript_whitespace);
    let rest = rest.strip_prefix("ignore")?;
    if !rest.starts_with(javascript_whitespace) {
        return None;
    }
    let rest = rest.trim_start_matches(javascript_whitespace);
    ["next", "if", "else", "file"].into_iter().find_map(|kind| {
        rest.strip_prefix(kind)
            .filter(|suffix| !suffix.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
            .map(|_| (provider, kind))
    })
}

pub(super) struct CoverageExpressionTarget {
    pub(super) source: Span,
    pub(super) runtime: Span,
}

pub(super) struct CoverageTarget {
    pub(super) span: Span,
    pub(super) is_expression: bool,
}

// Postfix TypeScript wrappers erase without adding runtime operations.
pub(super) fn coverage_runtime_expression<'e, 'a>(
    mut expression: &'e Expression<'a>,
) -> &'e Expression<'a> {
    loop {
        expression = match expression {
            Expression::ParenthesizedExpression(node) => &node.expression,
            Expression::TSAsExpression(node) => &node.expression,
            Expression::TSSatisfiesExpression(node) => &node.expression,
            Expression::TSNonNullExpression(node) => &node.expression,
            Expression::TSInstantiationExpression(node) => &node.expression,
            _ => return expression,
        };
    }
}

struct IfArms {
    consequent: Span,
    alternate: Option<Span>,
}

// Where Istanbul places counters, so coverage hints can find their targets.
#[derive(Default)]
pub(super) struct CoverageFacts {
    pub(super) targets: BTreeMap<u32, CoverageTarget>,
    next_targets: BTreeSet<Span>,
    method_functions: BTreeSet<u32>,
    hoisted_values: BTreeSet<u32>,
    pub(super) expression_targets: BTreeMap<u32, CoverageExpressionTarget>,
    declarations: BTreeSet<u32>,
    if_arms: BTreeMap<u32, IfArms>,
}

impl CoverageFacts {
    pub(super) fn record_method_functions(&mut self, node: AstKind<'_>) {
        // OXC exposes method bodies as Function nodes; Istanbul visits their method wrapper.
        match node {
            AstKind::MethodDefinition(method) => {
                self.method_functions.insert(method.value.span.start);
            }
            AstKind::ObjectProperty(property)
                if property.method || property.kind != PropertyKind::Init =>
            {
                if let Some(start) = initialized_function(&property.value) {
                    self.method_functions.insert(start);
                }
            }
            _ => {}
        }
    }

    pub(super) fn record_hoistable_declarations(&mut self, node: AstKind<'_>) {
        let statements = match node {
            AstKind::Program(program) => program.body.as_slice(),
            AstKind::BlockStatement(block) => block.body.as_slice(),
            AstKind::FunctionBody(body) => body.statements.as_slice(),
            _ => &[],
        };
        for statement in statements {
            if let Statement::VariableDeclaration(declaration) = statement {
                self.record_hoistable(declaration);
            }
        }
        // Istanbul wraps these single-statement bodies in blocks before adding counters.
        let body = match node {
            AstKind::IfStatement(statement) => Some(&statement.consequent),
            AstKind::ForStatement(statement) => Some(&statement.body),
            AstKind::ForInStatement(statement) => Some(&statement.body),
            AstKind::ForOfStatement(statement) => Some(&statement.body),
            AstKind::WhileStatement(statement) => Some(&statement.body),
            AstKind::DoWhileStatement(statement) => Some(&statement.body),
            AstKind::WithStatement(statement) => Some(&statement.body),
            _ => None,
        };
        if let Some(Statement::VariableDeclaration(declaration)) = body {
            self.record_hoistable(declaration);
        }
        if let AstKind::IfStatement(statement) = node
            && let Some(Statement::VariableDeclaration(declaration)) = &statement.alternate
        {
            self.record_hoistable(declaration);
        }
        if let AstKind::ExportDeclaration(export) = node
            && let Declaration::VariableDeclaration(declaration) = &export.declaration
        {
            self.record_hoistable(declaration);
        }
    }

    pub(super) fn record_targets(&mut self, node: AstKind<'_>) {
        let coverage_target = match node {
            AstKind::Function(_)
            | AstKind::ArrowFunctionExpression(_)
            | AstKind::ParenthesizedExpression(_)
            | AstKind::ExportDeclaration(_)
            | AstKind::ExportDefaultDeclaration(_)
            | AstKind::VariableDeclaration(_)
            | AstKind::VariableDeclarator(_)
            | AstKind::Class(_)
            | AstKind::MethodDefinition(_)
            | AstKind::PropertyDefinition(_) => true,
            AstKind::ObjectProperty(property) => {
                property.method || property.kind != PropertyKind::Init
            }
            _ => false,
        };
        let subtree_target = match node {
            AstKind::Class(class) => class.r#type == ClassType::ClassDeclaration,
            AstKind::MethodDefinition(method) => !method.key.is_private_identifier(),
            AstKind::Function(function) => !self.method_functions.contains(&function.span.start),
            AstKind::ParenthesizedExpression(_) => false,
            _ => {
                coverage_target
                    || matches!(
                        node,
                        AstKind::BlockStatement(_)
                            | AstKind::ConditionalExpression(_)
                            | AstKind::LogicalExpression(_)
                    )
            }
        };
        if subtree_target {
            self.next_targets.insert(node.span());
        }
        if coverage_target {
            self.targets
                .entry(node.span().start)
                .or_insert(CoverageTarget {
                    span: node.span(),
                    is_expression: false,
                });
        }
        if matches!(
            node,
            AstKind::VariableDeclaration(_) | AstKind::VariableDeclarator(_)
        ) {
            self.declarations.insert(node.span().start);
        }
    }

    pub(super) fn record_if_arms(&mut self, node: AstKind<'_>) {
        if let AstKind::IfStatement(statement) = node {
            self.if_arms.insert(
                statement.span.start,
                IfArms {
                    consequent: statement.consequent.span(),
                    alternate: statement.alternate.as_ref().map(GetSpan::span),
                },
            );
        }
    }

    fn record_hoistable(&mut self, declaration: &VariableDeclaration<'_>) {
        for declarator in &declaration.declarations {
            if let Some(value) = &declarator.init
                && counter_needs_hoisting(value)
            {
                self.hoisted_values.insert(value.span().start);
            }
        }
    }
}

/// A file's coverage suppression hints, as reports show them.
pub fn coverage_suppression_report(hints: &[Value]) -> Value {
    json!({"count":hints.len(),"hints":hints})
}

impl Analysis {
    pub(super) fn record_branch_end_ranges(&mut self, node: AstKind<'_>) {
        if let AstKind::ParenthesizedExpression(expression) = node {
            self.branch_end_ranges.push(Span::new(
                expression.expression.without_parentheses().span().end,
                expression.span.end,
            ));
        }
        if let AstKind::JSXExpressionContainer(container) = node {
            // Empty comment containers have no executable value. Both forms
            // close before any following child or attribute.
            self.branch_end_ranges.push(Span::new(
                container
                    .expression
                    .as_expression()
                    .map_or(container.span.start, |expression| {
                        expression.without_parentheses().span().end
                    }),
                container.span.end,
            ));
        }
        if let AstKind::JSXText(text) = node
            && text.value.trim().is_empty()
        {
            self.branch_end_ranges.push(text.span);
        }
        if let AstKind::JSXOpeningElement(element) = node
            && let Some(JSXAttributeItem::Attribute(attribute)) = element.attributes.last()
            && let Some(JSXAttributeValue::ExpressionContainer(container)) = &attribute.value
        {
            // Only the final attribute is followed solely by tag punctuation.
            self.branch_end_ranges
                .push(Span::new(container.span.end, element.span.end));
        }
        let jsx = match node {
            AstKind::JSXElement(element) => Some((&element.children, element.span.end)),
            AstKind::JSXFragment(fragment) => Some((&fragment.children, fragment.span.end)),
            _ => None,
        };
        if let Some((children, end)) = jsx
            && let Some(JSXChild::ExpressionContainer(container)) = children.last()
        {
            // Only a final expression child is followed solely by a closing tag.
            self.branch_end_ranges
                .push(Span::new(container.span.end, end));
        }
        match node {
            // Source maps can include an enclosing operator's punctuation, but
            // must stop before its next executable operand or outcome.
            AstKind::ConditionalExpression(expression) => {
                self.branch_end_ranges.push(Span::new(
                    expression.test.without_parentheses().span().end,
                    expression.consequent.without_parentheses().span().start,
                ));
                self.branch_end_ranges.push(Span::new(
                    expression.consequent.without_parentheses().span().end,
                    expression.alternate.without_parentheses().span().start,
                ));
            }
            AstKind::LogicalExpression(expression) => {
                self.branch_end_ranges.push(Span::new(
                    expression.left.without_parentheses().span().end,
                    expression.right.without_parentheses().span().start,
                ));
            }
            AstKind::IfStatement(statement) => {
                self.branch_end_ranges.push(Span::new(
                    statement.test.without_parentheses().span().end,
                    statement.consequent.span().start,
                ));
                if let Some(alternate) = &statement.alternate {
                    // A mapped consequent can include `else`, but not its executable arm.
                    self.branch_end_ranges.push(Span::new(
                        statement.consequent.span().end,
                        alternate.span().start,
                    ));
                }
            }
            AstKind::ObjectExpression(expression) => {
                // A property's comma and the final closing brace evaluate no
                // code. Stop at the next property, including computed keys.
                for (index, property) in expression.properties.iter().enumerate() {
                    self.branch_end_ranges.push(Span::new(
                        property.span().end,
                        expression
                            .properties
                            .get(index + 1)
                            .map_or(expression.span.end, |next| next.span().start),
                    ));
                }
            }
            _ => {}
        }
    }

    pub(super) fn record_branch_site(&mut self, node: AstKind<'_>) {
        let branch = match node {
            AstKind::IfStatement(statement) => Some(BranchSite {
                kind: "if",
                span: statement.span,
                // Istanbul maps the true outcome to the entire if, and an
                // implicit else has no source location but still has a counter.
                outcomes: vec![
                    Some(statement.span),
                    statement.alternate.as_ref().map(GetSpan::span),
                ],
            }),
            AstKind::ConditionalExpression(expression) => Some(BranchSite {
                kind: "cond-expr",
                span: expression.span,
                outcomes: vec![
                    Some(expression.consequent.without_parentheses().span()),
                    Some(expression.alternate.without_parentheses().span()),
                ],
            }),
            AstKind::LogicalExpression(expression) => {
                fn leaves(expression: &Expression<'_>, outcomes: &mut Vec<Option<Span>>) {
                    match expression.without_parentheses() {
                        Expression::LogicalExpression(expression) => {
                            leaves(&expression.left, outcomes);
                            leaves(&expression.right, outcomes);
                        }
                        expression => outcomes.push(Some(expression.span())),
                    }
                }
                let mut outcomes = Vec::new();
                leaves(&expression.left, &mut outcomes);
                leaves(&expression.right, &mut outcomes);
                Some(BranchSite {
                    kind: "binary-expr",
                    span: expression.span,
                    outcomes,
                })
            }
            AstKind::FormalParameter(parameter) => {
                parameter.initializer.as_ref().map(|value| BranchSite {
                    kind: "default-arg",
                    span: parameter.span,
                    outcomes: vec![Some(value.without_parentheses().span())],
                })
            }
            AstKind::AssignmentPattern(pattern) => Some(BranchSite {
                kind: "default-arg",
                span: pattern.span,
                outcomes: vec![Some(pattern.right.without_parentheses().span())],
            }),
            AstKind::SwitchStatement(statement) => Some(BranchSite {
                kind: "switch",
                span: statement.span,
                outcomes: statement.cases.iter().map(|case| Some(case.span)).collect(),
            }),
            _ => None,
        };
        if let Some(branch) = branch {
            // Istanbul records one flattened logical tree. A logical expression
            // inside a leaf, such as a conditional or function, is a new site.
            let flattened = branch.kind == "binary-expr"
                && self.branches.iter().any(|parent| {
                    parent.kind == "binary-expr"
                        && parent.span.start <= branch.span.start
                        && branch.span.end <= parent.span.end
                        && !parent.outcomes.iter().flatten().any(|leaf| {
                            leaf.start <= branch.span.start && branch.span.end <= leaf.end
                        })
                });
            if !flattened {
                self.branches.push(branch);
            }
        }
    }

    pub(super) fn record_coverage_statement(&mut self, node: AstKind<'_>) {
        let required_statement = match node {
            _ if counted_statement(node) => Some(CoverageStatement {
                span: node.span(),
                unwrapped: node.span(),
                kind: CoverageStatementKind::Statement,
            }),
            AstKind::VariableDeclarator(v) => v.init.as_ref().map(|value| CoverageStatement {
                span: value.span(),
                unwrapped: value.without_parentheses().span(),
                kind: CoverageStatementKind::Initializer {
                    hoisted: self
                        .coverage_facts
                        .hoisted_values
                        .contains(&value.span().start),
                },
            }),
            AstKind::PropertyDefinition(property) => {
                property.value.as_ref().map(|value| CoverageStatement {
                    span: value.span(),
                    unwrapped: value.without_parentheses().span(),
                    kind: CoverageStatementKind::Initializer { hoisted: false },
                })
            }
            AstKind::ArrowFunctionExpression(f) => {
                f.body.as_expression().map(|value| CoverageStatement {
                    span: value.span(),
                    unwrapped: value.without_parentheses().span(),
                    kind: CoverageStatementKind::ConciseReturn,
                })
            }
            _ => None,
        };
        if let Some(statement) = required_statement {
            self.coverage_facts.next_targets.insert(node.span());
            self.coverage_statements.push(statement);
        }
    }

    // Only the last Istanbul hint on a target takes effect; `last_hints` records it.
    pub(super) fn apply_coverage_hint(
        &mut self,
        source: &str,
        comments: &[Comment],
        comment: &Comment,
        last_hints: &BTreeMap<Span, u32>,
    ) {
        let span = comment.content_span();
        let Some((provider, kind)) = coverage_hint(&source[span.start as usize..span.end as usize])
        else {
            return;
        };
        let file_level = kind == "file";
        let attached = (kind != "file")
            .then(|| {
                self.coverage_comment_target(
                    source,
                    comments,
                    comment.attached_to,
                    comment.span.end,
                )
            })
            .flatten();
        let is_last = attached.is_none_or(|target| {
            let target = self.coverage_runtime_target(target);
            last_hints.get(&target) == Some(&comment.span.start)
        });
        let effective_istanbul =
            provider == "istanbul" && (file_level || (!self.coverage_ignored_file && is_last));
        let validate_hint = effective_istanbul
            && !file_level
            && !self.coverage_ignored(comment.span.start)
            && self
                .owner(comment.span.start)
                .is_none_or(|owner| !self.scopes[owner].coverage_suppressed);
        let target = if matches!(kind, "if" | "else") {
            attached
                .and_then(|target| self.coverage_facts.if_arms.get(&target.start))
                .and_then(|arms| {
                    if kind == "if" {
                        Some(arms.consequent)
                    } else {
                        arms.alternate
                    }
                })
        } else {
            attached
        };
        let normalized_target = target.map(|target| {
            self.coverage_expression_target(target)
                .map_or(target, |expression| expression.source)
        });
        // These counters wrap their value before its visitor runs, moving its hint
        // to an unvisited sequence expression. Hoisted function creation is exempt.
        let rewritten_value = normalized_target.is_some_and(|target| {
            self.coverage_statements.iter().any(|statement| {
                statement.kind == CoverageStatementKind::Initializer { hoisted: false }
                    && statement.unwrapped == target
            }) || self.branches.iter().any(|branch| {
                branch.kind == "default-arg" && branch.outcomes.contains(&Some(target))
            })
        });
        let runtime_target = target.map(|target| self.coverage_runtime_target(target));
        let visitor_target = !rewritten_value
            && [target, runtime_target]
                .into_iter()
                .flatten()
                .any(|span| self.coverage_facts.next_targets.contains(&span));
        let ignores_subtree =
            file_level || matches!(kind, "if" | "else") || (kind == "next" && visitor_target);
        let mut ignored_outcomes = Vec::new();
        let mut outcome_owners = BTreeSet::new();
        if kind == "next"
            && let Some(target) = normalized_target
        {
            for branch in &self.branches {
                if matches!(branch.kind, "cond-expr" | "binary-expr") {
                    for (index, outcome) in branch.outcomes.iter().enumerate() {
                        let subtree_outcome = ignores_subtree
                            && outcome.is_some_and(|outcome| {
                                target.start <= outcome.start
                                    && outcome.end <= target.end
                                    && branch.span.start <= target.start
                                    && target.end <= branch.span.end
                            });
                        if *outcome == Some(target) || subtree_outcome {
                            ignored_outcomes.push(IgnoredOutcome {
                                kind: branch.kind,
                                start: branch.span.start,
                                index,
                            });
                            if let Some(owner) = self.owner(branch.span.start) {
                                outcome_owners.insert(owner);
                            }
                        }
                    }
                }
            }
        }
        if validate_hint {
            if matches!(kind, "if" | "else") {
                if let Some(statement) =
                    attached.filter(|span| self.coverage_facts.if_arms.contains_key(&span.start))
                {
                    self.coverage_ignored_outcomes.insert(IgnoredOutcome {
                        kind: "if",
                        start: statement.start,
                        index: usize::from(kind == "else"),
                    });
                } else {
                    self.coverage_hint_errors.push(format!(
                        "coverage ignore {kind} has no matching if statement at {}",
                        comment.span.start
                    ));
                }
            } else if target.is_none() {
                self.coverage_hint_errors.push(format!(
                    "coverage ignore next has no matching AST target at {}",
                    comment.span.start
                ));
            }
        }
        let affected: Vec<_> = self
            .scopes
            .iter()
            .enumerate()
            .filter(|(_, scope)| {
                file_level
                    || ((provider != "istanbul" || ignores_subtree)
                        && target.is_some_and(|target| {
                            target.start <= scope.span.start && scope.span.end <= target.end
                        }))
            })
            .map(|(i, _)| i)
            .collect();
        if validate_hint
            && kind == "next"
            && let Some(target) = target
        {
            // Istanbul checks direct leaf hints explicitly; other expressions need a visitor.
            let branch_outcome = !ignored_outcomes.is_empty();
            let omitted_work = self
                .coverage_statements
                .iter()
                .map(|statement| statement.span)
                .any(|statement| target.start <= statement.start && statement.end <= target.end)
                || self.branches.iter().any(|branch| {
                    target.start <= branch.span.start && branch.span.end <= target.end
                });
            let instrumented_target = visitor_target && (omitted_work || !affected.is_empty());
            if !instrumented_target && !branch_outcome {
                self.coverage_hint_errors.push(format!(
                    "coverage ignore next has no instrumented target at {}",
                    comment.span.start
                ));
            }
        }
        let owner = self.owner(comment.span.start);
        // Ignoring a declaration can also remove work outside its nested functions.
        let partial_owner = owner.filter(|&owner| {
            !file_level
                && (affected.is_empty()
                    || matches!(kind, "if" | "else")
                    || target.is_some_and(|target| {
                        self.coverage_facts.declarations.contains(&target.start)
                            || self.coverage_statements.iter().any(|statement| {
                                target.start <= statement.span.start
                                    && statement.span.end <= target.end
                                    && (target.start < statement.span.start
                                        || statement.kind == CoverageStatementKind::Statement)
                                    && self.statement_owner(statement.span.start) == Some(owner)
                            })
                            || self.branches.iter().any(|branch| {
                                target.start <= branch.span.start
                                    && branch.span.end <= target.end
                                    && self.owner(branch.span.start) == Some(owner)
                            })
                    }))
        });
        let partial_owners: BTreeSet<_> = partial_owner.into_iter().chain(outcome_owners).collect();
        if effective_istanbul && !file_level {
            self.coverage_ignored_outcomes.extend(ignored_outcomes);
        }
        if effective_istanbul
            && !file_level
            && ignores_subtree
            && let Some(target) = target
        {
            self.coverage_ignored_ranges.push(target);
        }
        let attributed: BTreeSet<_> = affected
            .iter()
            .copied()
            .chain(partial_owners.iter().copied())
            .collect();
        for (index, scope) in self.scopes.iter_mut().enumerate() {
            if attributed.contains(&index) {
                scope.coverage_suppressions += 1;
            }
            if effective_istanbul && affected.contains(&index) {
                scope.coverage_suppressed = true;
            }
            if effective_istanbul && partial_owners.contains(&index) {
                scope.coverage_partial_suppression = true;
            }
        }
        self.coverage_ignored_file |= provider == "istanbul" && file_level;
        self.coverage_suppressions
            .push(json!({"provider":provider,"kind":kind,
            "start":comment.span.start,"end":comment.span.end,
            "functions":attributed.iter().map(|&i| self.scopes[i].span.start).collect::<Vec<_>>(),
            "wholeFunction":provider == "istanbul" && (file_level || !affected.is_empty())}));
    }

    pub fn coverage_suppressions(&self) -> Value {
        coverage_suppression_report(&self.coverage_suppressions)
    }

    pub(super) fn coverage_comment_target(
        &self,
        source: &str,
        comments: &[Comment],
        attached_to: u32,
        comment_end: u32,
    ) -> Option<Span> {
        self.coverage_facts
            .targets
            .get(&attached_to)
            .map(|target| target.span)
            .filter(|target| comment_end <= target.start)
            .or_else(|| {
                // OXC can classify the first comment in a leading group as trailing.
                self.coverage_facts
                    .targets
                    .range(comment_end..)
                    .next()
                    .filter(|(start, _)| {
                        let mut end = comment_end;
                        for comment in comments.iter().filter(|comment| {
                            comment.span.start >= comment_end && comment.span.end <= **start
                        }) {
                            if !source[end as usize..comment.span.start as usize]
                                .chars()
                                .all(javascript_whitespace)
                            {
                                return false;
                            }
                            end = comment.span.end;
                        }
                        source[end as usize..**start as usize]
                            .chars()
                            .all(javascript_whitespace)
                    })
                    .map(|(_, target)| target.span)
            })
    }

    pub(super) fn coverage_runtime_target(&self, target: Span) -> Span {
        self.coverage_expression_target(target)
            .map_or(target, |expression| expression.runtime)
    }

    fn coverage_expression_target(&self, target: Span) -> Option<&CoverageExpressionTarget> {
        // A statement and its expression remain separate visitors, even without a semicolon.
        self.coverage_facts
            .targets
            .get(&target.start)
            .filter(|candidate| candidate.is_expression && candidate.span == target)
            .and_then(|_| self.coverage_facts.expression_targets.get(&target.start))
    }

    pub fn coverage_ignored(&self, start: u32) -> bool {
        self.coverage_ignored_ranges
            .iter()
            .any(|range| range.start <= start && start < range.end)
    }

    pub fn coverage_statement_ignored(&self, start: u32) -> bool {
        // CommonJS export assignments can map to declarations outside function coverage.
        if self.statement_owner(start).is_none() {
            return false;
        }
        // Initializer and concise-return counters precede the child expression's visit.
        // A hint on that expression keeps the enclosing counter; a hint on an ancestor does not.
        self.coverage_ignored_ranges.iter().any(|range| {
            range.start <= start
                && start < range.end
                && !self.coverage_statements.iter().any(|statement| {
                    matches!(
                        statement.kind,
                        CoverageStatementKind::Initializer { hoisted: true }
                            | CoverageStatementKind::ConciseReturn
                    ) && (statement.span.start == start || statement.unwrapped.start == start)
                        && (statement.span == *range || statement.unwrapped == *range)
                        && self
                            .statement_owner(start)
                            .is_none_or(|owner| !self.scopes[owner].coverage_suppressed)
                })
        })
    }

    pub fn coverage_outcome_ignored(&self, site: &BranchSite, index: usize) -> bool {
        self.coverage_ignored_outcomes.contains(&IgnoredOutcome {
            kind: site.kind,
            start: site.span.start,
            index,
        })
    }
}
