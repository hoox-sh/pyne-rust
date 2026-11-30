// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Scaffolding floor — the week-1 kill-gate measurement.
//!
//! Design: `.oo/perf/phase6a-compiled-backend.md` §3.5 / §8. The compiled
//! unit is the *whole* bar loop; this module compiles the smallest honest
//! such loop: for each bar it loads the five OHLCV seed columns plus `time`,
//! folds them into a floating-point checksum, bumps a bar counter, honours a
//! per-bar fuel budget, and writes two words back at the end. No `Value`
//! enum, no series machinery — only the floor that any compiled bar loop has
//! to clear before the tier-1 lowering is worth building.
//!
//! Kill gate (design §8): if the measured cost of this loop is **> 100 ns/bar**
//! on the host, the spike stops and reports NO-GO before any real lowering.
//!
//! The context layout is shared between Rust and the generated code through
//! `offset_of!` constants only — never hand-maintained numbers.

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, AbiParam, BlockArg, InstBuilder, MemFlagsData, Signature};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Linkage, Module};

use super::native_isa;

const _: () = assert!(std::mem::size_of::<usize>() == 8, "spike is x86_64-only");

const OFF_OPEN: i32 = std::mem::offset_of!(FloorCtx, open) as i32;
const OFF_HIGH: i32 = std::mem::offset_of!(FloorCtx, high) as i32;
const OFF_LOW: i32 = std::mem::offset_of!(FloorCtx, low) as i32;
const OFF_CLOSE: i32 = std::mem::offset_of!(FloorCtx, close) as i32;
const OFF_VOLUME: i32 = std::mem::offset_of!(FloorCtx, volume) as i32;
const OFF_TIME: i32 = std::mem::offset_of!(FloorCtx, time) as i32;
const OFF_N: i32 = std::mem::offset_of!(FloorCtx, n) as i32;
const OFF_FUEL: i32 = std::mem::offset_of!(FloorCtx, fuel) as i32;
const OFF_CHECKSUM: i32 = std::mem::offset_of!(FloorCtx, checksum) as i32;
const OFF_BARS: i32 = std::mem::offset_of!(FloorCtx, bars) as i32;

/// Shared context block: input column pointers, loop bound, fuel, and the
/// two output words. Field order is part of the JIT ABI — the generated
/// code reads fields at the `offset_of!` offsets above.
// P1-4 (phase 8c): layout invariants for the FFI context.
const _: () = assert!(std::mem::align_of::<FloorCtx>() == 8);
const _: () = assert!(std::mem::offset_of!(FloorCtx, open).is_multiple_of(8));
const _: () = assert!(std::mem::offset_of!(FloorCtx, n).is_multiple_of(8));
const _: () = assert!(std::mem::offset_of!(FloorCtx, fuel).is_multiple_of(8));
const _: () = assert!(std::mem::offset_of!(FloorCtx, checksum).is_multiple_of(8));
const _: () = assert!(std::mem::offset_of!(FloorCtx, bars).is_multiple_of(8));

#[repr(C)]
pub struct FloorCtx {
    pub open: *const f64,
    pub high: *const f64,
    pub low: *const f64,
    pub close: *const f64,
    pub volume: *const f64,
    pub time: *const i64,
    /// Number of bars to process (`n >= 0`).
    pub n: i64,
    /// Per-run fuel: decremented once per bar; the loop bails with
    /// [`FLOOR_FUEL_EXHAUSTED`] when it would go negative.
    pub fuel: i64,
    /// Output: running checksum folded over all processed bars.
    pub checksum: f64,
    /// Output: number of bars actually processed.
    pub bars: i64,
}

/// Result code returned by the compiled kernel: normal completion.
pub const FLOOR_OK: i32 = crate::jit::JitExit::Ok as i32;
/// Result code returned by the compiled kernel: fuel ran out mid-loop.
pub const FLOOR_FUEL_EXHAUSTED: i32 = crate::jit::JitExit::FuelExhausted as i32;

/// Outcome of one floor run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloorOutcome {
    pub checksum: f64,
    pub bars: i64,
    /// True when the kernel stopped early on fuel rather than `n`.
    pub fuel_exhausted: bool,
}

/// A compiled floor kernel. Not `Send`/`Sync` on purpose: the spike drives it
/// from one thread, like the VM.
pub struct FloorKernel {
    _module: JITModule,
    func: unsafe extern "C" fn(*mut FloorCtx) -> i32,
}

impl FloorKernel {
    /// Compile the floor kernel for the host ISA (x86_64 only for now).
    pub fn compile() -> Result<Self, String> {
        let isa = native_isa()?;
        let frontend_config = isa.frontend_config();
        let ptr_ty = isa.pointer_type();
        let jit_builder = JITBuilder::with_isa(isa, default_libcall_names());
        let mut module = JITModule::new(jit_builder);

        let mut sig = Signature::new(CallConv::SystemV);
        sig.params.push(AbiParam::new(ptr_ty));
        sig.returns.push(AbiParam::new(types::I32));

        let mut ctx = module.make_context();
        ctx.func.signature = sig;

        {
            let mut builder_ctx = FunctionBuilderContext::new();
            let mut fb = FunctionBuilder::new(&mut ctx.func, &mut builder_ctx);

            let entry = fb.create_block();
            let loop_header = fb.create_block();
            let fuel_check = fb.create_block();
            let work = fb.create_block();
            let exit_ok = fb.create_block();
            let exit_fuel = fb.create_block();

            fb.append_block_params_for_function_params(entry);
            let flags = MemFlagsData::trusted();

            // ---- entry: load loop-invariant pointers, enter the loop ----
            fb.switch_to_block(entry);
            let ctx_ptr = fb.block_params(entry)[0];
            let n = fb.ins().load(types::I64, flags, ctx_ptr, OFF_N);
            let fuel0 = fb.ins().load(types::I64, flags, ctx_ptr, OFF_FUEL);
            let p_open = fb.ins().load(ptr_ty, flags, ctx_ptr, OFF_OPEN);
            let p_high = fb.ins().load(ptr_ty, flags, ctx_ptr, OFF_HIGH);
            let p_low = fb.ins().load(ptr_ty, flags, ctx_ptr, OFF_LOW);
            let p_close = fb.ins().load(ptr_ty, flags, ctx_ptr, OFF_CLOSE);
            let p_volume = fb.ins().load(ptr_ty, flags, ctx_ptr, OFF_VOLUME);
            let p_time = fb.ins().load(ptr_ty, flags, ctx_ptr, OFF_TIME);
            let zero = fb.ins().iconst(types::I64, 0);
            let acc0 = fb.ins().f64const(0.0);
            fb.ins().jump(
                loop_header,
                &[
                    BlockArg::Value(zero),
                    BlockArg::Value(acc0),
                    BlockArg::Value(fuel0),
                ],
            );

            // ---- loop header: exit test ----
            fb.switch_to_block(loop_header);
            let i = fb.append_block_param(loop_header, types::I64);
            let acc = fb.append_block_param(loop_header, types::F64);
            let fuel = fb.append_block_param(loop_header, types::I64);
            let done = fb.ins().icmp(IntCC::SignedGreaterThanOrEqual, i, n);
            fb.ins().brif(
                done,
                exit_ok,
                &[BlockArg::Value(acc), BlockArg::Value(i)],
                fuel_check,
                &[
                    BlockArg::Value(i),
                    BlockArg::Value(acc),
                    BlockArg::Value(fuel),
                ],
            );

            // ---- fuel check: one unit per bar, bail before going negative ----
            fb.switch_to_block(fuel_check);
            let f_i = fb.append_block_param(fuel_check, types::I64);
            let f_acc = fb.append_block_param(fuel_check, types::F64);
            let f_fuel = fb.append_block_param(fuel_check, types::I64);
            let fuel2 = fb.ins().iadd_imm_s(f_fuel, -1);
            fb.ins().store(flags, fuel2, ctx_ptr, OFF_FUEL);
            let fuel_ok = fb.ins().icmp(IntCC::SignedGreaterThanOrEqual, fuel2, zero);
            fb.ins().brif(
                fuel_ok,
                work,
                &[
                    BlockArg::Value(f_i),
                    BlockArg::Value(f_acc),
                    BlockArg::Value(fuel2),
                ],
                exit_fuel,
                &[BlockArg::Value(f_acc), BlockArg::Value(f_i)],
            );

            // ---- body: load seeds, fold into the checksum ----
            fb.switch_to_block(work);
            let w_i = fb.append_block_param(work, types::I64);
            let w_acc = fb.append_block_param(work, types::F64);
            let w_fuel = fb.append_block_param(work, types::I64);
            let byte_off = fb.ins().imul_imm_s(w_i, 8);
            let a_open = fb.ins().iadd(p_open, byte_off);
            let a_high = fb.ins().iadd(p_high, byte_off);
            let a_low = fb.ins().iadd(p_low, byte_off);
            let a_close = fb.ins().iadd(p_close, byte_off);
            let a_vol = fb.ins().iadd(p_volume, byte_off);
            let a_time = fb.ins().iadd(p_time, byte_off);
            let o = fb.ins().load(types::F64, flags, a_open, 0);
            let h = fb.ins().load(types::F64, flags, a_high, 0);
            let l = fb.ins().load(types::F64, flags, a_low, 0);
            let c = fb.ins().load(types::F64, flags, a_close, 0);
            let v = fb.ins().load(types::F64, flags, a_vol, 0);
            // Keep the time load live but keep the magnitude small so the
            // checksum stays exact in f64 for any plausible bar count.
            let t = fb.ins().load(types::I64, flags, a_time, 0);
            let t_small = fb.ins().band_imm_u(t, 1023);
            let t_f = fb.ins().fcvt_from_sint(types::F64, t_small);
            // (o + h) + (l + c) + v + (t & 1023)
            let s1 = fb.ins().fadd(o, h);
            let s2 = fb.ins().fadd(l, c);
            let s3 = fb.ins().fadd(s1, s2);
            let s4 = fb.ins().fadd(s3, v);
            let s5 = fb.ins().fadd(s4, t_f);
            let acc2 = fb.ins().fadd(w_acc, s5);
            let i2 = fb.ins().iadd_imm_s(w_i, 1);
            fb.ins().jump(
                loop_header,
                &[
                    BlockArg::Value(i2),
                    BlockArg::Value(acc2),
                    BlockArg::Value(w_fuel),
                ],
            );

            // ---- exits ----
            fb.switch_to_block(exit_ok);
            let e_acc = fb.append_block_param(exit_ok, types::F64);
            let e_i = fb.append_block_param(exit_ok, types::I64);
            fb.ins().store(flags, e_acc, ctx_ptr, OFF_CHECKSUM);
            fb.ins().store(flags, e_i, ctx_ptr, OFF_BARS);
            let ok = fb.ins().iconst(types::I32, FLOOR_OK as i64);
            fb.ins().return_(&[ok]);

            fb.switch_to_block(exit_fuel);
            let x_acc = fb.append_block_param(exit_fuel, types::F64);
            let x_i = fb.append_block_param(exit_fuel, types::I64);
            fb.ins().store(flags, x_acc, ctx_ptr, OFF_CHECKSUM);
            fb.ins().store(flags, x_i, ctx_ptr, OFF_BARS);
            let exhausted = fb.ins().iconst(types::I32, FLOOR_FUEL_EXHAUSTED as i64);
            fb.ins().return_(&[exhausted]);

            fb.seal_all_blocks();
            fb.finalize(frontend_config);
        }

        let id = module
            .declare_function("pyne_floor_bars", Linkage::Export, &ctx.func.signature)
            .map_err(|e| e.to_string())?;
        module
            .define_function(id, &mut ctx)
            .map_err(|e| e.to_string())?;
        module.clear_context(&mut ctx);
        module.finalize_definitions().map_err(|e| e.to_string())?;
        let ptr = module.get_finalized_function(id);
        // SAFETY: `ptr` points at executable memory owned by `module`, which
        // is moved into `FloorKernel` and outlives every call. The signature
        // matches `FloorCtx`'s documented layout.
        let func = unsafe {
            std::mem::transmute::<*const u8, unsafe extern "C" fn(*mut FloorCtx) -> i32>(ptr)
        };
        Ok(FloorKernel {
            _module: module,
            func,
        })
    }

    /// Run the floor kernel over the given columns. All slices must have the
    /// same length. Fuel defaults to one unit per bar (the design minimum);
    /// pass a smaller value to exercise the fuel-exhaustion path.
    pub fn run(&self, columns: &FloorColumns<'_>, fuel: Option<i64>) -> FloorOutcome {
        let n = columns.open.len();
        assert_eq!(columns.high.len(), n, "floor: column length mismatch");
        assert_eq!(columns.low.len(), n, "floor: column length mismatch");
        assert_eq!(columns.close.len(), n, "floor: column length mismatch");
        assert_eq!(columns.volume.len(), n, "floor: column length mismatch");
        assert_eq!(columns.time.len(), n, "floor: column length mismatch");
        let mut ctx = FloorCtx {
            open: columns.open.as_ptr(),
            high: columns.high.as_ptr(),
            low: columns.low.as_ptr(),
            close: columns.close.as_ptr(),
            volume: columns.volume.as_ptr(),
            time: columns.time.as_ptr(),
            n: n as i64,
            fuel: fuel.unwrap_or(n as i64),
            checksum: 0.0,
            bars: 0,
        };
        // SAFETY: `func` was built for exactly this signature; `ctx` is a
        // valid, aligned `FloorCtx` whose pointers reference slices that
        // outlive the call; the generated code only touches `n` bars.
        let code = unsafe { (self.func)(&mut ctx) };
        FloorOutcome {
            checksum: ctx.checksum,
            bars: ctx.bars,
            fuel_exhausted: code != FLOOR_OK,
        }
    }
}

/// Borrowed column views for one floor run.
pub struct FloorColumns<'a> {
    pub open: &'a [f64],
    pub high: &'a [f64],
    pub low: &'a [f64],
    pub close: &'a [f64],
    pub volume: &'a [f64],
    pub time: &'a [i64],
}

#[cfg(test)]
mod tests {
    use super::*;

    type ColSet = (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<i64>);

    fn cols(n: usize) -> ColSet {
        let closes: Vec<f64> = (0..n).map(|i| 100.0 + (i as f64 * 0.5).sin()).collect();
        let opens: Vec<f64> = closes.iter().map(|c| c - 0.25).collect();
        let highs: Vec<f64> = closes.iter().map(|c| c + 1.0).collect();
        let lows: Vec<f64> = closes.iter().map(|c| c - 1.0).collect();
        let vols: Vec<f64> = (0..n).map(|i| 1000.0 + (i % 50) as f64).collect();
        let times: Vec<i64> = (0..n).map(|i| (i as i64 + 1) * 86_400_000).collect();
        (opens, highs, lows, closes, vols, times)
    }

    #[test]
    fn floor_counts_every_bar() {
        let kernel = FloorKernel::compile().expect("floor compile");
        let (o, h, l, c, v, t) = cols(10_000);
        let out = kernel.run(
            &FloorColumns {
                open: &o,
                high: &h,
                low: &l,
                close: &c,
                volume: &v,
                time: &t,
            },
            None,
        );
        assert_eq!(out.bars, 10_000);
        assert!(!out.fuel_exhausted);
        assert!(out.checksum.is_finite());
        // Deterministic: same inputs, same checksum.
        let out2 = kernel.run(
            &FloorColumns {
                open: &o,
                high: &h,
                low: &l,
                close: &c,
                volume: &v,
                time: &t,
            },
            None,
        );
        assert_eq!(out.checksum.to_bits(), out2.checksum.to_bits());
    }

    #[test]
    fn floor_respects_fuel() {
        let kernel = FloorKernel::compile().expect("floor compile");
        let (o, h, l, c, v, t) = cols(1_000);
        let out = kernel.run(
            &FloorColumns {
                open: &o,
                high: &h,
                low: &l,
                close: &c,
                volume: &v,
                time: &t,
            },
            Some(7),
        );
        assert!(out.fuel_exhausted);
        assert_eq!(out.bars, 7);
    }
}
