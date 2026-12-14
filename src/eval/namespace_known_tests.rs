// Copyright (C) 2026 jango-blockchained (hoox-sh)
// SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
//! Equivalence between `namespace_member_known` (the allocation-free probe
//! behind PYNE's qualified-path rule) and the actual resolvers.
//!
//! For every namespace and every member the resolver accepts, `known` must
//! agree with `resolver(ns, attr).is_ok()` — an accepted member rejected by
//! the probe would silently break the qualified-path rule for that member;
//! a rejected member reported as known would shadow a local binding that
//! PYNE resolves lexically. The accepted set is enumerated from the same
//! tables the resolvers use; the only hand-copied list is the seven
//! `barstate` flags (declared inline in `barstate_member`'s match, out of
//! scope for the single-source refactor) and it is mirrored here with a
//! comment so a drift fails loudly instead of silently.

use super::builtins;
use super::*;

const ZERO_SPAN: Span = Span {
    start: 0,
    end: 0,
    line: 0,
    column: 0,
};

/// Resolve exactly the way the VM's `GetAttr` does: barstate / timeframe /
/// strategy get their dedicated resolvers; everything else goes through
/// [`namespace_member`] (which itself routes `strategy.*` through
/// `strategy::nested_member` before the builtin tables).
fn resolve_like_vm(ns: &str, attr: &str) -> Result<Value, EvalError> {
    match ns {
        "barstate" => barstate_member(&BarMeta::default(), attr, ZERO_SPAN),
        "timeframe" => timeframe::member(&BarMeta::default(), attr, ZERO_SPAN),
        "strategy" => strategy::member(&Env::new(), attr, ZERO_SPAN),
        _ => namespace_member(ns, attr, ZERO_SPAN),
    }
}

/// Every (namespace, member) pair the resolvers accept, derived from the
/// shared tables. Currency is excluded: its member set is open.
fn accepted_pairs() -> Vec<(&'static str, &'static str)> {
    fn add(
        out: &mut Vec<(&'static str, &'static str)>,
        ns: &'static str,
        members: &[&'static str],
    ) {
        out.extend(members.iter().map(|m| (ns, *m)));
    }
    fn add_pairs<T>(
        out: &mut Vec<(&'static str, &'static str)>,
        ns: &'static str,
        members: &[(&'static str, T)],
    ) {
        out.extend(members.iter().map(|(m, _)| (ns, *m)));
    }

    let mut p = Vec::new();
    // barstate is intentionally inline: `barstate_member` owns its match and
    // the single-source refactor for it is out of scope; mirror the flags.
    add(
        &mut p,
        "barstate",
        &[
            "isfirst",
            "islast",
            "isnew",
            "ishistory",
            "isconfirmed",
            "isrealtime",
            "islastconfirmedhistory",
        ],
    );
    add(&mut p, "timeframe", timeframe::TIMEFRAME_MEMBERS);
    add(&mut p, "strategy", strategy::KNOWN);
    add(&mut p, "strategy", builtins::STRATEGY_DECL_MEMBERS);
    add(&mut p, "strategy.risk", strategy::RISK_MEMBERS);
    add(&mut p, "strategy.oca", builtins::STRATEGY_OCA_MEMBERS);
    add(
        &mut p,
        "strategy.direction",
        builtins::STRATEGY_DIRECTION_MEMBERS,
    );
    add(
        &mut p,
        "strategy.commission",
        builtins::STRATEGY_COMMISSION_MEMBERS,
    );

    add_pairs(&mut p, "math", builtins::MATH_CONSTS);
    add(&mut p, "math", builtins::MATH_FNS);
    add(&mut p, "str", builtins::STR_FNS);
    add(&mut p, "input", builtins::INPUT_FNS);
    add(&mut p, "array", builtins::ARRAY_FNS);
    add(&mut p, "array", &["new_chart"]);
    add(&mut p, "array.new_chart", builtins::ARRAY_NEW_CHART_MEMBERS);
    add_pairs(&mut p, "matrix", super::matrix::MEMBERS);
    add_pairs(&mut p, "map", super::map::MEMBERS);
    add(&mut p, "ta", builtins::TA_FNS);
    add(&mut p, "ticker", builtins::TICKER_MEMBERS);
    add(&mut p, "format", builtins::FORMAT_MEMBERS);
    add_pairs(&mut p, "syminfo", builtins::SYMINFO_MEMBERS);
    add_pairs(&mut p, "color", builtins::NAMED_COLORS);
    add(&mut p, "color", builtins::COLOR_FNS);
    add(&mut p, "plot", builtins::PLOT_STYLE);
    add(&mut p, "plot", super::plots::LINESTYLE_CONSTANTS);
    add_pairs(&mut p, "hline", builtins::HLINE_STYLE);
    add(&mut p, "shape", builtins::SHAPES);
    add(&mut p, "location", builtins::LOCATIONS);
    add(&mut p, "size", builtins::SIZE_MEMBERS);
    add(&mut p, "text", builtins::TEXT_ALIGN);
    add(&mut p, "display", builtins::DISPLAY_MEMBERS);
    add(&mut p, "xloc", builtins::XLOC_MEMBERS);
    add(&mut p, "yloc", builtins::YLOC_MEMBERS);
    add(&mut p, "position", builtins::POSITIONS);
    add(&mut p, "extend", builtins::EXTEND_MEMBERS);
    add(&mut p, "line", builtins::LINE_FNS);
    add_pairs(&mut p, "line", builtins::LINE_STYLE);
    add(&mut p, "label", builtins::LABEL_FNS);
    add_pairs(&mut p, "label", builtins::LABEL_STYLE);
    add(&mut p, "table", builtins::TABLE_FNS);
    add(&mut p, "box", builtins::BOX_FNS);
    add(&mut p, "polyline", builtins::POLYLINE_FNS);
    add(&mut p, "chart", builtins::CHART_MEMBERS);
    add(&mut p, "chart.point", builtins::CHART_POINT_FNS);
    add(&mut p, "linefill", builtins::LINEFILL_FNS);
    add(&mut p, "runtime", builtins::RUNTIME_MEMBERS);
    add(&mut p, "alert", builtins::ALERT_MEMBERS);
    add(&mut p, "log", builtins::LOG_FNS);
    add(&mut p, "footprint", super::host::FOOTPRINT_MEMBERS);
    add(&mut p, "volume_row", super::host::VOLUME_ROW_MEMBERS);
    add(&mut p, "request", builtins::REQUEST_MEMBERS);
    add(&mut p, "aggressor", builtins::AGGRESSOR_MEMBERS);
    p
}

/// Every namespace the probe knows how to answer for, INCLUDING the open-set
/// `currency` (checked separately).
fn all_namespaces() -> Vec<&'static str> {
    let mut ns: Vec<&'static str> = accepted_pairs().into_iter().map(|(ns, _)| ns).collect();
    ns.push("currency");
    ns.sort_unstable();
    ns.dedup();
    ns
}

#[test]
fn known_agrees_with_resolver_for_every_accepted_member() {
    let pairs = accepted_pairs();
    let total = pairs.len();
    for (ns, member) in pairs {
        let known = namespace_member_known(ns, member);
        let resolved = resolve_like_vm(ns, member);
        assert!(
            resolved.is_ok(),
            "resolver rejected table member {ns}.{member} — the shared table is broken"
        );
        assert!(
            known,
            "member_known rejected resolver-accepted member {ns}.{member}"
        );
    }
    eprintln!("equivalence: {total} (namespace, member) pairs checked against resolvers");
    assert_eq!(
        total, 793,
        "namespace table size changed: expected 793 pairs, got {total} — if this is intentional, update the expected count and add an anchor for the changed namespace"
    );
}

#[test]
fn unknown_members_are_rejected_by_both() {
    for ns in all_namespaces() {
        for probe in ["", "zzz_not_a_member_zzz"] {
            // The open-set namespace accepts everything; skip its probes here.
            if ns == "currency" {
                continue;
            }
            assert!(
                !namespace_member_known(ns, probe),
                "member_known accepted {ns}.{probe:?}"
            );
            assert!(
                resolve_like_vm(ns, probe).is_err(),
                "resolver accepted {ns}.{probe:?}"
            );
        }
    }
}

#[test]
fn currency_is_an_open_set_in_both() {
    for probe in ["USD", "EUR", "zzz_not_a_currency_code"] {
        assert!(namespace_member_known("currency", probe));
        assert!(resolve_like_vm("currency", probe).is_ok());
    }
}

/// Anchors: must stay accepted even if a shared table is accidentally
/// shrunk (the enumeration above cannot see a member removed from a table).
#[test]
fn anchor_members_stay_accepted() {
    const ANCHORS: &[(&str, &str)] = &[
        ("math", "abs"),
        ("math", "pi"),
        ("str", "tostring"),
        ("input", "int"),
        ("array", "new"),
        ("array", "new_chart"),
        ("ta", "atr"),
        ("plot", "style_line"),
        ("plot", "linestyle_dashed"),
        ("hline", "style_solid"),
        ("color", "red"),
        ("color", "rgb"),
        ("syminfo", "ticker"),
        ("size", "normal"),
        ("display", "status_line"),
        ("position", "top_left"),
        ("request", "security"),
        ("line", "new"),
        ("table", "new"),
        ("shape", "flag"),
        ("timeframe", "period"),
        ("barstate", "islast"),
        ("strategy", "entry"),
        ("strategy", "avg_price_stock"),
        ("strategy.risk", "max_drawdown"),
        ("strategy.oca", "reduce"),
        ("chart.point", "new"),
        ("runtime", "error"),
        ("aggressor", "buy"),
        ("aggressor", "sell"),
    ];
    for (ns, member) in ANCHORS {
        assert!(
            namespace_member_known(ns, member),
            "anchor {ns}.{member} lost from member_known"
        );
        assert!(
            resolve_like_vm(ns, member).is_ok(),
            "anchor {ns}.{member} no longer resolves"
        );
    }
}
