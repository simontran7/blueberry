use crate::core::common::diagnostic::{Diagnostic, DiagnosticCode, DiagnosticLabel};
use crate::core::common::text_range::AbsoluteTextRange;

/// A syntax error the parser found, whose range and found text aren't known until the CST is assembled. This is
/// because the parser never sees trivia or the source, so it can't tell where a token is in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnresolvedSyntaxDiagnostic {
    expected: String,
}

impl UnresolvedSyntaxDiagnostic {
    pub(crate) fn new(expected: String) -> Self {
        Self { expected }
    }

    pub(crate) fn resolve(&self, range: AbsoluteTextRange, found: &str) -> Diagnostic {
        let Self { expected } = self;
        Diagnostic::new(
            DiagnosticCode::E0201,
            &format!("expected `{expected}`, found `{found}`"),
            range,
            vec![DiagnosticLabel::primary(
                range,
                format!("expected `{expected}`"),
            )],
        )
    }
}
