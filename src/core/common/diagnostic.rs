use crate::core::common::text_range::AbsoluteTextRange;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub message: String,
    pub range: AbsoluteTextRange,
    pub labels: Vec<DiagnosticLabel>,
    /// Shown after the source snippet as `= note: ...`.
    pub note: Option<String>,
    /// Shown after the source snippet as `= help: ...`.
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
        code: &'static str,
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
