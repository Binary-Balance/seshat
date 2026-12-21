// Mutation operator sites, their source edits and equivalence declarations.
use super::{
    Analysis, EquivalentDeclaration, MutationOperator, OperatorExpression, OperatorSite,
    OperatorSiteCounts, Scope, javascript_whitespace,
};
use crate::assessment::DeclarationStatus;
use oxc_ast::{
    AstKind,
    ast::{
        AccessorPropertyType, BinaryExpression, Comment, Expression, MethodDefinitionKind,
        PropertyDefinitionType,
    },
};
use oxc_span::{GetSpan, SourceType, Span};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const EQUIVALENT_SYNTAX: &str = "expected /* seshat-equivalent ORIGINAL -> REPLACEMENT: reason */";

// None for ordinary comments; otherwise the declared original, replacement and reason.
fn equivalent_declaration(content: &str) -> Option<Result<(&str, &str, &str), &'static str>> {
    let rest = content
        .trim_start_matches(javascript_whitespace)
        .strip_prefix("seshat-equivalent")?;
    let (head, reason) = rest.split_once(':').unwrap_or((rest, ""));
    let reason = reason.trim_matches(javascript_whitespace);
    let labels: Vec<_> = head
        .split(javascript_whitespace)
        .filter(|label| !label.is_empty())
        .collect();
    Some(match labels[..] {
        [original, "->", replacement]
            if rest.starts_with(javascript_whitespace) && !reason.is_empty() =>
        {
            Ok((
                original,
                if replacement == "\"\"" {
                    ""
                } else {
                    replacement
                },
                reason,
            ))
        }
        _ => Err(EQUIVALENT_SYNTAX),
    })
}

// Each declaration binds to the token after it. Adjacent declarations share
// that token, which is the only way to declare several replacements at a site.
pub(super) fn equivalent_declarations(
    source: &str,
    comments: &[Comment],
    sites: &[OperatorSite],
    enabled: &[MutationOperator],
) -> Result<Vec<EquivalentDeclaration>, String> {
    let mut parsed = Vec::new();
    for comment in comments {
        let span = comment.content_span();
        let Some(declaration) =
            equivalent_declaration(&source[span.start as usize..span.end as usize])
        else {
            continue;
        };
        let error = |message: &str| {
            format!(
                "seshat-equivalent at byte {}: {message}",
                comment.span.start
            )
        };
        if comment.is_line() {
            return Err(error("use a block comment"));
        }
        parsed.push((comment.span, declaration.map_err(error)?));
    }
    let mut declarations = Vec::new();
    let mut following: Option<(u32, usize)> = None;
    for (span, (original, replacement, reason)) in parsed.into_iter().rev() {
        let rest = &source[span.end as usize..];
        let next =
            span.end as usize + rest.len() - rest.trim_start_matches(javascript_whitespace).len();
        let offset = match following {
            Some((start, offset)) if start as usize == next => offset,
            _ => next,
        };
        following = Some((span.start, offset));
        let error =
            |message: String| format!("seshat-equivalent at byte {}: {message}", span.start);
        let Some((site, replacement)) = sites
            .iter()
            .filter(|site| site.offset == offset && site.original == original)
            .find_map(|site| {
                let index = site
                    .replacements
                    .iter()
                    .position(|each| *each == replacement)?;
                Some((site, index))
            })
        else {
            return Err(error(format!(
                "no eligible {original:?} -> {replacement:?} mutant follows it"
            )));
        };
        if declarations.iter().any(|other: &EquivalentDeclaration| {
            other.offset == offset
                && other.original == original
                && other.replacement == site.replacements[replacement]
        }) {
            return Err(error("duplicates another declaration".into()));
        }
        declarations.push(EquivalentDeclaration {
            start: span.start,
            end: span.end,
            offset,
            original: site.original,
            replacement: site.replacements[replacement],
            reason: reason.to_owned(),
            local_id: enabled
                .contains(&site.kind)
                .then_some(site.first_id + replacement),
        });
    }
    declarations.reverse();
    Ok(declarations)
}

// Where operator sites sit, and the syntax that makes them ineligible.
#[derive(Default)]
pub(super) struct OperatorFacts {
    pub(super) non_runtime: Vec<Span>,
    string_operands: Vec<Span>,
    statement_excluded_functions: BTreeSet<u32>,
    super_calls: Vec<Span>,
    chains: Vec<Span>,
}

impl OperatorFacts {
    pub(super) fn is_non_runtime(&self, span: Span) -> bool {
        self.non_runtime
            .iter()
            .any(|range| range.contains_inclusive(span))
    }
}

// Follows Stryker: arithmetic on a string literal is concatenation or
// coercion, and turning `'total: ' + n` into NaN is killed by any assertion
// on the result. Checking the left operand's right side also covers chains
// such as `a + 'x' + b`.
fn has_string_operand(b: &BinaryExpression<'_>) -> bool {
    let string = |e: &Expression<'_>| {
        matches!(
            e.without_parentheses(),
            Expression::StringLiteral(_) | Expression::TemplateLiteral(_)
        )
    };
    let left = match b.left.without_parentheses() {
        Expression::BinaryExpression(inner) => &inner.right,
        left => left,
    };
    string(left) || string(&b.right)
}

impl EquivalentDeclaration {
    /// `status` is mutation's finding. Until it has one, the declaration is
    /// `unresolved`, or `inactive` when its operator family is disabled.
    pub fn status(&self, status: Option<DeclarationStatus>) -> &'static str {
        match (status, self.local_id) {
            (Some(status), _) => status.label(),
            (None, Some(_)) => "unresolved",
            (None, None) => "inactive",
        }
    }

    pub fn json(&self, status: Option<DeclarationStatus>) -> Value {
        json!({"start":self.start,"end":self.end,"offset":self.offset,
            "original":self.original,"replacement":self.replacement,
            "reason":self.reason,"localId":self.local_id,"status":self.status(status)})
    }
}

impl Analysis {
    pub(super) fn record_non_runtime(&mut self, node: AstKind<'_>) {
        let span = node.span();
        let declaration_only = match node {
            AstKind::VariableDeclaration(declaration) => declaration.declare,
            AstKind::Class(class) => class.declare,
            AstKind::Function(function) => function.body.is_none(),
            AstKind::PropertyDefinition(property) => {
                property.declare
                    || property.r#type == PropertyDefinitionType::TSAbstractPropertyDefinition
            }
            AstKind::AccessorProperty(property) => {
                property.r#type == AccessorPropertyType::TSAbstractAccessorProperty
            }
            AstKind::MethodDefinition(method) => method.value.body.is_none(),
            AstKind::TSEnumDeclaration(declaration) => declaration.declare,
            AstKind::TSNamespaceDeclaration(declaration) => declaration.declare,
            AstKind::TSExternalModuleDeclaration(_)
            | AstKind::TSGlobalDeclaration(_)
            | AstKind::TSInterfaceDeclaration(_)
            | AstKind::TSTypeAliasDeclaration(_) => true,
            _ => false,
        };
        if declaration_only {
            self.operator_facts.non_runtime.push(span);
        }
    }

    pub(super) fn record_statement_site(&mut self, node: AstKind<'_>) {
        let span = node.span();
        let removable = match node {
            AstKind::ExpressionStatement(_) => Some("expression-statement"),
            AstKind::ReturnStatement(statement) if statement.argument.is_none() => Some("return"),
            _ => None,
        };
        if let Some(original) = removable {
            self.operators.push(OperatorSite {
                kind: MutationOperator::Statement,
                span,
                expression: OperatorExpression::Statement,
                offset: span.start as usize,
                original,
                replacements: &[";"],
                first_id: 0,
            });
        }
    }

    pub(super) fn record_statement_exclusions(&mut self, node: AstKind<'_>) {
        match node {
            AstKind::MethodDefinition(method)
                if method.kind == MethodDefinitionKind::Constructor =>
            {
                self.operator_facts
                    .statement_excluded_functions
                    .insert(method.value.span.start);
            }
            AstKind::CallExpression(call) if matches!(call.callee, Expression::Super(_)) => {
                self.operator_facts.super_calls.push(call.span);
            }
            _ => {}
        }
    }

    pub(super) fn record_optional_site(&mut self, node: AstKind<'_>) {
        if let AstKind::ChainExpression(chain) = node {
            self.operator_facts.chains.push(chain.span);
        }
        let optional = match node {
            AstKind::StaticMemberExpression(member) if member.optional => {
                Some((member.object.span().end, "."))
            }
            AstKind::ComputedMemberExpression(member) if member.optional => {
                Some((member.object.span().end, ""))
            }
            AstKind::CallExpression(call) if call.optional => Some((call.callee.span().end, "")),
            _ => None,
        };
        if let Some((after, replacement)) = optional {
            self.operators.push(OperatorSite {
                kind: MutationOperator::Optional,
                // Wrapping a chain prefix would end its short-circuit boundary early.
                span: *self
                    .operator_facts
                    .chains
                    .last()
                    .expect("optional segment belongs to a chain"),
                expression: OperatorExpression::Optional { after },
                offset: 0,
                original: "?.",
                replacements: if replacement == "." { &["."] } else { &[""] },
                first_id: 0,
            });
        }
    }

    pub(super) fn record_operator_site(&mut self, node: AstKind<'_>) {
        let (span, left, right, original) = match node {
            AstKind::BinaryExpression(b) => {
                if has_string_operand(b) {
                    self.operator_facts.string_operands.push(b.span);
                }
                (b.span, b.left.span(), b.right.span(), b.operator.as_str())
            }
            AstKind::LogicalExpression(b) => {
                (b.span, b.left.span(), b.right.span(), b.operator.as_str())
            }
            _ => return,
        };
        let replacements: &'static [&'static str] = match original {
            "<" => &["<=", ">="],
            "<=" => &["<", ">"],
            ">" => &[">=", "<="],
            ">=" => &[">", "<"],
            "==" => &["!="],
            "!=" => &["=="],
            "===" => &["!=="],
            "!==" => &["==="],
            "&&" => &["||"],
            "||" => &["&&"],
            "??" => &["||"],
            "+" => &["-"],
            "-" => &["+"],
            "*" => &["/"],
            "/" => &["*"],
            _ => return,
        };
        self.operators.push(OperatorSite {
            kind: match original {
                "&&" | "||" => MutationOperator::Logical,
                "??" => MutationOperator::Optional,
                "+" | "-" | "*" | "/" => MutationOperator::Arithmetic,
                _ => MutationOperator::Comparison,
            },
            span,
            expression: OperatorExpression::Binary { left, right },
            offset: 0,
            original,
            replacements,
            first_id: 0,
        });
    }
    pub(super) fn retain_eligible_operators(
        &mut self,
        source_type: SourceType,
        enabled: &[MutationOperator],
    ) {
        let mut operators = std::mem::take(&mut self.operators);
        operators.retain(|site| {
            let eligible =
                !source_type.is_typescript_definition()
                    && !self.operator_facts.is_non_runtime(site.span)
                    && !(site.kind == MutationOperator::Arithmetic
                        && self.operator_facts.string_operands.contains(&site.span))
                    && (site.kind != MutationOperator::Statement
                        || (self.statement_owner(site.span.start).is_some_and(|owner| {
                            let scope = &self.scopes[owner];
                            !scope.implicit
                                && !self
                                    .operator_facts
                                    .statement_excluded_functions
                                    .contains(&scope.span.start)
                        }) && !self.operator_facts.super_calls.iter().any(|call| {
                            site.span.start <= call.start && call.end <= site.span.end
                        })));
            if enabled.contains(&site.kind) {
                let counts =
                    self.operator_sites
                        .entry(site.original)
                        .or_insert(OperatorSiteCounts {
                            kind: site.kind,
                            eligible: 0,
                            excluded: 0,
                        });
                if eligible {
                    counts.eligible += 1;
                } else {
                    counts.excluded += 1;
                }
            }
            // Disabled families stay until declarations are matched, so a
            // declaration for one is inactive rather than unmatched.
            eligible
        });
        self.operators = operators;
    }

    pub(super) fn number_operators(
        &mut self,
        source: &str,
        enabled: &[MutationOperator],
    ) -> Result<(), String> {
        self.operators.sort_by_key(|c| {
            (
                c.span.start,
                std::cmp::Reverse(c.span.end),
                c.kind != MutationOperator::Statement,
                match c.expression {
                    OperatorExpression::Optional { after } => after,
                    _ => 0,
                },
            )
        });
        let mut id = 0;
        for c in &mut self.operators {
            let mut offset = c.offset;
            let after = match c.expression {
                OperatorExpression::Binary { left, .. } => Some(left.end),
                OperatorExpression::Optional { after } => Some(after),
                _ => None,
            };
            if let Some(after) = after {
                offset = after as usize;
                loop {
                    let gap = &source[offset..];
                    let trimmed = gap.trim_start_matches(javascript_whitespace);
                    offset += gap.len() - trimmed.len();
                    if let Some(body) = trimmed.strip_prefix("/*") {
                        // Search after the opener: `/*/` does not close itself.
                        offset += body.find("*/").ok_or("unclosed comment")? + 4;
                    } else if trimmed.starts_with("//") {
                        offset += trimmed
                            .find(['\r', '\n', '\u{2028}', '\u{2029}'])
                            .ok_or("missing comment end")?;
                    } else {
                        break;
                    }
                }
            }
            if c.kind != MutationOperator::Statement && !source[offset..].starts_with(c.original) {
                return Err(format!("operator mismatch at {offset}"));
            }
            c.offset = offset;
            if enabled.contains(&c.kind) {
                c.first_id = id;
                id += c.replacements.len();
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn equivalent_declarations_json(&self) -> Value {
        json!(
            self.equivalences
                .iter()
                .map(|declaration| declaration.json(None))
                .collect::<Vec<_>>()
        )
    }

    pub fn count(&self) -> usize {
        self.operators.iter().map(|c| c.replacements.len()).sum()
    }

    pub(super) fn statement_separator(&self, site: u32, rendered_start: u32) -> &'static str {
        // Parentheses must not join preceding statements or split recursive operands.
        if site > rendered_start && self.expression_statements.contains(&site) {
            ";"
        } else {
            ""
        }
    }

    pub fn replace(&self, source: &str, id: usize) -> Result<String, String> {
        for c in &self.operators {
            if let Some(op) = id
                .checked_sub(c.first_id)
                .and_then(|i| c.replacements.get(i))
            {
                if let OperatorExpression::Statement = c.expression {
                    // An empty statement preserves bodies, labels and directive barriers.
                    return Ok(format!(
                        "{};{}",
                        &source[..c.span.start as usize],
                        &source[c.span.end as usize..]
                    ));
                }
                if let OperatorExpression::Optional { .. } = c.expression {
                    return Ok(format!(
                        "{}{:>2}{}",
                        &source[..c.offset],
                        op,
                        &source[c.offset + 2..]
                    ));
                }
                if let OperatorExpression::LogicalNot = c.expression {
                    // Parentheses preserve the operand's grouping without converting its value.
                    return Ok(format!(
                        "{}{}({}){}",
                        &source[..c.offset],
                        self.statement_separator(c.span.start, 0),
                        &source[c.offset + 1..c.span.end as usize],
                        &source[c.span.end as usize..]
                    ));
                }
                if let OperatorExpression::BooleanLiteral = c.expression {
                    return Ok(format!(
                        "{}{op}{}",
                        &source[..c.offset],
                        &source[c.offset + c.original.len()..]
                    ));
                }
                if matches!(
                    c.kind,
                    MutationOperator::Logical | MutationOperator::Optional
                ) && let OperatorExpression::Binary { left, right } = c.expression
                {
                    // Keep the AST's operand grouping when &&/|| precedence changes.
                    return Ok(format!(
                        "{}{}(({}){}{}{}({})){}",
                        &source[..c.span.start as usize],
                        self.statement_separator(c.span.start, 0),
                        &source[c.span.start as usize..left.end as usize],
                        &source[left.end as usize..c.offset],
                        op,
                        &source[c.offset + c.original.len()..right.start as usize],
                        &source[right.start as usize..c.span.end as usize],
                        &source[c.span.end as usize..]
                    ));
                }
                // Separate tokens, including TypeScript's postfix ! before equality operators.
                let prefix = &source[..c.offset];
                let suffix = &source[c.offset + c.original.len()..];
                let before = if prefix.ends_with(javascript_whitespace) {
                    ""
                } else {
                    " "
                };
                let after = if suffix.starts_with(javascript_whitespace) {
                    ""
                } else {
                    " "
                };
                return Ok(format!("{prefix}{before}{op}{after}{suffix}"));
            }
        }
        Err("unknown mutant".into())
    }

    pub fn replace_extreme(&self, source: &str, index: usize) -> Result<String, String> {
        let scope = self.scopes.get(index).ok_or("unknown function")?;
        if scope.extreme_skip.is_some() {
            return Err("function is excluded from extreme mutation".into());
        }
        Ok(format!(
            "{}{}{}",
            &source[..scope.body.start as usize],
            self.extreme_body(scope),
            &source[scope.body.end as usize..]
        ))
    }

    pub fn extreme_body(&self, scope: &Scope) -> &'static str {
        if scope.returns_value {
            // Target functions can shadow the identifier `undefined`.
            "{ return void 0; }"
        } else {
            "{}"
        }
    }
}
