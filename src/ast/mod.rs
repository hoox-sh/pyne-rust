// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! AST for the PYNE Pine Script v6 dialect, mirroring `pynescript.ast.node`
//! (ASDL) node-for-node for the implemented subset.
//!
//! Node class names and field names match the Python ASDL exactly; `dump()`
//! reproduces `pynescript.ast.helper.dump` byte-for-byte (spans are not
//! printed — PYNE's `include_attributes=False` drops them).
//!
//! Every statement/expression node carries a `span` (byte offsets plus
//! 1-based line / 0-based column of the first token). Spans are for
//! diagnostics; they do not affect `dump()`.

use crate::lexer::Span;

/// Context of an expression (load vs store position).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExprCtx {
    Load,
    Store,
}

/// Binary operators (`operator`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mult,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    LShift,
    RShift,
}

/// Boolean operators (`bool_op`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    And,
    Or,
}

/// Unary operators (`unary_op`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    UAdd,
    USub,
    Invert,
}

/// Comparison operators (`compare_op`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    NotEq,
    Lt,
    LtE,
    Gt,
    GtE,
}

/// Declaration mode on typed declarations (`decl_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclMode {
    Var,
    VarIp,
}

/// Value of a `Constant` node.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstantValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

/// `Script` module root.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub body: Vec<Stmt>,
    pub annotations: Vec<String>,
}

/// `stmt` nodes in the implemented subset.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Expr(ExprStmt),
    Assign(Assign),
    ReAssign(ReAssign),
    AugAssign(AugAssign),
    Break(Break),
    Continue(Continue),
    Import(Import),
    FunctionDef(FunctionDef),
    TypeDef(TypeDef),
    EnumDef(EnumDef),
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Expr(s) => s.span,
            Stmt::Assign(s) => s.span,
            Stmt::ReAssign(s) => s.span,
            Stmt::AugAssign(s) => s.span,
            Stmt::Break(s) => s.span,
            Stmt::Continue(s) => s.span,
            Stmt::Import(s) => s.span,
            Stmt::FunctionDef(s) => s.span,
            Stmt::TypeDef(s) => s.span,
            Stmt::EnumDef(s) => s.span,
        }
    }
}

/// `Expr(value=...)` — expression statement.
#[derive(Clone, Debug, PartialEq)]
pub struct ExprStmt {
    pub value: Expr,
    pub span: Span,
}

/// `Assign` — `target = value`. `value` is `None` only for fields in
/// `type`/`enum` declarations (`float x` / `Red`), mirroring PYNE.
#[derive(Clone, Debug, PartialEq)]
pub struct Assign {
    pub target: Expr,
    pub value: Option<Expr>,
    pub r#type: Option<Expr>,
    pub mode: Option<DeclMode>,
    pub export: Option<i64>,
    pub annotations: Vec<String>,
    pub span: Span,
}

/// `ReAssign` — `target := value` and the `x[i] = v` / `x.y = v` forms the
/// Python builder routes to `ReAssign`.
#[derive(Clone, Debug, PartialEq)]
pub struct ReAssign {
    pub target: Expr,
    pub value: Expr,
    pub span: Span,
}

/// `AugAssign` — `target op= value`.
#[derive(Clone, Debug, PartialEq)]
pub struct AugAssign {
    pub target: Expr,
    pub op: BinOp,
    pub value: Expr,
    pub span: Span,
}

/// `Break()` / `Continue()`
#[derive(Clone, Debug, PartialEq)]
pub struct Break {
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Continue {
    pub span: Span,
}

/// Expression nodes — variant names match the ASDL class names.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Name(Name),
    Attribute(Attribute),
    Subscript(Subscript),
    Call(Call),
    Constant(Constant),
    Tuple(Tuple),
    BinOp(BinOpExpr),
    BoolOp(BoolOpExpr),
    UnaryOp(UnaryOpExpr),
    Compare(Compare),
    Conditional(Conditional),
    /// `if` blocks are expressions in Pine; used via `ExprStmt`.
    If(Box<If>),
    ForTo(Box<ForTo>),
    ForIn(Box<ForIn>),
    While(Box<While>),
    Switch(Box<Switch>),
    Once(Box<Once>),
    Qualify(Qualify),
    Specialize(Specialize),
    /// Compile-time sweep parameter slot (see `Param`); only produced by
    /// `specialize_inputs_dynamic`, never by the parser.
    Param(Box<SweepParam>),
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Name(n) => n.span,
            Expr::Attribute(n) => n.span,
            Expr::Subscript(n) => n.span,
            Expr::Call(n) => n.span,
            Expr::Constant(n) => n.span,
            Expr::Tuple(n) => n.span,
            Expr::BinOp(n) => n.span,
            Expr::BoolOp(n) => n.span,
            Expr::UnaryOp(n) => n.span,
            Expr::Compare(n) => n.span,
            Expr::Conditional(n) => n.span,
            Expr::If(n) => n.span,
            Expr::ForTo(n) => n.span,
            Expr::ForIn(n) => n.span,
            Expr::While(n) => n.span,
            Expr::Switch(n) => n.span,
            Expr::Once(n) => n.span,
            Expr::Qualify(n) => n.span,
            Expr::Specialize(n) => n.span,
            Expr::Param(n) => n.span,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub id: String,
    pub ctx: ExprCtx,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub value: Box<Expr>,
    pub attr: String,
    pub ctx: ExprCtx,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Subscript {
    pub value: Box<Expr>,
    pub slice: Option<Box<Expr>>,
    /// `None` for the type-position `T[]` suffix (PYNE dumps `ctx=None`).
    pub ctx: Option<ExprCtx>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub func: Box<Expr>,
    pub args: Vec<Arg>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    pub value: Expr,
    pub name: Option<String>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tuple {
    pub elts: Vec<Expr>,
    pub ctx: ExprCtx,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BinOpExpr {
    pub left: Box<Expr>,
    pub op: BinOp,
    pub right: Box<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoolOpExpr {
    pub op: BoolOp,
    pub values: Vec<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnaryOpExpr {
    pub op: UnaryOp,
    pub operand: Box<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Compare {
    pub left: Box<Expr>,
    pub ops: Vec<CmpOp>,
    pub comparators: Vec<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conditional {
    pub test: Box<Expr>,
    pub body: Box<Expr>,
    pub orelse: Box<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct If {
    pub test: Expr,
    pub body: Vec<Stmt>,
    pub orelse: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForTo {
    pub target: Expr,
    pub start: Box<Expr>,
    pub end: Box<Expr>,
    pub body: Vec<Stmt>,
    pub step: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForIn {
    pub target: Expr,
    pub iter: Box<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct While {
    pub test: Box<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub cases: Vec<Case>,
    pub subject: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub body: Vec<Stmt>,
    pub pattern: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Once {
    pub test: Option<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

/// Type qualifier (`type_qual`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeQual {
    Const,
    Input,
    Simple,
    Series,
}

/// `Qualify(qualifier=..., value=...)` — e.g. `series int`.
#[derive(Clone, Debug, PartialEq)]
pub struct Qualify {
    pub qualifier: TypeQual,
    pub value: Box<Expr>,
    pub span: Span,
}

/// `Specialize(value=..., args=...)` — type arguments, e.g. `array<int>`,
/// `map<string, float>` (multi-arg args is a Tuple).
#[derive(Clone, Debug, PartialEq)]
pub struct Specialize {
    pub value: Box<Expr>,
    /// `None` for empty argument lists (`array<>`).
    pub args: Option<Box<Expr>>,
    pub span: Span,
}

/// A compile-time sweep parameter reference passed to [`Expr::Param`].
/// Constructed **only** by `specialize_inputs_dynamic` (never by the
/// parser): `slot` indexes the parameter block the compiled backend fills
/// per run (`RunState::params`).
#[derive(Clone, Debug, PartialEq)]
pub struct SweepParam {
    /// Axis title, kept for diagnostics.
    pub name: String,
    /// Index into the run's parameter block (`RunState::params`).
    pub slot: u32,
    pub span: Span,
}

/// `Param(name=..., default=..., type=...)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub default: Option<Expr>,
    pub r#type: Option<Expr>,
    pub span: Span,
}

/// `TypeDef` — Pine `type Name` declarations. Fields are `Assign` nodes
/// (`value=None` when there is no default), mirroring PYNE.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeDef {
    pub name: String,
    pub body: Vec<Stmt>,
    pub export: i64,
    pub annotations: Vec<String>,
    pub span: Span,
}

/// `EnumDef` — Pine `enum Name` declarations. Members are `Assign` nodes
/// (`value=None` or an expression), mirroring PYNE.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumDef {
    pub name: String,
    pub body: Vec<Stmt>,
    pub export: i64,
    pub annotations: Vec<String>,
    pub span: Span,
}

/// `Import` — `import namespace/name/version [as alias]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub namespace: String,
    pub name: String,
    pub version: ConstantValue,
    pub alias: Option<String>,
    pub span: Span,
}

/// `FunctionDef` — Pine user-defined functions.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionDef {
    pub name: String,
    pub args: Vec<Param>,
    pub body: Vec<Stmt>,
    pub returns: Option<Expr>,
    pub method: i64,
    pub export: i64,
    pub annotations: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Constant {
    pub value: ConstantValue,
    pub kind: Option<String>,
    pub span: Span,
}

mod dump;

pub use dump::dump;
pub(crate) use dump::py_repr_float;
