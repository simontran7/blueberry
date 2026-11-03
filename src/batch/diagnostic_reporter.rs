use std::path::Path;

use ariadne::{Color, Label, Report, ReportKind, Source};
use blueberry::core::compiler::{Compiler, Diagnostic, LabelKind, SourceFileKey};

pub(crate) struct DiagnosticReporter<'a, 'db> {
    compiler: &'a Compiler<'db>,
    files: Vec<(SourceFileKey, String)>,
}

pub(crate) enum Stage {
    Lexical,
    Syntax,
    Semantic,
}

impl<'a, 'db> DiagnosticReporter<'a, 'db> {
    /// Creates a reporter for `entry_file` and every file it imports, each named by its path
    /// relative to `project_root`.
    pub(crate) fn new(
        compiler: &'a Compiler<'db>,
        project_root: &Path,
        entry_file: SourceFileKey,
    ) -> Self {
        let mut files = Vec::new();
        for file in compiler.reachable_files_from(entry_file) {
            let name = compiler
                .path(file)
                .strip_prefix(project_root)
                .unwrap()
                .with_extension("");
            files.push((file, name.to_string_lossy().into_owned()));
        }

        Self { compiler, files }
    }

    pub(crate) fn report(&self, stage: Stage) -> bool {
        let mut has_diagnostics = false;

        for (file, name) in &self.files {
            let diagnostics = match stage {
                Stage::Lexical => self.compiler.lexical_diagnostics(*file),
                Stage::Syntax => self.compiler.syntax_diagnostics(*file),
                Stage::Semantic => self.compiler.semantic_diagnostics(*file),
            };

            if !diagnostics.is_empty() {
                has_diagnostics = true;
            }
            self.report_diagnostics(diagnostics, *file, name);
        }

        has_diagnostics
    }

    fn report_diagnostics(
        &self,
        diagnostics: Vec<Diagnostic>,
        file: SourceFileKey,
        filename: &str,
    ) {
        // split into lines once per file, not once per diagnostic
        let mut cache = (filename, Source::from(self.compiler.contents(file)));

        for diagnostic in diagnostics {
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
                let mut ariadne_label =
                    Label::new((filename, label.range.into())).with_color(color);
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

            report.finish().eprint(&mut cache).unwrap();
        }
    }
}
