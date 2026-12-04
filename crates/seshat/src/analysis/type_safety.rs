// Type-safety escapes and TypeScript suppression directives.
use super::{Analysis, initialized_function, javascript_whitespace};
use oxc_ast::{
    AstKind,
    ast::{
        Comment, Declaration, ExportDefaultDeclarationKind, Expression, Program, TSType, TSTypeName,
    },
};
use oxc_span::{GetSpan, Span};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeSafety {
    pub explicit_any: u32,
    pub type_assertions: u32,
    pub double_assertions: u32,
    pub non_null_assertions: u32,
    pub ts_ignore: u32,
    pub ts_expect_error: u32,
    pub ts_nocheck: u32,
}

/// A file's findings outside function rows, as reports show them.
pub fn file_type_safety(unowned: &TypeSafety, suppressions: &[Value]) -> Value {
    json!({"unowned":unowned,"suppressions":suppressions})
}

pub(super) enum Escape {
    Any,
    Assertion,
    DoubleAssertion,
    NonNull,
    Ignore,
    ExpectError,
    Nocheck,
}

impl TypeSafety {
    fn count(&mut self, escape: Escape) {
        let count = match escape {
            Escape::Any => &mut self.explicit_any,
            Escape::Assertion => &mut self.type_assertions,
            Escape::DoubleAssertion => &mut self.double_assertions,
            Escape::NonNull => &mut self.non_null_assertions,
            Escape::Ignore => &mut self.ts_ignore,
            Escape::ExpectError => &mut self.ts_expect_error,
            Escape::Nocheck => &mut self.ts_nocheck,
        };
        *count += 1;
    }
}

fn const_assertion(annotation: &TSType<'_>) -> bool {
    matches!(annotation, TSType::TSTypeReference(reference)
        if matches!(&reference.type_name, TSTypeName::IdentifierReference(name) if name.name == "const"))
}

fn asserted(expression: &Expression<'_>) -> bool {
    match expression.without_parentheses() {
        Expression::TSAsExpression(assertion) => !const_assertion(&assertion.type_annotation),
        Expression::TSTypeAssertion(assertion) => !const_assertion(&assertion.type_annotation),
        _ => false,
    }
}

pub(super) struct EscapeSite {
    pub(super) span: Span,
    pub(super) escape: Escape,
}

// Escapes are counted against their owning scope once all scopes exist.
#[derive(Default)]
pub(super) struct TypeSafetyFacts {
    pub(super) escapes: Vec<EscapeSite>,
    // A leading directive on a declaration applies to the function it initializes.
    suppression_targets: BTreeMap<u32, u32>,
}

impl TypeSafetyFacts {
    pub(super) fn record_suppression_target(&mut self, node: AstKind<'_>) {
        let suppression_target = match node {
            AstKind::ExportDeclaration(export) => match &export.declaration {
                Declaration::FunctionDeclaration(function) => Some(function.span.start),
                Declaration::VariableDeclaration(declaration) => declaration
                    .declarations
                    .first()
                    .and_then(|declarator| declarator.init.as_ref())
                    .and_then(initialized_function),
                _ => None,
            },
            AstKind::ExportDefaultDeclaration(export) => match &export.declaration {
                ExportDefaultDeclarationKind::FunctionDeclaration(function) => {
                    Some(function.span.start)
                }
                expression => expression.as_expression().and_then(initialized_function),
            },
            AstKind::VariableDeclaration(declaration) => declaration
                .declarations
                .first()
                .and_then(|declarator| declarator.init.as_ref())
                .and_then(initialized_function),
            AstKind::VariableDeclarator(declarator) => {
                declarator.init.as_ref().and_then(initialized_function)
            }
            AstKind::MethodDefinition(method) => Some(method.value.span.start),
            AstKind::ObjectProperty(property) => initialized_function(&property.value),
            AstKind::PropertyDefinition(property) => {
                property.value.as_ref().and_then(initialized_function)
            }
            AstKind::AccessorProperty(property) => {
                property.value.as_ref().and_then(initialized_function)
            }
            _ => None,
        };
        if let Some(target) = suppression_target {
            self.suppression_targets.insert(node.span().start, target);
        }
    }

    pub(super) fn record_escapes(&mut self, node: AstKind<'_>) {
        let assertion = match node {
            AstKind::TSAnyKeyword(_) => {
                self.escapes.push(EscapeSite {
                    span: node.span(),
                    escape: Escape::Any,
                });
                None
            }
            AstKind::TSNonNullExpression(_) => {
                let end = node.span().end;
                self.escapes.push(EscapeSite {
                    span: Span::new(end - 1, end),
                    escape: Escape::NonNull,
                });
                None
            }
            AstKind::TSAsExpression(assertion) if !const_assertion(&assertion.type_annotation) => {
                Some((&assertion.expression, assertion.type_annotation.span()))
            }
            AstKind::TSTypeAssertion(assertion) if !const_assertion(&assertion.type_annotation) => {
                Some((&assertion.expression, assertion.type_annotation.span()))
            }
            _ => None,
        };
        if let Some((expression, span)) = assertion {
            self.escapes.push(EscapeSite {
                span,
                escape: Escape::Assertion,
            });
            if asserted(expression) {
                self.escapes.push(EscapeSite {
                    span,
                    escape: Escape::DoubleAssertion,
                });
            }
        }
    }
}

impl Analysis {
    pub(super) fn record_typescript_directive(
        &mut self,
        source: &str,
        program: &Program<'_>,
        comment: &Comment,
    ) {
        let span = comment.content_span();
        let content = &source[span.start as usize..span.end as usize];
        // TypeScript line directives start the comment; block directives use its last line.
        let line = if comment.is_line() {
            content
                .strip_prefix('/')
                .unwrap_or(content)
                .trim_start_matches(javascript_whitespace)
        } else {
            // Keep delimiters before whitespace to match TypeScript's directive prefix.
            source[comment.span.start as usize..comment.span.end as usize]
                .split(['\r', '\n', '\u{2028}', '\u{2029}'])
                .next_back()
                .unwrap_or("")
                .trim_start_matches(javascript_whitespace)
                .trim_start_matches(['/', '*'])
                .trim_start_matches(javascript_whitespace)
        };
        let directive = [
            ("@ts-ignore", Escape::Ignore),
            ("@ts-expect-error", Escape::ExpectError),
            ("@ts-nocheck", Escape::Nocheck),
        ]
        .into_iter()
        .find(|(name, _)| {
            if *name == "@ts-nocheck" {
                comment.is_line()
                    && line
                        .get(..name.len())
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(name))
                    && line.get(name.len()..).is_some_and(|rest| {
                        rest.is_empty()
                            || rest.starts_with(':')
                            || rest.starts_with(javascript_whitespace)
                    })
            } else {
                line.starts_with(name)
            }
        });
        if let Some((kind, escape)) = directive {
            let first_code = program
                .directives
                .first()
                .map(GetSpan::span)
                .or_else(|| program.body.first().map(GetSpan::span));
            let file_level = kind == "@ts-nocheck"
                && first_code.is_none_or(|span| comment.span.end <= span.start);
            let owner = if file_level {
                None
            } else if comment.is_leading() {
                let target = self
                    .type_safety_facts
                    .suppression_targets
                    .get(&comment.attached_to)
                    .copied()
                    .unwrap_or(comment.attached_to);
                self.owner(target)
                    .or_else(|| self.owner(comment.span.start))
            } else {
                self.owner(comment.span.start)
            };
            self.suppressions
                .push(json!({"kind":kind,"start":comment.span.start,
                "end":comment.span.end,"owner":owner.map(|index| self.scopes[index].span.start),
                "fileLevel":file_level}));
            self.count_escape(owner, escape);
        }
    }

    pub(super) fn count_escape(&mut self, owner: Option<usize>, escape: Escape) {
        if let Some(index) = owner {
            self.scopes[index].type_safety.count(escape);
        } else {
            self.unowned_type_safety.count(escape);
        }
    }

    pub fn type_safety(&self) -> Value {
        file_type_safety(&self.unowned_type_safety, &self.suppressions)
    }
}
