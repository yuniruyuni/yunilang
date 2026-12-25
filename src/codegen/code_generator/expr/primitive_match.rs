//! プリミティブ型のパターンマッチング

use crate::ast::*;
use crate::error::{CodegenError, YuniError, YuniResult};
use inkwell::values::BasicValueEnum;

use crate::codegen::code_generator::CodeGenerator;

impl<'ctx> CodeGenerator<'ctx> {
    /// 各パターンとガードを宣言順に試し、成功した枝の値だけを合流させる。
    pub(super) fn compile_primitive_match(
        &mut self,
        value: BasicValueEnum<'ctx>,
        ty: Type,
        expr: &MatchExpr,
    ) -> YuniResult<BasicValueEnum<'ctx>> {
        let function = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| {
                YuniError::Codegen(CodegenError::Internal {
                    message: "match の生成先がありません".into(),
                })
            })?;
        let end = self.context.append_basic_block(function, "match.end");
        let mut incoming = Vec::new();
        for arm in &expr.arms {
            let next = self.context.append_basic_block(function, "match.next");
            let body = self.context.append_basic_block(function, "match.arm");
            let condition = match (&arm.pattern, value) {
                (Pattern::Literal(LiteralPattern::Integer(n)), BasicValueEnum::IntValue(v))
                    if ty != Type::Bool =>
                {
                    Some(self.builder.build_int_compare(
                        inkwell::IntPredicate::EQ,
                        v,
                        v.get_type().const_int(*n as u64, *n < 0),
                        "eq",
                    )?)
                }
                (Pattern::Literal(LiteralPattern::Bool(b)), BasicValueEnum::IntValue(v))
                    if ty == Type::Bool =>
                {
                    Some(if *b {
                        v
                    } else {
                        self.builder.build_not(v, "not")?
                    })
                }
                (Pattern::Literal(LiteralPattern::String(s)), _) if ty == Type::String => {
                    let lit = self.compile_string_literal(&StringLit {
                        value: s.clone(),
                        span: expr.span,
                    })?;
                    let eq = self
                        .runtime_manager
                        .get_function("yuni_string_eq")
                        .ok_or_else(|| {
                            YuniError::Codegen(CodegenError::Undefined {
                                name: "yuni_string_eq".into(),
                                span: expr.span,
                            })
                        })?;
                    Some(
                        self.builder
                            .build_call(eq, &[value.into(), lit.into()], "eq")?
                            .try_as_basic_value()
                            .basic()
                            .unwrap()
                            .into_int_value(),
                    )
                }
                (Pattern::Wildcard | Pattern::Identifier(..), _) => None,
                _ => {
                    return Err(YuniError::Codegen(CodegenError::InvalidType {
                        message: "パターンと対象の型が一致しません".into(),
                        span: expr.span,
                    }))
                }
            };
            if let Some(test) = condition {
                self.builder.build_conditional_branch(test, body, next)?;
            } else {
                self.builder.build_unconditional_branch(body)?;
            }
            self.builder.position_at_end(body);
            self.scope_manager.push_scope();
            let result = (|| {
                if let Pattern::Identifier(name, mutable) = &arm.pattern {
                    let ptr = self.create_entry_block_alloca(name, &ty)?;
                    self.builder.build_store(ptr, value)?;
                    self.scope_manager
                        .define_variable(name.clone(), ptr, ty.clone(), *mutable);
                }
                if let Some(guard) = &arm.guard {
                    let test = self.compile_expression(guard)?.into_int_value();
                    let pass = self.context.append_basic_block(function, "match.pass");
                    self.builder.build_conditional_branch(test, pass, next)?;
                    self.builder.position_at_end(pass);
                }
                self.compile_expression(&arm.expr)
            })();
            self.scope_manager.pop_scope();
            let result = result?;
            if !self.current_block_has_terminator() {
                incoming.push((result, self.builder.get_insert_block().unwrap()));
                self.builder.build_unconditional_branch(end)?;
            }
            self.builder.position_at_end(next);
        }
        self.compile_panic("一致するパターンがありません")?;
        self.builder.position_at_end(end);
        let result_type = incoming
            .first()
            .ok_or_else(|| {
                YuniError::Codegen(CodegenError::InvalidType {
                    message: "match に分岐がありません".into(),
                    span: expr.span,
                })
            })?
            .0
            .get_type();
        let phi = self.builder.build_phi(result_type, "match.result")?;
        for (result, block) in incoming {
            if result.get_type() != result_type {
                return Err(YuniError::Codegen(CodegenError::InvalidType {
                    message: "match の分岐の型が一致しません".into(),
                    span: expr.span,
                }));
            }
            phi.add_incoming(&[(&result, block)]);
        }
        Ok(phi.as_basic_value())
    }

    /// パニックを生成
    pub fn compile_panic(&mut self, message: &str) -> YuniResult<()> {
        let panic_msg = self
            .builder
            .build_global_string_ptr(message, "panic_msg")?
            .as_pointer_value();

        // yuni_panic関数を呼び出し
        let panic_fn = self
            .runtime_manager
            .get_function("yuni_panic")
            .ok_or_else(|| {
                YuniError::Codegen(CodegenError::Undefined {
                    name: "yuni_panic".to_string(),
                    span: Span::dummy(),
                })
            })?;

        self.builder
            .build_call(panic_fn, &[panic_msg.into()], "panic_call")?;
        self.builder.build_unreachable()?;

        Ok(())
    }
}
