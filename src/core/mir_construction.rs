pub(crate) mod hir_body_lowerer;
pub(crate) mod mir;
pub(crate) mod mir_body_builder;
pub(crate) mod mir_dumper;

use std::sync::Arc;

use crate::core::mir_construction::hir_body_lowerer::HirBodyLowerer;
use crate::core::mir_construction::mir::{MirBody, MirSignature};
use crate::core::semantic_analysis::name_resolution::definition_list::Definition;
use crate::core::semantic_analysis::type_checking::types::TyKind;
use crate::core::semantic_analysis::{body, signature};

#[derive(Clone, Copy, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(crate) enum MirLowerError {
    /// The signature or body has errors, which semantic analysis already reported.
    /// The lowerer only handles error-free HIR.
    HasErrors,
}

/// Returns the MIR signature of `definition`
/// A constant is a function with no parameters, and zero-sized parameters are dropped.
#[salsa::tracked]
pub(crate) fn mir_signature_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Arc<MirSignature<'db>> {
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
            MirSignature {
                parameter_types: parameters
                    .iter()
                    .copied()
                    .filter(|&ty| !ty.is_zero_sized(db))
                    .collect(),
                return_type: *r#return,
            }
        }
        Definition::Constant(_) => MirSignature {
            parameter_types: Box::new([]),
            return_type: signature_type,
        },
    })
}

/// Returns the MIR of `definition`'s body.
#[salsa::tracked]
pub(crate) fn mir_body_of<'db>(
    db: &'db dyn crate::Db,
    definition: Definition<'db>,
) -> Result<Arc<MirBody<'db>>, MirLowerError> {
    let signature_type = *signature::type_of(db, definition);
    let semantics = body::semantics_of(db, definition);
    if signature_type.is_poisoned(db) || semantics.has_errors(db) {
        return Err(MirLowerError::HasErrors);
    }
    let hir = body::hir_of(db, definition);
    Ok(Arc::new(HirBodyLowerer::new(db, hir, semantics).lower()))
}
