use ariadne::{Color, Label, Report, ReportKind, Source};
use blueberry::core::compiler::{Diagnostic, LabelKind};

pub(crate) fn render_diagnostic(diagnostic: Diagnostic, filename: &str, source: &str) {
    let mut report = Report::build(
        ReportKind::Error,
        filename,
        usize::from(diagnostic.range.start()),
    )
    .with_code(diagnostic.code)
    .with_message(diagnostic.message);

    for label in diagnostic.labels {
        let color = match label.kind {
            LabelKind::Primary => Color::Red,
            LabelKind::Secondary => Color::Blue,
        };
        let mut ariadne_label = Label::new((filename, label.range.into())).with_color(color);
        if let Some(message) = label.message {
            ariadne_label = ariadne_label.with_message(message);
        }
        report = report.with_label(ariadne_label);
    }

    if let Some(note) = diagnostic.note {
        report = report.with_note(note);
    }
    if let Some(help) = diagnostic.help {
        report = report.with_help(help);
    }

    report
        .finish()
        .eprint((filename, Source::from(source)))
        .unwrap();
}
