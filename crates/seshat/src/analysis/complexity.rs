// Cyclomatic and cognitive complexity, including direct recursion.
use super::{Analysis, lexical_boundary};
use oxc_ast::{
    AstKind,
    ast::{Expression, FunctionType, Statement, VariableDeclarationKind},
};
use oxc_span::{GetSpan, Span};
use std::collections::{BTreeMap, BTreeSet};

// The scope that owns cognitive complexity at a node, and its nesting depth.
#[derive(Clone, Copy, Default)]
pub(super) struct CognitiveContext {
    pub(super) owner: Option<usize>,
    pub(super) depth: u32,
}

// A field initializer's scope, which takes ownership when its value is entered.
pub(super) struct PendingInitializer {
    pub(super) span: Span,
    pub(super) scope: usize,
}

#[derive(Default)]
pub(super) struct CognitiveTraversal {
    pub(super) context: CognitiveContext,
    pub(super) stack: Vec<CognitiveContext>,
    parameter_decorators: BTreeMap<u32, CognitiveContext>,
    pub(super) initializers: Vec<PendingInitializer>,
    bodies: BTreeSet<Span>,
    else_ifs: BTreeSet<u32>,
    logical_children: BTreeSet<u32>,
}

impl CognitiveTraversal {
    // Switches context where a parent node arranged it: decorators and field
    // initializers run outside the code around them, and bodies nest.
    pub(super) fn enter(&mut self, node: AstKind<'_>) {
        let span = node.span();
        if let AstKind::Decorator(decorator) = node
            && let Some(context) = self.parameter_decorators.remove(&decorator.span.start)
        {
            self.context = context;
        }
        if let Some(initializer) = self
            .initializers
            .pop_if(|initializer| initializer.span == span)
        {
            self.context = CognitiveContext {
                owner: Some(initializer.scope),
                depth: 0,
            };
        }
        if self.bodies.remove(&span) {
            self.context.depth += 1;
        }
        if let AstKind::Function(f) = node
            && f.body.is_some()
        {
            // Parameter decorators execute when the enclosing scope defines the class.
            for decorator in f
                .params
                .items
                .iter()
                .flat_map(|p| &p.decorators)
                .chain(f.params.rest.iter().flat_map(|p| &p.decorators))
            {
                self.parameter_decorators
                    .insert(decorator.span.start, self.context);
            }
        }
    }
}

// A function bound to a name, and the range where that name is visible.
struct NamedFunction {
    name: String,
    span: Span,
    visibility: Span,
}

// A call by plain name from the scope that owns it.
struct Call {
    caller: usize,
    callee: String,
    span: Span,
}

// Syntax-only facts for finding direct recursion; see `cognitive_recursion`.
#[derive(Default)]
pub(super) struct RecursionFacts {
    pub(super) lexical_scopes: Vec<Span>,
    bindings: BTreeMap<String, usize>,
    functions: Vec<NamedFunction>,
    calls: Vec<Call>,
    write_ranges: Vec<Span>,
    writes: BTreeSet<String>,
    dynamic_bindings: bool,
}

impl RecursionFacts {
    pub(super) fn enter(&mut self, node: AstKind<'_>, owner: Option<usize>) {
        let span = node.span();
        match node {
            AstKind::BindingIdentifier(id) => {
                *self.bindings.entry(id.name.to_string()).or_default() += 1;
            }
            AstKind::Function(f) if f.body.is_some() => {
                if let Some(id) = &f.id {
                    let visibility = if f.r#type == FunctionType::FunctionDeclaration {
                        *self.lexical_scopes.last().unwrap()
                    } else {
                        f.span
                    };
                    self.functions.push(NamedFunction {
                        name: id.name.to_string(),
                        span: f.span,
                        visibility,
                    });
                }
            }
            AstKind::VariableDeclaration(declaration)
                if declaration.kind == VariableDeclarationKind::Const =>
            {
                for binding in &declaration.declarations {
                    if let Some(id) = binding.id.get_binding_identifier()
                        && let Some(init) = &binding.init
                        && matches!(
                            init.without_parentheses(),
                            Expression::FunctionExpression(_)
                                | Expression::ArrowFunctionExpression(_)
                        )
                    {
                        self.functions.push(NamedFunction {
                            name: id.name.to_string(),
                            span: init.without_parentheses().span(),
                            visibility: *self.lexical_scopes.last().unwrap(),
                        });
                    }
                }
            }
            AstKind::AssignmentExpression(a) => self.write_ranges.push(a.left.span()),
            AstKind::UpdateExpression(a) => self.write_ranges.push(a.argument.span()),
            AstKind::ForInStatement(a) => self.write_ranges.push(a.left.span()),
            AstKind::ForOfStatement(a) => self.write_ranges.push(a.left.span()),
            AstKind::IdentifierReference(id)
                if self
                    .write_ranges
                    .iter()
                    .any(|range| range.start <= span.start && span.end <= range.end) =>
            {
                self.writes.insert(id.name.to_string());
            }
            AstKind::CallExpression(call) => {
                if let Expression::Identifier(id) = call.callee.without_parentheses() {
                    // `eval?.()` is indirect, so it cannot rebind local names.
                    self.dynamic_bindings |= id.name == "eval" && !call.optional;
                    if let Some(caller) = owner {
                        self.calls.push(Call {
                            caller,
                            callee: id.name.to_string(),
                            span: call.span,
                        });
                    }
                }
            }
            AstKind::WithStatement(_) => self.dynamic_bindings = true,
            _ => {}
        }
        if lexical_boundary(node) {
            // Case bindings are not visible while evaluating the discriminant.
            let visibility = match node {
                AstKind::SwitchStatement(statement) => {
                    Span::new(statement.discriminant.span().end, span.end)
                }
                _ => span,
            };
            self.lexical_scopes.push(visibility);
        }
    }
}

// Decision points, counted against their owning scope's complexity once all
// scopes exist.
#[derive(Default)]
pub(super) struct ComplexityFacts {
    pub(super) decisions: Vec<Span>,
}

impl ComplexityFacts {
    pub(super) fn record(&mut self, node: AstKind<'_>) {
        let decision = match node {
            AstKind::IfStatement(_)
            | AstKind::ForStatement(_)
            | AstKind::ForInStatement(_)
            | AstKind::ForOfStatement(_)
            | AstKind::WhileStatement(_)
            | AstKind::DoWhileStatement(_)
            | AstKind::CatchClause(_)
            | AstKind::ConditionalExpression(_)
            | AstKind::LogicalExpression(_)
            | AstKind::AssignmentPattern(_) => true,
            AstKind::FormalParameter(p) => p.initializer.is_some(),
            AstKind::SwitchCase(c) => c.test.is_some(),
            AstKind::AssignmentExpression(a) => {
                matches!(a.operator.as_str(), "&&=" | "||=" | "??=")
            }
            AstKind::StaticMemberExpression(m) => m.optional,
            AstKind::ComputedMemberExpression(m) => m.optional,
            AstKind::PrivateFieldExpression(m) => m.optional,
            AstKind::CallExpression(c) => c.optional,
            _ => false,
        };
        if decision {
            self.decisions.push(node.span());
        }
    }
}

impl Analysis {
    pub(super) fn cognitive_node(&mut self, node: AstKind<'_>) {
        let Some(owner) = self.cognitive.context.owner else {
            return;
        };
        let mut increment = 0;
        let mut bodies = Vec::new();
        match node {
            AstKind::IfStatement(statement) => {
                increment = if self.cognitive.else_ifs.remove(&statement.span.start) {
                    1
                } else {
                    1 + self.cognitive.context.depth
                };
                bodies.push(statement.consequent.span());
                if let Some(alternate) = &statement.alternate {
                    if let Statement::IfStatement(next) = alternate {
                        self.cognitive.else_ifs.insert(next.span.start);
                    } else {
                        increment += 1;
                        bodies.push(alternate.span());
                    }
                }
            }
            AstKind::ForStatement(statement) => bodies.push(statement.body.span()),
            AstKind::ForInStatement(statement) => bodies.push(statement.body.span()),
            AstKind::ForOfStatement(statement) => bodies.push(statement.body.span()),
            AstKind::WhileStatement(statement) => bodies.push(statement.body.span()),
            AstKind::DoWhileStatement(statement) => bodies.push(statement.body.span()),
            AstKind::CatchClause(clause) => bodies.push(clause.body.span),
            AstKind::SwitchStatement(statement) => {
                increment = 1 + self.cognitive.context.depth;
                bodies.extend(statement.cases.iter().map(GetSpan::span));
            }
            AstKind::ConditionalExpression(expression) => {
                bodies.extend([expression.consequent.span(), expression.alternate.span()]);
            }
            AstKind::BreakStatement(statement) if statement.label.is_some() => increment = 1,
            AstKind::ContinueStatement(statement) if statement.label.is_some() => increment = 1,
            AstKind::AssignmentExpression(expression)
                if matches!(expression.operator.as_str(), "&&=" | "||=") =>
            {
                increment = 1
            }
            AstKind::LogicalExpression(expression)
                if expression.operator.as_str() != "??"
                    && !self
                        .cognitive
                        .logical_children
                        .contains(&expression.span.start) =>
            {
                fn operators(
                    expression: &Expression<'_>,
                    result: &mut Vec<&'static str>,
                    children: &mut BTreeSet<u32>,
                ) {
                    if let Expression::LogicalExpression(expression) =
                        expression.without_parentheses()
                        && expression.operator.as_str() != "??"
                    {
                        children.insert(expression.span.start);
                        operators(&expression.left, result, children);
                        result.push(expression.operator.as_str());
                        operators(&expression.right, result, children);
                    }
                }
                let mut sequence = Vec::new();
                operators(
                    &expression.left,
                    &mut sequence,
                    &mut self.cognitive.logical_children,
                );
                sequence.push(expression.operator.as_str());
                operators(
                    &expression.right,
                    &mut sequence,
                    &mut self.cognitive.logical_children,
                );
                increment = 1 + sequence
                    .windows(2)
                    .filter(|pair| pair[0] != pair[1])
                    .count() as u32;
            }
            _ => {}
        }
        if increment == 0 && !bodies.is_empty() {
            increment = 1 + self.cognitive.context.depth;
        }
        self.scopes[owner].cognitive_complexity += increment;
        self.cognitive.bodies.extend(bodies);
    }

    pub(super) fn cognitive_recursion(&mut self) {
        if self.recursion.dynamic_bindings {
            return;
        }
        // Syntax alone cannot resolve aliases or shadowing. Only unique, unwritten bindings qualify.
        let functions: BTreeMap<_, _> = self
            .recursion
            .functions
            .iter()
            .filter(|function| {
                self.recursion.bindings.get(&function.name) == Some(&1)
                    && !self.recursion.writes.contains(&function.name)
            })
            .filter_map(|function| {
                self.scopes
                    .iter()
                    .position(|scope| !scope.implicit && scope.span == function.span)
                    .map(|index| (function.name.as_str(), (index, function.visibility)))
            })
            .collect();
        let mut edges = vec![BTreeSet::new(); self.scopes.len()];
        for call in &self.recursion.calls {
            if let Some((callee, visibility)) = functions.get(call.callee.as_str())
                && visibility.start <= call.span.start
                && call.span.end <= visibility.end
            {
                edges[call.caller].insert(*callee);
            }
        }
        // shortcut: reachability per function, use strongly connected components if call graphs grow large.
        for start in 0..edges.len() {
            if edges[start].is_empty() {
                continue;
            }
            let mut pending: Vec<_> = edges[start].iter().copied().collect();
            let mut seen = BTreeSet::new();
            while let Some(next) = pending.pop() {
                if next == start {
                    self.scopes[start].cognitive_complexity += 1;
                    break;
                }
                if seen.insert(next) {
                    pending.extend(edges[next].iter().copied());
                }
            }
        }
    }
}
