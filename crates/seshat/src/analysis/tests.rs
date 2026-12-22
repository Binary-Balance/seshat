use super::coverage_hints::coverage_hint;
use super::*;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;

#[test]
fn load_evidence_requires_direct_uncaught_error_construction() {
    let source = "const emoji='🎸';\r\nif (true) throw new Error('module');\r\nfunction f(){throw new Error('function');}\ntry {throw new Error('caught');} catch {}\nthrow 'primitive';\nthrow new TypeError('unsupported');";
    let analysis = Analysis::inspect("fixture.ts", source).unwrap();
    let sites = analysis.load_failure_sites(source);
    assert_eq!(sites.len(), 3);
    assert_eq!(sites[0], [2, 17, 2, 36]);
    assert_eq!(sites[1], [3, 20, 3, 41]);
    assert_eq!(sites[2][0], 6);
    for separator in ["\r", "\u{2028}", "\u{2029}"] {
        let alternate = source.replace("\r\n", separator);
        assert!(
            Analysis::inspect("fixture.ts", &alternate)
                .unwrap()
                .load_failure_sites(&alternate)
                .is_empty()
        );
    }
}

#[test]
fn load_evidence_respects_catch_blocks_and_function_boundaries() {
    for (source, recognised) in [
        ("try { throw new Error('caught'); } catch {}", false),
        ("try {} catch { throw new Error('catch'); }", true),
        (
            "try {} catch {} finally { throw new Error('finally'); }",
            true,
        ),
        ("try { throw new Error('no catch'); } finally {}", true),
        (
            "try { try {} catch { throw new Error('outer catch'); } } catch {}",
            false,
        ),
        (
            "try { try {} finally { throw new Error('outer catch'); } } catch {}",
            false,
        ),
        (
            "try { function later() { throw new Error('function'); } } catch {}",
            true,
        ),
        (
            "try { const later = () => { throw new Error('arrow'); }; } catch {}",
            true,
        ),
        (
            "try { const obj = { later() { throw new Error('method'); } }; } catch {}",
            true,
        ),
        (
            "try { class C { later() { throw new Error('method'); } } } catch {}",
            true,
        ),
        (
            "try { class C { static { throw new Error('caught static'); } } } catch {}",
            false,
        ),
        (
            "try { function later() { try { throw new Error('inner catch'); } catch {} } } catch {}",
            false,
        ),
    ] {
        let analysis = Analysis::inspect("fixture.ts", source).unwrap();
        let sites = analysis.load_failure_sites(source);
        assert_eq!(sites.len(), usize::from(recognised), "{source}: {sites:?}");
        if recognised {
            assert_eq!(sites[0][0], 1);
            assert_eq!(sites[0][1], source.find("new Error").unwrap() + 1);
        }
    }
}

#[test]
fn cognitive_complexity_follows_flow_and_nesting_rules() {
    for (body, expected) in [
        ("return value;", 0),
        ("if(a) return 1; if(b) return 2;", 2),
        ("if(a) { if(b) { if(c) return 1; } }", 6),
        ("if(a) {} else if(b) {} else if(c) {} else {}", 4),
        (
            "if(a) { if(b) {} else if(c) { if(d) {} } else { if(e) {} } }",
            11,
        ),
        ("if(a) {} else { if(b) {} }", 4),
        ("for(;;) { while(a) { do {} while(b); } }", 6),
        ("for(const item in value) {} for(const item of value) {}", 2),
        (
            "try { if(a) {} } catch(error) { if(b) {} } finally { if(c) {} }",
            5,
        ),
        ("try { return value; } finally {}", 0),
        (
            "switch(value) { case 1: break; case 2: break; default: return 0; }",
            1,
        ),
        (
            "if(a) { switch(value) { case 1: if(b) {} break; default: break; } }",
            6,
        ),
        ("return a ? b : c;", 1),
        ("return a ? (b ? c : d) : (e ? f : g);", 5),
        ("return a && b && c && d;", 1),
        ("return a || b || c || d;", 1),
        ("return a && b || c || d && e;", 3),
        ("return a && (b || c) && d;", 3),
        ("return a && !(b && c);", 2),
        ("return call(a && b, c && d);", 2),
        ("if(a && b || c) {}", 3),
        ("value &&= a; value ||= b; value ??= c;", 2),
        ("return a?.b?.(c) ?? d;", 0),
        ("return a ?? (b && c);", 1),
        ("return a && (b ?? (c && d));", 2),
        ("outer: for(;;) { if(a) continue outer; break outer; }", 5),
        ("for(;;) { if(a) break; continue; } throw error;", 3),
        ("return <div>{a && b}{a ? b : c}</div>;", 2),
    ] {
        let source = format!("function f() {{{body}}}");
        let analysis = Analysis::inspect("fixture.tsx", &source).unwrap();
        assert_eq!(analysis.scopes[0].cognitive_complexity, expected, "{body}");
    }
}

#[test]
fn cognitive_complexity_owns_nested_functions_separately() {
    let source = "function outer(a = value ?? 1) { if(a) { const inner = () => { if(a) return 1; }; function nested() { while(a) {} } } } class C { field = value ? 1 : 2; static { if(value) {} } method() { if(value) {} } }";
    let analysis = Analysis::inspect("fixture.ts", source).unwrap();
    assert_eq!(
        analysis
            .scopes
            .iter()
            .map(|scope| scope.cognitive_complexity)
            .collect::<Vec<_>>(),
        [1, 1, 1, 1, 1, 1]
    );
    assert_eq!(
        analysis.scopes[0].complexity, 4,
        "cyclomatic defaults/nullish still count"
    );
    let unmeasured = crate::coverage::attribute(
        &analysis,
        "fixture.ts",
        source,
        std::iter::empty::<&Value>(),
    )
    .json();
    assert_eq!(unmeasured["functions"][0]["status"], "unknown");
    assert_eq!(unmeasured["functions"][0]["cognitiveComplexity"], 1);
}

#[test]
fn cognitive_class_keys_stay_in_the_enclosing_scope() {
    for (source, expected) in [
        (
            "function outer() { class C { [a ? b : c] = value; } }",
            vec![1, 0],
        ),
        (
            "function outer() { class C { static [a ? b : c] = value; } }",
            vec![1, 0],
        ),
        (
            "function outer() { if(a) { class C { [a ? b : c] = a ? b : c; } } }",
            vec![3, 1],
        ),
        (
            "function outer() { class C { @decorate(a ? b : c) field = a ? b : c; } }",
            vec![1, 1],
        ),
        (
            "function outer() { class C { [(function key() { if(a) return b; return c; })()] = a ? b : c; } }",
            vec![0, 1, 1],
        ),
        (
            "function outer() { class C { [a ? b : c]() { if(a) work(); } } }",
            vec![1, 1],
        ),
        (
            "function outer() { class C { field = class D { [a ? b : c] = a ? b : c; }; } }",
            vec![0, 1, 1],
        ),
        (
            "function outer() { class C { static { if(a) work(); } } }",
            vec![0, 1],
        ),
        (
            "function outer() { class C { [outer()] = value; } }",
            vec![1, 0],
        ),
    ] {
        let analysis = Analysis::inspect("fixture.ts", source).unwrap();
        assert_eq!(
            analysis
                .scopes
                .iter()
                .map(|scope| scope.cognitive_complexity)
                .collect::<Vec<_>>(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn cognitive_accessors_use_implicit_initializer_scopes() {
    for (source, expected) in [
        (
            "function outer(flag: boolean) { if(flag) { class C { accessor field = flag ? 1 : 2; } } }",
            vec![(1, false), (1, true)],
        ),
        (
            "class C { accessor field = flag ? 1 : 2; }",
            vec![(1, true)],
        ),
        (
            "function outer() { if(a) { class C { static accessor #field = a ? b : c; } } }",
            vec![(1, false), (1, true)],
        ),
        (
            "function outer() { if(a) { class C { @decorate(a ? b : c) accessor [a ? b : c] = a ? b : c; } } }",
            vec![(5, false), (1, true)],
        ),
        (
            "function outer() { if(a) { class C { @decorate(a ? b : c) accessor [a ? b : c]: number; } } if(a) work(); }",
            vec![(6, false)],
        ),
        (
            "function outer() { if(a) { class C { accessor field = (value: any) => { if(a) work(); }; } } if(a) work(); }",
            vec![(2, false), (0, true), (1, false)],
        ),
        (
            "function outer() { class C { accessor field = (() => { if(a) { class D { method(@decorate(a ? b : c) value = a ? b : c) { if(a) work(); } } } return a ? b : c; })() || fallback; } }",
            vec![(0, false), (1, true), (4, false), (2, false)],
        ),
        (
            "function outer() { class C { accessor [outer()] = outer(); } }",
            vec![(1, false), (0, true)],
        ),
        (
            "class C {\n// @ts-ignore\naccessor field = (value: any) => value; }",
            vec![(0, true), (0, false)],
        ),
        (
            "function outer() { if(a) { class C { accessor first = a ? b : c; field = a ? b : c; accessor second = a ? b : c; method() { if(a) work(); } } } }",
            vec![(1, false), (1, true), (1, true), (1, true), (1, false)],
        ),
    ] {
        let analysis = Analysis::inspect("fixture.ts", source).unwrap();
        assert_eq!(
            analysis
                .scopes
                .iter()
                .map(|scope| (scope.cognitive_complexity, scope.implicit))
                .collect::<Vec<_>>(),
            expected,
            "{source}"
        );
        let ordinary = Analysis::inspect("fixture.ts", &source.replace("accessor ", "")).unwrap();
        assert_eq!(
            analysis
                .scopes
                .iter()
                .map(|scope| json!([scope.complexity, scope.type_safety]))
                .collect::<Vec<_>>(),
            ordinary
                .scopes
                .iter()
                .map(|scope| json!([scope.complexity, scope.type_safety]))
                .collect::<Vec<_>>(),
            "{source}"
        );
        let unmeasured = crate::coverage::attribute(
            &analysis,
            "fixture.ts",
            source,
            std::iter::empty::<&Value>(),
        )
        .json();
        for (scope, row) in analysis
            .scopes
            .iter()
            .zip(unmeasured["functions"].as_array().unwrap())
        {
            if scope.implicit {
                assert_eq!(row["status"], "complexity-only", "{source}");
                assert_eq!(row["crap"], Value::Null, "{source}");
            }
        }
    }
}

#[test]
fn cognitive_parameter_decorators_stay_in_the_enclosing_scope() {
    for (source, expected) in [
        (
            "function outer(flag: boolean) { if(flag) { class C { method(@decorate(flag ? 'yes' : 'no') value: number) { return value; } } } }",
            vec![3, 0],
        ),
        (
            "function outer(flag: boolean) { if(flag) { class C { constructor(@decorate(flag ? 'yes' : 'no') value: number) { void value; } } } }",
            vec![3, 0],
        ),
        (
            "function outer() { if(a) { class C { method(@decorate(a ? b : c) ...values: number[]) {} } } }",
            vec![3, 0],
        ),
        (
            "function outer() { while(a) { if(b) { class C { method(@decorate(a ? b : c) value) {} } } } }",
            vec![6, 0],
        ),
        (
            "function outer() { if(a) { class C { method(@decorate(a ? b : c) value = a ? b : c) { if(a) work(); } } } if(a) work(); }",
            vec![4, 2],
        ),
        (
            "function outer() { if(a) { class C { constructor(@decorate(a ? b : c) public value = a ? b : c) { if(a) work(); } } } if(a) work(); }",
            vec![4, 2],
        ),
        (
            "function outer() { class C { field = (() => { if(a) { class D { method(@decorate(a ? b : c) value = a ? b : c) { if(a) work(); } } } return a ? b : c; })() || fallback; } }",
            vec![0, 1, 4, 2],
        ),
        (
            "function outer() { if(a) { class C { method(@decorate(() => { if(a) work(); }) value = a ? b : c) { if(a) work(); } } } }",
            vec![1, 2, 1],
        ),
        (
            "function outer() { class C { method(@decorate(outer()) value) {} constructor(@decorate(outer()) value) {} } }",
            vec![1, 0, 0],
        ),
        (
            "class C { method(@decorate(a ? b : c) value = a ? b : c) { if(a) work(); } }",
            vec![2],
        ),
    ] {
        let analysis = Analysis::inspect("fixture.ts", source).unwrap();
        assert_eq!(
            analysis
                .scopes
                .iter()
                .map(|scope| scope.cognitive_complexity)
                .collect::<Vec<_>>(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn cognitive_recursion_respects_lexical_boundaries() {
    for (source, expected) in [
        (
            "class C { static { const Number = () => String(); Number(); } static { const String = () => Number(); String(); } }",
            vec![0, 0, 0, 0],
        ),
        (
            "class C { static { function Number() { return String(); } Number(); } static { function String() { return Number(); } String(); } }",
            vec![0, 0, 0, 0],
        ),
        (
            "class C { static { const first = () => second(); const second = () => first(); } }",
            vec![0, 1, 1],
        ),
        (
            "function outer() { outer(); class C { static { const inner = () => inner(); } } }",
            vec![1, 0, 1],
        ),
        (
            "function first() { second(); } function second() { first(); } class C { static { const inner = () => first(); } }",
            vec![1, 1, 0, 0],
        ),
        (
            "function Boolean() { switch(Symbol()) { default: const Symbol = () => Boolean(); } return 'ok'; }",
            vec![1, 0],
        ),
        (
            "function outer(value) { switch(value) { case 0: const first = () => second(); break; default: const second = () => first(); } }",
            vec![1, 1, 1],
        ),
        (
            "function Boolean() { for(let index = Number(); index < 1; index++) { const Number = () => Boolean(); } return true; }",
            vec![1, 0],
        ),
        (
            "function Boolean() { for(const item in {[Symbol()]: 0}) { const Symbol = () => Boolean(); } return true; }",
            vec![1, 0],
        ),
        (
            "function Boolean() { for(const item of [Symbol()]) { const Symbol = () => Boolean(); } return true; }",
            vec![1, 0],
        ),
        (
            "function outer() { for(;;) { const first = () => second(); const second = () => first(); } }",
            vec![1, 1, 1],
        ),
        (
            "function Boolean() { try { Number(); } catch(error) { const Number = () => Boolean(); } return true; }",
            vec![1, 0],
        ),
        (
            "function outer() { try {} catch(error) { const first = () => second(); const second = () => first(); } }",
            vec![1, 1, 1],
        ),
    ] {
        let analysis = Analysis::inspect("fixture.ts", source).unwrap();
        assert_eq!(
            analysis
                .scopes
                .iter()
                .map(|scope| scope.cognitive_complexity)
                .collect::<Vec<_>>(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn cognitive_recursion_requires_unambiguous_visible_bindings() {
    for (source, expected) in [
        ("function f() { f(); f(); }", vec![1]),
        ("function f() { g(); } function g() { f(); }", vec![1, 1]),
        ("const f = () => f();", vec![1]),
        ("const f = function named() { named(); };", vec![1]),
        (
            "function outer() { function f() { g(); } function g() { f(); } }",
            vec![0, 1, 1],
        ),
        ("function f(f) { f(); }", vec![0]),
        ("function f() { const f = external; f(); }", vec![0]),
        ("function f() { f(); } f = external;", vec![0]),
        ("function f() { f(); } ({f} = external);", vec![0]),
        ("function f() { f(); } for(f of external) {}", vec![0]),
        ("function f(n) { n--; f(n); }", vec![1]),
        ("function f() { this.f(); }", vec![0]),
        ("function f() { const alias = f; alias(); }", vec![0]),
        ("let f = () => f();", vec![0]),
        (
            "const f = function g() { f(); }; function h() { g(); }",
            vec![1, 0],
        ),
        (
            "{ function f() { g(); } } function g() { f(); }",
            vec![0, 0],
        ),
        (
            "function f() { f(); } function g() { eval('f = external'); }",
            vec![0, 0],
        ),
        ("function f() { f(); } eval!('0');", vec![0]),
        ("function f() { f(); } (eval as any)('0');", vec![0]),
        ("function f() { f(); } (eval satisfies any)('0');", vec![0]),
        ("function f() { f(); } (<any>eval)('0');", vec![0]),
        // Optional and comma calls are indirect: they cannot rebind local names.
        ("function f() { f(); } (eval as any)?.('0');", vec![1]),
        ("function f() { f(); } (0, eval!)('0');", vec![1]),
        (
            "function f(n:number):number{return n ? f(n-1) : 1;} eval?.('0');",
            vec![2],
        ),
        (
            "function f() { f(); } function g() { eval?.('f = external'); }",
            vec![1, 0],
        ),
        (
            "function f() { f(); } function g() { (0, eval)('f = external'); }",
            vec![1, 0],
        ),
    ] {
        let analysis = Analysis::inspect("fixture.ts", source).unwrap();
        assert_eq!(
            analysis
                .scopes
                .iter()
                .map(|scope| scope.cognitive_complexity)
                .collect::<Vec<_>>(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn statement_candidates_use_function_statements_and_bare_returns() {
    let source = "boot(); function f(flag: boolean) { 'use strict'; work(); if (flag) return; else other(); for (;;) { tick(); break; } label: last(); function nested() { inner(); } return value; }";
    let analysis =
        Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Statement])
            .unwrap();
    let facts = analysis.json();
    let rows = facts["mutants"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter()
            .map(|row| row["original"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "expression-statement",
            "return",
            "expression-statement",
            "expression-statement",
            "expression-statement",
            "expression-statement"
        ]
    );
    for (id, row) in rows.iter().enumerate() {
        assert_eq!(row["id"], id);
        assert_eq!(row["kind"], "statement");
        assert_eq!(row["replacement"], ";");
        let mutant = analysis.replace(source, id).unwrap();
        assert_ne!(mutant, source);
        Analysis::inspect("mutant.ts", &mutant).unwrap();
    }
    assert_eq!(
        analysis.json(),
        Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Statement])
            .unwrap()
            .json()
    );
    assert!(default_mutation_operators().contains(&MutationOperator::Statement));
}

#[test]
fn statement_candidates_exclude_structural_code() {
    for source in [
        "boot(); class C { static { boot(); } }",
        "function f() { 'use strict'; const value = 1; function nested() {} return value; }",
        "function f() { return void work(); }",
        "class C { constructor() { work(); return; } }",
        "class C extends B { constructor() { (() => { consume(super()); })(); } }",
        "declare namespace Ambient { function f(): void; }",
    ] {
        assert_eq!(
            Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Statement])
                .unwrap()
                .count(),
            0,
            "{source}"
        );
    }
    for source in [
        "async function outer() { function inner() { work(); } }",
        "function* outer() { const inner = () => { work(); }; }",
        "class C { constructor() { const inner = () => { work(); }; } }",
        "class C extends B { method() { super.work(); } }",
    ] {
        assert_eq!(
            Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Statement])
                .unwrap()
                .count(),
            1,
            "{source}"
        );
    }
}

#[test]
fn statement_candidates_include_async_and_generator_bodies() {
    for (source, expected) in [
        ("async function f() { work(); await other(); return; }", 3),
        (
            "const f = async () => { work(); await other(); return; };",
            3,
        ),
        (
            "function* f() { work(); yield 1; yield* other(); return; }",
            4,
        ),
        (
            "async function* f() { await work(); yield 1; yield* other(); return; }",
            4,
        ),
        (
            "const obj = { async f() { await work(); }, *g() { yield 1; } };",
            2,
        ),
        (
            "class C { async f() { await work(); } async *g() { yield 1; } }",
            2,
        ),
    ] {
        let analysis =
            Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Statement])
                .unwrap();
        assert_eq!(analysis.count(), expected, "{source}");
        for id in 0..expected {
            Analysis::inspect("mutant.ts", &analysis.replace(source, id).unwrap()).unwrap();
        }
        Analysis::inspect("switched.ts", &analysis.switched(source).unwrap()).unwrap();
    }
}

#[test]
fn operator_site_counts_include_exclusions_but_not_disabled_families() {
    let source = "boot(); class C { constructor() { work(); return; } } async function f() { work(); await other(); return; } function positive(n: number) { return n > 0; }";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    let expressions = &analysis.operator_sites["expression-statement"];
    assert_eq!((expressions.eligible, expressions.excluded), (2, 2));
    let returns = &analysis.operator_sites["return"];
    assert_eq!((returns.eligible, returns.excluded), (1, 1));
    let comparisons = &analysis.operator_sites[">"];
    assert_eq!((comparisons.eligible, comparisons.excluded), (1, 0));
    assert_eq!(analysis.count(), 5);
    let declared = Analysis::inspect_with_operators(
        "source.d.ts",
        "declare const fixed = true;",
        &[MutationOperator::Boolean],
    )
    .unwrap();
    assert!(declared.operators.is_empty());
    let literal = &declared.operator_sites["true"];
    assert_eq!((literal.eligible, literal.excluded), (0, 1));
    let disabled = Analysis::inspect_with_operators("source.ts", source, &[]).unwrap();
    assert!(disabled.operator_sites.is_empty());
}

#[test]
fn statement_removal_preserves_syntax_and_statement_boundaries() {
    for (source, expected) in [
        (
            "function f(){if(a)work();else other();}",
            "function f(){if(a);else other();}",
        ),
        ("function f(){label: work();}", "function f(){label: ;}"),
        (
            "function f(){do work();while(a);}",
            "function f(){do ;while(a);}",
        ),
        ("function f(){return\nwork();}", "function f(){;\nwork();}"),
        (
            "function f(){work()\n'use strict';}",
            "function f(){;\n'use strict';}",
        ),
        (
            "function f(){/* 🎸 */ work(/* retained outside */); next();}",
            "function f(){/* 🎸 */ ; next();}",
        ),
    ] {
        let analysis =
            Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Statement])
                .unwrap();
        assert_eq!(analysis.replace(source, 0).unwrap(), expected, "{source}");
        Analysis::inspect("mutant.ts", expected).unwrap();
        Analysis::inspect("switched.ts", &analysis.switched(source).unwrap()).unwrap();
    }
    for source in [
        "function f(){true}",
        "function f(){if(a)true;else false;}",
        "function f(){(()=>{!value;})();}",
        "function f(){try{throw error;}finally{return;}}",
        "function f(){switch(value){case 1: work(); break; default: other();}}",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        let switched = analysis.switched_with_offset(source, 7).unwrap();
        assert!(switched.contains("__seshat_active !== 7"), "{switched}");
        Analysis::inspect("switched.ts", &switched).unwrap();
    }
}

#[test]
fn boolean_mutants_follow_runtime_expressions_and_selected_families() {
    let source = "// true false !\nconst text = 'true false !'; type Flag = true | false; interface Flags { yes: true; false: false; } declare const fixed = true; declare namespace Ambient { const fixed = false; } declare class Declared { readonly yes = true; } const obj = {true: false, false: true}; function f(value: unknown) { return [true, false, !!value, value!]; }";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    let definitions = analysis.json();
    let rows = definitions["mutants"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter()
            .map(|row| (
                row["original"].as_str().unwrap(),
                row["replacement"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("false", "true"),
            ("true", "false"),
            ("true", "false"),
            ("false", "true"),
            ("!", ""),
            ("!", "")
        ]
    );
    for (id, row) in rows.iter().enumerate() {
        assert_eq!(row["id"], id);
        assert_eq!(row["kind"], "boolean");
        let offset = row["offset"].as_u64().unwrap() as usize;
        assert!(source[offset..].starts_with(row["original"].as_str().unwrap()));
        let mutant = analysis.replace(source, id).unwrap();
        assert_ne!(mutant, source);
        Analysis::inspect("mutant.ts", &mutant).unwrap();
    }
    assert_eq!(
        Analysis::inspect("source.ts", source).unwrap().json(),
        definitions
    );
    assert_eq!(
        Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Boolean])
            .unwrap()
            .json(),
        definitions
    );
    assert_eq!(
        Analysis::inspect_with_operators(
            "source.ts",
            source,
            &[
                MutationOperator::Comparison,
                MutationOperator::Logical,
                MutationOperator::Arithmetic
            ]
        )
        .unwrap()
        .count(),
        0
    );
    for path in ["source.d.ts", "source.d.mts", "source.d.cts"] {
        assert_eq!(
            Analysis::inspect(path, "declare const fixed = true;")
                .unwrap()
                .count(),
            0
        );
    }
    let jsx = "const element = <div ready={true}>{false}{!value!}true false !</div>;";
    assert_eq!(Analysis::inspect("source.tsx", jsx).unwrap().count(), 3);
    let computed = "const obj = {[true as any]: false};";
    assert_eq!(Analysis::inspect("source.ts", computed).unwrap().count(), 2);
    for source in [
        "interface Flag { [!true]: false; }",
        "type Flag = { [!true]: false };",
        "class C { declare [!true]: boolean; }",
        "abstract class C { abstract [!true]: boolean; }",
        "abstract class C { abstract accessor [!true]: boolean; }",
        "abstract class C { abstract [!true](): boolean; }",
    ] {
        assert_eq!(
            Analysis::inspect("source.ts", source).unwrap().count(),
            0,
            "{source}"
        );
    }
}

#[test]
fn boolean_replacements_preserve_grouping_trivia_and_exactly_one_site() {
    for (source, expected) in [
        ("true;", "false;"),
        ("false.toString();", "true.toString();"),
        ("const value=!input;", "const value=(input);"),
        ("!!value;", "(!value);"),
        ("!(left && right);", "((left && right));"),
        ("!/* 🎸 ! */value!;", "(/* 🎸 ! */value!);"),
        ("!// ! retained\nvalue;", "(// ! retained\nvalue);"),
        (
            "function f(){return!value;}",
            "function f(){return(value);}",
        ),
        (
            "async function f(){return !await value;}",
            "async function f(){return (await value);}",
        ),
        (
            "function* f(){return !(yield value);}",
            "function* f(){return ((yield value));}",
        ),
        ("!eval('value');", "(eval('value'));"),
        ("!object.method();", "(object.method());"),
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        let mutant = analysis.replace(source, 0).unwrap();
        assert_eq!(mutant, expected, "{source}");
        Analysis::inspect("mutant.ts", &mutant).unwrap();
    }
    let nested = "!!value;";
    assert_eq!(
        Analysis::inspect("source.ts", nested)
            .unwrap()
            .replace(nested, 1)
            .unwrap(),
        "!(value);"
    );
}

#[test]
fn operator_rendering_preserves_statement_boundaries() {
    for (source, expected) in [
        ("a.x = 1\n!a.y;", "a.x = 1\n;(a.y);"),
        ("a.x = 1\nx && y;", "a.x = 1\n;((x) || (y));"),
        ("if (ready) !value;", "if (ready) (value);"),
        ("label: !value;", "label: (value);"),
        ("do !value; while (ready);", "do (value); while (ready);"),
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert_eq!(analysis.replace(source, 0).unwrap(), expected, "{source}");
    }
    for source in ["a.x = 1\n!a.y;", "a.x = 1\ntrue;", "a.x = 1\n!x && y;"] {
        let switched = Analysis::inspect("source.ts", source)
            .unwrap()
            .switched(source)
            .unwrap();
        assert!(
            switched.contains("a.x = 1\n;(__seshat_active"),
            "{switched}"
        );
        Analysis::inspect("switched.ts", &switched).unwrap();
    }
}

#[test]
fn boolean_switching_uses_inline_arms_and_global_ids() {
    for (path, source) in [
        ("source.ts", "!!true;"),
        (
            "source.tsx",
            "const element = <div ready={!true}>{false}</div>;",
        ),
        (
            "source.ts",
            "async function f(){return !await value;} function* g(){return !(yield value);}",
        ),
    ] {
        let analysis = Analysis::inspect(path, source).unwrap();
        let switched = analysis.switched_with_offset(source, 7).unwrap();
        assert!(switched.contains("__seshat_active === 7 ?"));
        assert!(!switched.contains("Boolean("));
        Analysis::inspect(path, &switched).unwrap();
    }
    let switched = Analysis::inspect("source.ts", "!!true;")
        .unwrap()
        .switched_with_offset("!!true;", 7)
        .unwrap();
    assert!(switched.contains("__seshat_active === 8 ?"));
    assert!(switched.contains("__seshat_active === 9 ? false : true"));
    let mixed = Analysis::inspect("source.ts", "!true && false;")
        .unwrap()
        .json();
    assert_eq!(
        mixed["mutants"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["original"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["&&", "!", "true", "false"]
    );
    let nested = format!("{}value;", "!".repeat(25));
    assert!(
        Analysis::inspect("source.ts", &nested)
            .unwrap()
            .switched(&nested)
            .unwrap_err()
            .contains("exceeds 8 MiB")
    );
}

#[test]
fn switching_rejects_negation_removal_that_exposes_references() {
    for source in [
        "(!object.method)();",
        "(!object.method)?.();",
        "(!object?.method)();",
        "((!object.method) as any)();",
        "((!object.method) satisfies any)();",
        "(<any>!object.method)();",
        "((!object.method)<unknown>)();",
        "(!object.method)!();",
        "(!object.method)`tag`;",
        "(!eval)('value');",
        "delete (!object.field);",
        "typeof (!unbound);",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert!(analysis.replace(source, 0).is_ok());
        assert!(
            analysis
                .switched(source)
                .unwrap_err()
                .contains("expose references"),
            "{source}"
        );
        let binary_only =
            Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Comparison])
                .unwrap();
        assert!(binary_only.switched(source).is_ok());
    }
    for source in [
        "!object.method();",
        "!eval('value');",
        "typeof (!call());",
        "delete (!call());",
    ] {
        assert!(
            Analysis::inspect("source.ts", source)
                .unwrap()
                .switched(source)
                .is_ok()
        );
    }
}

#[test]
fn operator_mutants_follow_ast_sites_and_selected_families() {
    let source = "// 🎸 && + ignored\nconst text = '|| /'; function f(a: number, b: number) { return [a && b, a || b, a + b, a - b, a * b, a / b, a < b, a ?? b, +a]; }";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    let definitions = analysis.json();
    let rows = definitions["mutants"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    assert_eq!(
        rows.iter()
            .map(|r| (
                r["original"].as_str().unwrap(),
                r["replacement"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        vec![
            ("&&", "||"),
            ("||", "&&"),
            ("+", "-"),
            ("-", "+"),
            ("*", "/"),
            ("/", "*"),
            ("<", "<="),
            ("<", ">="),
            ("??", "||")
        ]
    );
    for (id, row) in rows.iter().enumerate() {
        assert_eq!(row["id"], id);
        let offset = row["offset"].as_u64().unwrap() as usize;
        assert!(source[offset..].starts_with(row["original"].as_str().unwrap()));
        Analysis::inspect("mutant.ts", &analysis.replace(source, id).unwrap()).unwrap();
    }
    let logical =
        Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Logical])
            .unwrap();
    assert_eq!(logical.count(), 2);
    assert_eq!(logical.json()["mutants"][1]["id"], 1);
    assert_eq!(
        Analysis::inspect_with_operators("source.ts", source, &[])
            .unwrap()
            .count(),
        0
    );
    let chain = "a && b && c;";
    let analysis = Analysis::inspect("source.ts", chain).unwrap();
    assert_eq!(analysis.replace(chain, 1).unwrap(), "((a) || (b)) && c;");
    let trivia = "a /* 🎸 && */ \u{feff}\u{2028}&& // || ignored\n b;";
    let analysis = Analysis::inspect("source.ts", trivia).unwrap();
    assert!(
        analysis
            .replace(trivia, 0)
            .unwrap()
            .contains("\u{2028}|| // || ignored")
    );
}

#[test]
fn operator_replacements_preserve_token_boundaries() {
    for (source, expected) in [
        ("a+-b;", "a - -b;"),
        ("a-+b;", "a + +b;"),
        ("a*/*comment*/b;", "a / /*comment*/b;"),
        // The opener's `*` and a following `/` are not a closing `*/`.
        ("a /*/ x */ + b;", "a /*/ x */ - b;"),
        ("8*/xx/.source.length;", "8 / /xx/.source.length;"),
        ("a/-b;", "a * -b;"),
        ("a+// comment\nb;", "a - // comment\nb;"),
        ("a!!=b;", "a! == b;"),
        ("a!!==b;", "a! === b;"),
        ("a != b;", "a == b;"),
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        let mutant = analysis.replace(source, 0).unwrap();
        assert_eq!(mutant, expected);
        Analysis::inspect("mutant.ts", &mutant).unwrap();
    }
}

#[test]
fn logical_switching_bounds_nested_expansion() {
    let source = format!("{}true;", "true && ".repeat(30));
    let analysis = Analysis::inspect("source.ts", &source).unwrap();
    assert!(
        analysis
            .switched(&source)
            .unwrap_err()
            .contains("exceeds 8 MiB")
    );
    assert!(analysis.replace(&source, 0).is_ok());
}

#[test]
fn extreme_mutation_replaces_only_the_owning_body() {
    for (source, expected) in [
        (
            "function side() { console.log('side'); }",
            "function side() {}",
        ),
        ("function side() { return; }", "function side() {}"),
        (
            "function side(): void { return work(); }",
            "function side(): void {}",
        ),
        (
            "function side() { return void work(); }",
            "function side() {}",
        ),
        (
            "const side = (): void => work();",
            "const side = (): void => {};",
        ),
        ("const side = () => void work();", "const side = () => {};"),
        (
            "function outer() { function inner() { return 1; } inner(); }",
            "function outer() {}",
        ),
        (
            "async function value() { return 1; }",
            "async function value() { return void 0; }",
        ),
        (
            "const value = () => ({ answer: 42 });",
            "const value = () => { return void 0; };",
        ),
        (
            "function value(undefined: number) { return 1; }",
            "function value(undefined: number) { return void 0; }",
        ),
        (
            "const undefined = 1; const value = () => 1;",
            "const undefined = 1; const value = () => { return void 0; };",
        ),
        (
            "const side = () => { console.log('side'); };",
            "const side = () => {};",
        ),
    ] {
        let analysis = Analysis::inspect("fixture.ts", source).unwrap();
        let replacement = analysis.replace_extreme(source, 0).unwrap();
        assert_eq!(replacement, expected, "{source}");
        Analysis::inspect("fixture.ts", &replacement).unwrap();
    }
}

#[test]
fn extreme_mutation_skips_empty_functions_and_special_methods() {
    let source = "function empty(a = work()) {} function* generator() { yield 1; } const obj = { get value() { return 1; }, set value(v) { work(v); }, method() { return 1; } }; class C { constructor() { work(); } get value() { return 1; } set value(v) { work(v); } method() { work(); } }";
    let analysis = Analysis::inspect("fixture.ts", source).unwrap();
    let reasons: Vec<_> = analysis
        .scopes
        .iter()
        .map(|scope| scope.extreme_skip)
        .collect();
    assert_eq!(
        reasons,
        [
            Some("empty"),
            Some("generator"),
            Some("accessor"),
            Some("accessor"),
            None,
            Some("constructor"),
            Some("accessor"),
            Some("accessor"),
            None
        ]
    );
    for (index, scope) in analysis.scopes.iter().enumerate() {
        assert_eq!(
            analysis.replace_extreme(source, index).is_err(),
            scope.extreme_skip.is_some()
        );
    }
}

#[test]
fn switching_preserves_hashbangs_and_directives() {
    for source in [
        "",
        "#!/usr/bin/env node",
        "#!/usr/bin/env node\n1 < 2;",
        "\u{feff}\"use strict\"; 1 < 2;",
        "/* 🎸 */ 'use client'; \"use strict\"\n1 < 2;",
        "'use strict' // trailing comment",
        "#!/usr/bin/env node\r\n'use strict'\r\n1 < 2;",
        "'use strict'\u{2028}1 < 2;",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        let switched = analysis.switched(source).unwrap();
        let allocator = Allocator::default();
        let before = Parser::new(&allocator, source, SourceType::ts()).parse();
        let after = Parser::new(&allocator, &switched, SourceType::ts()).parse();
        assert!(
            after.diagnostics.is_empty(),
            "{source}: {:?}",
            after.diagnostics
        );
        assert_eq!(
            before.program.hashbang.as_ref().map(|h| h.value.as_str()),
            after.program.hashbang.as_ref().map(|h| h.value.as_str()),
            "{source}"
        );
        assert_eq!(
            before
                .program
                .directives
                .iter()
                .map(|d| d.directive.as_str())
                .collect::<Vec<_>>(),
            after
                .program
                .directives
                .iter()
                .map(|d| d.directive.as_str())
                .collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn coverage_hints_distinguish_whole_functions_and_partial_suppressions() {
    for source in [
        "/* istanbul ignore next */ function ignored() { return 1; }",
        "// istanbul ignore next\nexport function ignored() { return 1; }",
        "/* istanbul ignore next */ export default function() { return 1; }",
        "/* istanbul ignore next */ const ignored = () => 1, alsoIgnored = () => 2;",
        "const ignored = /* istanbul ignore next */ () => 1;",
        "const ignored = /* istanbul ignore next */ (() => 1);",
        "const ignored = /* istanbul ignore next */\n(() => 1);",
        "const ignored = /* istanbul ignore next */ ((function () { return 1; }));",
        "const object = { /* istanbul ignore next */ ignored() { return 1; } };",
        "const object = { /* istanbul ignore next */ get value() { return 1; } };",
        "const object = { /* istanbul ignore next */ set value(value: number) { work(value); } };",
        "class C { /* istanbul ignore next */ ignored() { return 1; } }",
        "/* istanbul ignore next */ function ignored() { function nested() { return 1; } return nested(); }",
        "/* istanbul ignore file */ function ignored() { return 1; }",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert_eq!(analysis.coverage_suppressions()["count"], 1, "{source}");
        for scope in &analysis.scopes {
            assert!(scope.coverage_suppressed, "{source}: {scope:?}");
            assert_eq!(scope.coverage_suppressions, 1, "{source}");
            assert!(!scope.coverage_partial_suppression, "{source}");
        }
    }
    for source in [
        "function f() { /* istanbul ignore next */ work(); return 1; }",
        "function f(x: boolean) { /* istanbul ignore else */ if (x) return 1; return 2; }",
        "function f(x: boolean) { /* istanbul ignore if */ if (x) return 1; return 2; }",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert_eq!(analysis.coverage_suppressions()["count"], 1);
        assert!(!analysis.scopes[0].coverage_suppressed, "{source}");
        assert!(analysis.scopes[0].coverage_partial_suppression, "{source}");
    }
}

#[test]
fn ignored_declarations_preserve_partial_suppression_in_the_enclosing_function() {
    for source in [
        "function outer(flag: boolean) { /* istanbul ignore next */ const inner = flag ? () => 1 : () => 2; return 0; }",
        "function outer(flag: boolean) { const object = { /* istanbul ignore next */ [flag ? 'a' : 'b']() { return 1; } }; return 0; }",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert!(analysis.scopes[0].coverage_partial_suppression);
        assert_eq!(analysis.scopes[0].coverage_suppressions, 1);
        for scope in &analysis.scopes[1..] {
            assert!(scope.coverage_suppressed);
            assert_eq!(scope.coverage_suppressions, 1);
        }
        assert_eq!(
            analysis.coverage_suppressions()["hints"][0]["functions"],
            json!(
                analysis
                    .scopes
                    .iter()
                    .map(|scope| scope.span.start)
                    .collect::<Vec<_>>()
            )
        );
    }
    for source in [
        "function outer() { /* istanbul ignore next */ function inner() { return 1; } return 0; }",
        "function outer() { const inner = /* istanbul ignore next */ (() => 1); return 0; }",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert!(!analysis.scopes[0].coverage_partial_suppression, "{source}");
        assert!(analysis.scopes[1].coverage_suppressed, "{source}");
    }
    let source =
        "function outer() { const inner = /* istanbul ignore next */ (() => 1); return 0; }";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    assert!(
        analysis
            .statement_starts
            .contains(&analysis.scopes[1].span.start)
    );
}

#[test]
fn function_valued_exclusions_also_mark_the_containing_scope_partial() {
    for source in [
        "function f(flag: boolean) { return flag ? /* istanbul ignore next */ (()=>1) : ()=>2; }",
        "function f(flag: boolean) { return flag || /* istanbul ignore next */ (()=>1); }",
        "function f(flag: boolean) { return flag || /* istanbul ignore next */ (flag && (()=>1)); }",
        "function f() { /* istanbul ignore next */ (()=>1)(); return 2; }",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert!(analysis.scopes[0].coverage_partial_suppression, "{source}");
        assert!(!analysis.scopes[0].coverage_suppressed, "{source}");
        assert_eq!(analysis.scopes[0].coverage_suppressions, 1);
        assert!(analysis.scopes[1].coverage_suppressed, "{source}");
        assert_eq!(analysis.scopes[1].coverage_suppressions, 1);
    }
}

#[test]
fn coverage_subtrees_require_an_unmodified_istanbul_visitor() {
    for source in [
        "function f(flag: boolean) { const value = /* istanbul ignore next */ flag ? 1 : 2; return value; }",
        "function f(fn = /* istanbul ignore next */ ()=>1) { return fn(); }",
        "function f() { for (let value = /* istanbul ignore next */ ()=>1; false;) {} }",
        "function f(n: number) { switch(n) { case 1: var value = /* istanbul ignore next */ ()=>1; return value; } }",
        "class C { value = /* istanbul ignore next */ ()=>1; }",
        "function f(flag: boolean) { return /* istanbul ignore next */ class { m() { return flag ? 1 : 2; } }; }",
        "function f(flag: boolean) { const C = /* istanbul ignore next */ class { m() { return flag ? 1 : 2; } }; return C; }",
        "class C { /* istanbul ignore next */ #m(flag: boolean) { return flag ? 1 : 2; } }",
        "class C { #m /* istanbul ignore next */ (flag: boolean) { return flag ? 1 : 2; } }",
        "class C { m /* istanbul ignore next */ (flag: boolean) { return flag ? 1 : 2; } }",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert!(!analysis.coverage_hint_errors.is_empty(), "{source}");
        assert!(
            analysis
                .scopes
                .iter()
                .all(|scope| !scope.coverage_suppressed),
            "{source}"
        );
    }
    for source in [
        "/* istanbul ignore next */ class C { m() { return 1; } }",
        "/* istanbul ignore next */ class C { /* istanbul ignore next */ #m() { return 1; } }",
        "class C { /* istanbul ignore next */ m() { return 1; } }",
        "class C { /* istanbul ignore next */ #value = () => 1; }",
        "function f(flag: boolean) { if (flag) var value = /* istanbul ignore next */ ()=>1; return value; }",
    ] {
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        assert!(
            analysis.coverage_hint_errors.is_empty(),
            "{source}: {:?}",
            analysis.coverage_hint_errors
        );
        assert!(
            analysis
                .scopes
                .iter()
                .any(|scope| scope.coverage_suppressed && !scope.implicit),
            "{source}"
        );
    }
    let source = "function f(flag: boolean) { return flag ? /* istanbul ignore next */ class { m() { return flag ? 1 : 2; } } : null; }";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    assert!(analysis.coverage_hint_errors.is_empty());
    assert!(analysis.scopes[0].coverage_partial_suppression);
    assert_eq!(analysis.scopes[0].coverage_suppressions, 1);
    assert!(!analysis.scopes[1].coverage_suppressed);
    assert_eq!(analysis.scopes[1].coverage_suppressions, 0);
}

#[test]
fn subtree_visitors_use_full_runtime_spans_instead_of_shared_starts() {
    for expression in [
        "function(){ return flag ? 1 : 2; }()",
        "function(){ return flag ? 1 : 2; }.call(null)",
        "function(){ return flag ? 1 : 2; } === null",
    ] {
        let source = format!(
            "function f(flag: boolean) {{ return /* istanbul ignore next */ {expression}; }}"
        );
        let analysis = Analysis::inspect("source.ts", &source).unwrap();
        assert!(!analysis.coverage_hint_errors.is_empty(), "{source}");
        assert!(
            analysis
                .scopes
                .iter()
                .all(|scope| !scope.coverage_suppressed)
        );
    }
    let source = "function f(flag: boolean) { return /* istanbul ignore next */ function(){ return flag ? 1 : 2; } as Function; }";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    assert!(
        analysis.coverage_hint_errors.is_empty(),
        "{:?}",
        analysis.coverage_hint_errors
    );
    assert!(analysis.scopes[1].coverage_suppressed);
}

#[test]
fn coverage_hint_precedence_follows_erased_expression_wrappers() {
    for expression in [
        "n ? 1 : 2",
        "n || false",
        "function() { return n ? 1 : 2; }",
    ] {
        for suffix in ["", " as unknown", "!"] {
            for (first, last) in [("next", "else"), ("else", "next"), ("next", "next")] {
                let source = format!(
                    "function f(n: boolean) {{ return /* istanbul ignore {first} */ (/* istanbul ignore {last} */ {expression}){suffix}; }}"
                );
                let analysis = Analysis::inspect("source.ts", &source).unwrap();
                assert_eq!(
                    analysis.coverage_hint_errors.is_empty(),
                    last == "next",
                    "{source}"
                );
                assert_eq!(analysis.coverage_suppressions()["count"], 2);
                if last == "else" {
                    assert!(analysis.coverage_ignored_ranges.is_empty(), "{source}");
                    assert!(analysis.coverage_ignored_outcomes.is_empty(), "{source}");
                    assert!(
                        analysis
                            .scopes
                            .iter()
                            .all(|scope| !scope.coverage_suppressed)
                    );
                }
            }
        }
    }
}

#[test]
fn statement_hints_keep_their_identity_beside_child_expression_hints() {
    for expression in [
        "n ? 1 : 2",
        "n || false",
        "function() { return n ? 1 : 2; }",
    ] {
        for inner in ["next", "else"] {
            for semicolon in [";", ""] {
                let source = format!(
                    "function f(n) {{ const kept = 1; /* istanbul ignore next */ (/* istanbul ignore {inner} */ {expression}){semicolon}\nreturn kept; }}"
                );
                let analysis = Analysis::inspect("source.js", &source).unwrap();
                assert!(
                    analysis.coverage_hint_errors.is_empty(),
                    "{source}: {:?}",
                    analysis.coverage_hint_errors
                );
                assert_eq!(analysis.coverage_suppressions()["count"], 2);
                assert!(analysis.scopes[0].coverage_partial_suppression);
                let statement = source.find("(/* istanbul").unwrap() as u32;
                assert!(analysis.coverage_statement_ignored(statement), "{source}");
            }
        }
    }
    let source =
        "function f(n) { /* istanbul ignore else */ (/* istanbul ignore next */ n ? 1 : 2); }";
    let analysis = Analysis::inspect("source.js", source).unwrap();
    assert!(!analysis.coverage_hint_errors.is_empty());
}

#[test]
fn trailing_coverage_hints_recover_across_parser_comments_only() {
    for comments in [
        "/* istanbul ignore next */\n /* istanbul ignore if */",
        "// istanbul ignore next\n // istanbul ignore if\n",
        "/* istanbul ignore next */\n // explanation\n /* istanbul ignore if */",
        "// istanbul ignore next\n /* istanbul ignore if */",
    ] {
        let source = format!("function f(n) {{ {comments}\n if(n) return 1; else return 2; }}");
        let analysis = Analysis::inspect("source.js", &source).unwrap();
        assert!(
            analysis.coverage_hint_errors.is_empty(),
            "{source}: {:?}",
            analysis.coverage_hint_errors
        );
        assert!(
            analysis
                .coverage_ignored_outcomes
                .contains(&IgnoredOutcome {
                    kind: "if",
                    start: source.find("if(n)").unwrap() as u32,
                    index: 0,
                })
        );
        assert!(
            !analysis
                .coverage_ignored_outcomes
                .contains(&IgnoredOutcome {
                    kind: "if",
                    start: source.find("if(n)").unwrap() as u32,
                    index: 1,
                })
        );
    }
    let source = "function f(n) { return /* istanbul ignore next */; /* explanation */ } function g() { return 1; }";
    let analysis = Analysis::inspect("source.js", source).unwrap();
    assert!(!analysis.coverage_hint_errors.is_empty());
    assert!(!analysis.scopes[1].coverage_suppressed);
}

#[test]
fn coverage_hint_counts_do_not_infer_support_from_other_providers() {
    for provider in ["c8", "v8"] {
        for kind in ["next", "file"] {
            let source = format!("/* {provider} ignore {kind} */ function f() {{ return 1; }}");
            let analysis = Analysis::inspect("source.ts", &source).unwrap();
            assert_eq!(analysis.coverage_suppressions()["count"], 1);
            assert_eq!(analysis.scopes[0].coverage_suppressions, 1);
            assert!(!analysis.scopes[0].coverage_suppressed);
            assert!(!analysis.scopes[0].coverage_partial_suppression);
            assert_eq!(
                analysis.coverage_suppressions()["hints"][0]["wholeFunction"],
                false
            );
            assert_eq!(
                analysis.coverage_suppressions()["hints"][0]["functions"],
                json!([analysis.scopes[0].span.start])
            );
            assert!(!analysis.coverage_ignored_file);
        }
    }
    for content in [
        "istanbul ignore nextSuffix",
        "istanbul ignore next_suffix",
        "prose istanbul ignore file",
        "Istanbul ignore next",
        "istanbulignore next",
        "istanbul ignorefile",
    ] {
        assert_eq!(coverage_hint(content), None, "{content}");
    }
    for content in [
        "istanbul  ignore\tnext: reason",
        "istanbul\u{feff}ignore next",
        "\n istanbul ignore next\n",
    ] {
        assert_eq!(
            coverage_hint(content),
            Some(("istanbul", "next")),
            "{content}"
        );
    }
    let source = "function f() { const text = 'istanbul ignore file'; return text; }";
    assert_eq!(
        Analysis::inspect("source.ts", source)
            .unwrap()
            .coverage_suppressions()["count"],
        0
    );
}

#[test]
fn type_safety_counts_syntax_and_preserves_unowned_suppressions() {
    let source = r#"// @TS-NOCHECK
let moduleValue: any;
// @ts-ignore deliberate suppression
export function outer<T extends any>(value: any): any {
  const quoted = "any as T ! // @ts-ignore";
  const template = `@ts-expect-error ${value}`;
  /* mention @ts-ignore, not a directive */
  // prose @ts-ignore is not a directive
  /* @ts-nocheck is not a file pragma */
  const narrowed = value as const;
  const asserted = value as unknown as string;
  const angle = <number>value;
  const present = value!;
  // @ts-expect-error nested declaration
  function nested(input: Array<any>): any {
    /* @ts-ignore reason */
    return input[0] as any;
  }
  return nested(value);
}
const callback = ((input: any): any => input) as unknown as Function;
"#;
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    let scopes = analysis.json()["scopes"].as_array().unwrap().clone();
    assert_eq!(
        scopes[0]["typeSafety"],
        json!({"explicitAny":3,"typeAssertions":3,
        "doubleAssertions":1,"nonNullAssertions":1,"tsIgnore":1,"tsExpectError":0,"tsNocheck":0})
    );
    assert_eq!(
        scopes[1]["typeSafety"],
        json!({"explicitAny":3,"typeAssertions":1,
        "doubleAssertions":0,"nonNullAssertions":0,"tsIgnore":1,"tsExpectError":1,"tsNocheck":0})
    );
    assert_eq!(scopes[2]["typeSafety"]["explicitAny"], 2);
    assert_eq!(scopes[2]["typeSafety"]["typeAssertions"], 0);
    let file = analysis.type_safety();
    assert_eq!(file["unowned"]["explicitAny"], 1);
    assert_eq!(file["unowned"]["typeAssertions"], 2);
    assert_eq!(file["unowned"]["doubleAssertions"], 1);
    assert_eq!(file["unowned"]["tsNocheck"], 1);
    assert_eq!(file["suppressions"].as_array().unwrap().len(), 4);
    assert_eq!(file["suppressions"][0]["fileLevel"], true);
    assert_eq!(file["suppressions"][0]["owner"], Value::Null);
    let failed_coverage =
        crate::coverage::attribute(&analysis, "source.ts", source, std::iter::empty()).json();
    assert_eq!(
        failed_coverage["functions"][0]["typeSafety"],
        scopes[0]["typeSafety"]
    );
    assert_eq!(failed_coverage["typeSafety"], file);
}

#[test]
fn type_safety_assigns_leading_suppressions_to_initialized_functions_and_methods() {
    let source = r#"function outer() {
  // @ts-ignore
  const inner = (value: number = "wrong"): number => value;
  // @ts-expect-error
  const expression = function expression(value: number = "wrong"): number { return value; };
  const object = {
    // @ts-ignore
    method(value: number = "wrong"): number { return value; },
    // @ts-expect-error
    callback: (value: number = "wrong"): number => value,
  };
}
class Base { method(): number { return 1; } }
class Model extends Base {
  // @ts-ignore
  override method(): string { return "wrong"; }
  // @ts-expect-error
  callback = (value: number = "wrong"): number => value;
}
// @ts-ignore
export const exported = (value: number = "wrong"): number => value;
"#;
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    let findings = analysis.type_safety();
    let suppressions = findings["suppressions"].as_array().unwrap();
    let targets = [
        "const inner = (value",
        "const expression = function expression(value",
        "method(value",
        "callback: (value",
        "override method()",
        "callback = (value",
        "export const exported = (value",
    ];
    assert_eq!(suppressions.len(), targets.len());
    for (suppression, target) in suppressions.iter().zip(targets) {
        let start = source.find(target).unwrap() + target.find('(').unwrap();
        let owner = analysis.owner(start as u32).unwrap();
        assert_eq!(
            suppression["owner"], analysis.scopes[owner].span.start,
            "{suppression}, target {target}"
        );
        let counts = serde_json::to_value(analysis.scopes[owner].type_safety).unwrap();
        assert_eq!(
            counts[if suppression["kind"] == "@ts-ignore" {
                "tsIgnore"
            } else {
                "tsExpectError"
            }],
            1
        );
    }
    assert_eq!(analysis.json()["scopes"][0]["typeSafety"]["tsIgnore"], 0);
    assert_eq!(
        analysis.json()["scopes"][0]["typeSafety"]["tsExpectError"],
        0
    );
    assert_eq!(findings["unowned"]["tsIgnore"], 0);
    assert_eq!(findings["unowned"]["tsExpectError"], 0);
}

#[test]
fn type_safety_assigns_leading_suppressions_to_default_export_functions() {
    for expression in [
        r#"(value: number = "wrong"): number => value"#,
        r#"((value: number = "wrong"): number => value)"#,
        r#"(((value: number = "wrong"): number => value))"#,
        r#"(function(value: number = "wrong"): number { return value; })"#,
        r#"function declared(value: number = "wrong"): number { return value; }"#,
    ] {
        for (kind, field) in [
            ("@ts-ignore", "tsIgnore"),
            ("@ts-expect-error", "tsExpectError"),
        ] {
            let source = format!("// {kind}\nexport default {expression};");
            let analysis = Analysis::inspect("source.ts", &source).unwrap();
            let findings = analysis.type_safety();
            let scopes = analysis.json()["scopes"].as_array().unwrap().clone();
            assert_eq!(scopes.len(), 1, "{source}");
            assert_eq!(findings["suppressions"].as_array().unwrap().len(), 1);
            assert_eq!(
                findings["suppressions"][0]["owner"], scopes[0]["start"],
                "{source}"
            );
            assert_eq!(findings["suppressions"][0]["fileLevel"], false);
            assert_eq!(scopes[0]["typeSafety"][field], 1, "{source}");
            assert_eq!(findings["unowned"][field], 0, "{source}");
        }
    }
}

#[test]
fn type_safety_nocheck_uses_typescript_pragma_separators() {
    for (suffix, count) in [
        ("", 1),
        (": temporary", 1),
        ("::", 1),
        (" temporary", 1),
        ("\t", 1),
        ("\u{feff}temporary", 1),
        ("er", 0),
        ("!", 0),
        ("-temporary", 0),
        ("/", 0),
        ("\u{0085}temporary", 0),
    ] {
        let source = format!(
            "// @ts-nocheck{suffix}\nfunction f(value: number = \"wrong\") {{ return value; }}"
        );
        let analysis = Analysis::inspect("source.ts", &source).unwrap();
        let findings = analysis.type_safety();
        assert_eq!(
            findings["suppressions"].as_array().unwrap().len(),
            count,
            "{source}"
        );
        assert_eq!(findings["unowned"]["tsNocheck"], count, "{source}");
        assert_eq!(analysis.json()["scopes"][0]["typeSafety"]["tsNocheck"], 0);
        if count != 0 {
            assert_eq!(findings["suppressions"][0]["fileLevel"], true);
            assert_eq!(findings["suppressions"][0]["owner"], Value::Null);
        }
    }
}

#[test]
fn type_safety_directives_use_javascript_whitespace() {
    for (prefix, count) in [
        ("\t", 1),
        ("\u{000b}", 1),
        ("\u{000c}", 1),
        (" ", 1),
        ("\u{00a0}", 1),
        ("\u{1680}", 1),
        ("\u{2000}", 1),
        ("\u{2001}", 1),
        ("\u{2002}", 1),
        ("\u{2003}", 1),
        ("\u{2004}", 1),
        ("\u{2005}", 1),
        ("\u{2006}", 1),
        ("\u{2007}", 1),
        ("\u{2008}", 1),
        ("\u{2009}", 1),
        ("\u{200a}", 1),
        ("\u{202f}", 1),
        ("\u{205f}", 1),
        ("\u{3000}", 1),
        ("\u{feff}", 1),
        ("\u{0085}", 0),
        ("\u{180e}", 0),
        ("\u{200b}", 0),
    ] {
        for comment in [
            format!("// {prefix}@ts-ignore"),
            format!("/// {prefix}@ts-expect-error: reason"),
            format!("/* {prefix}@ts-ignore */"),
            format!("/* explanation\n{prefix}* @ts-expect-error */"),
            format!("// {prefix}@ts-nocheck"),
        ] {
            let source =
                format!("{comment}\nfunction f(value: number = \"wrong\") {{ return value; }}");
            let analysis = Analysis::inspect("source.ts", &source).unwrap();
            assert_eq!(
                analysis.type_safety()["suppressions"]
                    .as_array()
                    .unwrap()
                    .len(),
                count,
                "{comment:?}"
            );
        }
    }
    for comment in [
        "// @ts-ignore!",
        "// @ts-ignorex",
        "// @ts-expect-error:",
        "// @ts-expect-errorx",
    ] {
        let source =
            format!("{comment}\nfunction f(value: number = \"wrong\") {{ return value; }}");
        let analysis = Analysis::inspect("source.ts", &source).unwrap();
        assert_eq!(
            analysis.type_safety()["suppressions"]
                .as_array()
                .unwrap()
                .len(),
            1,
            "{comment}"
        );
    }
}

#[test]
fn type_safety_block_directives_preserve_prefix_order_and_last_line() {
    for (comment, count) in [
        ("/* * @ts-ignore */", 0),
        ("/* / @ts-expect-error */", 0),
        ("/* @ts-ignore */", 1),
        ("/** @ts-expect-error */", 1),
        ("/* explanation\n * @ts-ignore */", 1),
        ("/* explanation\r\n * @ts-expect-error */", 1),
        ("/* @ts-ignore\n */", 0),
    ] {
        let source = format!("function f() {{\n{comment}\nreturn 1;\n}}");
        let analysis = Analysis::inspect("source.ts", &source).unwrap();
        let findings = analysis.type_safety();
        assert_eq!(
            findings["suppressions"].as_array().unwrap().len(),
            count,
            "{comment}"
        );
        let counts = &analysis.json()["scopes"][0]["typeSafety"];
        assert_eq!(
            counts["tsIgnore"].as_u64().unwrap() + counts["tsExpectError"].as_u64().unwrap(),
            count as u64,
            "{comment}"
        );
    }
}

#[test]
fn type_safety_handles_tsx_and_angle_const_assertions() {
    for (path, source) in [
        (
            "source.tsx",
            "// @ts-ignore\nexport default function render(value: any) { return <div>{(value as string)!}</div>; }",
        ),
        (
            "source.ts",
            "// @ts-ignore\nexport default (value: any) => { const literal = <const>[1]; return <string>value!; };",
        ),
    ] {
        let analysis = Analysis::inspect(path, source).unwrap();
        let counts = &analysis.json()["scopes"][0]["typeSafety"];
        assert_eq!(counts["explicitAny"], 1);
        assert_eq!(counts["typeAssertions"], 1);
        assert_eq!(counts["nonNullAssertions"], 1);
        assert_eq!(counts["tsIgnore"], 1);
    }
}

#[test]
fn switched_sources_can_use_run_wide_ids_and_reject_helper_collisions() {
    let source = "export const first = value >= 1;\nexport const second = value < 3;\n";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    let switched = analysis.switched_with_offset(source, 7).unwrap();
    assert!(switched.contains("__seshat_compare(7"));
    assert!(switched.contains("[7,7,\">\"]"));
    assert!(switched.contains("[9,9,\"<=\"]"));
    assert!(switched.contains("const __seshat_alternatives = [[7,7,\">\"]"));
    assert!(switched.contains("__seshat_alternatives[__seshat_active - 7]"));
    assert!(!switched.contains("null"));
    let single = analysis.switched(source).unwrap();
    assert!(single.contains("const __seshat_alternatives = [[0,0,\">\"]"));
    assert!(single.contains("__seshat_alternatives[__seshat_active];"));

    let collision = "const __seshat_compare = () => true;\nexport const value = 1 < 2;\n";
    let analysis = Analysis::inspect("source.ts", collision).unwrap();
    assert!(matches!(
        analysis.switched(collision),
        Err(error) if error == "proof helper name collision"
    ));
}

#[test]
fn switching_rejects_module_bindings_that_shadow_the_selector() {
    for (binding, name) in [
        ("const globalThis = {};", "globalThis"),
        ("function globalThis() {}", "globalThis"),
        ("export default class Error {}", "Error"),
        ("export const {x: [Error]} = value;", "Error"),
        ("if (ready) { var globalThis; }", "globalThis"),
        ("for (var Error of values) {}", "Error"),
        ("import {x as Error} from 'lib';", "Error"),
        ("import globalThis from 'lib';", "globalThis"),
        ("import * as Error from 'lib';", "Error"),
        ("import Error = require('lib');", "Error"),
        ("enum Error { Failed }", "Error"),
        ("namespace globalThis { export const x = 1; }", "globalThis"),
        (r"let glob\u0061lThis;", "globalThis"),
    ] {
        let source = format!("{binding}\nexport const result = a < b;");
        let analysis = Analysis::inspect("source.ts", &source).unwrap();
        let error = analysis.switched(&source).unwrap_err();
        assert!(
            error.contains(name) && error.contains("use source replacement"),
            "{binding}: {error}"
        );
        assert!(analysis.replace(&source, 0).is_ok());
    }
}

#[test]
fn switching_checks_block_functions_that_can_hoist_in_commonjs() {
    for (path, prefix) in [
        ("source.cts", ""),
        ("source.ts", ""),
        ("source.ts", "import type {T} from './types';"),
        ("source.ts", "export declare class T {}"),
        (
            "source.ts",
            "export type T = number; if (Number.isNaN(1)) await (Promise.resolve());",
        ),
        (
            "source.ts",
            "export type T = number; if (Number.isNaN(1)) await [1];",
        ),
        (
            "source.ts",
            "export type T = number; if (Number.isNaN(1)) await +1;",
        ),
        (
            "source.ts",
            "export type T = number; if (Number.isNaN(1)) await\nPromise.resolve();",
        ),
        (
            "source.ts",
            "export namespace T { export type Alias = number; }",
        ),
        (
            "source.ts",
            "declare class T extends (import.meta ? Object : Object) {}",
        ),
        (
            "source.ts",
            "declare class T extends (await Promise.resolve(Object)) {}",
        ),
        (
            "source.ts",
            "const f = async () => await Promise.resolve();",
        ),
    ] {
        let source = format!("{prefix}\n{{ function globalThis() {{}} }}\nconsole.log(1 < 1);");
        let analysis = Analysis::inspect(path, &source).unwrap();
        assert!(
            analysis
                .switched(&source)
                .unwrap_err()
                .contains("globalThis")
        );
    }
    for (path, binding) in [
        ("source.mts", "{ function globalThis() {} }"),
        ("source.ts", "export {}; { function Error() {} }"),
        (
            "source.ts",
            "await using resource = null; { function Error() {} }",
        ),
        (
            "source.ts",
            "export abstract class T {} { function Error() {} }",
        ),
        (
            "source.ts",
            "export default abstract class T {} { function globalThis() {} }",
        ),
        (
            "source.ts",
            "import type {T} from './types'; { function Error() {} } void import.meta.url;",
        ),
        (
            "source.ts",
            "{ function Error() {} } await Promise.resolve();",
        ),
        ("source.cts", "'use strict'; { function globalThis() {} }"),
        ("source.cts", "function outer() { { function Error() {} } }"),
        (
            "source.cts",
            "{ async function Error() {} function* globalThis() {} }",
        ),
    ] {
        let source = format!("{binding}\nconsole.log(1 < 1);");
        let analysis = Analysis::inspect(path, &source).unwrap();
        assert!(analysis.switched(&source).is_ok(), "{path}: {binding}");
    }
}

#[test]
fn switching_checks_whether_the_selected_operators_wrap_await_operands() {
    for operand in ["true", "Promise?.resolve()"] {
        let source = format!(
            "export type T = number; if (Number.isNaN(1)) await {operand};\n\
             {{ function globalThis() {{}} }} console.log(1 < 1);"
        );
        let all = Analysis::inspect("source.ts", &source).unwrap();
        assert!(all.switched(&source).unwrap_err().contains("globalThis"));

        let comparisons =
            Analysis::inspect_with_operators("source.ts", &source, &[MutationOperator::Comparison])
                .unwrap();
        assert!(comparisons.switched(&source).is_ok());
    }
}

#[test]
fn switching_allows_local_names_and_type_only_bindings() {
    for binding in [
        "function f(globalThis: unknown) { var Error; }",
        "class C { static { var globalThis; } }",
        "{ const Error = 0; }",
        "for (let globalThis of values) {}",
        "const C = class Error {}; const f = function globalThis() {};",
        "const {Error: other} = value; globalThis.Error;",
        "import {Error as Other, type globalThis} from 'lib';",
        "import type Error from 'lib';",
        "type globalThis = string; interface Error {}",
        "declare const globalThis: unknown; declare function Error(): void;",
        "namespace Outer.Error { export var globalThis; }",
    ] {
        let source = format!("{binding}\nexport const result = a < b;");
        let analysis = Analysis::inspect("source.ts", &source).unwrap();
        assert!(analysis.switched(&source).is_ok(), "{binding}");
    }
}

#[test]
fn switched_files_activate_their_own_mutants_by_run_wide_id() {
    fn run(source: &str, active: Option<usize>) -> String {
        let mut command = std::process::Command::new("node");
        command.args(["--input-type=module-typescript", "-e", source]);
        command.env_remove("SESHAT_MUTANT_ID");
        if let Some(id) = active {
            command.env("SESHAT_MUTANT_ID", id.to_string());
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
    let operators = [MutationOperator::Comparison, MutationOperator::Arithmetic];
    // Each site runs on several inputs so every replacement prints differently.
    let files = [
        "const f = (a: number, b: number) => a - b > 0;\nconsole.log(f(3, 2), f(2, 2), f(2, 3));\n",
        // A module's own Number must not decide which mutant the selector activates.
        "const lt = (a: number, b: number) => a < b;\nfunction Number() { return -1; }\nconsole.log(lt(2, 3), lt(3, 3), lt(4, 3));\n",
    ];
    let mut offset = 0;
    let mut prepared = Vec::new();
    for source in files {
        let analysis = Analysis::inspect_with_operators("source.ts", source, &operators).unwrap();
        let switched = analysis.switched_with_offset(source, offset).unwrap();
        prepared.push((source, analysis, offset, switched));
        offset += prepared.last().unwrap().1.count();
    }
    assert_eq!(offset, 5);
    for (source, analysis, offset, switched) in &prepared {
        let original = run(source, None);
        assert_eq!(run(switched, None), original);
        for id in 0..5_usize {
            let expected = match id.checked_sub(*offset) {
                Some(local) if local < analysis.count() => {
                    let mutated = run(&analysis.replace(source, local).unwrap(), None);
                    assert_ne!(mutated, original, "{source} {local}");
                    mutated
                }
                _ => original.clone(),
            };
            assert_eq!(run(switched, Some(id)), expected, "{source} {id}");
        }
    }
}

#[test]
fn optional_candidates_preserve_tokens_and_stable_ids() {
    let source = "/* 🎸 */ const value = object /* ?. */ ?.method?.<number>(key?.[next()])?.field ?? fallback;";
    let inspect = || {
        Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Optional])
            .unwrap()
    };
    let analysis = inspect();
    assert!(default_mutation_operators().contains(&MutationOperator::Optional));
    assert_eq!(analysis.count(), 5);
    assert_eq!(analysis.json(), inspect().json());
    for (id, row) in analysis.json()["mutants"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        assert_eq!(row["id"], id);
        assert_eq!(row["kind"], "optional");
        let offset = row["offset"].as_u64().unwrap() as usize;
        assert_eq!(
            &source[offset..offset + 2],
            row["original"].as_str().unwrap()
        );
        let changed = analysis.replace(source, id).unwrap();
        assert!(changed.starts_with("/* 🎸 */"));
        Analysis::inspect("mutant.ts", &changed).unwrap();
    }
    Analysis::inspect_with_operators("prepared.ts", &analysis.switched(source).unwrap(), &[])
        .unwrap();
    assert_eq!(
        Analysis::inspect_with_operators("source.ts", source, &[])
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn optional_candidates_exclude_non_runtime_syntax() {
    for (path, source) in [
        (
            "source.ts",
            "type T = { property?: string; method?(): void }; interface I { p?: number } let value; value ??= 7; function f(value = 7) {}",
        ),
        (
            "source.ts",
            "declare namespace N { const value = object?.field ?? fallback; }",
        ),
        ("source.d.ts", "declare const value: { field?: number };"),
    ] {
        assert_eq!(
            Analysis::inspect_with_operators(path, source, &[MutationOperator::Optional])
                .unwrap()
                .count(),
            0
        );
    }
}

#[test]
fn arithmetic_candidates_exclude_string_operands() {
    let only = [MutationOperator::Arithmetic];
    for source in [
        "'a' + b;",
        "`a${x}` + b;",
        "b + ('a');",
        "b - `a`;",
        "'2' * b;",
        "a + 'x' + b;",
    ] {
        let analysis = Analysis::inspect_with_operators("source.ts", source, &only).unwrap();
        assert_eq!(analysis.count(), 0, "{source}");
    }
    // Stryker looks one level into the left operand, so the outer `+` of a
    // chain that starts with a string is still mutated.
    for (source, mutants) in [("a + b;", 1), ("'a' + b + c;", 1), ("a + b + 'c';", 1)] {
        let analysis = Analysis::inspect_with_operators("source.ts", source, &only).unwrap();
        assert_eq!(analysis.count(), mutants, "{source}");
    }
    let counts = &Analysis::inspect_with_operators("source.ts", "'a' + b + c;", &only)
        .unwrap()
        .operator_sites["+"];
    assert_eq!((counts.eligible, counts.excluded), (1, 1));
}

#[test]
fn binary_candidates_exclude_non_runtime_syntax() {
    // Ambient enums emit no JavaScript, so a mutant in one can never be killed.
    for (path, source) in [
        ("source.ts", "declare namespace N { const v = 1 < 2; }"),
        ("source.ts", "declare enum E { A = 1 + 2, B = A * 2 }"),
        (
            "source.ts",
            "declare namespace N { enum E { A = 1 - 2, B = 1 / 2 } }",
        ),
        (
            "source.d.ts",
            "enum E { A = 1 + 2, B = A > 1 || A < 0 ? 1 : 0 }",
        ),
    ] {
        assert_eq!(
            Analysis::inspect(path, source).unwrap().count(),
            0,
            "{source}"
        );
    }
    assert_eq!(
        Analysis::inspect("source.ts", "enum E { A = 1 + 2 }")
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn optional_switching_rejects_reference_contexts() {
    for source in [
        "(object?.method)();",
        "(object?.method)?.();",
        "(object?.tag)`text`;",
        "delete object?.field;",
        "(object?.method as any)();",
        "delete (object?.field!);",
    ] {
        let analysis =
            Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Optional])
                .unwrap();
        assert!(
            analysis
                .switched(source)
                .unwrap_err()
                .contains("optional chains"),
            "{source}"
        );
        for id in 0..analysis.count() {
            Analysis::inspect("mutant.ts", &analysis.replace(source, id).unwrap()).unwrap();
        }
    }
}

#[test]
fn equivalent_declarations_bind_one_named_replacement_at_one_site() {
    let source = "export function f(row: {c: number | null}, a: number, b: number, o?: {x: number, m(): void}, k?: number[]) {
  const c = row.c /* seshat-equivalent ?? -> ||: c is 1-5 or null */ ?? undefined;
  const lt = a < b && a /* seshat-equivalent < -> >=: second site only */ < b;
  const both = a /* seshat-equivalent <= -> <: r1 */
    /* seshat-equivalent <= -> >: r2 */ <= b;
  const sum = a /* seshat-equivalent + -> -: b is 0 */ + b;
  const flag = /* seshat-equivalent true -> false: unused */ true;
  const not = /* seshat-equivalent ! -> \"\": already boolean */ !lt;
  const either = lt /* seshat-equivalent || -> &&: same here */ || not;
  const x = o/* seshat-equivalent ?. -> .: o is set */?.x;
  const first = k /* seshat-equivalent ?. -> \"\": k is set */ ?.[0];
  /* seshat-equivalent expression-statement -> ;: no effect */ o?.m();
  if (a === b) {
    /* seshat-equivalent return -> ;: last statement */ return;
  }
  return [c, both, sum, flag, either, x, first];
}
";
    let analysis = Analysis::inspect("source.ts", source).unwrap();
    let declared: Vec<_> = analysis
        .equivalences
        .iter()
        .map(|declaration| {
            let id = declaration.local_id.unwrap();
            let mutant = &analysis.json()["mutants"][id];
            assert_eq!(mutant["original"], declaration.original);
            assert_eq!(mutant["replacement"], declaration.replacement);
            assert_eq!(mutant["offset"], declaration.offset);
            assert_eq!(
                &source[declaration.start as usize..declaration.start as usize + 2],
                "/*"
            );
            assert_eq!(
                &source[declaration.end as usize - 2..declaration.end as usize],
                "*/"
            );
            (
                declaration.original,
                declaration.replacement,
                declaration.reason.as_str(),
            )
        })
        .collect();
    assert_eq!(
        declared,
        [
            ("??", "||", "c is 1-5 or null"),
            ("<", ">=", "second site only"),
            ("<=", "<", "r1"),
            ("<=", ">", "r2"),
            ("+", "-", "b is 0"),
            ("true", "false", "unused"),
            ("!", "", "already boolean"),
            ("||", "&&", "same here"),
            ("?.", ".", "o is set"),
            ("?.", "", "k is set"),
            ("expression-statement", ";", "no effect"),
            ("return", ";", "last statement"),
        ]
    );
    // The first `<` and its other replacement stay undeclared.
    let comparisons: Vec<_> = analysis.json()["mutants"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|mutant| mutant["original"] == "<")
        .map(|mutant| {
            analysis.equivalences.iter().any(|declaration| {
                declaration.local_id == mutant["id"].as_u64().map(|id| id as usize)
            })
        })
        .collect();
    assert_eq!(comparisons, [false, false, false, true]);
    // Declarations sit in operator gaps, so every rendering must still parse.
    let parses = |text: &str| {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, text, SourceType::ts()).parse();
        !parsed.panicked && parsed.diagnostics.is_empty()
    };
    for id in 0..analysis.count() {
        assert!(
            parses(&analysis.replace(source, id).unwrap()),
            "mutant {id}"
        );
    }
    assert!(parses(&analysis.switched(source).unwrap()));
}

#[test]
fn equivalent_declarations_for_disabled_families_are_inactive_but_still_checked() {
    let source = "export const f = (a: number, v: number | null) => a /* seshat-equivalent < -> <=: r */ < 1 && (v /* seshat-equivalent ?? -> ||: r */ ?? 2);";
    let analysis =
        Analysis::inspect_with_operators("source.ts", source, &[MutationOperator::Comparison])
            .unwrap();
    let ids: Vec<_> = analysis.equivalences.iter().map(|d| d.local_id).collect();
    assert_eq!(ids, [Some(0), None]);
    assert_eq!(
        analysis.equivalent_declarations_json()[1]["status"],
        "inactive"
    );
    assert_eq!(
        analysis.equivalent_declarations_json()[0]["status"],
        "unresolved"
    );
    let wrong = source.replace("?? -> ||", "?? -> &&");
    let error = Analysis::inspect_declared("source.ts", &wrong, &[MutationOperator::Comparison])
        .err()
        .unwrap();
    assert!(
        error.contains("no eligible \"??\" -> \"&&\" mutant"),
        "{error}"
    );
}

#[test]
fn invalid_equivalent_declarations_are_input_errors() {
    for (source, expected) in [
        (
            "const x = 1 /* seshat-equivalent + -> -: */ + 2;",
            "expected /*",
        ),
        (
            "const x = 1 /* seshat-equivalent + to -: r */ + 2;",
            "expected /*",
        ),
        (
            "const x = 1 /* seshat-equivalent+ -> -: r */ + 2;",
            "expected /*",
        ),
        (
            "const x = 1 /* seshat-equivalent + -> - r */ + 2;",
            "expected /*",
        ),
        (
            "const x = 1 // seshat-equivalent + -> -: r\n + 2;",
            "use a block comment",
        ),
        (
            "const x = 1 /* seshat-equivalent + -> -: r */ /* seshat-equivalent + -> -: s */ + 2;",
            "duplicates",
        ),
        (
            "const x = 1 /* seshat-equivalent + -> *: r */ + 2;",
            "no eligible",
        ),
        (
            "const x = 1 /* seshat-equivalent - -> +: r */ + 2;",
            "no eligible",
        ),
        (
            "const x = /* seshat-equivalent + -> -: r */ 1 + 2;",
            "no eligible",
        ),
        (
            "const x = 1 /* seshat-equivalent + -> -: r */ /* other */ + 2;",
            "no eligible",
        ),
        (
            "/* seshat-equivalent + -> -: r */\nconst x = 1;",
            "no eligible",
        ),
        // Statement removal excludes constructors; extreme mutations take no declarations.
        (
            "class C { constructor() { /* seshat-equivalent expression-statement -> ;: r */ work(); } }",
            "no eligible",
        ),
        (
            "function f() /* seshat-equivalent {} -> {}: r */ { work(); }",
            "no eligible",
        ),
        (
            "declare const x: boolean; type T = /* seshat-equivalent true -> false: r */ true;",
            "no eligible",
        ),
    ] {
        assert!(Analysis::inspect("source.ts", source).is_ok(), "{source}");
        let error = Analysis::inspect_declared("source.ts", source, &default_mutation_operators())
            .err()
            .unwrap_or_default();
        assert!(error.contains(expected), "{source}: {error}");
        assert!(
            error.starts_with("seshat-equivalent at byte "),
            "{source}: {error}"
        );
    }
}
