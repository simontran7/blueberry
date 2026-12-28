use crate::core::common::diagnostic::{Diagnostic, DiagnosticCode, DiagnosticLabel};
use crate::core::common::text_range::{AbsoluteTextRange, TextLength};
use crate::core::semantic_analysis::ast_lowering::nodes::{
    self, ExpressionHandle, TypeExpressionHandle,
};
use crate::core::semantic_analysis::body;
use crate::core::semantic_analysis::keys::FunctionKey;
use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
use crate::core::semantic_analysis::name_resolution::resolver::{Resolution, ResolveError};
use crate::core::semantic_analysis::type_checking::inference_table::VariableOrigin;
use crate::core::semantic_analysis::type_checking::types::{Ty, TyKind};
use crate::core::syntactic_analysis::cst::ast::AstNode;

#[derive(Debug, Clone, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) enum UnresolvedSemanticDiagnostic<'db> {
    TypeMismatch {
        expression_handle: ExpressionHandle,
        expected: Ty<'db>,
        found: Ty<'db>,
        cause: TypeMismatchCause,
    },
    ReturnWithoutValue {
        expression_handle: ExpressionHandle,
        expected: Ty<'db>,
    },
    UnresolvedPath {
        expression_handle: ExpressionHandle,
        error: ResolveError<'db>,
    },
    ExpectedValueFoundModule {
        expression_handle: ExpressionHandle,
    },
    UnknownType {
        type_expression_handle: TypeExpressionHandle,
    },
    UnknownField {
        expression_handle: ExpressionHandle,
        ty: Ty<'db>,
        is_primitive: bool,
    },
    ExpectedFunction {
        call_handle: ExpressionHandle,
        found: Ty<'db>,
    },
    MismatchedArgumentCount {
        call_handle: ExpressionHandle,
        function: Option<FunctionKey<'db>>,
        parameters: Box<[Ty<'db>]>,
    },
    UnaryOperatorCannotBeApplied {
        expression_handle: ExpressionHandle,
        operator: nodes::UnaryOperator,
        found: Ty<'db>,
        is_unsigned: bool,
    },
    BinaryOperatorCannotBeApplied {
        expression_handle: ExpressionHandle,
        operator: nodes::BinaryOperator,
        lhs: Ty<'db>,
        rhs: Ty<'db>,
    },
    InvalidAssignmentTarget {
        assignment_handle: ExpressionHandle,
        target_handle: ExpressionHandle,
    },
    BreakOutsideOfLoop {
        expression_handle: ExpressionHandle,
    },
    ContinueOutsideOfLoop {
        expression_handle: ExpressionHandle,
    },
    BreakWithValueFromWhile {
        expression_handle: ExpressionHandle,
    },
    ReturnOutsideFunction {
        expression_handle: ExpressionHandle,
    },
    TypeMustBeKnown {
        expression_handle: ExpressionHandle,
        origin: VariableOrigin,
    },
    LiteralOutOfRange {
        expression_handle: ExpressionHandle,
        ty: Ty<'db>,
        suggested_ty: Option<Ty<'db>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) enum TypeMismatchCause {
    General,
    ReturnValue,
    ImplicitUnitReturn,
    IfElse {
        then_branch_handle: ExpressionHandle,
    },
    IfWithoutElse,
}

impl<'db> UnresolvedSemanticDiagnostic<'db> {
    pub(crate) fn resolve(
        &self,
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> Diagnostic {
        let body = body::hir_of(db, definition);
        let ranges = body::ranges_of(db, definition);
        let semantics = body::semantics_of(db, definition);
        let anchor = definition.anchor(db);

        match self {
            Self::TypeMismatch {
                expression_handle,
                expected,
                found,
                cause,
            } => {
                let kinds = (expected.kind(db), found.kind(db));
                let expected = expected.display(db);
                let found = found.display(db);
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                match *cause {
                    TypeMismatchCause::ImplicitUnitReturn => {
                        let Definition::Function(key) = definition else {
                            unreachable!("only a function's body has an implicit return")
                        };
                        let node = key.to_ast_node(db);
                        let return_type_range =
                            node.return_type_annotation().unwrap().red().range();
                        Diagnostic::new(
                            DiagnosticCode::E0401,
                            "mismatched types",
                            return_type_range,
                            vec![
                                DiagnosticLabel::primary(
                                    return_type_range,
                                    format!("expected `{expected}`, found `()`"),
                                ),
                                DiagnosticLabel::secondary(
                                    // a definition without a name is never collected
                                    node.name().unwrap().range(),
                                    "implicitly returns `()` as its body has no tail or `return` expression",
                                ),
                            ],
                        )
                    }
                    TypeMismatchCause::IfElse { then_branch_handle } => {
                        let mut then_value_handle = then_branch_handle;
                        while let nodes::Expression::Block {
                            tail_handle: Some(tail_handle),
                            ..
                        } = body.store().expression(then_value_handle)
                        {
                            then_value_handle = *tail_handle;
                        }

                        let mut else_value_handle = *expression_handle;
                        while let nodes::Expression::Block {
                            tail_handle: Some(tail_handle),
                            ..
                        } = body.store().expression(else_value_handle)
                        {
                            else_value_handle = *tail_handle;
                        }

                        let then_range =
                            ranges.expression_absolute_range(then_value_handle, anchor);
                        let else_range =
                            ranges.expression_absolute_range(else_value_handle, anchor);

                        Diagnostic::new(
                            DiagnosticCode::E0401,
                            "`if` and `else` have incompatible types",
                            else_range,
                            vec![
                                DiagnosticLabel::secondary(then_range, "expected because of this"),
                                DiagnosticLabel::primary(
                                    else_range,
                                    format!("expected `{expected}`, found `{found}`"),
                                ),
                            ],
                        )
                    }
                    TypeMismatchCause::IfWithoutElse => Diagnostic::new(
                        DiagnosticCode::E0402,
                        "`if` may be missing an `else` clause",
                        range,
                        vec![DiagnosticLabel::primary(
                            range,
                            format!("expected `{expected}`, found `()`"),
                        )],
                    )
                    .with_note("`if` expressions without `else` evaluate to `()`")
                    .with_help(
                        "consider adding an `else` block that evaluates to the expected type",
                    ),
                    TypeMismatchCause::General | TypeMismatchCause::ReturnValue => {
                        let mut diagnostic = Diagnostic::new(
                            DiagnosticCode::E0401,
                            "mismatched types",
                            range,
                            Vec::new(),
                        );

                        // we report the lengths rather than the two types, because the difference
                        // is easier to see
                        if let (TyKind::Tuple(expected_elements), TyKind::Tuple(found_elements)) =
                            kinds
                            && expected_elements.len() != found_elements.len()
                        {
                            let expected_length = expected_elements.len();
                            let found_length = found_elements.len();
                            diagnostic.labels.push(DiagnosticLabel::primary(
                                range,
                                format!(
                                    "expected a tuple with {expected_length} element{}, found one with \
                                     {found_length} element{}",
                                    if expected_length == 1 { "" } else { "s" },
                                    if found_length == 1 { "" } else { "s" },
                                ),
                            ));

                            diagnostic.note = Some(format!(
                                "expected tuple `{expected}`, found tuple `{found}`"
                            ));
                        } else {
                            diagnostic.labels.push(DiagnosticLabel::primary(
                                range,
                                format!("expected `{expected}`, found `{found}`"),
                            ));
                        }

                        if *cause == TypeMismatchCause::ReturnValue
                            && let Definition::Function(key) = definition
                            && let Some(annotation) = key.to_ast_node(db).return_type_annotation()
                        {
                            diagnostic.labels.push(DiagnosticLabel::secondary(
                                annotation.red().range(),
                                format!("expected `{expected}` because of return type"),
                            ));
                        }

                        diagnostic
                    }
                }
            }
            Self::ReturnWithoutValue {
                expression_handle,
                expected,
            } => {
                let Definition::Function(key) = definition else {
                    unreachable!("only a function's body can have a `return`")
                };

                let expected = expected.display(db);
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                let return_type_range = key
                    .to_ast_node(db)
                    .return_type_annotation()
                    .unwrap()
                    .red()
                    .range();

                Diagnostic::new(
                    DiagnosticCode::E0403,
                    "`return;` in a function whose return type is not `()`",
                    range,
                    vec![
                        DiagnosticLabel::primary(
                            range,
                            format!("expected `{expected}`, found `()`"),
                        ),
                        DiagnosticLabel::secondary(
                            return_type_range,
                            format!("expected `{expected}` because of return type"),
                        ),
                    ],
                )
            }
            Self::UnresolvedPath {
                expression_handle,
                error,
            } => {
                let nodes::Expression::Path(path) = body.store().expression(*expression_handle)
                else {
                    unreachable!("reported on paths")
                };

                let segments = path.segments(db);
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                match *error {
                    ResolveError::Unresolved { .. } if segments.len() == 1 => {
                        let name = segments[0].text(db).to_string();
                        Diagnostic::new(
                            DiagnosticCode::E0305,
                            &format!("cannot find `{name}` in this scope"),
                            range,
                            vec![DiagnosticLabel::primary(range, "not found in this scope")],
                        )
                    }
                    ResolveError::Unresolved { segment_index } => {
                        let name = segments[segment_index].text(db).to_string();
                        let message = format!("use of unresolved module `{name}`");
                        Diagnostic::new(
                            DiagnosticCode::E0307,
                            &format!("failed to resolve: {message}"),
                            range,
                            vec![DiagnosticLabel::primary(range, message)],
                        )
                    }
                    ResolveError::MissingFromModule { segment_index } => {
                        let name = segments[segment_index].text(db).to_string();
                        let module = segments[segment_index - 1].text(db).to_string();
                        Diagnostic::new(
                            DiagnosticCode::E0305,
                            &format!("cannot find `{name}` in module `{module}`"),
                            range,
                            vec![DiagnosticLabel::primary(
                                range,
                                format!("not found in `{module}`"),
                            )],
                        )
                    }
                    ResolveError::NotAModule {
                        segment_index,
                        found,
                    } => {
                        let name = segments[segment_index].text(db).to_string();
                        let kind = match found {
                            Resolution::Local(_) => "a local variable",
                            Resolution::Function(_) => "a function",
                            Resolution::Constant(_) => "a constant",
                            Resolution::Module(_) | Resolution::Error => {
                                unreachable!("a module, or a failed import, can be qualified")
                            }
                        };
                        let message = format!("`{name}` is not a module, but {kind}");
                        Diagnostic::new(
                            DiagnosticCode::E0307,
                            &format!("failed to resolve: {message}"),
                            range,
                            vec![DiagnosticLabel::primary(range, message)],
                        )
                    }
                }
            }
            Self::ExpectedValueFoundModule { expression_handle } => {
                let nodes::Expression::Path(path) = body.store().expression(*expression_handle)
                else {
                    unreachable!("reported on paths")
                };

                let name = path.display(db).to_string();

                // a module was used as a callee instead of a function
                let mut kind = "value";
                for (_, expression) in body.store().expressions() {
                    if let nodes::Expression::Call { callee_handle, .. } = expression
                        && *callee_handle == *expression_handle
                    {
                        kind = "function";
                    }
                }

                let range = ranges.expression_absolute_range(*expression_handle, anchor);

                Diagnostic::new(
                    DiagnosticCode::E0308,
                    &format!("expected {kind}, found module `{name}`"),
                    range,
                    vec![DiagnosticLabel::primary(range, format!("not a {kind}"))],
                )
            }
            Self::UnknownType {
                type_expression_handle,
            } => {
                let nodes::TypeExpression::Path(path) =
                    body.store().type_expression(*type_expression_handle)
                else {
                    unreachable!("only path type expressions can be unknown")
                };

                let name = path.display(db);
                let range = ranges.type_expression_absolute_range(*type_expression_handle, anchor);

                Diagnostic::new(
                    DiagnosticCode::E0306,
                    &format!("cannot find type `{name}` in this scope"),
                    range,
                    vec![DiagnosticLabel::primary(range, "not found in this scope")],
                )
            }
            Self::UnknownField {
                expression_handle,
                ty,
                is_primitive,
            } => {
                let nodes::Expression::Field {
                    name: Some(name), ..
                } = body.store().expression(*expression_handle)
                else {
                    unreachable!("reported on named fields")
                };

                let name = name.text(db).to_string();

                let end = ranges
                    .expression_absolute_range(*expression_handle, anchor)
                    .end();
                let range = AbsoluteTextRange::new(end - TextLength::new(name.len()), end);

                let ty = ty.display(db);

                if *is_primitive {
                    Diagnostic::new(
                        DiagnosticCode::E0404,
                        &format!("`{ty}` is a primitive type and therefore doesn't have fields"),
                        range,
                        vec![DiagnosticLabel::unlabeled(range)],
                    )
                } else {
                    Diagnostic::new(
                        DiagnosticCode::E0405,
                        &format!("no field `{name}` on type `{ty}`"),
                        range,
                        vec![DiagnosticLabel::primary(range, "unknown field")],
                    )
                }
            }
            Self::ExpectedFunction { call_handle, found } => {
                let nodes::Expression::Call { callee_handle, .. } =
                    body.store().expression(*call_handle)
                else {
                    unreachable!("reported on calls")
                };

                let found = found.display(db);

                let callee = match body.store().expression(*callee_handle) {
                    nodes::Expression::Path(path) => {
                        format!("`{}` has type `{found}`", path.display(db))
                    }
                    _ => format!("this expression has type `{found}`"),
                };

                let call_range = ranges.expression_absolute_range(*call_handle, anchor);

                Diagnostic::new(
                    DiagnosticCode::E0406,
                    &format!("expected function, found `{found}`"),
                    call_range,
                    vec![
                        DiagnosticLabel::secondary(
                            ranges.expression_absolute_range(*callee_handle, anchor),
                            callee,
                        ),
                        DiagnosticLabel::primary(call_range, "only functions can be called"),
                    ],
                )
            }
            Self::MismatchedArgumentCount {
                call_handle,
                function,
                parameters,
            } => {
                let nodes::Expression::Call {
                    callee_handle,
                    argument_run,
                } = body.store().expression(*call_handle)
                else {
                    unreachable!("reported on calls")
                };

                let argument_handles = body.store().expression_handles(*argument_run);
                let callee_range = ranges.expression_absolute_range(*callee_handle, anchor);
                let mut labels = vec![DiagnosticLabel::unlabeled(callee_range)];
                if parameters.len() < argument_handles.len() {
                    for (index, &argument_handle) in
                        argument_handles.iter().enumerate().skip(parameters.len())
                    {
                        let ty = semantics.expression_type(argument_handle).display(db);
                        labels.push(DiagnosticLabel::secondary(
                            ranges.expression_absolute_range(argument_handle, anchor),
                            format!("unexpected argument #{} of type `{ty}`", index + 1),
                        ));
                    }
                } else {
                    for (index, parameter) in
                        parameters.iter().enumerate().skip(argument_handles.len())
                    {
                        let ty = parameter.display(db);
                        labels.push(DiagnosticLabel::secondary(
                            ranges.expression_absolute_range(*call_handle, anchor),
                            format!("argument #{} of type `{ty}` is missing", index + 1),
                        ));
                    }
                }

                // Only a definition in the same file can be shown alongside the call.
                if let Some(function) = function
                    && function.file(db) == definition.file(db)
                    && let Some(name) = function.to_ast_node(db).name()
                {
                    labels.push(DiagnosticLabel::secondary(
                        name.range(),
                        "function defined here",
                    ));
                }

                let expected = parameters.len();
                let found = argument_handles.len();

                Diagnostic::new(
                    DiagnosticCode::E0407,
                    &format!(
                        "this function takes {expected} argument{} but {found} argument{} {} supplied",
                        if expected == 1 { "" } else { "s" },
                        if found == 1 { "" } else { "s" },
                        if found == 1 { "was" } else { "were" },
                    ),
                    callee_range,
                    labels,
                )
            }
            Self::UnaryOperatorCannotBeApplied {
                expression_handle,
                operator,
                found,
                is_unsigned,
            } => {
                let operator = match operator {
                    nodes::UnaryOperator::Negation => "-",
                    nodes::UnaryOperator::Not => "not",
                };
                let found = found.display(db);
                let range = ranges.expression_absolute_range(*expression_handle, anchor);

                let mut diagnostic = Diagnostic::new(
                    DiagnosticCode::E0408,
                    &format!("cannot apply unary operator `{operator}` to type `{found}`"),
                    range,
                    vec![DiagnosticLabel::primary(
                        range,
                        format!("cannot apply unary operator `{operator}`"),
                    )],
                );

                if *is_unsigned {
                    diagnostic = diagnostic.with_note("unsigned values cannot be negated");
                }

                diagnostic
            }
            Self::BinaryOperatorCannotBeApplied {
                expression_handle,
                operator,
                lhs,
                rhs,
            } => {
                let nodes::Expression::BinaryOperation {
                    lhs_handle,
                    rhs_handle,
                    ..
                } = body.store().expression(*expression_handle)
                else {
                    unreachable!("reported on binary operations")
                };

                let lhs = lhs.display(db).to_string();
                let rhs = rhs.display(db).to_string();
                let range = ranges.expression_absolute_range(*expression_handle, anchor);

                let message = match operator {
                    nodes::BinaryOperator::Add => format!("cannot add `{rhs}` to `{lhs}`"),
                    nodes::BinaryOperator::Sub => format!("cannot subtract `{rhs}` from `{lhs}`"),
                    nodes::BinaryOperator::Mul => format!("cannot multiply `{lhs}` by `{rhs}`"),
                    nodes::BinaryOperator::Div => format!("cannot divide `{lhs}` by `{rhs}`"),
                    nodes::BinaryOperator::Mod => {
                        format!("cannot calculate the remainder of `{lhs}` divided by `{rhs}`")
                    }
                    nodes::BinaryOperator::Lt
                    | nodes::BinaryOperator::Gt
                    | nodes::BinaryOperator::Le
                    | nodes::BinaryOperator::Ge
                    | nodes::BinaryOperator::Eq
                    | nodes::BinaryOperator::Ne => format!("cannot compare `{lhs}` with `{rhs}`"),
                    nodes::BinaryOperator::And | nodes::BinaryOperator::Or => {
                        unreachable!("`coerce_or_report` reports mismatches for `and` and `or`")
                    }
                };

                Diagnostic::new(
                    DiagnosticCode::E0409,
                    &message,
                    range,
                    vec![
                        DiagnosticLabel::unlabeled(range),
                        DiagnosticLabel::secondary(
                            ranges.expression_absolute_range(*lhs_handle, anchor),
                            lhs,
                        ),
                        DiagnosticLabel::secondary(
                            ranges.expression_absolute_range(*rhs_handle, anchor),
                            rhs,
                        ),
                    ],
                )
            }
            Self::InvalidAssignmentTarget {
                assignment_handle,
                target_handle,
            } => {
                let range = ranges.expression_absolute_range(*assignment_handle, anchor);
                Diagnostic::new(
                    DiagnosticCode::E0412,
                    "invalid left-hand side of assignment",
                    range,
                    vec![
                        DiagnosticLabel::unlabeled(range),
                        DiagnosticLabel::secondary(
                            ranges.expression_absolute_range(*target_handle, anchor),
                            "cannot assign to this expression",
                        ),
                    ],
                )
            }
            Self::BreakOutsideOfLoop { expression_handle } => {
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                Diagnostic::new(
                    DiagnosticCode::E0413,
                    "`break` outside of a loop",
                    range,
                    vec![DiagnosticLabel::primary(
                        range,
                        "cannot `break` outside of a loop",
                    )],
                )
            }
            Self::ContinueOutsideOfLoop { expression_handle } => {
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                Diagnostic::new(
                    DiagnosticCode::E0413,
                    "`continue` outside of a loop",
                    range,
                    vec![DiagnosticLabel::primary(
                        range,
                        "cannot `continue` outside of a loop",
                    )],
                )
            }
            Self::BreakWithValueFromWhile { expression_handle } => {
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                Diagnostic::new(
                    DiagnosticCode::E0414,
                    "`break` with value from a `while` loop",
                    range,
                    vec![DiagnosticLabel::primary(
                        range,
                        "can only break with a value inside `loop`",
                    )],
                )
                .with_help("use `break` on its own without a value inside this `while` loop")
            }
            Self::ReturnOutsideFunction { expression_handle } => {
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                Diagnostic::new(
                    DiagnosticCode::E0415,
                    "return statement outside of function body",
                    range,
                    vec![DiagnosticLabel::unlabeled(range)],
                )
            }
            Self::TypeMustBeKnown {
                expression_handle,
                origin,
            } => {
                let range = ranges.expression_absolute_range(*expression_handle, anchor);
                match origin {
                    VariableOrigin::LocalBinding(binding_handle) => {
                        let name = body.store().local_binding(*binding_handle).name().text(db);
                        let origin_range =
                            ranges.local_binding_absolute_range(*binding_handle, anchor);
                        Diagnostic::new(
                            DiagnosticCode::E0410,
                            "type annotations needed",
                            origin_range,
                            vec![
                                DiagnosticLabel::primary(
                                    origin_range,
                                    format!("consider giving `{name}` an explicit type"),
                                ),
                                DiagnosticLabel::secondary(
                                    range,
                                    "type must be known at this point",
                                ),
                            ],
                        )
                    }
                    VariableOrigin::Expression(origin_handle) => {
                        let origin_range = ranges.expression_absolute_range(*origin_handle, anchor);
                        let mut labels = vec![DiagnosticLabel::primary(
                            range,
                            "type must be known at this point",
                        )];
                        if origin_range != range {
                            labels.push(DiagnosticLabel::secondary(
                                origin_range,
                                "cannot infer the type of this expression",
                            ));
                        }
                        Diagnostic::new(
                            DiagnosticCode::E0410,
                            "type annotations needed",
                            range,
                            labels,
                        )
                    }
                }
            }
            Self::LiteralOutOfRange {
                expression_handle,
                ty,
                suggested_ty,
            } => {
                let value_range = ty.integer_range(db).unwrap();
                let text_range = ranges.expression_absolute_range(*expression_handle, anchor);
                let literal = &definition.file(db).contents(db)[text_range];
                let ty = ty.display(db);

                let mut diagnostic = Diagnostic::new(
                    DiagnosticCode::E0411,
                    &format!("literal out of range for `{ty}`"),
                    text_range,
                    vec![DiagnosticLabel::unlabeled(text_range)],
                )
                .with_note(format!(
                    "the literal `{literal}` does not fit into the type `{ty}` whose range is `{value_range:?}`"
                ));

                if let Some(suggested_ty) = suggested_ty {
                    diagnostic = diagnostic.with_help(format!(
                        "consider using the type `{}` instead",
                        suggested_ty.display(db)
                    ));
                }

                diagnostic
            }
        }
    }
}
