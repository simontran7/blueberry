pub(crate) mod ast;
pub(crate) mod cst_assembler;
pub(crate) mod cst_dumper;

use std::sync::Arc;

use smol_str::SmolStr;

use crate::core::common::text_range::{AbsoluteTextRange, TextLength, TextOffset};
use crate::core::lexical_analysis::token_stream::TokenKind;

pub(crate) type GreenChild = NodeOrToken<Arc<GreenNode>, Arc<GreenToken>>;

pub(crate) type RedChild = NodeOrToken<RedNode, RedToken>;

#[derive(PartialEq, Eq)]
pub(crate) struct GreenNode {
    kind: SyntaxKind,
    width: TextLength,
    children: Vec<GreenChild>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct GreenToken {
    kind: SyntaxKind,
    text: SmolStr,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SyntaxKind {
    // --- token kinds ---

    // literals
    Identifier,
    Integer,

    // operators
    Equal,
    Plus,
    Minus,
    Star,
    LessThan,
    GreaterThan,
    LessEqual,
    GreaterEqual,
    EqualEqual,
    NotEqual,

    // punctuators
    Comma,
    Colon,
    ColonColon,
    Semicolon,
    OpenParen,
    CloseParen,
    OpenBrace,
    CloseBrace,
    ThinArrow,
    Dot,

    // keywords
    LogicalAnd,
    LogicalOr,
    LogicalNot,
    Div,
    Mod,
    Let,
    Mut,
    Const,
    Func,
    If,
    Else,
    Return,
    True,
    False,
    While,
    Loop,
    Break,
    Continue,
    Import,

    // trivia
    Whitespace,
    InlineComment,

    // --- node kinds ---

    // top-level items
    FunctionDefinition,
    ConstantDefinition,
    ImportDeclaration,

    // statements
    ExpressionStatement,
    DefinitionStatement,
    LetStatement,

    // expressions
    ParenthesizedExpression,
    TupleExpression,
    IntegerLiteral,
    BooleanLiteral,
    PathExpression,
    UnaryOperation,
    BinaryOperation,
    IfExpression,
    Block,
    ArgumentList,
    Argument,
    ReturnExpression,
    BreakExpression,
    ContinueExpression,
    Call,
    FieldExpression,
    Assignment,
    WhileLoop,
    InfiniteLoop,

    // types
    PathType,
    TupleType,
    ParenthesizedType,

    // special
    File,
    Tombstone,
    Error,

    // miscellaneous
    ParameterList,
    Parameter,
    Path,
    PathSegment,
}

#[derive(Clone)]
pub(crate) struct RedNode {
    parent: Option<Arc<RedNode>>,
    green: Arc<GreenNode>,
    index: u32,
    offset: TextOffset,
}

#[derive(Clone)]
pub(crate) struct RedToken {
    parent: Arc<RedNode>,
    green: Arc<GreenToken>,
    index: u32,
    offset: TextOffset,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, salsa::SalsaValue)]
pub(crate) struct RedNodeTag {
    pub(crate) kind: SyntaxKind,
    pub(crate) range: AbsoluteTextRange,
}

#[derive(PartialEq, Eq)]
pub(crate) enum NodeOrToken<N, T> {
    Node(N),
    Token(T),
}

pub(crate) struct SiblingsIter {
    current: Option<RedChild>,
}

pub(crate) struct DescendantsIter {
    stack: Vec<RedNode>,
}

impl GreenNode {
    pub(crate) fn new(kind: SyntaxKind) -> Self {
        Self {
            kind,
            width: TextLength::new(0),
            children: Vec::new(),
        }
    }

    pub(crate) fn kind(&self) -> SyntaxKind {
        self.kind
    }

    pub(crate) fn width(&self) -> TextLength {
        self.width
    }

    pub(crate) fn children(&self) -> &[GreenChild] {
        &self.children
    }

    pub(crate) fn add_child(&mut self, child: GreenChild) {
        let child_width = match &child {
            GreenChild::Node(node) => node.width(),
            GreenChild::Token(token) => token.width(),
        };
        self.width += child_width;
        self.children.push(child);
    }
}

impl GreenToken {
    pub(crate) fn new(kind: SyntaxKind, text: SmolStr) -> Self {
        Self { kind, text }
    }

    pub(crate) fn kind(&self) -> SyntaxKind {
        self.kind
    }

    pub(crate) fn lexeme(&self) -> &str {
        &self.text
    }

    pub(crate) fn width(&self) -> TextLength {
        TextLength::new(self.text.len())
    }
}

impl From<TokenKind> for SyntaxKind {
    fn from(kind: TokenKind) -> Self {
        match kind {
            TokenKind::Identifier => Self::Identifier,
            TokenKind::Integer => Self::Integer,
            TokenKind::Equal => Self::Equal,
            TokenKind::Plus => Self::Plus,
            TokenKind::Minus => Self::Minus,
            TokenKind::Star => Self::Star,
            TokenKind::LessThan => Self::LessThan,
            TokenKind::GreaterThan => Self::GreaterThan,
            TokenKind::LessEqual => Self::LessEqual,
            TokenKind::GreaterEqual => Self::GreaterEqual,
            TokenKind::EqualEqual => Self::EqualEqual,
            TokenKind::NotEqual => Self::NotEqual,
            TokenKind::Comma => Self::Comma,
            TokenKind::Colon => Self::Colon,
            TokenKind::ColonColon => Self::ColonColon,
            TokenKind::Semicolon => Self::Semicolon,
            TokenKind::OpenParen => Self::OpenParen,
            TokenKind::CloseParen => Self::CloseParen,
            TokenKind::OpenBrace => Self::OpenBrace,
            TokenKind::CloseBrace => Self::CloseBrace,
            TokenKind::ThinArrow => Self::ThinArrow,
            TokenKind::Dot => Self::Dot,
            TokenKind::LogicalAnd => Self::LogicalAnd,
            TokenKind::LogicalOr => Self::LogicalOr,
            TokenKind::LogicalNot => Self::LogicalNot,
            TokenKind::Div => Self::Div,
            TokenKind::Mod => Self::Mod,
            TokenKind::Let => Self::Let,
            TokenKind::Mut => Self::Mut,
            TokenKind::Const => Self::Const,
            TokenKind::Func => Self::Func,
            TokenKind::If => Self::If,
            TokenKind::Else => Self::Else,
            TokenKind::Return => Self::Return,
            TokenKind::True => Self::True,
            TokenKind::False => Self::False,
            TokenKind::While => Self::While,
            TokenKind::Loop => Self::Loop,
            TokenKind::Break => Self::Break,
            TokenKind::Continue => Self::Continue,
            TokenKind::Import => Self::Import,
            TokenKind::Whitespace => Self::Whitespace,
            TokenKind::InlineComment => Self::InlineComment,
            TokenKind::Error => Self::Error,
            TokenKind::Eof => panic!("`eof` token is never pushed as a tree token"),
        }
    }
}

impl RedNode {
    pub(crate) fn new(green: Arc<GreenNode>) -> Self {
        Self {
            parent: None,
            green,
            index: 0,
            offset: TextOffset::new(0),
        }
    }

    pub(crate) fn kind(&self) -> SyntaxKind {
        self.green.kind()
    }

    #[expect(dead_code, reason = "red-tree navigation API, for the language server")]
    pub(crate) fn green(&self) -> &GreenNode {
        &self.green
    }

    #[expect(dead_code, reason = "red-tree navigation API, for the language server")]
    pub(crate) fn offset(&self) -> TextOffset {
        self.offset
    }

    pub(crate) fn range(&self) -> AbsoluteTextRange {
        AbsoluteTextRange::new(self.offset, self.offset + self.green.width())
    }

    #[expect(dead_code, reason = "red-tree navigation API, for the language server")]
    pub(crate) fn parent(&self) -> Option<Arc<RedNode>> {
        self.parent.clone()
    }

    pub(crate) fn children(&self) -> impl Iterator<Item = RedChild> {
        let parent = Arc::new(self.clone());
        let mut offset = self.offset;
        self.green
            .children()
            .iter()
            .enumerate()
            .map(move |(index, child)| {
                let child_offset = offset;
                match child {
                    GreenChild::Node(node) => {
                        offset += node.width();
                        RedChild::Node(RedNode {
                            parent: Some(Arc::clone(&parent)),
                            green: Arc::clone(node),
                            index: u32::try_from(index).unwrap(),
                            offset: child_offset,
                        })
                    }
                    GreenChild::Token(token) => {
                        offset += token.width();
                        RedChild::Token(RedToken {
                            parent: Arc::clone(&parent),
                            green: Arc::clone(token),
                            index: u32::try_from(index).unwrap(),
                            offset: child_offset,
                        })
                    }
                }
            })
    }

    #[expect(dead_code, reason = "red-tree navigation API, for the language server")]
    pub(crate) fn descendants(&self) -> DescendantsIter {
        DescendantsIter {
            stack: vec![self.clone()],
        }
    }

    #[expect(dead_code, reason = "red-tree navigation API, for the language server")]
    pub(crate) fn siblings(&self) -> SiblingsIter {
        SiblingsIter {
            current: Some(RedChild::Node(self.clone())),
        }
    }
}

impl PartialEq for RedNode {
    fn eq(&self, other: &Self) -> bool {
        self.offset == other.offset && Arc::ptr_eq(&self.green, &other.green)
    }
}

impl Eq for RedNode {}

impl RedToken {
    pub(crate) fn kind(&self) -> SyntaxKind {
        self.green.kind()
    }

    pub(crate) fn lexeme(&self) -> &str {
        self.green.lexeme()
    }

    #[expect(dead_code, reason = "red-tree navigation API, for the language server")]
    pub(crate) fn offset(&self) -> TextOffset {
        self.offset
    }

    pub(crate) fn range(&self) -> AbsoluteTextRange {
        AbsoluteTextRange::new(self.offset, self.offset + self.green.width())
    }

    #[expect(dead_code, reason = "red-tree navigation API, for the language server")]
    pub(crate) fn parent(&self) -> &RedNode {
        &self.parent
    }
}

impl PartialEq for RedToken {
    fn eq(&self, other: &Self) -> bool {
        self.offset == other.offset && Arc::ptr_eq(&self.green, &other.green)
    }
}

impl RedNodeTag {
    pub(crate) fn new(node: &RedNode) -> Self {
        Self {
            kind: node.kind(),
            range: node.range(),
        }
    }

    pub(crate) fn to_red_node(self, root: &RedNode) -> Option<RedNode> {
        let mut node = root.clone();
        loop {
            if node.kind() == self.kind && node.range() == self.range {
                return Some(node);
            }
            let child = node.children().find_map(|child| match child {
                RedChild::Node(child) if child.range().contains(self.range) => Some(child),
                _ => None,
            })?;
            node = child;
        }
    }
}

impl Iterator for SiblingsIter {
    type Item = RedChild;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.current.take()?;

        let parent: Option<Arc<RedNode>> = match &current {
            RedChild::Node(node) => node.parent.clone(),
            RedChild::Token(token) => Some(Arc::clone(&token.parent)),
        };
        let (index, offset, width) = match &current {
            RedChild::Node(node) => (node.index, node.offset, node.green.width()),
            RedChild::Token(token) => (token.index, token.offset, token.green.width()),
        };

        if let Some(parent) = parent
            && let Some(sibling_green) = parent.green.children().get(index as usize + 1)
        {
            let sibling_offset = offset + width;
            self.current = Some(match sibling_green {
                GreenChild::Node(node) => RedChild::Node(RedNode {
                    parent: Some(Arc::clone(&parent)),
                    green: Arc::clone(node),
                    index: index + 1,
                    offset: sibling_offset,
                }),
                GreenChild::Token(token) => RedChild::Token(RedToken {
                    parent: Arc::clone(&parent),
                    green: Arc::clone(token),
                    index: index + 1,
                    offset: sibling_offset,
                }),
            });
        }

        Some(current)
    }
}

impl Iterator for DescendantsIter {
    type Item = RedNode;

    fn next(&mut self) -> Option<Self::Item> {
        let node = self.stack.pop()?;

        let children: Vec<RedNode> = node
            .children()
            .filter_map(|child| match child {
                RedChild::Node(child) => Some(child),
                RedChild::Token(_) => None,
            })
            .collect();
        self.stack.extend(children.into_iter().rev());

        Some(node)
    }
}
