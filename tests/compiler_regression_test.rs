//! 構文木から実行結果までを確認する回帰テスト。
use inkwell::{context::Context, OptimizationLevel};
use yunilang::ast::{Item, Type};
use yunilang::{runtime, CodeGenerator, Lexer, Parser, Program, SemanticAnalyzer};

fn parse(source: &str) -> Program {
    Parser::new(Lexer::new(source).collect_tokens())
        .parse()
        .unwrap()
}

fn evaluate(source: &str) -> i32 {
    let program = yunilang::analyzer::monomorphize_program(parse(source)).unwrap();
    SemanticAnalyzer::new().analyze(&program).unwrap();
    let context = Context::create();
    let mut generator = CodeGenerator::new(&context, "regression");
    generator.compile_program(&program).unwrap();
    let module = generator.get_module();
    module.verify().unwrap();
    let engine = module
        .create_jit_execution_engine(OptimizationLevel::None)
        .unwrap();
    for (name, addr) in [
        ("malloc", runtime::yuni_malloc as *const () as usize),
        (
            "yuni_string_eq",
            runtime::yuni_string_eq as *const () as usize,
        ),
        ("yuni_panic", runtime::yuni_panic as *const () as usize),
    ] {
        engine.add_global_mapping(&module.get_function(name).unwrap(), addr);
    }
    // 各入力の run は引数なし、戻り値は i32。エンジンの生存中に実行する。
    unsafe {
        let run = engine
            .get_function::<unsafe extern "C" fn() -> i32>("run")
            .unwrap();
        run.call()
    }
}

#[test]
fn guard_falls_through_and_bindings_are_local() {
    let result = evaluate(
        r#"
        package test
        fn run(): i32 {
            let n = 7;
            let value = match 3 {
                n if n > 3 => 100,
                n if n == 3 => n + 1,
                _ => 0
            };
            return value + n;
        }
    "#,
    );
    assert_eq!(result, 11);
}

#[test]
fn string_match_compares_contents() {
    let result = evaluate(
        r#"
        package test
        fn pick(s: string): i32 {
            return match s { "a" => 1, "ab" => 2, _ => 3 };
        }
        fn run(): i32 { return pick("ab") * 10 + pick("abc"); }
    "#,
    );
    assert_eq!(result, 23);
}

#[test]
fn receiver_and_reinitialized_value() {
    let result = evaluate(
        r#"
        package test
        struct Point { x: i32 }
        fn (p: &Point) sum(other: &Point): i32 { return p.x + other.x; }
        fn inc(p: Point): Point { return Point { x: p.x + 1 }; }
        fn run(): i32 {
            let mut a = Point { x: 4 };
            let b = Point { x: 2 };
            a = inc(a);
            return a.sum(&b);
        }
    "#,
    );
    assert_eq!(result, 7);
}

#[test]
fn repeat_update_break_and_local_struct() {
    let result = evaluate(
        r#"
        package test
        fn run(): i32 {
            struct Total { n: i32 }
            let mut t = Total { n: 0 };
            let a = [3; 4];
            for let mut i = 0; i < 4; i = i + 1 {
                t.n = t.n + a[i];
            }
            for { t.n = t.n + 1; break; }
            return t.n;
        }
    "#,
    );
    assert_eq!(result, 13);
}

#[test]
fn type_parameters_end_at_declaration_boundary() {
    let program = parse("package test struct Pair<T> { x: [T] } fn other(x: T) {}");
    let Item::Function(other) = &program.items[1] else {
        panic!()
    };
    assert_eq!(other.params[0].ty, Type::UserDefined("T".into()));
    assert!(SemanticAnalyzer::new().analyze(&program).is_err());
}

#[test]
fn specialized_signatures_and_lifetime_sources() {
    let program = parse(
        r#"
        package test
        fn id<T>(x: T): T { return x; }
        fn choose(a: &String, b: &String): (out: &String)
            lives out = a | b, a = b { return a; }
        fn main() { let n = id(1); let s = id("x"); let m = id(2); }
    "#,
    );
    let Item::Function(choose) = &program.items[1] else {
        panic!()
    };
    let constraints = &choose.lives_clause.as_ref().unwrap().constraints;
    assert_eq!(constraints.len(), 2);
    assert_eq!(constraints[0].target, "out");
    assert_eq!(constraints[0].sources, ["a", "b"]);
    assert_eq!(constraints[1].sources, ["b"]);

    let specialized = yunilang::analyzer::monomorphize_program(program).unwrap();
    let types: Vec<_> = specialized
        .items
        .iter()
        .filter_map(|item| {
            let Item::Function(f) = item else { return None };
            if f.params.len() != 1 {
                return None;
            }
            assert!(f.type_params.is_empty());
            assert_eq!(f.return_type.as_deref(), Some(&f.params[0].ty));
            Some(f.params[0].ty.clone())
        })
        .collect();
    assert_eq!(types.len(), 2);
    assert!(types.contains(&Type::I32) && types.contains(&Type::String));
}

#[test]
fn invalid_scopes_and_guards_are_rejected() {
    for source in [
        "package test fn f() { break; }",
        "package test fn f(): i32 { return match 1 { n if n > 0 => n }; }",
        "package test fn f(): i32 { return match 1 { n if 1 => n, _ => 0 }; }",
        "package test fn f() { struct A { n: i32 } } fn g() { let a = A { n: 1 }; }",
        "package test fn f() { if true { struct A { n: i32 } } let a = A { n: 1 }; }",
        "package test enum Result { A } enum Result { B }",
    ] {
        assert!(
            SemanticAnalyzer::new().analyze(&parse(source)).is_err(),
            "{source}"
        );
    }
}
