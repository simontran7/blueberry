pub(crate) mod sink;
mod source;
pub(crate) mod syntax_diagnostic;

use std::cell::Cell;

use crate::core::lexical_analysis::token_stream::{TokenKind, TokenStream};
use crate::core::syntactic_analysis::cst::SyntaxKind;
use crate::core::syntactic_analysis::parser::sink::{Event, Sink};
use crate::core::syntactic_analysis::parser::source::Source;
use crate::core::syntactic_analysis::parser::syntax_diagnostic::UnresolvedSyntaxDiagnostic;

pub(crate) struct Parser {
    cursor: SourceCursor,
    sink: Sink,
    diagnostics: Vec<UnresolvedSyntaxDiagnostic>,
}

struct SourceCursor {
    source: Source,
    index: usize,
    fuel: Cell<usize>,
}

struct OpenMarker {
    index: usize,
    closed: bool,
}

struct ClosedMarker {
    open_index: usize,
}

impl Parser {
    const PARAMETER_LIST_RECOVERY: &'static [TokenKind] =
        &[TokenKind::ThinArrow, TokenKind::OpenBrace, TokenKind::Func];
    const EXPRESSION_STARTERS: &'static [TokenKind] = &[
        TokenKind::Integer,
        TokenKind::True,
        TokenKind::False,
        TokenKind::Identifier,
        TokenKind::OpenParen,
        TokenKind::Minus,
        TokenKind::LogicalNot,
        TokenKind::Loop,
        TokenKind::While,
        TokenKind::If,
        TokenKind::OpenBrace,
        TokenKind::Return,
        TokenKind::Break,
        TokenKind::Continue,
    ];
    const BLOCK_LIKE_EXPRESSION_STARTERS: &'static [TokenKind] = &[
        TokenKind::Loop,
        TokenKind::While,
        TokenKind::If,
        TokenKind::OpenBrace,
    ];
    const MIN_BINDING_POWER: u8 = 0;

    pub(crate) fn new(tokens: &TokenStream) -> Self {
        Self {
            cursor: SourceCursor::new(Source::new(tokens)),
            sink: Sink::new(),
            diagnostics: Vec::new(),
        }
    }

    pub(crate) fn parse(mut self) -> (Sink, Vec<UnresolvedSyntaxDiagnostic>) {
        let marker = self.open();

        while !self.cursor.at_eof() {
            if self.cursor.at(TokenKind::Func) {
                self.parse_function_definition();
            } else if self.cursor.at(TokenKind::Const) {
                self.parse_constant_definition();
            } else if self.cursor.at(TokenKind::Import) {
                self.parse_import_declaration();
            } else {
                self.advance_with_error(&TokenKind::Func.to_string());
            }
        }

        self.close(marker, SyntaxKind::File);

        (self.sink, self.diagnostics)
    }

    fn parse_function_definition(&mut self) {
        assert!(self.cursor.at(TokenKind::Func));
        let marker = self.open();

        self.require(TokenKind::Func);
        self.require(TokenKind::Identifier);
        if self.cursor.at(TokenKind::OpenParen) {
            self.parse_parameter_list();
        } else {
            self.record_diagnostic("parameter list");
        }
        if self.eat(TokenKind::ThinArrow) {
            self.parse_type_expression();
        }
        if self.cursor.at(TokenKind::OpenBrace) {
            self.parse_block();
        } else {
            self.record_diagnostic("function body");
        }

        self.close(marker, SyntaxKind::FunctionDefinition);
    }

    fn parse_import_declaration(&mut self) {
        assert!(self.cursor.at(TokenKind::Import));
        let marker = self.open();

        self.require(TokenKind::Import);
        if self.cursor.at(TokenKind::Identifier) {
            self.parse_path();
        } else {
            self.record_diagnostic(&TokenKind::Identifier.to_string());
        }
        self.require(TokenKind::Semicolon);

        self.close(marker, SyntaxKind::ImportDeclaration);
    }

    fn parse_path(&mut self) {
        assert!(self.cursor.at(TokenKind::Identifier));
        let marker = self.open();

        self.parse_path_segment();

        let mut path = self.close(marker, SyntaxKind::Path);

        while self.cursor.at(TokenKind::ColonColon) {
            let marker = self.open_before(path);
            self.require(TokenKind::ColonColon);
            if self.cursor.at(TokenKind::Identifier) {
                self.parse_path_segment();
            } else {
                self.record_diagnostic(&TokenKind::Identifier.to_string());
            }
            path = self.close(marker, SyntaxKind::Path);
        }
    }

    fn parse_path_segment(&mut self) {
        assert!(self.cursor.at(TokenKind::Identifier));
        let marker = self.open();

        self.require(TokenKind::Identifier);

        self.close(marker, SyntaxKind::PathSegment);
    }

    fn parse_constant_definition(&mut self) {
        assert!(self.cursor.at(TokenKind::Const));
        let marker = self.open();

        self.require(TokenKind::Const);
        self.require(TokenKind::Identifier);
        self.require(TokenKind::Colon);
        self.parse_type_expression();
        self.require(TokenKind::Equal);
        if self.parse_expression(Self::MIN_BINDING_POWER).is_none() {
            self.record_diagnostic("expression");
        }
        self.require(TokenKind::Semicolon);

        self.close(marker, SyntaxKind::ConstantDefinition);
    }

    fn parse_definition_statement(&mut self) {
        assert!(self.cursor.at_any(&[TokenKind::Func, TokenKind::Const]));
        let marker = self.open();

        if self.cursor.at(TokenKind::Func) {
            self.parse_function_definition();
        } else {
            self.parse_constant_definition();
        }

        self.close(marker, SyntaxKind::DefinitionStatement);
    }

    fn parse_parameter_list(&mut self) {
        assert!(self.cursor.at(TokenKind::OpenParen));
        let marker = self.open();

        self.require(TokenKind::OpenParen);
        while !self.cursor.at(TokenKind::CloseParen) && !self.cursor.at_eof() {
            if self.cursor.at(TokenKind::Identifier) {
                self.parse_parameter();
            } else if self.cursor.at_any(Self::PARAMETER_LIST_RECOVERY) {
                break;
            } else {
                self.advance_with_error("parameter");
            }
        }
        self.require(TokenKind::CloseParen);

        self.close(marker, SyntaxKind::ParameterList);
    }

    fn parse_parameter(&mut self) {
        assert!(self.cursor.at(TokenKind::Identifier));
        let marker = self.open();

        self.require(TokenKind::Identifier);
        self.require(TokenKind::Colon);
        self.parse_type_expression();
        if !self.cursor.at(TokenKind::CloseParen) {
            self.require(TokenKind::Comma);
        }

        self.close(marker, SyntaxKind::Parameter);
    }

    fn parse_block(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::OpenBrace));
        let marker = self.open();

        self.require(TokenKind::OpenBrace);
        while !self.cursor.at(TokenKind::CloseBrace) && !self.cursor.at_eof() {
            match self.cursor.peek() {
                TokenKind::Let => self.parse_let(),
                TokenKind::Func | TokenKind::Const => self.parse_definition_statement(),
                _ => {
                    if self.cursor.at_any(Self::EXPRESSION_STARTERS) {
                        self.parse_expression_statement();
                    } else {
                        self.advance_with_error("statement");
                    }
                }
            }
        }
        self.require(TokenKind::CloseBrace);

        self.close(marker, SyntaxKind::Block)
    }

    fn parse_let(&mut self) {
        assert!(self.cursor.at(TokenKind::Let));
        let marker = self.open();

        self.require(TokenKind::Let);
        self.eat(TokenKind::Mut);
        self.require(TokenKind::Identifier);
        if self.eat(TokenKind::Colon) {
            self.parse_type_expression();
        }
        self.require(TokenKind::Equal);
        if self.parse_expression(Self::MIN_BINDING_POWER).is_none() {
            self.record_diagnostic("expression");
        }
        self.require(TokenKind::Semicolon);

        self.close(marker, SyntaxKind::LetStatement);
    }

    fn parse_return(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::Return));
        let marker = self.open();

        self.require(TokenKind::Return);
        let _ = self.parse_expression(Self::MIN_BINDING_POWER);

        self.close(marker, SyntaxKind::ReturnExpression)
    }

    fn parse_break(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::Break));
        let marker = self.open();

        self.require(TokenKind::Break);
        if self.cursor.at_any(Self::EXPRESSION_STARTERS) {
            let _ = self.parse_expression(Self::MIN_BINDING_POWER);
        }

        self.close(marker, SyntaxKind::BreakExpression)
    }

    fn parse_continue(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::Continue));
        let marker = self.open();

        self.require(TokenKind::Continue);

        self.close(marker, SyntaxKind::ContinueExpression)
    }

    fn parse_expression_statement(&mut self) {
        let marker = self.open();

        let is_block_like = self.cursor.at_any(Self::BLOCK_LIKE_EXPRESSION_STARTERS);
        // prevents parsing `if <cond> { ... } else { ... } <bin op> <operand>;` as a binary operation
        let _ = if is_block_like {
            self.nud()
        } else {
            self.parse_expression(Self::MIN_BINDING_POWER)
        };

        match self.cursor.peek() {
            TokenKind::Semicolon => self.advance(),
            TokenKind::CloseBrace => {} // no trailing `;` necessary for block-like expressions
            _ => {
                if !is_block_like {
                    self.require(TokenKind::Semicolon);
                }
            }
        }

        self.close(marker, SyntaxKind::ExpressionStatement);
    }

    fn parse_expression(&mut self, min_bp: u8) -> Option<ClosedMarker> {
        let mut lhs = self.nud()?;

        while let Some((lbp, ())) = self.cursor.peek().postfix_binding_power()
            && min_bp <= lbp
        {
            lhs = self.led_postfix(lhs);
        }
        while let Some((lbp, rbp)) = self.cursor.peek().infix_binding_power()
            && min_bp <= lbp
        {
            lhs = self.led_infix(lhs, rbp);
        }

        Some(lhs)
    }

    fn nud(&mut self) -> Option<ClosedMarker> {
        match self.cursor.peek() {
            TokenKind::Integer => Some(self.parse_integer_literal()),
            TokenKind::True | TokenKind::False => Some(self.parse_boolean_literal()),
            TokenKind::Identifier => Some(self.parse_path_expression()),
            TokenKind::OpenParen => Some(self.parse_parenthesized_or_tuple_expression()),
            TokenKind::Loop => Some(self.parse_infinite_loop()),
            TokenKind::While => Some(self.parse_while_loop()),
            TokenKind::If => Some(self.parse_if()),
            TokenKind::OpenBrace => Some(self.parse_block()),
            TokenKind::Return => Some(self.parse_return()),
            TokenKind::Break => Some(self.parse_break()),
            TokenKind::Continue => Some(self.parse_continue()),
            kind if kind.prefix_binding_power().is_some() => Some(self.parse_unary_operation()),
            _ => {
                assert!(!self.cursor.at_any(Self::EXPRESSION_STARTERS));
                None
            }
        }
    }

    fn parse_integer_literal(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::Integer));
        let marker = self.open();
        self.advance();
        self.close(marker, SyntaxKind::IntegerLiteral)
    }

    fn parse_boolean_literal(&mut self) -> ClosedMarker {
        assert!(self.cursor.at_any(&[TokenKind::True, TokenKind::False]));
        let marker = self.open();
        self.advance();
        self.close(marker, SyntaxKind::BooleanLiteral)
    }

    fn parse_path_expression(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::Identifier));
        let marker = self.open();
        self.parse_path();
        self.close(marker, SyntaxKind::PathExpression)
    }

    fn parse_parenthesized_or_tuple_expression(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::OpenParen));
        let marker = self.open();

        self.require(TokenKind::OpenParen);
        let mut saw_expression = false;
        let mut saw_comma = false;
        while !self.cursor.at(TokenKind::CloseParen) && !self.cursor.at_eof() {
            if !self.cursor.at_any(Self::EXPRESSION_STARTERS) {
                break;
            }
            saw_expression = true;
            let _ = self.parse_expression(Self::MIN_BINDING_POWER);
            if !self.cursor.at(TokenKind::CloseParen) {
                saw_comma = true;
                self.require(TokenKind::Comma);
            }
        }
        self.require(TokenKind::CloseParen);

        let kind = if saw_expression && !saw_comma {
            SyntaxKind::ParenthesizedExpression
        } else {
            SyntaxKind::TupleExpression
        };
        self.close(marker, kind)
    }

    fn parse_infinite_loop(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::Loop));
        let marker = self.open();

        self.require(TokenKind::Loop);
        if self.cursor.at(TokenKind::OpenBrace) {
            self.parse_block();
        } else {
            self.record_diagnostic("block");
        }

        self.close(marker, SyntaxKind::InfiniteLoop)
    }

    fn parse_while_loop(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::While));
        let marker = self.open();

        self.require(TokenKind::While);
        if self.parse_expression(Self::MIN_BINDING_POWER).is_none() {
            self.record_diagnostic("expression");
        }
        if self.cursor.at(TokenKind::OpenBrace) {
            self.parse_block();
        } else {
            self.record_diagnostic("block");
        }

        self.close(marker, SyntaxKind::WhileLoop)
    }

    fn parse_if(&mut self) -> ClosedMarker {
        assert!(self.cursor.at(TokenKind::If));
        let marker = self.open();

        self.require(TokenKind::If);
        if self.parse_expression(Self::MIN_BINDING_POWER).is_none() {
            self.record_diagnostic("expression");
        }
        if self.cursor.at(TokenKind::OpenBrace) {
            self.parse_block();
        } else {
            self.record_diagnostic("block");
        }
        if self.eat(TokenKind::Else) {
            if self.cursor.at(TokenKind::If) {
                self.parse_if();
            } else if self.cursor.at(TokenKind::OpenBrace) {
                self.parse_block();
            } else {
                self.record_diagnostic("block");
            }
        }

        self.close(marker, SyntaxKind::IfExpression)
    }

    fn parse_unary_operation(&mut self) -> ClosedMarker {
        assert!(self.cursor.peek().prefix_binding_power().is_some());
        let marker = self.open();

        let ((), rbp) = self.cursor.peek().prefix_binding_power().unwrap();
        self.advance();
        if self.parse_expression(rbp).is_none() {
            self.record_diagnostic("expression");
        }

        self.close(marker, SyntaxKind::UnaryOperation)
    }

    fn led_postfix(&mut self, lhs: ClosedMarker) -> ClosedMarker {
        let marker = self.open_before(lhs);
        if self.cursor.at(TokenKind::Dot) {
            self.require(TokenKind::Dot);
            if self
                .cursor
                .at_any(&[TokenKind::Integer, TokenKind::Identifier])
            {
                self.advance();
            } else {
                self.record_diagnostic("field name");
            }
            self.close(marker, SyntaxKind::FieldExpression)
        } else {
            self.parse_argument_list();
            self.close(marker, SyntaxKind::Call)
        }
    }

    fn led_infix(&mut self, lhs: ClosedMarker, rbp: u8) -> ClosedMarker {
        let marker = self.open_before(lhs);
        let op_kind = self.cursor.peek();
        self.advance();
        if self.parse_expression(rbp).is_none() {
            self.record_diagnostic("expression");
        }
        let kind = if op_kind == TokenKind::Equal {
            SyntaxKind::Assignment
        } else {
            SyntaxKind::BinaryOperation
        };
        self.close(marker, kind)
    }

    fn parse_argument_list(&mut self) {
        assert!(self.cursor.at(TokenKind::OpenParen));
        let marker = self.open();

        self.require(TokenKind::OpenParen);
        while !self.cursor.at(TokenKind::CloseParen) && !self.cursor.at_eof() {
            if self.cursor.at_any(Self::EXPRESSION_STARTERS) {
                self.parse_argument();
            } else {
                break;
            }
        }
        self.require(TokenKind::CloseParen);

        self.close(marker, SyntaxKind::ArgumentList);
    }

    fn parse_argument(&mut self) {
        let marker = self.open();

        let _ = self.parse_expression(Self::MIN_BINDING_POWER);
        if !self.cursor.at(TokenKind::CloseParen) {
            self.require(TokenKind::Comma);
        }

        self.close(marker, SyntaxKind::Argument);
    }

    fn parse_type_expression(&mut self) {
        if self.cursor.at(TokenKind::OpenParen) {
            self.parse_parenthesized_or_tuple_type();
        } else {
            self.parse_path_type();
        }
    }

    fn parse_path_type(&mut self) {
        let marker = self.open();

        if self.cursor.at(TokenKind::Identifier) {
            self.parse_path();
        } else {
            self.record_diagnostic(&TokenKind::Identifier.to_string());
        }

        self.close(marker, SyntaxKind::PathType);
    }

    fn parse_parenthesized_or_tuple_type(&mut self) {
        assert!(self.cursor.at(TokenKind::OpenParen));
        let marker = self.open();

        self.require(TokenKind::OpenParen);
        let mut type_count = 0;
        let mut trailing_comma = false;
        while !self.cursor.at(TokenKind::CloseParen) && !self.cursor.at_eof() {
            if !self
                .cursor
                .at_any(&[TokenKind::Identifier, TokenKind::OpenParen])
            {
                break;
            }
            type_count += 1;
            self.parse_type_expression();
            trailing_comma = self.eat(TokenKind::Comma);
            if !trailing_comma {
                break;
            }
        }
        self.require(TokenKind::CloseParen);

        let kind = if type_count == 1 && !trailing_comma {
            SyntaxKind::ParenthesizedType
        } else {
            SyntaxKind::TupleType
        };
        self.close(marker, kind);
    }

    fn open(&mut self) -> OpenMarker {
        let marker = OpenMarker {
            index: self.sink.len(),
            closed: false,
        };
        self.sink.push(Event::OpenNode {
            kind: SyntaxKind::Tombstone,
            forward_parent: None,
        });
        marker
    }

    fn open_before(&mut self, anchor: ClosedMarker) -> OpenMarker {
        let marker = OpenMarker {
            index: self.sink.len(),
            closed: false,
        };
        self.sink.push(Event::OpenNode {
            kind: SyntaxKind::Tombstone,
            forward_parent: None,
        });

        // set the forward parent of `anchor` to the new event
        if let Event::OpenNode { forward_parent, .. } = &mut self.sink[anchor.open_index] {
            *forward_parent = Some(marker.index - anchor.open_index); // `CstAssembler::assemble` walks forward parents by offset
        } else {
            unreachable!()
        }

        marker
    }

    fn close(&mut self, mut marker: OpenMarker, kind: SyntaxKind) -> ClosedMarker {
        assert!(matches!(
            self.sink[marker.index],
            Event::OpenNode {
                kind: SyntaxKind::Tombstone,
                ..
            }
        ));
        self.sink[marker.index] = Event::OpenNode {
            kind,
            forward_parent: None,
        };
        self.sink.push(Event::CloseNode);
        marker.closed = true;
        ClosedMarker {
            open_index: marker.index,
        }
    }

    fn advance(&mut self) {
        self.cursor.bump();
        self.sink.push(Event::AddToken);
    }

    fn advance_with_error(&mut self, expected: &str) {
        let marker = self.open();
        self.record_diagnostic(expected);
        self.advance();
        self.close(marker, SyntaxKind::Error);
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.cursor.at(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn require(&mut self, kind: TokenKind) {
        if self.eat(kind) {
            return;
        }
        self.record_diagnostic(&kind.to_string());
    }

    fn record_diagnostic(&mut self, expected: &str) {
        let index = self.diagnostics.len();
        self.diagnostics
            .push(UnresolvedSyntaxDiagnostic::new(expected.to_string()));
        self.sink.push(Event::AddDiagnostic {
            index,
            token_index: self.cursor.source.token_index(self.cursor.index),
        });
    }
}

impl SourceCursor {
    const MAX_FUEL: usize = 256;

    fn new(source: Source) -> Self {
        Self {
            source,
            index: 0,
            fuel: Cell::new(Self::MAX_FUEL),
        }
    }

    fn at_eof(&self) -> bool {
        self.source.kind_at(self.index) == TokenKind::Eof
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.peek() == kind
    }

    fn at_any(&self, kinds: &[TokenKind]) -> bool {
        kinds.contains(&self.peek())
    }

    fn peek(&self) -> TokenKind {
        self.peek_ahead(0)
    }

    fn peek_ahead(&self, n: usize) -> TokenKind {
        assert!(self.fuel.get() != 0, "parser is stuck");
        self.fuel.set(self.fuel.get() - 1);
        self.source.kind_at(self.index + n)
    }

    fn bump(&mut self) {
        assert!(!self.at_eof());
        self.fuel.set(Self::MAX_FUEL);
        self.index += 1;
    }
}

impl Drop for OpenMarker {
    fn drop(&mut self) {
        assert!(
            self.closed,
            "The event associated with this marker needs to be closed."
        );
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;
    use crate::core::lexical_analysis::tokenizer::Tokenizer;
    use crate::core::syntactic_analysis::cst::cst_assembler::CstAssembler;
    use crate::core::syntactic_analysis::cst::cst_dumper::CstDumper;
    use std::fs;

    #[test]
    fn test_parser_output() {
        insta::glob!("snapshot_inputs/**/*.bb", |path| {
            let input = fs::read_to_string(path).unwrap();
            let (tokens, _diagnostics) = Tokenizer::new(&input).tokenize();

            let (sink, diagnostics) = Parser::new(&tokens).parse();
            let (cst, diagnostics) =
                CstAssembler::new(&input, &tokens, sink, diagnostics).assemble();

            let mut dump = CstDumper::new(&cst).dump();
            if !diagnostics.is_empty() {
                dump.push_str("\n--- diagnostics ---\n");
                for diagnostic in &diagnostics {
                    writeln!(
                        dump,
                        "{} {:?} {:?}",
                        diagnostic.code, diagnostic.range, diagnostic.message
                    )
                    .unwrap();
                }
            }

            insta::assert_snapshot!(dump);
        });
    }
}
