//! L2 optimisation passes — IR→IR transforms (`docs/01-architecture.md` §4). Conservative passes such
//! as `merge_collinear` preserve simulation metrics.
//!
//! **Arc fitting is disabled.** No pipeline here runs `arc_fit`: it never checks how far a chord lies
//! from the arc that replaces it, so it turned a square into a circle. See its own documentation.
//!
//! `merge_collinear` is the first: it coalesces consecutive collinear moves that share *all* process
//! state (feedrate, bead, channels, orientation, travel/extrude) and the same filament per millimetre
//! into one longer move — dropping the redundant intermediate point. Length, volume and filament are
//! summed, so `simulate` is unchanged except for the (now lower) segment count.

mod adaptive_speed;
mod arc;
mod coasting;
mod engagement;
mod lookahead;
mod merge;
mod scurve;
mod travel;
mod z_hop;

#[cfg(test)]
mod tests;

use crate::ir::Toolpath;
use crate::profile::MachineKinematics;
use crate::verify::{errors_and_unchecked, errors_by_declared_length, Contracts, RuleId};

pub use self::adaptive_speed::{
    adaptive_speed, adaptive_speed_with_kinematics, adaptive_speed_with_params,
};
pub(crate) use self::adaptive_speed::{
    get_tangents, junction_cos_half_angle, junction_velocity_limit_mm_s,
};
#[allow(deprecated)]
pub use self::arc::arc_fit;
pub use self::coasting::{coasting, coasting_with_dist};
pub use self::engagement::{
    apply_chip_thinning_compensation, calculate_chip_thinning_multiplier,
    calculate_radial_engagement_angle, generate_trochoidal_corner_peel, generate_trochoidal_slot,
    optimize_constant_mrr, optimize_corner_feedrate, optimize_radial_engagement,
};
pub use self::lookahead::{
    angle_between_orientations_deg, optimize_five_axis_lookahead, FiveAxisLookaheadParams,
};
pub use self::merge::merge_collinear;
pub use self::scurve::{calculate_scurve_profile, SCurveParams, SCurveProfile};
pub use self::travel::travel_reorder;
pub use self::z_hop::{z_hop, z_hop_with_params};

/// The optimisation aggressiveness a caller opts into. Every mode is gated against the verifier the same
/// way (see [`apply_gated`]): a span's rewrite is kept only when it introduces no new error rule
/// (`docs/11-profiles-and-reports.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptimizeMode {
    /// Geometry canonicalisation only (`merge_collinear`), gated per span.
    Safe,
    /// `Safe` plus conservative `adaptive_speed` shaping (junction/curvature feedrate scaling); no
    /// reordering, coasting or z-hop.
    Balanced,
    /// The full order-changing pipeline on top of `Balanced`: also `coasting`, `travel_reorder` and
    /// `z_hop`.
    Max,
}

/// The standard L2 optimisation pipeline exposed by every adapter. It only runs geometry-local passes
/// that do not reorder authored/source motion.
pub fn optimize_pipeline(tp: &Toolpath) -> Toolpath {
    merge_collinear(tp)
}

/// The `safe` optimisation pipeline: exactly the geometry-canonicalisation subset (`merge_collinear`).
/// It is the body of [`optimize_pipeline`] under a name that pins its `safe`-mode role;
/// it deliberately excludes the adaptive-speed / coasting / travel-reorder / z-hop passes (reserved for
/// `balanced`/`max`).
pub fn safe_pipeline(tp: &Toolpath) -> Toolpath {
    merge_collinear(tp)
}

/// The `balanced` optimisation pipeline: the [`safe_pipeline`] geometry subset followed by conservative
/// `adaptive_speed` shaping (junction/curvature feedrate scaling). It deliberately stops short of the
/// order-changing `coasting` / `travel_reorder` / `z_hop` passes (reserved for `max`).
///
/// When `kinematics` carries a profile's deterministic machine limits, the shaping uses its max
/// acceleration for the arc centripetal limit and its max junction velocity for an absolute per-junction
/// feedrate cap (see [`adaptive_speed_with_kinematics`]); otherwise it falls back to the built-in 500
/// mm/s² acceleration with no junction-velocity cap.
pub fn balanced_pipeline(tp: &Toolpath, kinematics: Option<&MachineKinematics>) -> Toolpath {
    let safe = safe_pipeline(tp);
    match kinematics {
        Some(k) => adaptive_speed_with_kinematics(
            &safe,
            k.max_acceleration_mm_s2.unwrap_or(500.0),
            k.max_junction_velocity_mm_s,
        ),
        None => adaptive_speed(&safe),
    }
}

/// The `max` optimisation pipeline: the full order-changing body
/// (`merge_collinear` → `adaptive_speed` → `coasting` → `travel_reorder` → `z_hop`). This may reduce
/// travel/segment count but can change thermal/seam/process sequencing, so it is only reached
/// through the per-span gate.
pub fn max_pipeline(tp: &Toolpath) -> Toolpath {
    optimize_aggressive_pipeline(tp)
}

/// The IR→IR pipeline a given [`OptimizeMode`] runs before the gate decides whether to keep it. Only
/// `balanced` consumes `kinematics`; `safe` and `max` ignore it.
fn pipeline_for(
    mode: OptimizeMode,
    tp: &Toolpath,
    kinematics: Option<&MachineKinematics>,
) -> Toolpath {
    match mode {
        OptimizeMode::Safe => safe_pipeline(tp),
        OptimizeMode::Balanced => balanced_pipeline(tp, kinematics),
        OptimizeMode::Max => max_pipeline(tp),
    }
}

/// The outcome of a single gated rewrite ([`apply_gated`] / [`apply_safe_gated`]).
#[derive(Debug, Clone)]
pub struct GatedResult {
    /// The rewritten toolpath when accepted, or the input verbatim when rejected.
    pub toolpath: Toolpath,
    /// Whether the rewrite was accepted (introduced no new error rule).
    pub accepted: bool,
    /// The error rule ids the rewrite would have *introduced* (empty when accepted), and `not-checked` if
    /// it would have hidden one.
    pub new_error_rules: Vec<String>,
}

/// Run the pipeline for `mode` and accept the result only if it introduces no **new** error rule
/// relative to the input under `contracts`. Pre-existing input errors do not block; new warning-only
/// findings do not block, with one exception: a rule that gives errors and can no longer be checked for
/// want of a value that the input did not need (`not-checked`). Where the start of a move is unknown in
/// both, `max-flow` and `bead-volume` are compared by its declared length. On rejection the input is
/// returned verbatim, with the offending rule ids in `new_error_rules`. Apply this per motion span so a
/// rejected span passes through while its neighbours are still rewritten.
pub fn apply_gated(
    tp: &Toolpath,
    contracts: &Contracts,
    mode: OptimizeMode,
    kinematics: Option<&MachineKinematics>,
) -> GatedResult {
    let rewritten = pipeline_for(mode, tp, kinematics);
    let (pre_errors, pre_unchecked) = errors_and_unchecked(tp, contracts);
    let (mut new_errors, post_unchecked) = errors_and_unchecked(&rewritten, contracts);
    let pre_declared = errors_by_declared_length(tp, contracts);
    new_errors.extend(&errors_by_declared_length(&rewritten, contracts) - &pre_declared);
    new_errors.retain(|rule| !pre_errors.contains(rule));
    if !post_unchecked.is_subset(&pre_unchecked) {
        new_errors.insert(RuleId::NotChecked);
    }
    let mut new_error_rules: Vec<String> =
        new_errors.iter().map(|r| r.as_str().to_string()).collect();
    new_error_rules.sort_unstable();

    if new_error_rules.is_empty() {
        GatedResult {
            toolpath: rewritten,
            accepted: true,
            new_error_rules: vec![],
        }
    } else {
        GatedResult {
            toolpath: tp.clone(),
            accepted: false,
            new_error_rules,
        }
    }
}

/// The `safe`-mode gate: [`apply_gated`] with [`OptimizeMode::Safe`]. Kept as a thin wrapper for the
/// existing callers/tests. `safe` ignores kinematics, so this passes `None`.
pub fn apply_safe_gated(tp: &Toolpath, contracts: &Contracts) -> GatedResult {
    apply_gated(tp, contracts, OptimizeMode::Safe, None)
}

/// An order-changing L2 optimisation pipeline. This may reduce travel but can change thermal/seam/process
/// sequencing, so callers should expose it as an explicit opt-in.
pub fn optimize_aggressive_pipeline(tp: &Toolpath) -> Toolpath {
    let tp = merge_collinear(tp);
    let tp = adaptive_speed(&tp);
    let tp = coasting(&tp);
    let tp = travel_reorder(&tp);
    z_hop(&tp)
}
