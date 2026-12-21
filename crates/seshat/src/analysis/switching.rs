// The experimental switching transform: all mutants in one prepared source.
use super::{Analysis, MutationOperator, OperatorExpression, OperatorFacts, OperatorSite};
use oxc_ast::{
    AstKind,
    ast::{
        BindingIdentifier, Declaration, ExportDefaultDeclarationKind, Expression,
        ImportDeclarationSpecifier, VariableDeclarationKind,
    },
};
use oxc_span::{FileExtension, GetSpan, Span};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct SelectorBindings {
    local_depth: usize,
    strict: bool,
    await_prefixes: Vec<Span>,
    block_function: Option<&'static str>,
    shadowed: Option<&'static str>,
}

// A var in a block or loop still binds at module level unless a function,
// class static block or TypeScript module encloses it.
fn local_var_scope(node: AstKind<'_>) -> bool {
    matches!(
        node,
        AstKind::Function(_)
            | AstKind::ArrowFunctionExpression(_)
            | AstKind::StaticBlock(_)
            | AstKind::TSNamespaceDeclaration(_)
            | AstKind::TSModuleBlock(_)
    )
}

fn selector_global(id: &BindingIdentifier<'_>) -> Option<&'static str> {
    match id.name.as_str() {
        "globalThis" => Some("globalThis"),
        "Error" => Some("Error"),
        _ => None,
    }
}

fn shadowed_global(node: AstKind<'_>, top_level: bool) -> Option<&'static str> {
    match node {
        AstKind::VariableDeclaration(decl)
            if !decl.declare && (top_level || decl.kind.is_var()) =>
        {
            decl.declarations.iter().find_map(|binding| {
                if let Some(id) = binding.id.get_binding_identifier() {
                    return selector_global(id);
                }
                binding
                    .id
                    .get_binding_identifiers()
                    .into_iter()
                    .find_map(selector_global)
            })
        }
        _ if !top_level => None,
        AstKind::Class(c) if c.is_declaration() && !c.declare => selector_global(c.id.as_ref()?),
        AstKind::TSEnumDeclaration(decl) if !decl.declare => selector_global(&decl.id),
        AstKind::TSNamespaceDeclaration(decl) if !decl.declare => selector_global(&decl.id),
        AstKind::TSImportEqualsDeclaration(decl) if decl.import_kind.is_value() => {
            selector_global(&decl.id)
        }
        AstKind::ImportDeclaration(decl) if decl.import_kind.is_value() => {
            decl.specifiers.as_ref()?.iter().find_map(|specifier| {
                if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier
                    && named.import_kind.is_type()
                {
                    return None;
                }
                selector_global(specifier.local())
            })
        }
        _ => None,
    }
}

// Node chooses the module format after stripping types. An abstract class
// keeps its export, while a type import or ambient declaration disappears.
fn requires_strict_mode(node: AstKind<'_>) -> bool {
    match node {
        AstKind::Program(program) => {
            program.has_use_strict_directive()
                || program.source_type.extension() == Some(FileExtension::Mts)
        }
        AstKind::VariableDeclaration(decl) => decl.kind == VariableDeclarationKind::AwaitUsing,
        AstKind::ForOfStatement(statement) => statement.r#await,
        AstKind::ImportDeclaration(import) => import.import_kind.is_value(),
        AstKind::ExportDeclaration(export) => match &export.declaration {
            Declaration::ClassDeclaration(class) => !class.declare,
            // An entire namespace can disappear when it contains only types.
            _ => !export.is_typescript_syntax(),
        },
        AstKind::ExportDefaultDeclaration(export) => match &export.declaration {
            ExportDefaultDeclarationKind::ClassDeclaration(class) => !class.declare,
            _ => !export.is_typescript_syntax(),
        },
        AstKind::ExportAllDeclaration(export) => export.export_kind.is_value(),
        AstKind::ExportNamedDeclaration(export) => export.export_kind.is_value(),
        AstKind::ExportFromDeclaration(export) => export.export_kind.is_value(),
        _ => false,
    }
}

// After type stripping, a script can read await(x), await[x] or await +x
// as operations on an identifier. A line break can also end a statement.
// Only rely on an operand that forces a separate expression on the same line.
fn unambiguous_await(prefix: Span, source: &str) -> bool {
    if prefix
        .source_text(source)
        .contains(['\n', '\r', '\u{2028}', '\u{2029}'])
    {
        return false;
    }
    source[prefix.end as usize..].starts_with(|c: char| {
        c.is_alphanumeric() || matches!(c, '_' | '$' | '\'' | '"' | '{' | '~')
    })
}

impl SelectorBindings {
    pub(super) fn enter(&mut self, node: AstKind<'_>, top_level: bool, facts: &OperatorFacts) {
        // Even import.meta and await can occur in erased class heritage.
        if !self.strict
            && (matches!(node, AstKind::ImportMeta(_))
                || self.local_depth == 0 && requires_strict_mode(node))
            && !facts.is_non_runtime(node.span())
        {
            self.strict = true;
        }
        if self.local_depth == 0 && self.shadowed.is_none() {
            if let AstKind::AwaitExpression(expr) = node
                && !self.strict
                && !facts.is_non_runtime(expr.span)
            {
                self.await_prefixes
                    .push(Span::new(expr.span.start, expr.argument.span().start));
            }
            if let AstKind::Function(f) = node
                && f.is_declaration()
                && f.body.is_some()
            {
                let name = f.id.as_ref().and_then(selector_global);
                if top_level {
                    self.shadowed = name;
                } else if !f.r#async && !f.generator {
                    // Annex B can hoist ordinary block functions in non-strict CommonJS.
                    // A later export can still establish that the file is an ES module.
                    self.block_function = self.block_function.or(name);
                }
            } else {
                self.shadowed = shadowed_global(node, top_level);
            }
        }
        if local_var_scope(node) {
            self.local_depth += 1;
        }
    }

    pub(super) fn leave(&mut self, node: AstKind<'_>) {
        if local_var_scope(node) {
            self.local_depth -= 1;
        }
    }

    fn conflict(&self, source: &str, operators: &[OperatorSite]) -> Option<&'static str> {
        if self.shadowed.is_some() || self.strict {
            return self.shadowed;
        }
        let name = self.block_function?;
        // Switching can turn `await true` into `await (...)`, a valid call in
        // CommonJS. Only trust an operand whose first token stays untouched.
        for &prefix in &self.await_prefixes {
            if unambiguous_await(prefix, source)
                && operators
                    .binary_search_by_key(&prefix.end, |site| site.span.start)
                    .is_err()
            {
                return None;
            }
        }
        Some(name)
    }
}

// Nested inline arms duplicate text; fail explicitly before growth is unbounded.
fn check_switching_size(rendered: &str) -> Result<(), String> {
    if rendered.len() > 8 * 1024 * 1024 {
        return Err("experimental switching source exceeds 8 MiB; use source replacement".into());
    }
    Ok(())
}

impl Analysis {
    pub(super) fn record_switching_references(&mut self, node: AstKind<'_>) {
        let chain_reference = match node {
            AstKind::CallExpression(call) => Some(&call.callee),
            AstKind::TaggedTemplateExpression(template) => Some(&template.tag),
            AstKind::UnaryExpression(unary) if unary.operator.as_str() == "delete" => {
                Some(&unary.argument)
            }
            _ => None,
        };
        if let Some(expression) = chain_reference
            && let Expression::ChainExpression(chain) = expression.get_inner_expression()
        {
            self.switching_chain_references.insert(chain.span.start);
        }
        let reference_context = match node {
            AstKind::CallExpression(call) => Some(&call.callee),
            AstKind::TaggedTemplateExpression(template) => Some(&template.tag),
            AstKind::UnaryExpression(unary)
                if matches!(unary.operator.as_str(), "delete" | "typeof") =>
            {
                Some(&unary.argument)
            }
            _ => None,
        };
        if let Some(expression) = reference_context
            && let Expression::UnaryExpression(unary) = expression.get_inner_expression()
            && unary.operator.as_str() == "!"
        {
            let argument = unary.argument.get_inner_expression();
            if argument.is_identifier_reference()
                || argument.is_member_expression()
                || matches!(argument, Expression::ChainExpression(_))
            {
                self.switching_reference_sites.insert(unary.span.start);
            }
        }
    }

    pub fn switched(&self, source: &str) -> Result<String, String> {
        self.switched_with_offset(source, 0)
    }

    pub fn switched_with_offset(&self, source: &str, id_offset: usize) -> Result<String, String> {
        let start = self
            .switching_start
            .ok_or("experimental switching requires a non-declaration TypeScript source")?;
        if source.contains("__seshat_") {
            return Err("proof helper name collision".into());
        }
        if let Some(name) = self.selector_bindings.conflict(source, &self.operators) {
            return Err(format!(
                "a module binding may shadow {name} during experimental switching; use source replacement"
            ));
        }
        // Conditional arms produce values, so they cannot expose an operand's reference.
        if self.operators.iter().any(|site| {
            site.kind == MutationOperator::Boolean
                && self.switching_reference_sites.contains(&site.span.start)
        }) {
            return Err("experimental switching cannot remove ! in call/tag targets or delete/typeof operands that expose references; use source replacement".into());
        }
        if self.operators.iter().any(|site| {
            matches!(site.expression, OperatorExpression::Optional { .. })
                && self.switching_chain_references.contains(&site.span.start)
        }) {
            return Err("experimental switching cannot wrap optional chains in call/tag targets or delete operands; use source replacement".into());
        }
        fn render(
            a: &Analysis,
            source: &str,
            start: u32,
            end: u32,
            id_offset: usize,
            first_site: usize,
        ) -> Result<String, String> {
            let mut out = String::new();
            let mut cursor = start;
            for (index, c) in a.operators.iter().enumerate().skip(first_site) {
                if c.span.start < cursor || c.span.end > end {
                    continue;
                }
                out.push_str(&source[cursor as usize..c.span.start as usize]);
                if matches!(
                    c.kind,
                    MutationOperator::Logical | MutationOperator::Optional
                ) || matches!(
                    c.expression,
                    OperatorExpression::BooleanLiteral | OperatorExpression::LogicalNot
                ) {
                    out.push_str(a.statement_separator(c.span.start, start));
                }
                match c.expression {
                    OperatorExpression::Statement => {
                        let statement =
                            render(a, source, c.span.start, c.span.end, id_offset, index + 1)?;
                        // A block prevents a generated if from capturing an existing else.
                        out.push_str(&format!(
                            "{{ if (__seshat_active !== {}) {{\n{statement}\n;}} }}",
                            c.first_id + id_offset
                        ));
                    }
                    OperatorExpression::BooleanLiteral => {
                        out.push_str(&format!(
                            "(__seshat_active === {} ? {} : {})",
                            c.first_id + id_offset,
                            c.replacements[0],
                            c.original
                        ));
                    }
                    OperatorExpression::Optional { .. } => {
                        let next = a
                            .operators
                            .iter()
                            .enumerate()
                            .skip(index + 1)
                            .find(|(_, site)| {
                                site.span != c.span
                                    || !matches!(
                                        site.expression,
                                        OperatorExpression::Optional { .. }
                                    )
                            })
                            .map_or(a.operators.len(), |(index, _)| index);
                        let mut chain =
                            render(a, source, c.span.start, c.span.end, id_offset, next)?;
                        for site in a.operators[index..next].iter().rev() {
                            // Keep offsets valid for nested operators while rendering each arm.
                            let mut changed = source.to_owned();
                            changed.replace_range(
                                site.offset..site.offset + 2,
                                if site.replacements[0] == "." {
                                    " ."
                                } else {
                                    "  "
                                },
                            );
                            let alternative =
                                render(a, &changed, c.span.start, c.span.end, id_offset, next)?;
                            chain = format!(
                                "(__seshat_active === {} ? ({alternative}) : ({chain}))",
                                site.first_id + id_offset
                            );
                            check_switching_size(&chain)?;
                        }
                        out.push_str(&chain);
                    }
                    OperatorExpression::LogicalNot => {
                        let argument = render(
                            a,
                            source,
                            c.span.start + 1,
                            c.span.end,
                            id_offset,
                            index + 1,
                        )?;
                        out.push_str(&format!(
                            "(__seshat_active === {} ? ({argument}) : !({argument}))",
                            c.first_id + id_offset
                        ));
                    }
                    OperatorExpression::Binary { left, right } => {
                        let left = render(a, source, left.start, left.end, id_offset, index + 1)?;
                        let right =
                            render(a, source, right.start, right.end, id_offset, index + 1)?;
                        if matches!(
                            c.kind,
                            MutationOperator::Logical | MutationOperator::Optional
                        ) {
                            // Inline arms preserve short-circuiting, await/yield and direct eval scope.
                            out.push_str(&format!("(__seshat_active === {} ? (({left}) {} ({right})) : (({left}) {} ({right})))",
                        c.first_id + id_offset, c.replacements[0], c.original));
                        } else {
                            out.push_str(&format!(
                                "__seshat_compare({}, ({left}), ({right}), {:?})",
                                c.first_id + id_offset,
                                c.original
                            ));
                        }
                    }
                }
                check_switching_size(&out)?;
                cursor = c.span.end;
            }
            out.push_str(&source[cursor as usize..end as usize]);
            check_switching_size(&out)?;
            Ok(out)
        }
        // Each file's table starts at its first run-wide ID, so lookups subtract the offset.
        // Padding with earlier files' IDs grew total output quadratically with file count.
        let alternatives: Vec<Value> = self
            .operators
            .iter()
            .flat_map(|c| {
                c.replacements.iter().enumerate().map(move |(i, op)| {
                    json!([c.first_id + id_offset + i, c.first_id + id_offset, op])
                })
            })
            .collect();
        // Offset 0 keeps the single-file output unchanged.
        let active_index = if id_offset == 0 {
            "__seshat_active".to_owned()
        } else {
            format!("__seshat_active - {id_offset}")
        };
        // This helper proof intentionally measures transpile-only execution. Strict type checking
        // and syntax that observes transformed function text are separate compatibility checks.
        // Unary plus, not Number(): the assessed module can declare its own Number.
        let prefix = format!(
            "\nif (!(globalThis as any).process?.env) throw new Error('experimental switching requires globalThis.process.env');\nconst __seshat_active = +((globalThis as any).process.env.SESHAT_MUTANT_ID ?? -1);\nconst __seshat_alternatives = {};\n",
            json!(alternatives)
        );
        let helper = format!(
            "function __seshat_compare(site: number, a: any, b: any, op: string) {{\n  const alternative = __seshat_alternatives[{active_index}];\n  if (alternative && alternative[1] === site) op = alternative[2] as string;\n  switch(op) {{ case '<': return a < b; case '<=': return a <= b; case '>': return a > b; case '>=': return a >= b; case '==': return a == b; case '!=': return a != b; case '===': return a === b; case '!==': return a !== b; case '+': return a + b; case '-': return a - b; case '*': return a * b; case '/': return a / b; default: throw Error('unknown operator'); }}\n}}\n"
        );
        Ok(source[..start as usize].to_owned()
            + &prefix
            + &helper
            + &render(self, source, start, source.len() as u32, id_offset, 0)?)
    }
}
