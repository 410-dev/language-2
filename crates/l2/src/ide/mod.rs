//! Editor tooling (spec 15.4): analysis of a source file for the language server — diagnostics,
//! hover, go to definition, completion, signature help and document symbols.
//!
//! The analysis runs the normal front end (with parser error recovery) and lets the checker
//! record what names refer to. Completion and signature help analyse a patched copy of the
//! text in which the position being edited is a complete name (see [`analysis`]).

pub mod analysis;
pub mod builtins;
pub mod lint;
pub mod text;

pub use analysis::*;

use crate::diag::Span;

/// How the type of a completion candidate compares with the type its place needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// The very type that is needed.
    Exact,
    /// It converts implicitly (a wider number, a subclass, a nullable).
    Converts,
    /// The place takes anything, or the candidate has no value of its own (a type, a module).
    #[default]
    Unknown,
    /// Writing it here alone is a type error; a member of it may still fit.
    Mismatch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SymKind {
    Variable,
    Parameter,
    Field,
    Method,
    Function,
    Constructor,
    Class,
    Interface,
    TypeParam,
    Module,
    #[default]
    Keyword,
    Constant,
    BuiltinType,
    BuiltinMethod,
}

/// A name in the analysed file and what it refers to.
#[derive(Clone, Debug)]
pub struct IdeRef {
    /// Position of the name (1-based line and column, in characters).
    pub line: u32,
    pub col: u32,
    /// Length of the name in characters.
    pub len: u32,
    pub kind: SymKind,
    /// Declaration-like text shown in a code block (`Int64 count`, `function void run()`).
    pub code: String,
    /// One line describing the symbol (`field of Point`), may be empty.
    pub about: String,
    /// Built-in documentation (built-in members have no declaration to read it from).
    pub doc: Option<String>,
    /// Where the symbol is declared: the declaration's span and the declared name.
    pub def: Option<(Span, String)>,
    /// A variable whose value does something when it is released (`drop()`): it is of use even
    /// when it is never read.
    pub releases: bool,
}

/// A completion candidate.
#[derive(Clone, Debug, Default)]
pub struct CompItem {
    pub label: String,
    pub kind: SymKind,
    /// Signature or type shown next to the label.
    pub detail: String,
    pub doc: Option<String>,
    pub def: Option<(Span, String)>,
    /// For callables: whether the (first) overload takes parameters.
    pub takes_args: Option<bool>,
    /// The type of its value: a variable's type, a method's result.
    pub ty: Option<crate::types::Type>,
    /// `ty` as shown to the user; empty when it has none.
    pub value: String,
    pub fit: Fit,
    /// What to write in front of it: `*` where a mutable reference is needed.
    pub prefix: &'static str,
}

/// One signature of a callable, for signature help.
#[derive(Clone, Debug)]
pub struct SigInfo {
    pub label: String,
    pub params: Vec<String>,
    pub doc: Option<String>,
    pub def: Option<(Span, String)>,
}
