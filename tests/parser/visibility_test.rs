//! 可視性修飾子のパーサーテスト

use super::*;

#[test]
fn test_visibility_modifiers() {
    // 公開関数のテスト
    let source = r#"
    package main
    
    pub fn public_function() {
    }
    
    fn private_function() {
    }
    "#;
    
    let ast = assert_parse_success(source);
    assert_eq!(ast.items.len(), 2);
    
    if let Item::Function(ref func) = ast.items[0] {
        assert_eq!(func.name, "public_function");
        assert!(func.is_public);
    } else {
        panic!("Expected function");
    }
    
    if let Item::Function(ref func) = ast.items[1] {
        assert_eq!(func.name, "private_function");
        assert!(!func.is_public);
    } else {
        panic!("Expected function");
    }
}

#[test]
fn test_visibility_modifiers_on_methods() {
    // 公開メソッドのテスト
    let source = r#"
package main

type Point struct {
    x: i32,
    y: i32
}

pub fn (p1: &Point) add(p2: &Point): Point {
    return Point { x: p1.x + p2.x, y: p1.y + p2.y };
}

fn (p: &Point) private_method() {
}
"#;
    
    let ast = assert_parse_success(source);
    assert_eq!(ast.items.len(), 3);
    
    // メソッドのレシーバーは通常の引数とは別に保持される。
    let Item::Method(add) = &ast.items[1] else {
        panic!("公開メソッドが必要です");
    };
    assert_eq!(add.name, "add");
    assert!(add.is_public);
    assert_eq!(add.receiver.name.as_deref(), Some("p1"));
    assert_eq!(add.params.len(), 1);
    assert_eq!(add.params[0].name, "p2");

    let Item::Method(private) = &ast.items[2] else {
        panic!("非公開メソッドが必要です");
    };
    assert_eq!(private.name, "private_method");
    assert!(!private.is_public);
    assert_eq!(private.receiver.name.as_deref(), Some("p"));
    assert!(private.params.is_empty());
}

#[test]
fn test_visibility_modifiers_errors() {
    // 構造体に可視性修飾子を付けるとエラー
    assert_parse_error("package main\npub type Point struct { x: i32, }");
    
    // enumに可視性修飾子を付けるとエラー
    assert_parse_error("package main\npub type Option enum { Some, None }");
    
    // 型定義に可視性修飾子を付けるとエラー
    assert_parse_error("package main\npub type MyInt = i32;");
}