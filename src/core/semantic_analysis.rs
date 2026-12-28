pub(crate) mod ast_lowering;
pub(crate) mod keys;
pub(crate) mod name_resolution;
pub(crate) mod semantic_diagnostic;
pub(crate) mod type_checking;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::core::module_map::{ModuleMap, ModulePath};

use crate::core::semantic_analysis::ast_lowering::nodes;

use crate::core::semantic_analysis::keys::{BlockKey, DefinitionSource, FunctionKey};

use crate::core::semantic_analysis::name_resolution::definition_list::{
    Definition, DefinitionList,
};

use crate::core::common::diagnostic::{Diagnostic, DiagnosticCode, DiagnosticLabel};
use crate::core::semantic_analysis::name_resolution::import_list::ImportList;
use crate::core::semantic_analysis::name_resolution::resolver::Resolution;
use crate::core::semantic_analysis::name_resolution::scope_tree::ScopeTree;
use crate::core::semantic_analysis::type_checking::type_expression_resolution::resolve_type_expression;
use crate::core::semantic_analysis::type_checking::types::{SignedIntTy, Ty, TyKind};
use crate::core::source_file_key::SourceFileKey;
use crate::core::syntactic_analysis::cst::RedNode;
use crate::core::syntactic_analysis::cst::ast::{self, AstNode, File};
use crate::core::syntactic_analysis::cst_of;

// ---- Signatures ----
pub(crate) mod signature {
    use std::sync::Arc;

    use crate::core::semantic_analysis::ast_lowering::ast_signature_lowerer::AstSignatureLowerer;
    use crate::core::semantic_analysis::ast_lowering::nodes::{
        HirNodeRanges, Signature, SignatureKind,
    };
    use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
    use crate::core::semantic_analysis::type_checking::type_expression_resolution::resolve_type_expression;
    use crate::core::semantic_analysis::type_checking::types::Ty;

    /// Returns the type of `definition`, from its signature's annotations alone.
    #[salsa::tracked]
    pub(crate) fn type_of<'db>(db: &'db dyn crate::Db, definition: Definition<'db>) -> Ty<'db> {
        let signature = hir_of(db, definition);
        // the unknown paths are reported by `signature_diagnostics_of`
        let resolve = |annotation_handle| {
            resolve_type_expression(db, signature.store(), annotation_handle).ty
        };
        match signature.kind() {
            SignatureKind::Function(function) => {
                let parameters = function
                    .parameter_annotations()
                    .iter()
                    .map(|&annotation_handle| resolve(annotation_handle))
                    .collect();
                let return_type = function
                    .return_type_annotation()
                    .map_or_else(|| Ty::unit(db), resolve);
                Ty::function(db, parameters, return_type)
            }
            SignatureKind::Constant(constant) => {
                constant.annotation().map_or_else(|| Ty::error(db), resolve)
            }
        }
    }

    /// Returns the HIR of `definition`'s signature.
    #[salsa::tracked]
    pub(crate) fn hir_of<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> Arc<Signature<'db>> {
        hir_and_ranges_of(db, definition).0.clone()
    }

    /// Returns where each node of `definition`'s signature comes from in the text.
    pub(crate) fn ranges_of<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> Arc<HirNodeRanges> {
        hir_and_ranges_of(db, definition).1.clone()
    }

    #[salsa::tracked]
    fn hir_and_ranges_of<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> (Arc<Signature<'db>>, Arc<HirNodeRanges>) {
        let lowerer = AstSignatureLowerer::new(db, definition);
        let (signature, ranges) = match definition {
            Definition::Function(key) => lowerer.lower_function(&key.to_ast_node(db)),
            Definition::Constant(key) => lowerer.lower_constant(&key.to_ast_node(db)),
        };
        (Arc::new(signature), Arc::new(ranges))
    }
}

// ---- Bodies ----
pub(crate) mod body {
    use std::sync::Arc;

    use crate::core::semantic_analysis::ast_lowering::ast_body_lowerer::AstBodyLowerer;
    use crate::core::semantic_analysis::ast_lowering::nodes::{Body, HirNodeRanges};
    use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
    use crate::core::semantic_analysis::type_checking::type_checker::{
        BodySemantics, check_constant, check_function,
    };
    use crate::core::semantic_analysis::{scopes_of, signature};

    /// Returns the types of `definition`'s body: what each name in it refers to, and what type
    /// each expression has.
    #[salsa::tracked]
    pub(crate) fn semantics_of<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> Arc<BodySemantics<'db>> {
        let body = hir_of(db, definition);
        let scopes = scopes_of(db, definition);
        let signature_type = *signature::type_of(db, definition);
        Arc::new(match definition {
            Definition::Function(_) => check_function(db, body, scopes, signature_type),
            Definition::Constant(_) => check_constant(db, body, scopes, signature_type),
        })
    }

    /// Returns the HIR of `definition`'s body.
    #[salsa::tracked]
    pub(crate) fn hir_of<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> Arc<Body<'db>> {
        hir_and_ranges_of(db, definition).0.clone()
    }

    /// Returns where each node of `definition`'s body comes from in the text.
    pub(crate) fn ranges_of<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> Arc<HirNodeRanges> {
        hir_and_ranges_of(db, definition).1.clone()
    }

    #[salsa::tracked]
    fn hir_and_ranges_of<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
    ) -> (Arc<Body<'db>>, Arc<HirNodeRanges>) {
        let lowerer = AstBodyLowerer::new(db, definition.file(db), definition);
        let (body, ranges) = match definition {
            Definition::Function(key) => lowerer.lower_function(&key.to_ast_node(db)),
            Definition::Constant(key) => lowerer.lower_constant(&key.to_ast_node(db)),
        };
        (Arc::new(body), Arc::new(ranges))
    }
}

// ---- Name Collecting ----
#[salsa::tracked]
pub(crate) fn scopes_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Arc<ScopeTree<'db>> {
    Arc::new(ScopeTree::new(
        body::hir_of(db, definition),
        definition.file(db),
        definition.source(db).block(),
    ))
}

#[salsa::tracked]
pub(crate) fn top_level_definitions_of<'db>(
    db: &'db dyn crate::Db,
    file: SourceFileKey,
) -> Arc<DefinitionList<'db>> {
    let root = RedNode::new(cst_of(db, file).clone());
    let root = File::cast(root).unwrap();
    collect_definitions(
        db,
        file,
        DefinitionSource::TopLevel(file),
        root.items().filter_map(|item| match item {
            ast::TopLevelItem::Definition(definition) => Some(definition),
            ast::TopLevelItem::Import(_) => None,
        }),
    )
}

#[salsa::tracked]
pub(crate) fn block_definitions_of<'db>(
    db: &'db dyn crate::Db,
    block: BlockKey<'db>,
) -> Arc<DefinitionList<'db>> {
    collect_definitions(
        db,
        block.file(db),
        DefinitionSource::Block(block),
        block.to_ast_node(db).definitions(),
    )
}

fn collect_definitions<'db>(
    db: &'db dyn crate::Db,
    file: SourceFileKey,
    source: DefinitionSource<'db>,
    definitions: impl Iterator<Item = ast::Definition>,
) -> Arc<DefinitionList<'db>> {
    let mut definition_list = DefinitionList::new();
    for definition in definitions {
        let Some(name) = definition.name() else {
            continue;
        };
        let name = ast_lowering::path_lowering::lower_name(db, &name);
        definition_list.add_definition(db, file, source, name, definition);
    }
    Arc::new(definition_list)
}

/// Returns every definition in `file`, including nested ones, in a depth-first order
///
/// Used for diagnostics and MIR dumping.
pub(crate) fn all_definitions_of<'db>(
    db: &'db dyn crate::Db,
    file: SourceFileKey,
) -> Vec<Definition<'db>> {
    fn visit<'db>(
        db: &'db dyn crate::Db,
        definition: Definition<'db>,
        definitions: &mut Vec<Definition<'db>>,
    ) {
        definitions.push(definition);
        for expression in body::hir_of(db, definition)
            .store()
            .expressions()
            .map(|(_, expression)| expression)
        {
            if let nodes::Expression::Block {
                block_key: Some(block_key),
                ..
            } = expression
            {
                for nested_definition in block_definitions_of(db, *block_key).definitions() {
                    visit(db, *nested_definition, definitions);
                }
            }
        }
    }

    let mut definitions = Vec::new();

    for definition in top_level_definitions_of(db, file).definitions() {
        visit(db, *definition, &mut definitions);
    }

    definitions
}

#[salsa::tracked]
pub(crate) fn imports_of<'db>(db: &'db dyn crate::Db, file: SourceFileKey) -> Arc<ImportList<'db>> {
    let root_node = RedNode::new(cst_of(db, file).clone());
    let root_file = File::cast(root_node).unwrap();

    let mut paths = Vec::new();

    for item in root_file.items() {
        let ast::TopLevelItem::Import(import_declaration) = item else {
            continue;
        };
        let Some(ast_path) = import_declaration.path() else {
            continue;
        };
        if let Some(path) = ast_lowering::path_lowering::lower_path(db, &ast_path) {
            paths.push(path);
        }
    }

    Arc::new(ImportList::new(paths.into_boxed_slice()))
}

/// Takes an import's path and returns that module's [`SourceFileKey`]
#[salsa::tracked]
pub(crate) fn module_of<'db>(
    db: &'db dyn crate::Db,
    path: ast_lowering::nodes::Path<'db>,
) -> Option<SourceFileKey> {
    let modules = ModuleMap::try_get(db)?;
    modules.file(db, &ModulePath::from_import_path(db, path))
}

/// Returns the root file's `main` function, which is the function the program starts with.
pub(crate) fn main_function_of(db: &dyn crate::Db) -> Option<FunctionKey<'_>> {
    let root_file = ModuleMap::try_get(db)?.root_file(db)?;
    top_level_definitions_of(db, root_file)
        .definitions()
        .iter()
        .find_map(|definition| match definition {
            Definition::Function(key) if key.name(db).text(db) == "main" => Some(*key),
            _ => None,
        })
}

// ---- Diagnostics ----
/// Returns every semantic error in `file`, in source order.
pub(crate) fn semantic_diagnostics_of(db: &dyn crate::Db, file: SourceFileKey) -> Vec<Diagnostic> {
    let mut diagnostics = file_diagnostics_of(db, file);
    for definition in all_definitions_of(db, file) {
        diagnostics.extend(signature_diagnostics_of(db, definition).iter().cloned());
        diagnostics.extend(body_diagnostics_of(db, definition).iter().cloned());
        diagnostics.extend(constant_cycle_diagnostic_of(db, definition));
    }
    if let Some(main) = main_function_of(db)
        && main.file(db) == file
    {
        diagnostics.extend(main_diagnostics_of(db, main));
    }
    diagnostics.sort_by_key(|diagnostic| diagnostic.range.start());
    diagnostics
}

#[salsa::tracked]
fn signature_diagnostics_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Arc<[Diagnostic]> {
    // fetch the signature
    let signature = signature::hir_of(db, definition);
    let signature_ranges = signature::ranges_of(db, definition);
    let anchor = definition.anchor(db);

    // report unknown types in the signature
    let mut diagnostics = Vec::new();
    for annotation_handle in signature.annotation_handles() {
        let type_expression = resolve_type_expression(db, signature.store(), annotation_handle);
        for unknown_path in type_expression.unknown_paths {
            let name = unknown_path.path.display(db);
            let range =
                signature_ranges.type_expression_absolute_range(unknown_path.handle, anchor);
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::E0306,
                &format!("cannot find type `{name}` in this scope"),
                range,
                vec![DiagnosticLabel::primary(range, "not found in this scope")],
            ));
        }
    }

    // report parameters that share a name
    let hir = body::hir_of(db, definition);
    let ranges = body::ranges_of(db, definition);
    let mut parameter_names = HashSet::new();
    for &binding_handle in hir.parameters() {
        let name = hir.store().local_binding(binding_handle).name();
        if parameter_names.insert(name) {
            continue;
        }

        let name = name.text(db);
        let range = ranges.local_binding_absolute_range(binding_handle, anchor);
        diagnostics.push(Diagnostic::new(
            DiagnosticCode::E0304,
            &format!("identifier `{name}` is bound more than once in this parameter list"),
            range,
            vec![DiagnosticLabel::primary(
                range,
                "used as parameter more than once",
            )],
        ));
    }

    diagnostics.into()
}

#[salsa::tracked]
fn body_diagnostics_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Arc<[Diagnostic]> {
    let semantics = body::semantics_of(db, definition);
    semantics
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.resolve(db, definition))
        .collect()
}

/// Reports a constant whose value depends on itself (e.g., `const A: I32 = B;` and
/// `const B: I32 = A;`).
fn constant_cycle_diagnostic_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Option<Diagnostic> {
    let Definition::Constant(key) = definition else {
        return None; // functions may be recursive
    };
    if !*depends_on_itself(db, definition) {
        return None;
    }

    let name = definition.name(db).text(db);
    let range = key.to_ast_node(db).name().unwrap().range();
    Some(Diagnostic::new(
        DiagnosticCode::E0416,
        &format!("the value of constant `{name}` depends on itself"),
        range,
        vec![DiagnosticLabel::primary(
            range,
            format!("computing `{name}` requires its own value"),
        )],
    ))
}

/// Returns whether following the constants and functions that `definition`'s body mentions leads
/// back to `definition`.
///
/// It asks itself the same question about each of them. If that leads back to a definition it's
/// still working on, salsa detects the cycle, and every definition in it gets
/// `depends_on_itself_cycle_result` instead.
#[salsa::tracked(cycle_result = depends_on_itself_cycle_result)]
fn depends_on_itself<'db>(db: &'db dyn crate::Db, definition: Definition<'db>) -> bool {
    let semantics = body::semantics_of(db, definition);
    for (expression_handle, _) in body::hir_of(db, definition).store().expressions() {
        let mentioned_definition = match semantics.path_resolution(expression_handle) {
            Some(Resolution::Constant(key)) => Definition::Constant(key),
            Some(Resolution::Function(key)) => Definition::Function(key),
            _ => continue,
        };
        // the answer is about `mentioned_definition`, so it's ignored. Asking is what finds the
        // cycle.
        depends_on_itself(db, mentioned_definition);
    }
    false
}

fn depends_on_itself_cycle_result<'db>(
    _db: &'db dyn crate::Db,
    _id: salsa::Id,
    _definition: Definition<'db>,
) -> bool {
    true
}

/// Reports a `main` that can't start a program, because of its parameters or its return type.
fn main_diagnostics_of<'db>(db: &'db dyn crate::Db, main: FunctionKey<'db>) -> Vec<Diagnostic> {
    let TyKind::Function {
        parameters,
        r#return,
    } = signature::type_of(db, Definition::Function(main)).kind(db)
    else {
        unreachable!("a function's signature type is always a function type");
    };
    let node = main.to_ast_node(db);
    let mut diagnostics = Vec::new();

    if !parameters.is_empty() {
        let range = node.parameter_list().unwrap().red().range();
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::E0417,
                "`main` can't have parameters",
                range,
                vec![DiagnosticLabel::primary(
                    range,
                    "nothing passes arguments to `main`",
                )],
            )
            .with_help("remove the parameters"),
        );
    }

    let can_be_returned = matches!(
        r#return.kind(db),
        TyKind::Signed(SignedIntTy::I32) | TyKind::Bottom | TyKind::Error // an error type is already reported
    ) || *r#return == Ty::unit(db);
    if !can_be_returned {
        let return_type = r#return.display(db);
        let range = node.return_type_annotation().unwrap().red().range();
        diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::E0417,
                &format!("`main` has invalid return type `{return_type}`"),
                range,
                vec![DiagnosticLabel::primary(
                    range,
                    "`main` can only return `()` or `I32`",
                )],
            )
            .with_note("the `I32` that `main` returns is the program's exit code"),
        );
    }

    diagnostics
}

fn file_diagnostics_of(db: &dyn crate::Db, file: SourceFileKey) -> Vec<Diagnostic> {
    let green_root = cst_of(db, file).clone();
    let red_root = RedNode::new(green_root);
    let ast_root = File::cast(red_root).unwrap();

    let mut diagnostics = Vec::new();

    let mut import_ranges = HashMap::new();

    for item in ast_root.items() {
        if let ast::TopLevelItem::Import(import_declaration) = item
            && let Some(ast_path) = import_declaration.path()
            && let Some(hir_path) = ast_lowering::path_lowering::lower_path(db, &ast_path)
        {
            let range = ast_path.red().range();

            // report imports of modules that don't exist or can't be read
            if module_of(db, hir_path).is_none() {
                let module_path = ModulePath::from_import_path(db, hir_path);
                if let Some(read_error) =
                    ModuleMap::try_get(db).and_then(|modules| modules.read_error(db, &module_path))
                {
                    let file_path = module_path.file_path();
                    diagnostics.push(Diagnostic::new(
                        DiagnosticCode::E0309,
                        &format!("couldn't read `{file_path}`: {read_error}"),
                        range,
                        vec![DiagnosticLabel::primary(range, "couldn't read this module")],
                    ));
                } else {
                    let label = match module_path.segments().split_last() {
                        Some((name, [])) => format!("no `{name}` in the root"),
                        Some((name, parent)) => format!("no `{name}` in `{}`", parent.join("::")),
                        None => unreachable!("an import path has at least one segment"),
                    };
                    diagnostics.push(Diagnostic::new(
                        DiagnosticCode::E0301,
                        &format!("unresolved import `{}`", hir_path.display(db)),
                        range,
                        vec![DiagnosticLabel::primary(range, label)],
                    ));
                }
            }

            // report imports that bring the same name into scope
            let name = *hir_path.segments(db).last().unwrap();
            if let Some(previous_range) = import_ranges.insert(name, range) {
                let name = name.text(db);
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::E0302,
                    &format!("the name `{name}` is defined multiple times"),
                    range,
                    vec![
                        DiagnosticLabel::primary(range, format!("`{name}` reimported here")),
                        DiagnosticLabel::secondary(
                            previous_range,
                            format!("previous import of `{name}` here"),
                        ),
                    ],
                ));
            }
        }
    }

    // report definitions in the same scope that share a name
    let mut name_ranges = HashMap::new();

    for definition in all_definitions_of(db, file) {
        let name = definition.name(db);

        let range = match definition {
            Definition::Function(key) => key.to_ast_node(db).name(),
            Definition::Constant(key) => key.to_ast_node(db).name(),
        }
        .unwrap() // a definition without a name is never collected
        .range();

        if let Some(previous_range) = name_ranges.insert((definition.source(db), name), range) {
            let name = name.text(db);
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::E0303,
                &format!("the name `{name}` is defined multiple times"),
                range,
                vec![
                    DiagnosticLabel::primary(range, format!("`{name}` redefined here")),
                    DiagnosticLabel::secondary(
                        previous_range,
                        format!("previous definition of `{name}` here"),
                    ),
                ],
            ));
        }
    }

    diagnostics
}
