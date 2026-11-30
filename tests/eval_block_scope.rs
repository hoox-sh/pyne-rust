// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Block-scope rules for tracked scalar bindings (`x = …` vs `x := …`).
//!
//! Regression tests for pyne-rust-bug-interpreter-in-a-b-49a427a8: a plain
//! `=` inside a block used to write through to an outer tracked binding
//! because the tracked-key lookup walked out of the frame. `=` binds in the
//! current scope; only `:=`/`+=` write through (nearest visible binding).
//!
//! Runs the interpreter and the VM (bar mode — the bug only manifests with a
//! live session). The `jit_cfg_parity` suite additionally pins the compiled
//! backend to the same values.

use pyne::eval::{eval_bars_full, Backend, Bar, EvalOptions, Value};
use pyne::ir::eval_bars_ir_with_options;
use pyne::parser::parse;

fn alt_bars() -> Vec<Bar> {
    // even bars: close > open; odd bars: close < open
    (0..6)
        .map(|i| {
            let up = i % 2 == 0;
            let (o, c): (f64, f64) = if up { (10.0, 12.0) } else { (12.0, 10.0) };
            Bar::new(
                o,
                c.max(o) + 1.0,
                c.min(o) - 1.0,
                c,
                1000.0 + i as f64,
                (i as i64 + 1) * 1000,
            )
        })
        .collect()
}

fn interp(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    eval_bars_full(&script, bars)
        .unwrap_or_else(|e| panic!("interp failed for {src:?}: {e}"))
        .values
}

fn vm(src: &str, bars: &[Bar]) -> Vec<Value> {
    let script = parse(src).unwrap_or_else(|e| panic!("parse failed for {src:?}: {e}"));
    let opts = EvalOptions {
        backend: Backend::Vm,
        ..Default::default()
    };
    eval_bars_ir_with_options(&script, bars, &opts)
        .unwrap_or_else(|e| panic!("vm failed for {src:?}: {e}"))
        .values
}

fn fnum(v: &Value) -> f64 {
    match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        Value::Na => f64::NAN,
        other => panic!("expected number, got {other:?}"),
    }
}

fn assert_series(xs: &[Value], want: &[f64]) {
    assert_eq!(xs.len(), want.len(), "length mismatch: {xs:?} vs {want:?}");
    for (i, (v, w)) in xs.iter().zip(want).enumerate() {
        let got = fnum(v);
        assert!(
            got.to_bits() == w.to_bits() || (got.is_nan() && w.is_nan()),
            "bar {i}: got {got}, want {w}"
        );
    }
}

const SHADOW: &str = "x = 0.0\nif close > open\n    x = 1.0\nelse\n    x = 2.0\nx\n";
const WRITE_THROUGH: &str = "x = 0.0\nif close > open\n    x := 1.0\nelse\n    x := 2.0\nx\n";
const NESTED: &str =
    "x = 0.0\nif close > open\n    x = 1.0\n    if close > 11.0\n        x = 2.0\n    else\n        x = 3.0\nx\n";

#[test]
fn plain_assign_in_block_leaves_outer_alone_interp() {
    // The bug: interpreter wrote the block-local `x` into the outer
    // tracked buffer, leaking the block value outward.
    assert_series(&interp(SHADOW, &alt_bars()), &[0.0; 6]);
}

#[test]
fn plain_assign_in_block_leaves_outer_alone_vm() {
    assert_series(&vm(SHADOW, &alt_bars()), &[0.0; 6]);
}

#[test]
fn reassign_writes_through_in_block() {
    let bars = alt_bars();
    let want = [1.0, 2.0, 1.0, 2.0, 1.0, 2.0];
    assert_series(&interp(WRITE_THROUGH, &bars), &want);
    assert_series(&vm(WRITE_THROUGH, &bars), &want);
}

#[test]
fn nested_block_shadow_never_leaks() {
    let bars = alt_bars();
    assert_series(&interp(NESTED, &bars), &[0.0; 6]);
    assert_series(&vm(NESTED, &bars), &[0.0; 6]);
}

#[test]
fn outer_tracked_history_not_polluted_by_block() {
    // `x[1]` reads the OUTER buffer; the block's `x = 1.0` must not land in it.
    let src = "x = 0.0\nif close > open\n    x = 1.0\nx[1]\n";
    let bars = alt_bars();
    let want = [f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0];
    assert_series(&interp(src, &bars), &want);
    assert_series(&vm(src, &bars), &want);
}

#[test]
fn same_scope_rebind_keeps_single_tracked_buffer() {
    // Two `=` in the same scope share one tracked buffer: the second write
    // overwrites the first in the same slot, visible via history.
    let src = "x = 10.0\nx = 20.0\nx[1]\n";
    let bars = alt_bars();
    let want = [f64::NAN, 20.0, 20.0, 20.0, 20.0, 20.0];
    assert_series(&interp(src, &bars), &want);
    assert_series(&vm(src, &bars), &want);
}

#[test]
fn same_scope_block_rebind_stays_local() {
    // Two `=` in one block both bind the block-local buffer; the outer `x`
    // keeps its value.
    let src = "x = 0.0\nif close > open\n    x = 1.0\n    x = 2.0\nx\n";
    let bars = alt_bars();
    assert_series(&interp(src, &bars), &[0.0; 6]);
    assert_series(&vm(src, &bars), &[0.0; 6]);
}

// A plain `=` on a `var`/`varip` name inside a block binds a block-local;
// the var itself is untouched (VM semantics, pinned against both engines).
// A plain `=` in the *same* scope as the `var` binds the var itself.
#[test]
fn var_plain_assign_in_block_binds_block_local() {
    let src = "var x = 0.0\nif close > open\n    x = 1.0\nx\n";
    let bars = alt_bars();
    assert_series(&interp(src, &bars), &[0.0; 6]);
    assert_series(&vm(src, &bars), &[0.0; 6]);
}

#[test]
fn varip_plain_assign_in_block_binds_block_local() {
    let src = "varip x = 0.0\nif close > open\n    x = 1.0\nx\n";
    let bars = alt_bars();
    assert_series(&interp(src, &bars), &[0.0; 6]);
    assert_series(&vm(src, &bars), &[0.0; 6]);
}

#[test]
fn var_plain_assign_same_scope_binds_the_var() {
    let src = "var x = 0.0\nx = 1.0\nx\n";
    let bars = alt_bars();
    assert_series(&interp(src, &bars), &[1.0; 6]);
    assert_series(&vm(src, &bars), &[1.0; 6]);
}

#[test]
fn varip_plain_assign_same_scope_binds_the_var() {
    let src = "varip x = 0.0\nx = 1.0\nx\n";
    let bars = alt_bars();
    assert_series(&interp(src, &bars), &[1.0; 6]);
    assert_series(&vm(src, &bars), &[1.0; 6]);
}

#[test]
fn var_block_assign_does_not_pollute_history() {
    // VM-pinned: outer `x[1]` history is untouched by the block's `=`,
    // while `:=` in the same position lands in the var buffer.
    let shadow = "var x = 0.0\nif close > open\n    x = 1.0\nx[1]\n";
    let through = "var x = 0.0\nif close > open\n    x := 1.0\nx[1]\n";
    let bars = alt_bars();
    assert_series(&interp(shadow, &bars), &[f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_series(&vm(shadow, &bars), &[f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_series(
        &interp(through, &bars),
        &[f64::NAN, 1.0, 1.0, 1.0, 1.0, 1.0],
    );
    assert_series(&vm(through, &bars), &[f64::NAN, 1.0, 1.0, 1.0, 1.0, 1.0]);
}

#[test]
fn var_block_aug_assign_writes_through() {
    let src = "var x = 10.0\nif close > open\n    x += 1.0\nx\n";
    let bars = alt_bars();
    assert_series(&interp(src, &bars), &[11.0, 11.0, 12.0, 12.0, 13.0, 13.0]);
    assert_series(&vm(src, &bars), &[11.0, 11.0, 12.0, 12.0, 13.0, 13.0]);
}

#[test]
fn var_same_scope_double_assign_shares_history() {
    let src = "var x = 0.0\nx = 1.0\nx = 2.0\nx[1]\n";
    let bars = alt_bars();
    let want = [f64::NAN, 2.0, 2.0, 2.0, 2.0, 2.0];
    assert_series(&interp(src, &bars), &want);
    assert_series(&vm(src, &bars), &want);
}

#[test]
fn var_reassign_writes_through_everywhere() {
    // `var` persists across bars; `:=` writes through in both engines, so
    // once set on bar 0 the value sticks on every later bar.
    let src = "var x = 0.0\nif close > open\n    x := 1.0\nx\n";
    let bars = alt_bars();
    let want = [1.0; 6];
    assert_series(&interp(src, &bars), &want);
    assert_series(&vm(src, &bars), &want);
}

#[test]
fn aug_assign_writes_through_nearest_visible() {
    let src = "x = 0.0\nif close > open\n    x += 1.0\nx\n";
    let bars = alt_bars();
    let want = [1.0, 0.0, 1.0, 0.0, 1.0, 0.0];
    assert_series(&interp(src, &bars), &want);
    assert_series(&vm(src, &bars), &want);
}

#[test]
fn backends_bit_identical_on_block_scope_scripts() {
    for (name, src) in [
        ("shadow", SHADOW),
        ("write-through", WRITE_THROUGH),
        ("nested", NESTED),
    ] {
        let bars = alt_bars();
        let i = interp(src, &bars);
        let v = vm(src, &bars);
        assert_eq!(i.len(), v.len(), "{name}: length mismatch");
        for (k, (a, b)) in i.iter().zip(&v).enumerate() {
            let (na, nb) = (fnum(a), fnum(b));
            assert!(
                na.to_bits() == nb.to_bits() || (na.is_nan() && nb.is_nan()),
                "{name}: bar {k} differs: interp {na} vs vm {nb}"
            );
        }
    }
}
