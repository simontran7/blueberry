use std::fmt;

use crate::core::common::text_range::AbsoluteTextRange;

/// Codes are numbered by the compiler stage that reports them:
/// 100s for lexical analysis, 200s for parsing, 300s for name resolution, and 400s for type
/// checking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticCode {
    // lexical analysis
    /// Unknown start of token.
    E0101,

    // parsing
    /// Expected a token, found something else.
    E0201,

    // name resolution
    /// Unresolved import.
    E0301,
    /// Two imports bring the same name into scope.
    E0302,
    /// A name is defined multiple times in the same scope.
    E0303,
    /// A parameter name is bound more than once.
    E0304,
    /// Cannot find a name.
    E0305,
    /// Cannot find a type.
    E0306,
    /// Failed to resolve a path.
    E0307,
    /// Expected a value or function, found a module.
    E0308,
    /// An imported module's file exists but can't be read.
    E0309,

    // type checking
    /// Mismatched types.
    E0401,
    /// `if` may be missing an `else` clause.
    E0402,
    /// `return;` in a function whose return type is not `()`.
    E0403,
    /// Field access on a primitive type.
    E0404,
    /// No such field on a type.
    E0405,
    /// Call of something that is not a function.
    E0406,
    /// Wrong number of arguments.
    E0407,
    /// Unary operator applied to an unsupported type.
    E0408,
    /// Binary operator applied to unsupported types.
    E0409,
    /// Type annotations needed.
    E0410,
    /// Literal out of range for its type.
    E0411,
    /// Invalid left-hand side of an assignment.
    E0412,
    /// `break` or `continue` outside of a loop.
    E0413,
    /// `break` with a value from a `while` loop.
    E0414,
    /// `return` outside of a function body.
    E0415,
    /// A constant's value depends on itself.
    E0416,
    /// `main` has parameters, or a return type that isn't `()` or `I32`.
    E0417,
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub message: String,
    pub range: AbsoluteTextRange,
    pub labels: Vec<DiagnosticLabel>,
    pub note: Option<String>,
    pub help: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticLabel {
    pub range: AbsoluteTextRange,
    pub message: Option<String>,
    pub kind: LabelKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKind {
    Primary,
    Secondary,
}

impl Diagnostic {
    pub(crate) fn new(
        code: DiagnosticCode,
        message: &str,
        range: AbsoluteTextRange,
        labels: Vec<DiagnosticLabel>,
    ) -> Self {
        Self {
            code,
            message: message.to_string(),
            range,
            labels,
            note: None,
            help: None,
        }
    }

    pub(crate) fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub(crate) fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }
}

impl DiagnosticLabel {
    pub(crate) fn primary(range: AbsoluteTextRange, message: impl Into<String>) -> Self {
        Self {
            range,
            message: Some(message.into()),
            kind: LabelKind::Primary,
        }
    }

    pub(crate) fn secondary(range: AbsoluteTextRange, message: impl Into<String>) -> Self {
        Self {
            range,
            message: Some(message.into()),
            kind: LabelKind::Secondary,
        }
    }

    pub(crate) fn unlabeled(range: AbsoluteTextRange) -> Self {
        Self {
            range,
            message: None,
            kind: LabelKind::Primary,
        }
    }
}
