// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Local library resolution for `import` (slice 9a).
//!
//! `import namespace/name/version [as alias]` resolves to a `.pine` file on
//! a caller-provided search path — there is no registry, no network and no
//! package manager. The contract (both engines, one implementation):
//!
//! * For each path `p` in [`crate::eval::EvalOptions::library_paths`], in
//!   order, the candidate file is `p/<namespace>/<name>/<version>.pine`.
//! * The first existing candidate wins. Namespace/name may not contain `/`,
//!   `\`, `.` or `..` segments (path-traversal guard).
//! * If no candidate exists but a `<namespace>/<name>/<N>.pine` file exists
//!   in some search path, the import fails with a *version mismatch* error
//!   listing the versions present. Otherwise it fails as *missing library*
//!   and lists the paths that were searched.
//! * The library is evaluated once per run (definitions only: `export`
//!   declarations, imports and the `library(...)` declaration — trailing
//!   "usage" code in a library file is skipped, mirroring PYNE). Exported
//!   members are collected and bound to the alias: `alias.member`.
//! * One `Rc<LibraryModule>` per `(namespace, name, version)` per run; the
//!   second import of the same library reuses the cached module. Instrumented
//!   alias binding is per environment, so two imports binding the same alias
//!   to *different* libraries in one scope is a duplicate-alias error.
//! * Import cycles are detected across nested libraries and reported as
//!   `import cycle detected: a -> b -> a`.
//!
//! Calling an exported library function runs its body in a throwaway
//! interpreter environment built from the library's frame-0 snapshot (so
//! library-private helpers resolve), with the caller's bar session, bar
//! metadata and import cache attached (so `ta.*` state and `bar_index`
//! behave as if the call happened in the caller). Frame-0 globals are
//! written back after the call, so library `var` globals persist. Library
//! bodies always run through the interpreter, even on the IR path.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;

use crate::ast::{ConstantValue, Expr, Stmt};
use crate::eval::{self, Env, EvalError, Value};
use crate::lexer::Span;

/// A loaded library: the namespace alias binds to this.
///
/// `exports` is in declaration order; duplicate names collapse to the
/// last value (keeping the first position). `globals` is the library's
/// frame-0 snapshot, shared with every [`LibraryFn`] export so calls see a
/// consistent view of library-global state.
pub struct LibraryModule {
    pub namespace: String,
    pub name: String,
    pub version: i64,
    /// Absolute or as-resolved path of the `.pine` file that was loaded.
    pub path: PathBuf,
    exports: Vec<(String, Value)>,
    pub(crate) globals: Rc<RefCell<HashMap<String, Value>>>,
}

impl LibraryModule {
    /// The canonical `namespace/name/version` identity string.
    pub fn id(&self) -> String {
        format!("{}/{}/{}", self.namespace, self.name, self.version)
    }

    /// Exported members in declaration order.
    pub fn exports(&self) -> &[(String, Value)] {
        &self.exports
    }

    /// Look up an exported member by name.
    pub fn export(&self, name: &str) -> Option<&Value> {
        self.exports.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
}

impl fmt::Debug for LibraryModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryModule")
            .field("id", &self.id())
            .field("path", &self.path)
            .field(
                "exports",
                &self.exports.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl fmt::Display for LibraryModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id())
    }
}

impl PartialEq for LibraryModule {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.globals, &other.globals) && self.id() == other.id()
    }
}

/// An exported library function or method. Calling it evaluates the
/// function body in a fresh interpreter frame chained to a copy of the
/// library's global frame, so library-private helpers and constants resolve
/// without leaking into the caller's namespace.
pub struct LibraryFn {
    /// The function's declared name (for diagnostics).
    pub name: String,
    /// The owning library's `namespace/name/version` id.
    pub library: String,
    pub(crate) def: Rc<crate::ast::FunctionDef>,
    pub(crate) globals: Rc<RefCell<HashMap<String, Value>>>,
}

impl fmt::Debug for LibraryFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryFn")
            .field("name", &self.name)
            .field("library", &self.library)
            .finish()
    }
}

// ────────────────────────────── search & load ──────────────────────────────

type Key = (String, String, i64);

fn key_string(key: &Key) -> String {
    format!("{}/{}/{}", key.0, key.1, key.2)
}

/// Per-run import state: the search paths plus the resolution cache and the
/// loading stack (cycle detection). One instance per run, shared by every
/// environment the run creates (main script and libraries).
#[derive(Debug)]
pub struct ImportState {
    paths: Vec<PathBuf>,
    cache: HashMap<Key, Rc<LibraryModule>>,
    loading: Vec<String>,
}

impl ImportState {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        ImportState {
            paths,
            cache: HashMap::new(),
            loading: Vec::new(),
        }
    }
}

impl Default for ImportState {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

/// Parse the version from an import's version literal. Versions are
/// non-negative integers; a fractional version truncates toward zero
/// (PYNE `int(node.version)`).
pub(crate) fn version_from_constant(c: &ConstantValue) -> Result<i64, String> {
    match c {
        ConstantValue::Int(i) => Ok(*i),
        ConstantValue::Float(f) => {
            if f.fract() == 0.0 && f.abs() <= 9_223_372_036_854_775_808.0 {
                Ok(*f as i64)
            } else {
                Err(format!("library version must be a whole number, got {f}"))
            }
        }
        ConstantValue::Bool(b) => Ok(i64::from(*b)),
        ConstantValue::Str(_) => Err("library version must be a number".to_string()),
    }
}

fn valid_component(part: &str, what: &str) -> Result<(), String> {
    if part.is_empty()
        || part == "."
        || part == ".."
        || part.contains("..")
        || part.contains(['/', '\\'])
        || part.chars().any(char::is_control)
    {
        return Err(format!(
            "invalid library {what} `{part}` (path traversal is not allowed)"
        ));
    }
    Ok(())
}

/// Resolve, load and evaluate `namespace/name/version`, returning the cached
/// module when already loaded in this run. `alias` is used only for the
/// duplicate-alias diagnostic; pass the statement's alias (or `name` when
/// omitted). `caller` supplies the session / bar metadata / import state the
/// library needs to behave like part of the current run.
pub(crate) fn load(
    namespace: &str,
    name: &str,
    version: i64,
    alias: &str,
    span: Span,
    caller: &mut Env,
) -> Result<Rc<LibraryModule>, EvalError> {
    valid_component(namespace, "namespace")
        .and_then(|_| valid_component(name, "name"))
        .map_err(|m| EvalError::at(span, m))?;
    let key: Key = (namespace.to_string(), name.to_string(), version);
    let key_s = key_string(&key);
    let state = caller.import_state_or_init();

    // Fast path: already loaded this run.
    if let Some(m) = state.borrow().cache.get(&key).cloned() {
        check_duplicate_alias(caller, alias, &m, span)?;
        return Ok(m);
    }
    // Cycle detection before doing any work.
    {
        let st = state.borrow();
        if st.loading.iter().any(|k| k == &key_s) {
            let mut chain = st.loading.clone();
            chain.push(key_s.clone());
            return Err(EvalError::at(
                span,
                format!("import cycle detected: {}", chain.join(" -> ")),
            ));
        }
    }
    state.borrow_mut().loading.push(key_s.clone());
    let result = load_inner(&key, &key_s, span, &state, caller);
    state.borrow_mut().loading.pop();
    let module = result?;
    check_duplicate_alias(caller, alias, &module, span)?;
    Ok(module)
}

/// The alias-binding rule: one alias may not name two different libraries
/// within the same environment (scope). Re-binding the *same* library is
/// allowed (keeps per-bar re-execution idempotent).
fn check_duplicate_alias(
    env: &mut Env,
    alias: &str,
    module: &Rc<LibraryModule>,
    span: Span,
) -> Result<(), EvalError> {
    env.import_alias_check(alias, &module.id(), span)
}

fn load_inner(
    key: &Key,
    key_s: &str,
    span: Span,
    state: &Rc<RefCell<ImportState>>,
    caller: &mut Env,
) -> Result<Rc<LibraryModule>, EvalError> {
    let (namespace, name, version) = key;
    let paths = state.borrow().paths.clone();

    let mut available: Vec<i64> = Vec::new();
    let mut searched: Vec<PathBuf> = Vec::with_capacity(paths.len());
    let mut found: Option<PathBuf> = None;
    for root in &paths {
        let dir = root.join(namespace).join(name);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                if let Some(v) = entry.file_name().to_str().and_then(version_from_filename) {
                    if !available.contains(&v) {
                        available.push(v);
                    }
                }
            }
        }
        let candidate = dir.join(format!("{version}.pine"));
        searched.push(candidate.clone());
        if found.is_none() && candidate.is_file() {
            found = Some(candidate);
        }
    }
    let path = match found {
        Some(p) => p,
        None => {
            if paths.is_empty() {
                return Err(EvalError::at(
                    span,
                    format!(
                        "library '{key_s}' not found: no library search paths configured \
                         (set `EvalOptions::library_paths`)"
                    ),
                ));
            }
            available.sort_unstable();
            if !available.is_empty() {
                let have = available
                    .iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(EvalError::at(
                    span,
                    format!("library '{key_s}' has no version {version} (available: {have})"),
                ));
            }
            let searched = searched
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(EvalError::at(
                span,
                format!("library '{key_s}' not found (searched: {searched})"),
            ));
        }
    };

    let source = std::fs::read_to_string(&path).map_err(|e| {
        EvalError::at(
            span,
            format!(
                "library '{key_s}' at {}: cannot read file: {e}",
                path.display()
            ),
        )
    })?;
    let script = crate::parser::parse(&source).map_err(|e| {
        EvalError::at(
            span,
            format!(
                "malformed library '{key_s}' at {}: {} (line {}, column {})",
                path.display(),
                e.message,
                e.span.line,
                e.span.column
            ),
        )
    })?;

    // Evaluate the library's definitions (never its "usage" tail) in a
    // throwaway global environment with its own (discarded) session, so a
    // `library(...)` declaration cannot clobber the importing run's record.
    // The throwaway draws from the caller's seed (not a hard-coded default)
    // so `math.random` in a library's top-level definitions is deterministic
    // under the caller's `EvalOptions::random_seed`; the draws are discarded
    // with the session and do not shift the caller's stream.
    let throwaway = std::rc::Rc::new(std::cell::RefCell::new(crate::eval::BarSession::with_seed(
        caller.random_seed(),
    )));
    let mut lib_env = Env::new();
    lib_env.set_session(std::rc::Rc::clone(&throwaway));
    lib_env.set_random_seed(caller.random_seed());
    lib_env.set_input_overrides(caller.input_overrides_rc());
    if let Some(meta) = caller.bar_meta_opt() {
        lib_env.set_bar_meta(meta);
    }
    lib_env.set_import_state(std::rc::Rc::clone(state));

    let mut saw_library = false;
    for stmt in &script.body {
        let keep = match stmt {
            Stmt::FunctionDef(_) | Stmt::TypeDef(_) | Stmt::EnumDef(_) | Stmt::Import(_) => true,
            Stmt::Assign(_) => true,
            Stmt::Expr(e) => {
                matches!(&e.value, Expr::Call(c) if is_named_call(c, "library"))
            }
            _ => false,
        };
        if !keep {
            continue;
        }
        if matches!(stmt, Stmt::Expr(_)) {
            saw_library = true;
        }
        eval::eval_stmt_discard(stmt, &mut lib_env).map_err(|e| EvalError {
            message: format!("in library '{key_s}' ({}): {}", path.display(), e.message),
            span: e.span,
        })?;
    }
    if !saw_library {
        return Err(EvalError::at(
            span,
            format!(
                "malformed library '{key_s}' at {}: no `library(...)` declaration found",
                path.display()
            ),
        ));
    }

    // Collect the registered exports (in declaration order), wrapping
    // functions in LibraryFn bound to this module's globals snapshot.
    let records = throwaway.borrow().exports.clone();
    let globals = Rc::new(RefCell::new(lib_env.frame0_snapshot()));
    let mut exports: Vec<(String, Value)> = Vec::with_capacity(records.len());
    let mut positions: HashMap<String, usize> = HashMap::new();
    for rec in records {
        let Some(value) = lib_env.get(&rec.name).cloned() else {
            continue;
        };
        let value = match value {
            Value::Function(def) => Value::LibraryFn(Rc::new(LibraryFn {
                name: def.name.clone(),
                library: key_s.to_string(),
                def,
                globals: Rc::clone(&globals),
            })),
            other => other,
        };
        match positions.get(&rec.name) {
            Some(&i) => exports[i].1 = value,
            None => {
                positions.insert(rec.name.clone(), exports.len());
                exports.push((rec.name.clone(), value));
            }
        }
    }

    let module = Rc::new(LibraryModule {
        namespace: namespace.clone(),
        name: name.clone(),
        version: *version,
        path,
        exports,
        globals,
    });
    state
        .borrow_mut()
        .cache
        .insert(key.clone(), Rc::clone(&module));
    Ok(module)
}

fn is_named_call(call: &crate::ast::Call, name: &str) -> bool {
    matches!(&*call.func, Expr::Name(n) if n.id == name)
}

fn version_from_filename(file: &str) -> Option<i64> {
    file.strip_suffix(".pine")?.parse::<i64>().ok()
}

/// Member access on a library value: `alias.member`.
pub(crate) fn library_member(
    module: &LibraryModule,
    attr: &str,
    span: Span,
) -> Result<Value, EvalError> {
    module.export(attr).cloned().ok_or_else(|| {
        EvalError::at(
            span,
            format!("library '{}' has no exported member `{attr}`", module.id()),
        )
    })
}

/// Call a library-exported function. The body runs in a fresh interpreter
/// environment whose global frame is the library's snapshot, with the
/// caller's session / bar metadata / import state attached, so `ta.*` state,
/// `var` persistence and nested imports behave as in the caller. After the
/// call, the library's frame-0 globals are written back so library-global
/// `var`s persist across calls and bars.
pub(crate) fn call_library_fn(
    f: &LibraryFn,
    call_span: Span,
    positional: &[Value],
    named: &[(String, Value)],
    caller: &mut Env,
) -> Result<Value, EvalError> {
    let mut lib_env = Env::new();
    lib_env.set_random_seed(caller.random_seed());
    lib_env.set_input_overrides(caller.input_overrides_rc());
    {
        let g = f.globals.borrow();
        lib_env.frame0_replace(g.clone());
    }
    if let Some(session) = caller.session_rc() {
        lib_env.set_session(session);
    }
    lib_env.set_bar_meta(caller.bar_meta_cloned());
    if let Some(state) = caller.import_state_rc() {
        lib_env.set_import_state(state);
    }
    let result =
        eval::eval_call(&f.def, call_span, positional, named, &mut lib_env, 0).map_err(|e| {
            EvalError {
                message: format!("in library '{}': {}", f.library, e.message),
                span: e.span,
            }
        });
    // Write the (possibly mutated) library globals back.
    *f.globals.borrow_mut() = lib_env.frame0_snapshot();
    result
}
