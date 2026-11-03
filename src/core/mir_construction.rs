pub(crate) mod hir_lowerer;
pub(crate) mod mir;
pub(crate) mod mir_body_builder;
pub(crate) mod mir_dumper;
pub(crate) mod ssa_variables;

use std::sync::Arc;

use crate::core::mir_construction::hir_lowerer::HirLowerer;
use crate::core::mir_construction::mir::{MirBody, Signature};
use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
use crate::core::semantic_analysis::type_checking::types::TyKind;
use crate::core::semantic_analysis::{body, signature};

/// Returns the MIR signature of `definition`: a constant is a function with no parameters, and
/// zero-sized parameters are dropped. Codegen can declare every definition from this without
/// lowering any body.
#[salsa::tracked]
pub(crate) fn mir_signature_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Arc<Signature<'db>> {
    let signature_type = *signature::type_of(db, definition);
    Arc::new(match definition {
        Definition::Function(_) => {
            let TyKind::Function {
                parameters,
                r#return,
            } = signature_type.kind(db)
            else {
                unreachable!("a function's signature type is always a function type");
            };
            Signature {
                parameter_types: parameters
                    .iter()
                    .copied()
                    .filter(|&ty| !ty.is_zero_sized(db))
                    .collect(),
                return_type: *r#return,
            }
        }
        Definition::Constant(_) => Signature {
            parameter_types: Box::new([]),
            return_type: signature_type,
        },
    })
}

/// Returns the MIR of `definition`'s body, or `None` if its signature or body has errors.
#[salsa::tracked]
pub(crate) fn mir_body_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Option<Arc<MirBody<'db>>> {
    let signature_type = *signature::type_of(db, definition);
    let semantics = body::semantics_of(db, definition);
    if signature_type.is_poisoned(db) || semantics.has_errors(db) {
        return None;
    }
    let body = body::hir_of(db, definition);
    Some(Arc::new(HirLowerer::new(db, body, semantics).lower_body()))
}
