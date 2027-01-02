//! `dry` — the toolpath compiler CLI. Operates on a Dry IR file (`{version, segments}`, or a fixture
//! wrapping it under an `ir` key). Phase-0 surface: `inspect` / `simulate` / `emit` (`docs/04-tasks.md`).

mod cloud;
mod picture;
mod printer_registry;

use clap::{Parser, Subcommand, ValueEnum};
use dry_core::complete::{complete_file, in_effect};
use dry_core::resolve::ResolveParams;
use dry_core::{
    apply_gated, emit_irbcam_to_writer, emit_otp_to_writer, emit_step_nc, emit_stream_to_writer,
    import_apt_reader_with_limits, import_apt_reader_with_map, import_gcode_reader_with_map,
    import_klipper, optimize_aggressive_pipeline, optimize_pipeline, parse_bounds_csv,
    parse_speed_range_csv, resolve_checked, simulate, simulate_stream,
    trace_summary_with_analytics, trace_summary_with_sources, try_pocket_design, try_tpms_ops,
    verify, verify_stream, AngleUnit, AptFrame, AptImportLimits, AptImportParams, AptUnits,
    BatchFileResult, Contracts, CutMode, Design, DwellPolicy, EmitParams, ExtrusionCarry,
    FirmwareFlavor, GcodeImportParams, ImportedGcode, IrbcamEmitStats, IrbcamFrame, IrbcamLayout,
    Kinematics, KrlFrame, OptimizeMode, OtpEmitStats, PocketOptions, PocketShape, Profile,
    RapidEncoding, ReviewBatch, RewriteReport, RewriteSpanResult, Toolpath, TpmsOptions,
    TraceAnalyticsOptions, UnknownMajorWordPolicy, REFERENCE_FIVE_AXIS_MACHINE,
};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

/// CLI surface for the **rotary-axes** selector on `dry emit` (the `--rotary-axes` flag): which two
/// rotary axes (`ab`/`ac`/`bc`) carry the toolframe orientation for 5-axis words. This is the
/// ab/ac/bc STRING — distinct from the machine motion-limits `kinematics` OBJECT
/// (`--max-accel` / `--junction-velocity`) consumed by `verify` / `rewrite-gcode --mode balanced`.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum RotaryAxesArg {
    Ab,
    Ac,
    Bc,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum EmitOutputFormat {
    /// Emit existing FFF-style G-code (Marlin/Klipper/Duet depending on flavor/profile).
    Gcode,
    /// Emit existing CNC/RS-274 output.
    Rs274,
    /// Emit GRBL (laser) output.
    #[value(alias = "laser")]
    Grbl,
    /// Emit a KUKA KRL module (structure only — never run on a controller; see docs/22-krl-emit.md).
    #[value(alias = "krl")]
    RobotKrl,
    /// Emit Siemens Sinumerik 840D / ONE CNC format.
    Siemens,
    /// Emit Heidenhain TNC conversational CNC format.
    Heidenhain,
    /// Emit Haas NextGen CNC format.
    Haas,
    /// DISABLED: ABB RAPID is refused with an error (speeds 60 times too fast, tool-up pose, dropped
    /// moves). `robot-krl` is a separate emitter.
    #[value(alias = "rapid")]
    RobotRapid,
    /// Emit IRBCAM target list in JSON format.
    #[value(alias = "irbcam-json")]
    Irbcam,
    /// Emit IRBCAM target list in CSV format.
    IrbcamCsv,
    /// Emit ISO 4343 APT-CL format.
    #[value(alias = "apt-cl")]
    Apt,
    /// Emit native OpenToolpath (.otp) package archive.
    #[value(alias = "opentoolpath")]
    Otp,
}

/// CLI surface for [`OptimizeMode`]: the gated optimisation mode selectable on `dry rewrite-gcode`.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum OptimizeModeArg {
    Safe,
    Balanced,
    Max,
}

impl From<OptimizeModeArg> for OptimizeMode {
    fn from(m: OptimizeModeArg) -> Self {
        match m {
            OptimizeModeArg::Safe => OptimizeMode::Safe,
            OptimizeModeArg::Balanced => OptimizeMode::Balanced,
            OptimizeModeArg::Max => OptimizeMode::Max,
        }
    }
}

/// CLI surface for `dry trace-gcode --format`: how the trace is rendered.
#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
enum TraceFormatArg {
    Json,
    Csv,
    LayersCsv,
}

impl From<RotaryAxesArg> for Kinematics {
    fn from(k: RotaryAxesArg) -> Self {
        match k {
            RotaryAxesArg::Ab => Kinematics::Ab {
                pivot_offset: [0.0, 0.0, 0.0],
                rotary_offset: [0.0, 0.0],
            },
            RotaryAxesArg::Ac => Kinematics::Ac {
                pivot_offset: [0.0, 0.0, 0.0],
                rotary_offset: [0.0, 0.0],
            },
            RotaryAxesArg::Bc => Kinematics::Bc {
                pivot_offset: [0.0, 0.0, 0.0],
                rotary_offset: [0.0, 0.0],
            },
        }
    }
}

#[derive(Parser)]
#[command(name = "dry", version, about = "Dry — toolpath compiler CLI")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum PrinterCmd {
    /// Search printers by identity, firmware, motion, material, hardware, and macro capabilities.
    Search {
        /// Free-text printer, vendor, model, or variant query.
        query: Option<String>,
        #[arg(long)]
        vendor: Vec<String>,
        #[arg(long)]
        firmware: Vec<String>,
        #[arg(long)]
        kinematics: Vec<String>,
        #[arg(long)]
        material: Vec<String>,
        #[arg(long)]
        nozzle: Option<f64>,
        #[arg(long)]
        build_x: Option<f64>,
        #[arg(long)]
        build_y: Option<f64>,
        #[arg(long)]
        build_z: Option<f64>,
        /// Require a macro definition id, for example `dry:macro/print-start`.
        #[arg(long = "macro")]
        macro_ids: Vec<String>,
        #[arg(long = "hardware-category")]
        hardware_categories: Vec<String>,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u16).range(1..=100))]
        first: u16,
        /// Emit the complete GraphQL result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Inspect the versioned capabilities and artifacts for one printer.
    Inspect {
        id: String,
        #[arg(long)]
        version: Option<String>,
        /// Emit the complete GraphQL result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Resolve, hash-verify, and download one runtime dry-profile-v1 artifact.
    Resolve {
        id: String,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        material: Option<String>,
        #[arg(long)]
        nozzle: Option<f64>,
        #[arg(long)]
        profile: Option<String>,
        #[arg(short, long)]
        out: Option<String>,
    },
}

#[derive(Subcommand)]
enum LicenseAction {
    /// Verify and store a license token (argument: token string or a file containing it).
    Activate { token_or_file: String },
    /// Show the active license, its tier and expiry state.
    Status,
}

#[derive(Subcommand)]
enum AuthCmd {
    /// Sign in with Dry Cloud's device authorization flow.
    Login,
    /// Show the current account and monthly usage.
    Status,
    /// Remove the locally stored Dry Cloud token.
    Logout,
}

#[derive(Subcommand)]
enum CloudCmd {
    /// Submit G-code for verification by Dry Cloud and wait for the report.
    Verify {
        /// G-code file to upload.
        file: String,
        /// Printer pack id in the public Dry printer registry.
        #[arg(long)]
        printer: String,
        /// Immutable printer-pack version. When omitted, the cloud resolves the registry default.
        #[arg(long)]
        pack_version: Option<String>,
        /// Print the complete verification report as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum GenerateCmd {
    /// Contour-parallel CNC pocket/profile (rect or circle). Writes resolved Dry IR JSON.
    Pocket(Box<PocketArgs>),
    /// DISABLED: refused with an error, because part placement is ignored and other files are
    /// accepted as STEP (issue #402).
    ///
    /// Analytic plane/cylinder/cone/sphere/torus intersection — no mesh tessellation, so no
    /// tessellation error.
    Brep {
        /// STEP (`.step` / `.stp`) file to slice.
        #[arg(long)]
        step: String,
        /// First slice plane, mm.
        #[arg(long, allow_hyphen_values = true, default_value_t = 0.0)]
        z_start: f64,
        /// Last slice plane, mm.
        #[arg(long, allow_hyphen_values = true)]
        z_end: f64,
        /// Layer height, mm.
        #[arg(long, default_value_t = 0.2)]
        layer_height: f64,
        /// Contour samples per slice.
        #[arg(long, default_value_t = 64)]
        samples_per_slice: usize,
        /// Cutting feed, mm/min.
        #[arg(long, default_value_t = 1200.0)]
        feedrate: f64,
        /// Machine/material profile JSON (supplies ResolveParams defaults).
        #[arg(long)]
        profile: Option<String>,
        /// Write the resolved Dry IR JSON here instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// Conformal 5-axis drape over an STL/OBJ triangle mesh. Writes resolved Dry IR JSON.
    ///
    /// BVH-accelerated ray projection (E1.3). The mesh is read from disk, which is why this is the
    /// one capability the browser bindings do not carry.
    Drape {
        /// Triangle mesh to drape onto: `.stl` (ASCII or binary) or `.obj`, chosen by extension.
        #[arg(long)]
        mesh: String,
        /// raster-x | raster-y | zigzag-x | zigzag-y | spiral-concentric
        #[arg(long, default_value = "raster-x")]
        pattern: String,
        /// Stepover line pitch, mm.
        #[arg(long, default_value_t = 1.0)]
        stepover: f64,
        /// Sampling resolution along each path, mm.
        #[arg(long, default_value_t = 0.5)]
        resolution: f64,
        /// Normal standoff offset, mm.
        #[arg(long, allow_hyphen_values = true, default_value_t = 0.0)]
        standoff_offset: f64,
        /// Machine/material profile JSON (supplies ResolveParams defaults).
        #[arg(long)]
        profile: Option<String>,
        /// Write the resolved Dry IR JSON here instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// DISABLED: refused with an error, because every cut came out as a G0 rapid (issue #386).
    ///
    /// Facing and OD turning are separate subcommands because they take genuinely different
    /// parameters — turning is specified by raw/target diameter, cut length and depth of cut, facing
    /// by a target Z and pass count. A merged flag set would be a shape neither engine call has.
    LatheFacing {
        /// Stock outer diameter, mm.
        #[arg(long, default_value_t = 40.0)]
        stock_diameter: f64,
        /// Z the face is cut to, mm.
        #[arg(long, allow_hyphen_values = true, default_value_t = 0.0)]
        target_z: f64,
        /// Radial clearance beyond the stock radius, mm.
        #[arg(long, default_value_t = 2.0)]
        clearance_x: f64,
        /// Axial clearance ahead of the face, mm.
        #[arg(long, default_value_t = 2.0)]
        clearance_z: f64,
        /// Cutting feed, mm/min.
        #[arg(long, default_value_t = 250.0)]
        feedrate: f64,
        /// Spindle speed, RPM.
        #[arg(long, default_value_t = 1200.0)]
        spindle_rpm: f64,
        /// Number of depth passes.
        #[arg(long, default_value_t = 3)]
        passes: usize,
        /// Depth of cut per pass along Z, mm.
        #[arg(long, default_value_t = 0.5)]
        depth_per_pass: f64,
        /// Machine/material profile JSON (supplies ResolveParams defaults).
        #[arg(long)]
        profile: Option<String>,
        /// Write the resolved Dry IR JSON here instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// DISABLED: refused with an error, because every cut came out as a G0 rapid (issue #386).
    LatheTurning {
        /// Starting raw stock diameter, mm.
        #[arg(long, default_value_t = 50.0)]
        raw_diameter: f64,
        /// Finished target outer diameter, mm.
        #[arg(long, default_value_t = 30.0)]
        target_diameter: f64,
        /// Length of cut along Z, mm (cuts from Z0 toward -Z).
        #[arg(long, default_value_t = 45.0)]
        cut_length: f64,
        /// Maximum radial depth of cut per pass, mm.
        #[arg(long, default_value_t = 2.0)]
        depth_of_cut: f64,
        /// Radial allowance left for the finishing pass, mm.
        #[arg(long, default_value_t = 0.5)]
        finish_allowance: f64,
        /// Radial clearance, mm.
        #[arg(long, default_value_t = 2.0)]
        clearance_x: f64,
        /// Axial clearance, mm.
        #[arg(long, default_value_t = 2.0)]
        clearance_z: f64,
        /// Roughing feed, mm/min.
        #[arg(long, default_value_t = 200.0)]
        rough_feedrate: f64,
        /// Finishing feed, mm/min.
        #[arg(long, default_value_t = 120.0)]
        finish_feedrate: f64,
        /// Spindle speed, RPM.
        #[arg(long, default_value_t = 1200.0)]
        spindle_rpm: f64,
        /// Machine/material profile JSON (supplies ResolveParams defaults).
        #[arg(long)]
        profile: Option<String>,
        /// Write the resolved Dry IR JSON here instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// TPMS lattice infill from an option bundle. Writes resolved Dry IR JSON.
    ///
    /// Takes the option bundle as JSON rather than a flag per field, deliberately: `TpmsOptions`
    /// carries 26 fields, and a hand-maintained flag set would drift from it the first time one was
    /// added. This is the same camelCase wire form the Python, wasm and TypeScript SDKs accept and
    /// `conformance/vectors` records, so a bundle is portable across every surface.
    Tpms {
        /// Option bundle as camelCase JSON: a file path, or `-` to read stdin.
        /// Example: `{"surface":"gyroid","cellSize":12,"cellsX":2,"cellsY":2,"cellsZ":1}`.
        #[arg(long, default_value = "-")]
        options: String,
        /// Machine/material profile JSON (supplies ResolveParams defaults).
        #[arg(long)]
        profile: Option<String>,
        /// Write the resolved Dry IR JSON here instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
}

/// Arguments for `dry generate pocket`.
///
/// Split out of [`GenerateCmd`] and boxed there: ~50 arguments carried inline made the enum lopsided
/// (`clippy::large_enum_variant`) the moment a second, smaller subcommand joined it. Extracting them
/// is the lint's structural fix and keeps every future `generate` subcommand cheap to add.
#[derive(clap::Args)]
struct PocketArgs {
    /// rect | circle
    #[arg(long, value_parser = ["rect", "circle"])]
    shape: String,
    #[arg(long, allow_hyphen_values = true)]
    x: Option<f64>,
    #[arg(long, allow_hyphen_values = true)]
    y: Option<f64>,
    #[arg(long)]
    width: Option<f64>,
    #[arg(long)]
    height: Option<f64>,
    #[arg(long, allow_hyphen_values = true)]
    cx: Option<f64>,
    #[arg(long, allow_hyphen_values = true)]
    cy: Option<f64>,
    #[arg(long)]
    radius: Option<f64>,
    /// pocket (clear the interior) | profile (single boundary contour)
    #[arg(long, default_value = "pocket", value_parser = ["pocket", "profile"])]
    cut_mode: String,
    #[arg(long)]
    tool_diameter: f64,
    /// Stepover as a fraction of tool diameter in (0, 1]. Rectangular pockets clamp the
    /// resulting inset to ~0.854 of the diameter, the largest value that still clears corners.
    #[arg(long)]
    stepover: Option<f64>,
    #[arg(long)]
    depth: f64,
    #[arg(long)]
    depth_per_pass: Option<f64>,
    #[arg(long, allow_hyphen_values = true)]
    z_top: Option<f64>,
    #[arg(long, allow_hyphen_values = true)]
    safe_z: Option<f64>,
    /// Cutting feed, mm/min.
    #[arg(long)]
    cut_feed: Option<f64>,
    /// Plunge feed, mm/min (default cut_feed / 3).
    #[arg(long)]
    plunge_feed: Option<f64>,
    /// DISABLED: `true` is refused with an error, because the helix can cut into the pocket's wall
    /// (issue #386). Without it the tool plunges straight down.
    #[arg(long)]
    helical_entry: Option<bool>,
    /// Machine/material profile JSON (supplies ResolveParams defaults).
    #[arg(long)]
    profile: Option<String>,
    /// Write the resolved Dry IR JSON here instead of stdout.
    #[arg(short, long)]
    out: Option<String>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Manage the commercial license (activate a token, show status).
    License {
        #[command(subcommand)]
        action: LicenseAction,
    },
    /// Authenticate with Dry Cloud.
    Auth {
        #[command(subcommand)]
        command: AuthCmd,
        /// Dry Cloud origin. `DRY_CLOUD_URL` takes precedence over the hosted default.
        #[arg(long, global = true)]
        cloud_url: Option<String>,
    },
    /// Run opt-in Dry Cloud operations.
    Cloud {
        #[command(subcommand)]
        command: CloudCmd,
        /// Dry Cloud origin. `DRY_CLOUD_URL` takes precedence over the hosted default.
        #[arg(long, global = true)]
        cloud_url: Option<String>,
    },
    /// Query Dry's hosted printer capability graph.
    Printer {
        #[command(subcommand)]
        command: PrinterCmd,
        /// Registry origin. Can also point at a local or private compatible registry.
        #[arg(
            long,
            global = true,
            default_value = printer_registry::DEFAULT_REGISTRY_URL
        )]
        source: String,
    },
    /// Parse + simulate a Dry IR file and print a concise summary.
    Inspect { file: String },
    /// Simulate a Dry IR file and print its metrics.
    Simulate {
        file: String,
        /// Print metrics as JSON instead of human-readable text.
        #[arg(long)]
        json: bool,
    },
    /// Write a complete printer file for a design: the start of the profile, the motion, the end.
    ///
    /// The file is read back as the firmware of the profile (klipper, marlin or duet) reads it, and is written only
    /// if it makes the moves and pushes the filament of the design. Exit code 1 if not.
    ///
    /// The nozzle temperature and the fan of the design are written before the first move that they hold for, so what the
    /// design states after its last move, dwell or verbatim line is not written, and each such operation is named on
    /// stderr: cooling down and stopping the fan is for the end of the profile. The start of the profile heats the bed, and
    /// the nozzle if the design states no temperature. Until the design has printed, the printer waits for the nozzle
    /// (`M109`) before filament moves, also if the start only sets it. The start also homes X, Y and Z and selects the tool:
    /// without that there is no file, nor for a design that needs another tool than the active one or states another
    /// orientation than (0, 0, 1). The end of the profile counts `E` from 0, and runs with absolute `E` unless the start
    /// leaves it relative.
    ///
    /// The design is also verified against the limits of the profile, as `dry verify` does, with the temperatures that are
    /// in effect in the file. The start and the end of the profile are not verified. An error writes nothing, exit code 1;
    /// a warning is printed and the file is written. Warnings also name what the printer has to have for arcs, and a heater
    /// that the file leaves on.
    ///
    /// It also draws a picture of what the written file will draw, from above and from the side, out of the moves that
    /// were read back. Without `--picture` it replaces only a picture that it drew itself, which it knows by a comment in
    /// the file: one that was edited since is replaced too. Another file there ends the run with exit code 2 before anything
    /// is read, and so does an output that is the design or the profile itself.
    ///
    /// On success it prints the printed length, the filament and the time of the design, the extent of its moves that
    /// print, and where the picture is. Travels reach further than the extent, so it is not all the room that the head
    /// needs. The time is that of `dry simulate`: the moves at their feedrates and the dwells, without acceleration,
    /// heating, the start or the end.
    Compile {
        /// Design JSON, with its operations at `ops` or at `l1.ops`. Its `resolve_params` count before the profile.
        design: String,
        /// Machine/material profile JSON with `firmware.flavor`, `start_gcode` and `end_gcode`.
        #[arg(long)]
        profile: String,
        /// Where to write the G-code.
        #[arg(short, long)]
        out: String,
        /// Also write the resolved Dry IR JSON here.
        #[arg(long)]
        ir: Option<String>,
        /// Also write here, as JSON, what was read back from the file (length, filament and extents) and the time.
        #[arg(long)]
        facts: Option<String>,
        /// Where to draw the picture of the file, an SVG [default: OUT with the extension `svg`].
        #[arg(long, conflicts_with = "no_picture")]
        picture: Option<String>,
        /// Draw no picture.
        #[arg(long)]
        no_picture: bool,
    },
    /// Emit motion g-code for a Dry IR file.
    ///
    /// For a printer this is motion only: no start, no end, no temperature, no fan, no tool change. `dry compile`
    /// writes a complete file.
    Emit {
        file: String,
        /// Emit absolute extrusion (default is relative E).
        #[arg(long)]
        absolute_e: bool,
        /// Machine/material profile JSON to supply defaults and rotary model.
        #[arg(long)]
        profile: Option<String>,
        /// Emit the toolframe orientation (5-axis), for the `robot-krl`, `apt`, `irbcam` and `otp` formats.
        /// DISABLED for g-code: refused with an error, because the rotary output is wrong (issue #386).
        #[arg(long)]
        five_axis: bool,
        /// Emit RS-274 / GRBL / KRL output instead of the default FFF G-code target.
        #[arg(long, visible_alias = "flavor", default_value = "gcode", value_enum)]
        format: EmitOutputFormat,
        /// Rotary axes (ab/ac/bc) that carry the toolframe orientation for 5-axis words. (Accepts the
        /// legacy `--kinematics` alias; this is the rotary-axes STRING, not the motion-limits object.)
        ///
        /// DISABLED: g-code with rotary words is refused for all three models (issue #386). The default is
        /// `bc`; the Python and TypeScript SDKs default to `ab`.
        /// `robot-krl` output is unaffected: that emitter resolves orientation through its own
        /// fixed `Bc` model regardless of this flag.
        #[arg(long, visible_alias = "kinematics", value_enum)]
        rotary_axes: Option<RotaryAxesArg>,
        /// Also write a STEP-NC intent file with the same program to this path.
        #[arg(long)]
        step_nc: Option<String>,
        /// Write to a file instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
        /// Constant spin around tool axis (rz2) in degrees for IRBCAM targets.
        #[arg(long, default_value = "0.0")]
        irbcam_spin_deg: f64,
        /// Rapid move encoding policy for IRBCAM (minus-one or explicit).
        #[arg(long)]
        irbcam_rapid: Option<String>,
        /// Dwell handling policy for IRBCAM (refuse or drop).
        #[arg(long)]
        irbcam_dwell: Option<String>,
        /// Extrusion handling policy for IRBCAM (refuse, motion-only, spindle-rate, or tool-toggle=E,T).
        #[arg(long)]
        irbcam_extrusion: Option<String>,
        /// Decimals for numeric fields in IRBCAM targets (6..=17).
        #[arg(long)]
        irbcam_decimals: Option<u8>,
        /// Angle unit for IRBCAM orientation (deg or rad).
        #[arg(long)]
        irbcam_angle_unit: Option<String>,
        /// Strict mode for IRBCAM emission: fail on any dropped dwells or unhandled extrusion.
        #[arg(long)]
        irbcam_strict: bool,
        /// Part number for APT-CL PARTNO statement.
        #[arg(long)]
        apt_partno: Option<String>,
        /// Machine specification for APT-CL MACHIN statement.
        #[arg(long)]
        apt_machin: Option<String>,
        /// Decimals for numeric fields in APT-CL output.
        #[arg(long)]
        apt_decimals: Option<u8>,
        /// Process domain for OpenToolpath package (additive, subtractive, hybrid, laser, robotics).
        #[arg(long)]
        otp_domain: Option<String>,
        /// Sub-type classification for OpenToolpath package (e.g. milling_5axis, fff).
        #[arg(long)]
        otp_sub_type: Option<String>,
        /// Description of the OpenToolpath package process.
        #[arg(long)]
        otp_description: Option<String>,
        /// Payload serialization format for OpenToolpath package (json, dry0, dry1).
        #[arg(long)]
        otp_payload_format: Option<String>,
        /// Conformance level for OpenToolpath package (strict or relaxed).
        #[arg(long)]
        otp_conformance: Option<String>,
    },
    /// Encode a Dry IR (JSON) file to the chunked streaming binary form.
    Pack {
        file: String,
        /// Output path for the `.dry` binary.
        #[arg(short, long)]
        out: String,
    },
    /// Decode a `.dry` binary back to Dry IR JSON (lossless).
    Unpack {
        file: String,
        /// Write JSON to a file instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// Generate a parametric design and write its resolved Dry IR.
    Generate {
        #[command(subcommand)]
        what: GenerateCmd,
    },
    /// Import a Klipper printer.cfg into a dry machine/material profile (kinematics, retraction, build volume).
    ImportPrinterCfg {
        file: String,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        name: Option<String>,
    },
    /// Import slicer G-code into Dry IR JSON for review, simulation, verification and optimisation.
    ImportGcode {
        file: String,
        /// Machine/material profile JSON to supply import defaults.
        #[arg(long)]
        profile: Option<String>,
        /// Filament diameter in mm, used to recover deposited volume from E motion.
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Optional line width in mm to attach to extruding segments.
        #[arg(long)]
        line_width: Option<f64>,
        /// Optional layer height in mm to attach to extruding segments.
        #[arg(long)]
        layer_height: Option<f64>,
        /// Write Dry IR JSON to a file instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// Review slicer G-code directly, reporting metrics and contract findings with source line numbers.
    ReviewGcode {
        file: String,
        /// Machine/material profile JSON to supply import defaults and verifier contracts.
        #[arg(long)]
        profile: Option<String>,
        /// Filament diameter in mm, used to recover deposited volume from E motion.
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Assumed line width in mm for structural bead and flow checks.
        #[arg(long)]
        line_width: Option<f64>,
        /// Assumed layer height in mm for structural bead and flow checks.
        #[arg(long)]
        layer_height: Option<f64>,
        /// Max volumetric flow (mm³/s).
        #[arg(long)]
        max_flow: Option<f64>,
        /// Build volume as `x0,x1,y0,y1,z0,z1` (mm).
        #[arg(long)]
        bounds: Option<String>,
        /// Require Z to be non-decreasing.
        #[arg(long)]
        monotonic_z: bool,
        /// Minimum nozzle temperature (°C) required to extrude.
        #[arg(long)]
        min_temp: Option<f64>,
        /// Allowed feedrate range `min,max` (mm/min) for extruding moves.
        #[arg(long)]
        speed_range: Option<String>,
        /// Maximum retraction distance (mm).
        #[arg(long)]
        max_retraction_distance: Option<f64>,
        /// Maximum retraction speed (mm/min).
        #[arg(long)]
        max_retraction_speed: Option<f64>,
        /// Maximum travel run distance (mm) allowed without a retraction.
        #[arg(long)]
        max_travel_without_retract: Option<f64>,
        /// Allowed first-layer Z height range `min,max` (mm).
        #[arg(long)]
        first_layer_height_range: Option<String>,
        /// Allowed first-layer feedrate range `min,max` (mm/min).
        #[arg(long)]
        first_layer_speed_range: Option<String>,
        /// Maximum toolhead acceleration (mm/s²) for the arc peak-acceleration check.
        #[arg(long)]
        max_accel: Option<f64>,
        /// Maximum junction (square-corner) velocity (mm/s) for the junction-velocity check.
        #[arg(long)]
        junction_velocity: Option<f64>,
        /// Print metrics/findings as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Import ISO 4343 APT-CL toolpath into Dry IR JSON for review, simulation, verification and optimisation.
    ImportApt {
        file: String,
        /// Machine/material profile JSON to supply import defaults.
        #[arg(long)]
        profile: Option<String>,
        /// Assume program units if UNITS/ is absent (mm or inches).
        #[arg(long)]
        assume_units: Option<String>,
        /// Unknown major word handling policy (refuse or preserve).
        #[arg(long)]
        unknown_major_words: Option<String>,
        /// Relative tolerance for planar arc reconstruction.
        #[arg(long)]
        arc_tolerance_rel: Option<f64>,
        /// Write Dry IR JSON to a file instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// Review ISO 4343 APT-CL directly, reporting metrics and contract findings with source line numbers.
    ReviewApt {
        file: String,
        /// Machine/material profile JSON to supply import defaults and verifier contracts.
        #[arg(long)]
        profile: Option<String>,
        /// Print metrics/findings as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Summarize slicer G-code as fixed-window motion/time-series JSON.
    TraceGcode {
        file: String,
        /// Machine/material profile JSON to supply import defaults.
        #[arg(long)]
        profile: Option<String>,
        /// Filament diameter in mm, used to recover deposited volume from E motion.
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Optional line width in mm to attach to extruding segments.
        #[arg(long)]
        line_width: Option<f64>,
        /// Optional layer height in mm to attach to extruding segments.
        #[arg(long)]
        layer_height: Option<f64>,
        /// Fixed trace window duration in seconds.
        #[arg(long, default_value_t = 5.0)]
        window_s: f64,
        /// Also compute layer linkage and higher-level statistics (`trace.layers`, `trace.analytics`).
        #[arg(long)]
        analytics: bool,
        /// Multiple of the window-peak p50 above which a window is flagged. Requires `--analytics`.
        #[arg(long)]
        flow_outlier_k: Option<f64>,
        /// Output shape: the full JSON report, the per-window CSV, or the per-layer CSV.
        /// `layers-csv` implies `--analytics`, since the analytics pass is the only producer of rows.
        #[arg(long, value_enum, default_value_t = TraceFormatArg::Json)]
        format: TraceFormatArg,
    },
    /// Review a batch of slicer G-code files, emitting a per-file + aggregate `ReviewBatch`.
    ///
    /// Unlike `review-gcode`, an unreadable/unimportable file does not abort the run — it becomes an
    /// `errored` result and every other file is still reviewed. Exit `0` if every file passed, `1` if
    /// every file was inspected and at least one has an error-severity finding, `2` if at least one
    /// file could not be inspected at all (or on a usage error) — `2` outranks `1`.
    ReviewBatch {
        /// G-code files to review, in order.
        files: Vec<String>,
        /// Also read newline-separated paths from this file (`-` for stdin), appended after `files`.
        #[arg(long)]
        files_from: Option<String>,
        /// Machine/material profile JSON to supply import defaults and verifier contracts, shared by
        /// every file in the batch.
        #[arg(long)]
        profile: Option<String>,
        /// Filament diameter in mm, used to recover deposited volume from E motion.
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Assumed line width in mm for structural bead and flow checks.
        #[arg(long)]
        line_width: Option<f64>,
        /// Assumed layer height in mm for structural bead and flow checks.
        #[arg(long)]
        layer_height: Option<f64>,
        /// Print the `ReviewBatch` envelope as JSON.
        #[arg(long)]
        json: bool,
        /// Write the output to a file instead of stdout.
        #[arg(long)]
        out: Option<String>,
    },
    /// Forensics: infer slicer behavior from G-code (slicer, features, layers, hotspots) with confidence tags.
    ForensicsGcode {
        file: String,
        /// Machine/material profile JSON to supply import defaults.
        #[arg(long)]
        profile: Option<String>,
        /// Filament diameter in mm, used to recover deposited volume from E motion.
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Optional line width in mm to attach to extruding segments.
        #[arg(long)]
        line_width: Option<f64>,
        /// Optional layer height in mm to attach to extruding segments.
        #[arg(long)]
        layer_height: Option<f64>,
        /// Print the full ForensicsReport as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Assemble an offline LLM-explanation bundle (trace + forensics + verify + a curated prompt).
    ///
    /// The engine never calls an LLM — `explain` produces a facts-plus-prompt briefing you paste into
    /// Claude (or hand to an agent). Markdown by default; `--json` emits the structured ExplainBundle.
    Explain {
        file: String,
        /// Machine/material profile JSON to supply import defaults and verifier contracts.
        #[arg(long)]
        profile: Option<String>,
        /// Filament diameter in mm, used to recover deposited volume from E motion.
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Assumed line width in mm for structural bead and flow checks.
        #[arg(long)]
        line_width: Option<f64>,
        /// Assumed layer height in mm for structural bead and flow checks.
        #[arg(long)]
        layer_height: Option<f64>,
        /// Max volumetric flow (mm³/s).
        #[arg(long)]
        max_flow: Option<f64>,
        /// Build volume as `x0,x1,y0,y1,z0,z1` (mm).
        #[arg(long)]
        bounds: Option<String>,
        /// Require Z to be non-decreasing.
        #[arg(long)]
        monotonic_z: bool,
        /// Minimum nozzle temperature (°C) required to extrude.
        #[arg(long)]
        min_temp: Option<f64>,
        /// Allowed feedrate range `min,max` (mm/min) for extruding moves.
        #[arg(long)]
        speed_range: Option<String>,
        /// Fixed trace window duration in seconds.
        #[arg(long, default_value_t = 5.0)]
        window_s: f64,
        /// Emit the structured ExplainBundle as JSON instead of Markdown.
        #[arg(long)]
        json: bool,
        /// Write the bundle to this file instead of stdout.
        #[arg(long)]
        out: Option<String>,
        /// Call Claude directly: build the bundle, get recommendations, apply the executable ones,
        /// and report measured before/after results. Requires --model and ANTHROPIC_API_KEY.
        #[arg(long)]
        llm: bool,
        /// Claude model id for --llm (e.g. claude-sonnet-4-6, claude-opus-4-8). Required with --llm.
        #[arg(long)]
        model: Option<String>,
        /// Cap on how many executable recommendations --llm actually applies (highest priority first).
        #[arg(long, default_value_t = 4)]
        max_applies: usize,
    },
    /// Diff two analysed g-code files: settings, time/flow, and safety findings (A → B).
    Compare {
        file_a: String,
        file_b: String,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        filament_diameter: Option<f64>,
        #[arg(long)]
        line_width: Option<f64>,
        #[arg(long)]
        layer_height: Option<f64>,
        #[arg(long, default_value_t = 5.0)]
        window_s: f64,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        out: Option<String>,
        /// Call the model directly: get a narrative over the forensic delta. Requires --model and ANTHROPIC_API_KEY.
        #[arg(long)]
        llm: bool,
        /// Claude model id for --llm (e.g. claude-sonnet-4-6). Required with --llm.
        #[arg(long)]
        model: Option<String>,
    },
    /// Re-emit imported motion while preserving non-motion source G-code lines in place.
    RewriteGcode {
        file: String,
        /// Machine/material profile JSON to supply import defaults.
        #[arg(long)]
        profile: Option<String>,
        /// Filament diameter in mm, used to recover deposited volume from E motion.
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Optional line width in mm to attach to extruding segments.
        #[arg(long)]
        line_width: Option<f64>,
        /// Optional layer height in mm to attach to extruding segments.
        #[arg(long)]
        layer_height: Option<f64>,
        /// Emit absolute extrusion (default is relative E).
        #[arg(long)]
        absolute_e: bool,
        /// Optimise each contiguous source motion span before splicing it back.
        #[arg(long)]
        optimize: bool,
        /// With `--optimize`, also reorder independent extrusion runs to reduce travel. Changes print
        /// order. Refused for CNC programs, like `--mode max`.
        #[arg(long)]
        reorder_travel: bool,
        /// Gated optimisation mode (`safe`|`balanced`|`max`). When set, each motion span is rewritten
        /// only if it introduces no new verifier error: `safe` merges collinear moves, `balanced` adds
        /// adaptive-speed shaping, `max` also reorders travel and adds z-hop. `max` is refused for CNC
        /// programs, whose cuts it would raise by 0.4 mm (issue #382): use `safe`.
        #[arg(long, value_enum)]
        mode: Option<OptimizeModeArg>,
        /// Emit a `RewriteReport` as JSON to stdout (requires `--out` for the rewritten G-code).
        #[arg(long)]
        json: bool,
        /// Write rewritten G-code to a file instead of stdout.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// Optimise a Dry IR file (merge collinear moves) and report the before/after.
    Optimize {
        file: String,
        /// Also reorder independent extrusion runs to reduce travel. Changes print order.
        #[arg(long)]
        reorder_travel: bool,
        /// Write the optimised IR JSON to a file.
        #[arg(short, long)]
        out: Option<String>,
    },
    /// Verify a g-code file and upload it to a Moonraker host (accept/warn/reject gate).
    Upload {
        /// G-code file to review and upload.
        file: String,
        /// Moonraker base URL, for example `http://voron.local`.
        #[arg(long)]
        moonraker: String,
        /// Environment variable containing the optional Moonraker API key.
        #[arg(long, default_value = "MOONRAKER_API_KEY")]
        api_key_env: String,
        /// End-to-end timeout for each Moonraker request, in seconds.
        #[arg(
            long,
            default_value_t = 120,
            value_parser = clap::value_parser!(u64).range(1..)
        )]
        timeout_s: u64,
        /// Start printing after upload; requires a profile and a clean gate unless forced.
        #[arg(long)]
        print: bool,
        /// Explicitly override error/warning/profile gates. Can start unsafe machine motion.
        #[arg(long)]
        force: bool,
        /// Rewrite with the selected gated optimization mode before review and upload. `max` is refused
        /// for CNC programs, as in `rewrite-gcode`.
        #[arg(long, value_enum)]
        rewrite: Option<OptimizeModeArg>,
        /// Machine/material profile JSON used for import defaults and safety contracts.
        #[arg(long)]
        profile: Option<String>,
        /// Override the import filament diameter (mm).
        #[arg(long)]
        filament_diameter: Option<f64>,
        /// Override the imported bead width (mm).
        #[arg(long)]
        line_width: Option<f64>,
        /// Override the imported layer height (mm).
        #[arg(long)]
        layer_height: Option<f64>,
        /// Override maximum volumetric flow (mm³/s).
        #[arg(long)]
        max_flow: Option<f64>,
        /// Override build volume as `x0,x1,y0,y1,z0,z1` (mm).
        #[arg(long)]
        bounds: Option<String>,
        /// Require Z to be non-decreasing.
        #[arg(long)]
        monotonic_z: bool,
        /// Override minimum nozzle temperature required for extrusion (°C).
        #[arg(long)]
        min_temp: Option<f64>,
        /// Override allowed extrusion feedrate range as `min,max` (mm/min).
        #[arg(long)]
        speed_range: Option<String>,
        /// Emit the gate and upload outcome as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check a Dry IR file against machine-safety contracts; exits 1 if any errors are found.
    /// Flags: `--bounds`, `--max-flow`, `--speed-range`, `--monotonic-z`, `--min-temp`,
    /// `--max-retraction-distance`, `--max-retraction-speed`, `--max-travel-without-retract`,
    /// `--first-layer-height-range`, `--first-layer-speed-range`, `--max-accel`,
    /// `--junction-velocity`, `--json`.
    Verify {
        file: String,
        /// Machine/material profile JSON to supply verifier contracts.
        #[arg(long)]
        profile: Option<String>,
        /// Max volumetric flow (mm³/s).
        #[arg(long)]
        max_flow: Option<f64>,
        /// Build volume as `x0,x1,y0,y1,z0,z1` (mm).
        #[arg(long)]
        bounds: Option<String>,
        /// Require Z to be non-decreasing (e.g. vase mode).
        #[arg(long)]
        monotonic_z: bool,
        /// Minimum nozzle temperature (°C) required to extrude.
        #[arg(long)]
        min_temp: Option<f64>,
        /// Allowed feedrate range `min,max` (mm/min) for extruding moves.
        #[arg(long)]
        speed_range: Option<String>,
        /// Maximum retraction distance (mm).
        #[arg(long)]
        max_retraction_distance: Option<f64>,
        /// Maximum retraction speed (mm/min).
        #[arg(long)]
        max_retraction_speed: Option<f64>,
        /// Maximum travel run distance (mm) allowed without a retraction.
        #[arg(long)]
        max_travel_without_retract: Option<f64>,
        /// Allowed first-layer Z height range `min,max` (mm).
        #[arg(long)]
        first_layer_height_range: Option<String>,
        /// Allowed first-layer feedrate range `min,max` (mm/min).
        #[arg(long)]
        first_layer_speed_range: Option<String>,
        /// Maximum toolhead acceleration (mm/s²) for the arc peak-acceleration check.
        #[arg(long)]
        max_accel: Option<f64>,
        /// Maximum junction (square-corner) velocity (mm/s) for the junction-velocity check.
        #[arg(long)]
        junction_velocity: Option<f64>,
        /// Print findings as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check a toolpath against machine capabilities for physical limits and boundaries.
    Check {
        file: String,
        /// Maximum machine X travel (mm).
        #[arg(long, default_value_t = 300.0)]
        max_x: f64,
        /// Maximum machine Y travel (mm).
        #[arg(long, default_value_t = 300.0)]
        max_y: f64,
        /// Maximum machine Z travel (mm).
        #[arg(long, default_value_t = 300.0)]
        max_z: f64,
        /// Maximum machine feedrate (mm/min).
        #[arg(long)]
        max_feedrate: Option<f64>,
        /// Maximum spindle speed (RPM).
        #[arg(long)]
        max_spindle_rpm: Option<f64>,
        /// Print report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Export JSON Schema for a versioned Dry dialect (e.g. intent/1, path/1, motion/1, tool/1).
    Schema {
        /// Dialect name or identifier.
        dialect: String,
    },
    /// Query Moonraker live printer status or send dynamic tuning commands to fleet.
    Fleet {
        #[command(subcommand)]
        cmd: FleetCmd,
    },
}

#[derive(Subcommand)]
enum FleetCmd {
    /// Query live Moonraker printer status (state, progress, temperatures).
    Status {
        /// Moonraker base URL, for example `http://voron.local`.
        #[arg(long)]
        url: String,
        /// Environment variable containing the optional Moonraker API key.
        #[arg(long, default_value = "MOONRAKER_API_KEY")]
        api_key_env: String,
        /// Print formatted JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Set Klipper dynamic pressure advance on a live printer.
    Tune {
        /// Moonraker base URL, for example `http://voron.local`.
        #[arg(long)]
        url: String,
        /// Pressure advance value (e.g. 0.045).
        #[arg(long)]
        pressure_advance: f64,
        /// Environment variable containing the optional Moonraker API key.
        #[arg(long, default_value = "MOONRAKER_API_KEY")]
        api_key_env: String,
    },
}

/// Resolve a generator's L1 ops under an optional profile and write the Dry IR JSON.
///
/// Shared by every `dry generate` subcommand that produces an op list, so the resolve-and-write tail
/// exists once rather than being copied per generator — which is how the four of them would drift.
fn write_generated_ir(
    ops: Vec<dry_core::Op>,
    profile: Option<&str>,
    out: Option<&str>,
    what: &str,
) -> ExitCode {
    let params = load_profile(profile)
        .map(|p| p.resolve_params())
        .unwrap_or_default();
    let toolpath = resolve_checked(&Design { ops }, &params)
        .unwrap_or_else(|e| die(format!("cannot resolve {what} design: {e}")));
    let json = toolpath.to_json();
    match out {
        Some(path) => fs::write(path, json + "\n")
            .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
        None => println!("{json}"),
    }
    ExitCode::SUCCESS
}

const STEP_SLICING_DISABLED: &str =
    "STEP slicing is disabled and nothing was written: it ignores the placement of every \
    surface, so a part is sliced at the origin at a made-up size, and a file that is not \
    STEP is sliced as a default cylinder (issue #402). Slice the part with a slicer, then \
    check its G-code with `dry review-gcode`.";

fn die(msg: String) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(2);
}

/// Production license-signing keys, installed by the release key ceremony. `prod-1` was
/// generated 2026-08-03 (Ed25519, WebCrypto keygen; verifying key below, signing key held
/// offline by the owner — never in this repo). Rotation: add a new key id here, keep the old
/// entry so already-issued licenses keep verifying.
const PRODUCTION_KEYS: &[(&str, [u8; 32])] = &[(
    "prod-1",
    [
        0x4c, 0x0b, 0x77, 0xdc, 0x2f, 0x2d, 0xb6, 0x9f, 0xc5, 0xdf, 0xb5, 0xef, 0xf8, 0x41, 0x60,
        0x76, 0xfd, 0x5c, 0xd0, 0xfa, 0x69, 0x3b, 0x24, 0x3a, 0x31, 0x59, 0x66, 0x03, 0x5f, 0x37,
        0x7b, 0xcd,
    ],
)];

/// The verification keys `resolve_license`/`activate` accept: production keys always, plus —
/// in debug builds only, and only with the explicit `DRY_LICENSE_ALLOW_TEST_KEY=1` opt-in — the
/// committed TEST key.
///
/// Decision: release binaries trust only `PRODUCTION_KEYS`, full stop, regardless of any env
/// var. The committed test key (and its fixture tokens under `crates/license/tests/fixtures/`)
/// only ever verifies in a debug build with the explicit opt-in; there is no way to make a
/// release binary accept it. Testing licensing behavior against a release binary requires a
/// real key from the release key ceremony (see the release runbook) — not this fixture.
fn license_keys() -> Vec<(&'static str, [u8; 32])> {
    let mut keys: Vec<(&'static str, [u8; 32])> = PRODUCTION_KEYS.to_vec();
    let allow_test = cfg!(debug_assertions)
        && std::env::var("DRY_LICENSE_ALLOW_TEST_KEY").is_ok_and(|v| v == "1");
    if allow_test {
        keys.push((dry_license::TEST_KEY_ID, dry_license::TEST_VERIFYING_KEY));
    }
    keys
}

/// Where an activated license token is stored. `XDG_CONFIG_HOME` is honored first — this is
/// also what makes CLI tests hermetic on macOS, where `dirs::config_dir()` ignores that
/// variable — falling back to the platform config dir, then a temp dir as a last resort.
fn license_config_path() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir);
    base.join("dry").join("license.token")
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The result of resolving a license from the environment/config file: either a verified
/// license (possibly in its grace period) or evaluation mode, optionally with a reason.
enum LicenseResolution {
    Licensed(dry_license::VerifiedLicense),
    Eval { warning: Option<String> },
}

/// Resolve the active license: `DRY_LICENSE` env var first, then the stored token file at
/// [`license_config_path`]. Never exits — any parse/signature/expiry problem falls back to
/// evaluation mode with an explanatory warning, per the spec's "never a hard exit from a
/// report command" rule.
fn resolve_license() -> LicenseResolution {
    let token = match std::env::var("DRY_LICENSE") {
        Ok(t) if !t.trim().is_empty() => Some(t),
        _ => std::fs::read_to_string(license_config_path()).ok(),
    };
    let Some(token) = token else {
        return LicenseResolution::Eval { warning: None };
    };
    let keys = license_keys();
    match dry_license::verify_token(&token, &keys, now_unix()) {
        Ok(v) => match v.state {
            dry_license::LicenseState::Expired => LicenseResolution::Eval {
                warning: Some(format!(
                    "license for {} expired {} (past the 14-day grace) — running in evaluation mode",
                    v.payload.licensee, v.payload.expires
                )),
            },
            _ => LicenseResolution::Licensed(v),
        },
        Err(e) => LicenseResolution::Eval {
            warning: Some(format!("{e} — running in evaluation mode")),
        },
    }
}

/// The eval-mode notice every report-producing command prints once to stderr when running
/// without a license. Exact text per the license product spec — `tests/license.rs` pins it.
const EVAL_BANNER: &str =
    "EVALUATION — not for production gating. https://dry-public-docs.pages.dev/pricing";

/// Map a resolved license to the passive stamp embedded in report envelopes (`dry_core::LicenseStamp`,
/// Task 4). Never fails: eval mode stamps `mode: "evaluation"` with no licensee/tier.
fn license_stamp(res: &LicenseResolution) -> dry_core::LicenseStamp {
    match res {
        LicenseResolution::Licensed(v) => dry_core::LicenseStamp {
            mode: "licensed".to_string(),
            licensee: Some(v.payload.licensee.clone()),
            tier: Some(v.payload.tier.to_string()),
        },
        LicenseResolution::Eval { .. } => dry_core::LicenseStamp {
            mode: "evaluation".to_string(),
            licensee: None,
            tier: None,
        },
    }
}

/// Emit the once-per-run stderr notice for a report-producing command: in evaluation mode, any
/// specific reason `resolve_license` recorded (expired past grace, bad signature, unknown key
/// id, malformed token) followed by the eval banner; absent that, just the eval banner. Also
/// prints a grace-period warning when the active license is past its expiry but still inside the
/// 14-day grace window. Prints nothing for a comfortably valid license.
fn license_notice(res: &LicenseResolution) {
    match res {
        LicenseResolution::Eval { warning } => {
            if let Some(w) = warning {
                eprintln!("warning: {w}");
            }
            eprintln!("{EVAL_BANNER}");
        }
        LicenseResolution::Licensed(v) => {
            if let dry_license::LicenseState::Grace { days_left } = v.state {
                eprintln!(
                    "warning: license for {} is in its grace period ({days_left} day(s) left) — \
                     see https://dry-public-docs.pages.dev/pricing to renew",
                    v.payload.licensee
                );
            }
        }
    }
}

fn run_license(action: LicenseAction) -> ExitCode {
    match action {
        LicenseAction::Activate { token_or_file } => {
            let token = match std::fs::read_to_string(&token_or_file) {
                Ok(contents) => contents,
                Err(_) => token_or_file,
            };
            let token = token.trim();
            let keys = license_keys();
            let verified = dry_license::verify_token(token, &keys, now_unix())
                .unwrap_or_else(|e| die(e.to_string()));
            let path = license_config_path();
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .unwrap_or_else(|e| die(format!("cannot create {}: {e}", parent.display())));
            }
            fs::write(&path, token)
                .unwrap_or_else(|e| die(format!("cannot write {}: {e}", path.display())));
            println!(
                "activated: {} ({}) expires {}",
                verified.payload.licensee, verified.payload.tier, verified.payload.expires
            );
            ExitCode::SUCCESS
        }
        LicenseAction::Status => {
            match resolve_license() {
                LicenseResolution::Licensed(v) => {
                    println!("licensee:  {}", v.payload.licensee);
                    println!("tier:      {}", v.payload.tier);
                    println!("machines:  {}", v.payload.machines);
                    println!("expires:   {}", v.payload.expires);
                    match v.state {
                        dry_license::LicenseState::Grace { days_left } => {
                            eprintln!(
                                "warning: license is in its grace period ({days_left} day(s) left)"
                            );
                            println!("state:     grace ({days_left} day(s) left)");
                        }
                        dry_license::LicenseState::Valid => println!("state:     valid"),
                        dry_license::LicenseState::Expired => unreachable!(
                            "resolve_license() maps Expired to LicenseResolution::Eval"
                        ),
                    }
                }
                LicenseResolution::Eval { warning } => {
                    if let Some(w) = &warning {
                        eprintln!("warning: {w}");
                    }
                    println!("mode:      evaluation");
                    println!("           see https://dry-public-docs.pages.dev/pricing to purchase a license");
                }
            }
            ExitCode::SUCCESS
        }
    }
}

/// Remove a leftover `.dry-partial` temp file. Never fails the command over it — the program's own
/// success/failure was already decided — but a surviving temp file is worth a warning rather than
/// silent disposal, since e.g. a permissions problem removing it would otherwise vanish unremarked.
fn cleanup_tmp(tmp: &str) {
    if let Err(e) = fs::remove_file(tmp) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!("warning: could not remove leftover temp file {tmp}: {e}");
        }
    }
}

/// Write `path`'s content to a sibling `{path}.dry-partial` via `write`, flushing before returning.
/// Does not rename into place — see [`commit_atomic`] — so a caller can stage several files before
/// any of them touch their final path. On failure the temp file is cleaned up and never left behind.
fn stage_atomic(
    path: &str,
    write: impl FnOnce(&mut std::io::BufWriter<fs::File>) -> Result<(), String>,
) -> Result<String, String> {
    let tmp = format!("{path}.dry-partial");
    let file = fs::File::create(&tmp).map_err(|e| format!("cannot write {path}: {e}"))?;
    let mut writer = std::io::BufWriter::new(file);
    let result = write(&mut writer).and_then(|()| {
        writer
            .flush()
            .map_err(|e| format!("cannot write {path}: {e}"))
    });
    drop(writer);
    match result {
        Ok(()) => Ok(tmp),
        Err(msg) => {
            cleanup_tmp(&tmp);
            Err(msg)
        }
    }
}

/// Rename a temp file staged by [`stage_atomic`] into place at `path`.
fn commit_atomic(tmp: &str, path: &str) -> Result<(), String> {
    fs::rename(tmp, path).map_err(|e| format!("cannot write {path}: {e}"))
}

/// Stream a program to `path` through a sibling temporary file, renaming it into place only once
/// the whole program is on disk.
///
/// `emit_stream_to_writer` writes lines as it produces them and refuses on *segment content* — a
/// non-finite word, an endpointless arc — which it can only discover mid-program, and [`die`] exits
/// on the spot. Streaming straight into the destination therefore leaves a truncated but
/// syntactically valid g-code file exactly where the caller asked for a program; under RS-274 that
/// prefix has also lost its `M9`/`M5`/`M30` postamble. Nothing appears at `path` unless the whole
/// program emitted.
fn write_program(
    path: &str,
    emit: impl FnOnce(&mut std::io::BufWriter<fs::File>) -> Result<(), String>,
) {
    let tmp = match stage_atomic(path, |writer| {
        emit(writer)
            .and_then(|()| writeln!(writer).map_err(|e| format!("cannot write {path}: {e}")))
    }) {
        Ok(tmp) => tmp,
        Err(msg) => die(msg),
    };
    if let Err(msg) = commit_atomic(&tmp, path) {
        cleanup_tmp(&tmp);
        die(msg);
    }
}

/// Atomically write a binary file (e.g. OpenToolpath ZIP container) without an extra newline.
fn write_binary_program(
    path: &str,
    emit: impl FnOnce(&mut std::io::BufWriter<fs::File>) -> Result<(), String>,
) {
    let tmp = match stage_atomic(path, |writer| {
        emit(writer).map_err(|e| format!("cannot write {path}: {e}"))
    }) {
        Ok(tmp) => tmp,
        Err(msg) => die(msg),
    };
    if let Err(msg) = commit_atomic(&tmp, path) {
        cleanup_tmp(&tmp);
        die(msg);
    }
}

/// Unwrap a shape-dependent optional flag or exit with a clap-style missing-argument error.
fn require(value: Option<f64>, flag: &str) -> f64 {
    value.unwrap_or_else(|| die(format!("{flag} is required for the selected --shape")))
}

/// Say on stderr what the Dry IR will not carry. A program emitted from it lacks these commands, and
/// unlike `rewrite-gcode` nothing puts them back.
fn warn_unmodeled(imported: &ImportedGcode) {
    let missing = &imported.unmodeled_commands;
    if missing.is_empty() {
        return;
    }
    eprintln!(
        "warning: {} source line(s) have commands or moves that the Dry IR does not carry, and a \
         program emitted from it will lack them:",
        missing.len()
    );
    for command in missing.iter().take(10) {
        eprintln!(
            "  line {}: {} in {:?}",
            command.source_line, command.command, command.raw
        );
    }
    if missing.len() > 10 {
        eprintln!("  ... and {} more (see review-gcode)", missing.len() - 10);
    }
}

/// Stop before a rewrite that would raise the cuts of a CNC program, and warn if the program does not say
/// whether it is one.
fn check_travel_lift(
    file: &str,
    imported: &dry_core::ImportedGcode,
    profile: Option<&dry_core::Profile>,
) {
    match imported.check_travel_lift(profile.and_then(|p| p.stated_flavor())) {
        Ok(None) => {}
        Ok(Some(warning)) => eprintln!("warning: {file}: {warning}"),
        Err(refusal) => die(format!("cannot rewrite {file}: {refusal}")),
    }
}

/// The wire label for an [`OptimizeMode`], used for the `RewriteReport.mode` string and stderr summary.
fn optimize_mode_label(mode: OptimizeMode) -> &'static str {
    match mode {
        OptimizeMode::Safe => "safe",
        OptimizeMode::Balanced => "balanced",
        OptimizeMode::Max => "max",
    }
}

/// Heuristic: does this text look like raw slicer G-code (rather than Dry IR JSON)? True when the first
/// meaningful line (skipping blanks and `;`/`(` comments) starts with a `G`/`M`/`T` word.
fn looks_like_gcode(text: &str) -> bool {
    for line in text.lines() {
        let t = line.trim_start();
        if t.is_empty() || t.starts_with(';') || t.starts_with('(') {
            continue;
        }
        let mut chars = t.chars();
        if let Some(c0) = chars.next() {
            if matches!(c0, 'G' | 'M' | 'T' | 'g' | 'm' | 't') {
                return chars.next().is_some_and(|c1| c1.is_ascii_digit());
            }
        }
        return false;
    }
    false
}

/// Die with an actionable hint when an IR command is handed raw G-code.
fn gcode_not_ir(file: &str) -> ! {
    die(format!(
        "{file} looks like raw G-code, not Dry IR JSON. Use `dry import-gcode {file}` to convert it to \
         Dry IR, or `dry review-gcode {file}` / `dry trace-gcode {file}` to work on it directly."
    ))
}

/// Load a Dry IR `Toolpath` from a file that is either a bare `{version, segments}` or a fixture with
/// an `ir` key.
fn load(file: &str) -> Toolpath {
    let text = fs::read_to_string(file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
    if looks_like_gcode(&text) {
        gcode_not_ir(file);
    }
    let v: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| die(format!("invalid JSON in {file}: {e}")));
    let ir = v.get("ir").cloned().unwrap_or(v);
    serde_json::from_value(ir).unwrap_or_else(|e| die(format!("not a Dry IR in {file}: {e}")))
}

fn load_streaming(
    file: &str,
) -> Result<
    Box<dyn Iterator<Item = Result<dry_core::Segment, dry_core::CodecError>>>,
    dry_core::CodecError,
> {
    let mut f =
        std::fs::File::open(file).map_err(|e| dry_core::CodecError::Other(e.to_string()))?;

    let mut magic = [0u8; 4];
    use std::io::Read;
    let bytes_read = f
        .read(&mut magic)
        .map_err(|e| dry_core::CodecError::Other(e.to_string()))?;

    use std::io::Seek;
    f.seek(std::io::SeekFrom::Start(0))
        .map_err(|e| dry_core::CodecError::Other(e.to_string()))?;

    if bytes_read == 4 && (magic == *b"DRY0" || magic == *b"DRY1") {
        let (_version, _meta, iter) = dry_core::decode_any_streaming(f)?;
        Ok(iter)
    } else {
        // Not a Dry binary: sniff a prefix for raw G-code mistakenly passed to an IR command.
        let mut prefix = [0u8; 256];
        let n = f
            .read(&mut prefix)
            .map_err(|e| dry_core::CodecError::Other(e.to_string()))?;
        f.seek(std::io::SeekFrom::Start(0))
            .map_err(|e| dry_core::CodecError::Other(e.to_string()))?;
        if looks_like_gcode(&String::from_utf8_lossy(&prefix[..n])) {
            gcode_not_ir(file);
        }
        let iter = dry_core::JsonSegmentsIterator::new(f);
        Ok(Box::new(iter))
    }
}

fn bbox(tp: &Toolpath) -> [[f64; 2]; 3] {
    let mut b = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
    for s in &tp.segments {
        for (i, axis) in s.end.iter().enumerate() {
            if let Some(v) = axis {
                b[i][0] = b[i][0].min(v.value());
                b[i][1] = b[i][1].max(v.value());
            }
        }
    }
    b
}

fn run(cli: Cli) -> ExitCode {
    let license = resolve_license();
    match cli.cmd {
        Cmd::License { action } => run_license(action),
        Cmd::Auth { command, cloud_url } => {
            let cloud_url = cloud::resolve_cloud_url(cloud_url.as_deref());
            match command {
                AuthCmd::Login => {
                    cloud::login(&cloud_url).unwrap_or_else(|error| die(error.to_string()))
                }
                AuthCmd::Status => {
                    cloud::status(&cloud_url).unwrap_or_else(|error| die(error.to_string()))
                }
                AuthCmd::Logout => cloud::logout().unwrap_or_else(|error| die(error.to_string())),
            }
            ExitCode::SUCCESS
        }
        Cmd::Cloud { command, cloud_url } => {
            let cloud_url = cloud::resolve_cloud_url(cloud_url.as_deref());
            match command {
                CloudCmd::Verify {
                    file,
                    printer,
                    pack_version,
                    json,
                } => cloud::verify(&cloud_url, &file, &printer, pack_version.as_deref(), json)
                    .unwrap_or_else(|error| die(error.to_string())),
            }
        }
        Cmd::Printer { command, source } => run_printer(command, &source),
        Cmd::Check {
            file,
            max_x,
            max_y,
            max_z,
            max_feedrate,
            max_spindle_rpm,
            json,
        } => {
            let tp = load(&file);
            let mut caps = dry_core::MachineCapabilities::new(
                "CLI-Machine",
                dry_core::AxisRange::new(0.0, max_x),
                dry_core::AxisRange::new(0.0, max_y),
                dry_core::AxisRange::new(0.0, max_z),
            );
            caps.max_feedrate_mm_min = max_feedrate;
            caps.max_spindle_rpm = max_spindle_rpm;
            let report = dry_core::check_compatibility(&tp, &caps);

            // `compatible` is false only for Error findings, and the two limits this subcommand
            // advertises — `--max-feedrate` and `--max-spindle-rpm` — only ever produce Warnings.
            // Reporting "fully compatible with machine limits" while holding a finding that says a
            // feedrate is thirty times the machine maximum is the report contradicting itself, so
            // findings are printed whatever their severity and the all-clear is claimed only when
            // there are none.
            let warnings = report
                .findings
                .iter()
                .filter(|f| f.severity != dry_core::CompatibilitySeverity::Error)
                .count();
            let errors = report.findings.len() - warnings;

            // Which limits were actually supplied. An envelope is always checked because the axis
            // ranges have defaults; the other two are opt-in, and a clean result that never looked
            // at them should not read like one that did.
            let mut checked = vec![format!("envelope {max_x}x{max_y}x{max_z}mm")];
            if max_feedrate.is_some() {
                checked.push("max feedrate".into());
            }
            if max_spindle_rpm.is_some() {
                checked.push("max spindle rpm".into());
            }

            if json {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else if report.findings.is_empty() {
                println!(
                    "OK: Toolpath '{file}' is within the limits checked ({}).",
                    checked.join(", ")
                );
            } else {
                let stream_label = if errors > 0 { "FAIL" } else { "WARN" };
                eprintln!(
                    "{stream_label}: Toolpath '{file}' has {} finding(s) against the limits checked ({}):",
                    report.findings.len(),
                    checked.join(", ")
                );
                for finding in &report.findings {
                    eprintln!(
                        "  [{:?}] {}: {}",
                        finding.severity, finding.code, finding.message
                    );
                }
            }

            // Exit status is unchanged: only an Error-severity finding fails the gate, so existing
            // callers that treat a warning as advisory keep working. What changed is that a warning
            // is now visible instead of being reported as full compatibility.
            if errors > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Cmd::Schema { dialect } => match dry_core::get_dialect_schema(&dialect) {
            Some(schema_str) => {
                println!("{schema_str}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("error: unknown dialect '{dialect}'. Supported dialects: 'intent/1', 'path/1', 'motion/1', 'tool/1'");
                ExitCode::from(2)
            }
        },
        Cmd::Inspect { file } => {
            let tp = load(&file);
            let m = simulate(&tp);
            let b = bbox(&tp);
            println!("inspect: {file}");
            if let Some(meta) = &tp.meta {
                let gen = meta.generator.as_deref().unwrap_or("?");
                let units = meta.units.as_deref().unwrap_or("?");
                println!(
                    "  header:    generator {gen}, units {units}, invariants [{}]",
                    meta.invariants.join(", ")
                );
            }
            println!(
                "  segments:  {} ({} moves with length)",
                tp.segments.len(),
                m.segment_count
            );
            println!(
                "  time:      {:.1}s (print {:.1}s, travel {:.1}s)",
                m.total_time_s.value(),
                m.print_time_s.value(),
                m.travel_time_s.value()
            );
            println!(
                "  material:  {:.4}mm filament, {:.3}mm^3 deposited",
                m.filament_length.value(),
                m.extruded_volume.value()
            );
            println!(
                "  distance:  {:.1}mm extruding, {:.1}mm travel",
                m.extruding_distance.value(),
                m.travel_distance.value()
            );
            println!("  peak flow: {:.2}mm^3/s", m.max_flow_rate.value());
            println!(
                "  bbox:      X[{:.2}, {:.2}] Y[{:.2}, {:.2}] Z[{:.2}, {:.2}]",
                b[0][0], b[0][1], b[1][0], b[1][1], b[2][0], b[2][1]
            );
            ExitCode::SUCCESS
        }
        Cmd::Simulate { file, json } => {
            let stream =
                load_streaming(&file).unwrap_or_else(|e| die(format!("cannot stream {file}: {e}")));
            let m = simulate_stream(stream)
                .unwrap_or_else(|e| die(format!("cannot simulate {file}: {e}")));
            if json {
                println!("{}", serde_json::to_string_pretty(&m).unwrap());
            } else {
                println!(
                    "time {:.3}s | {} segments | {:.4}mm filament | {:.3}mm^3 | peak {:.2}mm^3/s",
                    m.total_time_s.value(),
                    m.segment_count,
                    m.filament_length.value(),
                    m.extruded_volume.value(),
                    m.max_flow_rate.value()
                );
            }
            ExitCode::SUCCESS
        }
        Cmd::Compile {
            design: file,
            profile: profile_file,
            out,
            ir,
            facts,
            picture,
            no_picture,
        } => {
            let by_default = picture.is_none();
            let picture = (!no_picture).then(|| {
                let beside = || Path::new(&out).with_extension("svg");
                picture.unwrap_or_else(|| beside().to_string_lossy().into_owned())
            });
            let outputs: Vec<_> = [Some(&out), ir.as_ref(), facts.as_ref(), picture.as_ref()]
                .into_iter()
                .flatten()
                .collect();
            // Paths that differ only in case are one file on a file system that ignores it.
            let of = |path: &str| place(path).to_string_lossy().to_lowercase();
            let places: Vec<_> = outputs.iter().map(|path| of(path)).collect();
            for (n, path) in outputs.iter().enumerate() {
                for (input, what) in [(&file, "design"), (&profile_file, "profile")] {
                    if of(input) == places[n] {
                        die(format!(
                            "{path} is the {what} itself, with case ignored, and --out, --ir, --facts and --picture \
                             (by default OUT with the extension svg) replace what stands there"
                        ));
                    }
                }
                if places[..n].contains(&places[n]) {
                    die(format!(
                        "two of --out, --ir, --facts and --picture (by default OUT with the extension svg) are the \
                         same file, with case ignored: {path}"
                    ));
                }
            }
            if let (true, Some(path)) = (by_default, &picture) {
                let drawn = match fs::read(path) {
                    Ok(file) => picture::is_picture(&file),
                    Err(e) => e.kind() == std::io::ErrorKind::NotFound,
                };
                if !drawn {
                    die(format!(
                        "{path} is no picture that `dry compile` drew, so it is not replaced. Give the picture \
                         another place with --picture, or draw none with --no-picture"
                    ));
                }
            }
            let (design, params) = load_design(&file);
            let Some(profile) = load_profile(Some(&profile_file)) else {
                unreachable!("a path was given");
            };
            let of_profile = profile.material.filament_diameter;
            let other_filament = (params.as_ref().zip(of_profile))
                .map(|(params, of_profile)| (params.dia, of_profile))
                .filter(|(of_design, of_profile)| of_design != of_profile);
            let params = params.unwrap_or_else(|| profile.resolve_params());
            let toolpath = resolve_checked(&design, &params)
                .unwrap_or_else(|e| die(format!("cannot resolve {file}: {e}")));
            let refused = |why: &dyn std::fmt::Display| {
                eprintln!("error: {file} with {profile_file}: {why}. Nothing was written.");
                ExitCode::from(1)
            };
            // The temperature that the start leaves is what a segment without one is printed at.
            let effective = match in_effect(&toolpath, &profile) {
                Ok(effective) => effective,
                Err(refusal) => return refused(&refusal),
            };
            let contracts = contracts_from_inputs(Some(&profile), ContractOverrides::default());
            let report = verify(&effective, &contracts);
            if !report.findings.is_empty() {
                eprint!("{}", findings_text(&file, &report));
            }
            if !report.ok() {
                return refused(&"the design breaks a limit of the profile");
            }
            let complete = match complete_file(&toolpath, &profile) {
                Ok(complete) => complete,
                Err(refusal) => return refused(&refusal),
            };
            for (n, op) in not_written(&design, &params, toolpath.segments.len()) {
                eprintln!(
                    "warning: {file}: ops[{n}], {op}, stands after the last move, dwell or verbatim line of the \
                     design and is not written"
                );
            }
            if let Some((of_design, of_profile)) = other_filament {
                eprintln!(
                    "warning: {file}: its `resolve_params` have a filament of {of_design} mm, and {profile_file} has \
                     one of {of_profile} mm. The file is made for that of the design"
                );
            }
            for warning in &complete.warnings {
                eprintln!("warning: {profile_file}: {warning}");
            }
            let write = |path: &str, text: String| {
                write_program(path, |writer| {
                    (writer.write_all(text.as_bytes()))
                        .map_err(|e| format!("cannot write {path}: {e}"))
                });
            };
            // The program first: the others are about it.
            write(&out, complete.lines.join("\n"));
            if let Some(path) = ir {
                write(&path, toolpath.to_json());
            }
            let read = &complete.facts;
            let [x, y, z] = read.extents;
            let time_s = simulate(&toolpath).total_time_s.value();
            if let Some(path) = facts {
                let facts = serde_json::json!({
                    "design_lines": complete.design_lines,
                    "printed_length_mm": read.printed_length,
                    "filament_mm": read.filament,
                    "extents": { "x": x, "y": y, "z": z },
                    "time_s": time_s,
                });
                write(&path, facts.to_string());
            }
            if let Some(path) = &picture {
                write(
                    path,
                    picture::picture_svg(&complete.moves, complete.design_lines),
                );
            }
            println!("printed length: {:.3} mm", read.printed_length);
            println!("filament: {:.3} mm", read.filament);
            println!("time: {time_s:.3} s");
            println!(
                "extent: X {:.3} to {:.3}, Y {:.3} to {:.3}, Z {:.3} to {:.3} mm",
                x[0], x[1], y[0], y[1], z[0], z[1]
            );
            if let Some(path) = picture {
                println!("picture: {path}");
            }
            ExitCode::SUCCESS
        }
        Cmd::Emit {
            file,
            absolute_e,
            profile,
            five_axis,
            format,
            rotary_axes,
            step_nc,
            out,
            irbcam_spin_deg,
            irbcam_rapid,
            irbcam_dwell,
            irbcam_extrusion,
            irbcam_decimals,
            irbcam_angle_unit,
            irbcam_strict,
            apt_partno,
            apt_machin,
            apt_decimals,
            otp_domain,
            otp_sub_type,
            otp_description,
            otp_payload_format,
            otp_conformance,
        } => {
            let stream =
                load_streaming(&file).unwrap_or_else(|e| die(format!("cannot stream {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            // The fallback is deliberately the reference BC machine, not `Kinematics::default()`
            // (`Ab`) — see "harden 5-axis defaults and add BC fallback regression" and the test
            // `emit_five_axis_defaults_to_reference_bc_when_no_kinematics_provided`.
            //
            // Both SDKs fall back to `Ab` instead, so the same IR emits a different 5-axis program
            // depending on the front-end, and `bc` rotates the workpiece frame so the linear axes
            // move too. That divergence is real and is documented on the flag below and in the SDK
            // guide rather than silently reconciled here: choosing which model is canonical is a
            // machine-model decision, and this fallback was chosen on purpose.
            let kinematics = rotary_axes
                .map(Into::into)
                .or_else(|| profile.as_ref().and_then(|p| p.machine.five_axis))
                .unwrap_or(REFERENCE_FIVE_AXIS_MACHINE);
            let mut flavor = profile
                .as_ref()
                .map(|p| p.emit_params().flavor)
                .unwrap_or(FirmwareFlavor::Marlin);
            match format {
                EmitOutputFormat::Rs274 => flavor = FirmwareFlavor::Rs274,
                EmitOutputFormat::Grbl => flavor = FirmwareFlavor::Grbl,
                EmitOutputFormat::RobotKrl => flavor = FirmwareFlavor::RobotKrl,
                EmitOutputFormat::Siemens => flavor = FirmwareFlavor::Siemens,
                EmitOutputFormat::Heidenhain => flavor = FirmwareFlavor::Heidenhain,
                EmitOutputFormat::Haas => flavor = FirmwareFlavor::Haas,
                EmitOutputFormat::RobotRapid => flavor = FirmwareFlavor::Rapid,
                EmitOutputFormat::Irbcam => flavor = FirmwareFlavor::Irbcam,
                EmitOutputFormat::IrbcamCsv => flavor = FirmwareFlavor::IrbcamCsv,
                EmitOutputFormat::Apt => flavor = FirmwareFlavor::Apt,
                EmitOutputFormat::Otp => flavor = FirmwareFlavor::Otp,
                EmitOutputFormat::Gcode => {}
            }

            let mut irbcam_frame = profile
                .as_ref()
                .map(|p| p.emit_params().irbcam_frame)
                .unwrap_or_default();
            irbcam_frame.spin_deg = irbcam_spin_deg;
            if let Some(ref unit) = irbcam_angle_unit {
                irbcam_frame.angle_unit = match unit.to_ascii_lowercase().as_str() {
                    "deg" | "degree" | "degrees" => AngleUnit::Deg,
                    "rad" | "radian" | "radians" => AngleUnit::Rad,
                    _ => die(format!(
                        "invalid --irbcam-angle-unit: expected deg or rad, got {unit}"
                    )),
                };
            }
            if let Some(ref rapid) = irbcam_rapid {
                irbcam_frame.rapid = match rapid.to_ascii_lowercase().as_str() {
                    "minus-one" | "minus_one" | "-1" => RapidEncoding::MinusOne,
                    "explicit" => RapidEncoding::Explicit,
                    _ => die(format!(
                        "invalid --irbcam-rapid: expected minus-one or explicit, got {rapid}"
                    )),
                };
            }
            if let Some(ref dwell) = irbcam_dwell {
                irbcam_frame.dwell = match dwell.to_ascii_lowercase().as_str() {
                    "refuse" => DwellPolicy::Refuse,
                    "drop" => DwellPolicy::Drop,
                    _ => die(format!(
                        "invalid --irbcam-dwell: expected refuse or drop, got {dwell}"
                    )),
                };
            }
            if let Some(ref ext) = irbcam_extrusion {
                let s = ext.to_ascii_lowercase();
                irbcam_frame.extrusion = if s == "refuse" {
                    ExtrusionCarry::Refuse
                } else if s == "motion-only" || s == "motion_only" {
                    ExtrusionCarry::MotionOnly
                } else if s == "spindle-rate" || s == "spindle_rate" {
                    ExtrusionCarry::SpindleRate
                } else if s.starts_with("tool-toggle=") || s.starts_with("tool_toggle=") {
                    let parts: Vec<&str> = s.split('=').nth(1).unwrap_or("").split(',').collect();
                    if parts.len() == 2 {
                        let e = parts[0].trim().parse::<u32>();
                        let t = parts[1].trim().parse::<u32>();
                        match (e, t) {
                            (Ok(extrude_tool), Ok(travel_tool)) => {
                                ExtrusionCarry::ToolToggle {
                                    extrude_tool,
                                    travel_tool,
                                }
                            }
                            _ => die(format!(
                                "invalid --irbcam-extrusion tool-toggle format: expected integers, got {ext}"
                            )),
                        }
                    } else {
                        die(format!(
                            "invalid --irbcam-extrusion tool-toggle format: expected tool-toggle=E,T, got {ext}"
                        ));
                    }
                } else {
                    die(format!(
                        "invalid --irbcam-extrusion: expected refuse, motion-only, spindle-rate, or tool-toggle=E,T, got {ext}"
                    ));
                };
            }
            if let Some(dec) = irbcam_decimals {
                irbcam_frame.decimals = dec;
            }
            if flavor == FirmwareFlavor::IrbcamCsv {
                irbcam_frame.layout = IrbcamLayout::Csv;
            } else if flavor == FirmwareFlavor::Irbcam {
                irbcam_frame.layout = IrbcamLayout::Json;
            }
            if flavor == FirmwareFlavor::Irbcam || flavor == FirmwareFlavor::IrbcamCsv {
                irbcam_frame
                    .validate()
                    .unwrap_or_else(|e| die(format!("invalid IRBCAM frame: {e}")));
            }

            let mut apt_frame = profile
                .as_ref()
                .map(|p| p.emit_params().apt_frame)
                .unwrap_or_default();
            if let Some(pno) = apt_partno {
                apt_frame.partno = Some(pno);
            }
            if let Some(mch) = apt_machin {
                apt_frame.machin = Some(mch);
            }
            if let Some(dec) = apt_decimals {
                apt_frame.decimals = dec;
            }

            let mut otp_frame = profile
                .as_ref()
                .map(|p| p.emit_params().otp_frame)
                .unwrap_or_default();
            if let Some(d) = otp_domain {
                otp_frame.domain = Some(d);
            }
            if let Some(st) = otp_sub_type {
                otp_frame.sub_type = Some(st);
            }
            if let Some(desc) = otp_description {
                otp_frame.description = Some(desc);
            }
            if let Some(pf) = otp_payload_format {
                otp_frame.payload_format = Some(pf);
            }
            if let Some(conf) = otp_conformance {
                otp_frame.conformance_level = Some(conf);
            }

            let params = EmitParams {
                relative_e: !absolute_e,
                travel_g1_e0: false,
                five_axis,
                kinematics,
                flavor,
                cnc_frame: profile.as_ref().and_then(|p| p.emit_params().cnc_frame),
                krl_frame: KrlFrame::default(),
                irbcam_frame,
                apt_frame,
                otp_frame,
            };

            params
                .check_rotary_output()
                .unwrap_or_else(|e| die(format!("cannot emit {file}: {e}")));

            let is_otp = flavor == FirmwareFlavor::Otp;
            let mut otp_stats: Option<OtpEmitStats> = None;
            let is_irbcam = flavor == FirmwareFlavor::Irbcam || flavor == FirmwareFlavor::IrbcamCsv;
            let mut irbcam_stats: Option<IrbcamEmitStats> = None;

            if let Some(step_nc_path) = step_nc {
                let segments = stream
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap_or_else(|e| die(format!("cannot emit {file}: {e}")));
                let toolpath = Toolpath {
                    version: 0,
                    meta: None,
                    segments: segments.clone(),
                };
                let step_nc_text = emit_step_nc(&toolpath, &params)
                    .unwrap_or_else(|e| die(format!("cannot emit {step_nc_path}: {e}")));
                let step_nc_tmp = stage_atomic(&step_nc_path, |writer| {
                    writer
                        .write_all(step_nc_text.as_bytes())
                        .map_err(|e| format!("cannot write {step_nc_path}: {e}"))
                })
                .unwrap_or_else(|e| die(e));
                match out {
                    Some(path) => {
                        let mut stats_holder = None;
                        let mut otp_holder = None;
                        let gcode_tmp = stage_atomic(&path, |writer| {
                            if is_otp {
                                let stats = emit_otp_to_writer(
                                    segments.into_iter().map(Ok),
                                    &params,
                                    writer,
                                )
                                .map_err(|e| format!("cannot emit {file}: {e}"))?;
                                otp_holder = Some(stats);
                                Ok(())
                            } else if is_irbcam {
                                let stats = emit_irbcam_to_writer(
                                    segments.into_iter().map(Ok),
                                    &params,
                                    writer,
                                )
                                .map_err(|e| format!("cannot emit {file}: {e}"))?;
                                stats_holder = Some(stats);
                                writeln!(writer).map_err(|e| format!("cannot write {path}: {e}"))
                            } else {
                                emit_stream_to_writer(
                                    segments.into_iter().map(Ok),
                                    &params,
                                    writer,
                                )
                                .map_err(|e| format!("cannot emit {file}: {e}"))?;
                                writeln!(writer).map_err(|e| format!("cannot write {path}: {e}"))
                            }
                        })
                        .unwrap_or_else(|e| {
                            cleanup_tmp(&step_nc_tmp);
                            die(e)
                        });
                        if let Err(msg) = commit_atomic(&gcode_tmp, &path) {
                            cleanup_tmp(&gcode_tmp);
                            cleanup_tmp(&step_nc_tmp);
                            die(msg);
                        }
                        irbcam_stats = stats_holder;
                        otp_stats = otp_holder;
                        if let Err(msg) = commit_atomic(&step_nc_tmp, &step_nc_path) {
                            cleanup_tmp(&step_nc_tmp);
                            die(format!(
                                "{msg} (a complete g-code program was already written to {path})"
                            ));
                        }
                    }
                    None => {
                        let stdout = std::io::stdout();
                        let mut writer = stdout.lock();
                        if is_otp {
                            let stats = emit_otp_to_writer(
                                segments.into_iter().map(Ok),
                                &params,
                                &mut writer,
                            )
                            .unwrap_or_else(|e| {
                                cleanup_tmp(&step_nc_tmp);
                                die(format!("cannot emit {file}: {e}"));
                            });
                            writer.flush().unwrap_or_else(|e| {
                                cleanup_tmp(&step_nc_tmp);
                                die(format!("cannot write stdout: {e}"));
                            });
                            otp_stats = Some(stats);
                        } else if is_irbcam {
                            let stats = emit_irbcam_to_writer(
                                segments.into_iter().map(Ok),
                                &params,
                                &mut writer,
                            )
                            .unwrap_or_else(|e| {
                                cleanup_tmp(&step_nc_tmp);
                                die(format!("cannot emit {file}: {e}"));
                            });
                            irbcam_stats = Some(stats);
                        } else if let Err(e) = emit_stream_to_writer(
                            segments.into_iter().map(Ok),
                            &params,
                            &mut writer,
                        ) {
                            cleanup_tmp(&step_nc_tmp);
                            die(format!("cannot emit {file}: {e}"));
                        }
                        if !is_otp {
                            if let Err(e) = writeln!(writer) {
                                cleanup_tmp(&step_nc_tmp);
                                die(format!("cannot write stdout: {e}"));
                            }
                        }
                        if let Err(msg) = commit_atomic(&step_nc_tmp, &step_nc_path) {
                            cleanup_tmp(&step_nc_tmp);
                            die(format!(
                                "{msg} (the g-code program was already printed to stdout)"
                            ));
                        }
                    }
                }
            } else {
                match out {
                    Some(path) => {
                        if is_otp {
                            let mut stats_holder = None;
                            write_binary_program(&path, |writer| {
                                let stats = emit_otp_to_writer(stream, &params, writer)
                                    .map_err(|e| format!("cannot emit {file}: {e}"))?;
                                stats_holder = Some(stats);
                                Ok(())
                            });
                            otp_stats = stats_holder;
                        } else {
                            let mut stats_holder = None;
                            write_program(&path, |writer| {
                                if is_irbcam {
                                    let stats = emit_irbcam_to_writer(stream, &params, writer)
                                        .map_err(|e| format!("cannot emit {file}: {e}"))?;
                                    stats_holder = Some(stats);
                                    Ok(())
                                } else {
                                    emit_stream_to_writer(stream, &params, writer)
                                        .map_err(|e| format!("cannot emit {file}: {e}"))
                                }
                            });
                            irbcam_stats = stats_holder;
                        }
                    }
                    None => {
                        let stdout = std::io::stdout();
                        let mut writer = stdout.lock();
                        if is_otp {
                            let stats = emit_otp_to_writer(stream, &params, &mut writer)
                                .unwrap_or_else(|e| die(format!("cannot emit {file}: {e}")));
                            writer
                                .flush()
                                .unwrap_or_else(|e| die(format!("cannot write stdout: {e}")));
                            otp_stats = Some(stats);
                        } else if is_irbcam {
                            let stats = emit_irbcam_to_writer(stream, &params, &mut writer)
                                .unwrap_or_else(|e| die(format!("cannot emit {file}: {e}")));
                            irbcam_stats = Some(stats);
                            writeln!(writer)
                                .unwrap_or_else(|e| die(format!("cannot write stdout: {e}")));
                        } else {
                            emit_stream_to_writer(stream, &params, &mut writer)
                                .unwrap_or_else(|e| die(format!("cannot emit {file}: {e}")));
                            writeln!(writer)
                                .unwrap_or_else(|e| die(format!("cannot write stdout: {e}")));
                        }
                    }
                }
            }

            if let Some(stats) = otp_stats {
                eprintln!(
                    "otp: {} segment(s), {} tool(s), {} bytes written",
                    stats.segments_count, stats.tools_count, stats.total_bytes_written
                );
            }

            if let Some(stats) = irbcam_stats {
                eprintln!("irbcam: {} target(s), {} arc(s)", stats.targets, stats.arcs);
                if stats.dropped_dwells > 0 {
                    eprintln!(
                        "warning [irbcam-declared-loss]: {} dwell(s) dropped under --irbcam-dwell drop",
                        stats.dropped_dwells
                    );
                }
                if stats.dropped_poseless > 0 {
                    eprintln!(
                        "warning [irbcam-declared-loss]: {} poseless segment(s) dropped",
                        stats.dropped_poseless
                    );
                }
                if stats.extrusion_segments_lowered_motion_only > 0 {
                    eprintln!(
                        "warning [irbcam-declared-loss]: {} extrusion segment(s) lowered motion-only",
                        stats.extrusion_segments_lowered_motion_only
                    );
                }
                let total_dropped = stats.dropped_dwells
                    + stats.dropped_poseless
                    + stats.extrusion_segments_lowered_motion_only;
                if irbcam_strict && total_dropped > 0 {
                    return ExitCode::from(1);
                }
            }
            ExitCode::SUCCESS
        }
        Cmd::Pack { file, out } => {
            let bytes = load(&file)
                .try_to_streaming_bytes()
                .unwrap_or_else(|e| die(format!("cannot encode {file}: {e}")));
            fs::write(&out, &bytes).unwrap_or_else(|e| die(format!("cannot write {out}: {e}")));
            eprintln!("packed {file} → {out} ({} bytes)", bytes.len());
            ExitCode::SUCCESS
        }
        Cmd::Unpack { file, out } => {
            let bytes = fs::read(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let tp = Toolpath::from_bytes(&bytes)
                .unwrap_or_else(|e| die(format!("not a Dry IR binary {file}: {e}")));
            let json = tp.to_json();
            match out {
                Some(path) => fs::write(&path, json + "\n")
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => println!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::Generate {
            what: GenerateCmd::Pocket(args),
        } => {
            // Destructured out of the boxed `PocketArgs` so the body below reads exactly as it did
            // when these were inline enum fields.
            let PocketArgs {
                shape,
                x,
                y,
                width,
                height,
                cx,
                cy,
                radius,
                cut_mode,
                tool_diameter,
                stepover,
                depth,
                depth_per_pass,
                z_top,
                safe_z,
                cut_feed,
                plunge_feed,
                helical_entry,
                profile,
                out,
            } = *args;
            let shape = match shape.as_str() {
                "rect" => PocketShape::Rect {
                    x: require(x, "--x"),
                    y: require(y, "--y"),
                    width: require(width, "--width"),
                    height: require(height, "--height"),
                },
                _ => PocketShape::Circle {
                    cx: require(cx, "--cx"),
                    cy: require(cy, "--cy"),
                    radius: require(radius, "--radius"),
                },
            };
            let options = PocketOptions {
                shape,
                mode: if cut_mode == "profile" {
                    CutMode::Profile
                } else {
                    CutMode::Pocket
                },
                tool_diameter,
                stepover,
                depth,
                depth_per_pass,
                z_top,
                safe_z,
                cut_feed,
                plunge_feed,
                helical_entry,
                trochoidal: None,
                chip_thinning: None,
            };
            let design = try_pocket_design(&options)
                .unwrap_or_else(|e| die(format!("cannot generate pocket: {e}")));
            let params = load_profile(profile.as_deref())
                .map(|p| p.resolve_params())
                .unwrap_or_default();
            let toolpath = resolve_checked(&design, &params)
                .unwrap_or_else(|e| die(format!("cannot resolve pocket design: {e}")));
            let json = toolpath.to_json();
            match out {
                Some(path) => fs::write(&path, json + "\n")
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => println!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::Generate {
            what: GenerateCmd::Brep { .. },
        } => die(STEP_SLICING_DISABLED.to_string()),
        Cmd::Generate {
            what:
                GenerateCmd::Drape {
                    mesh,
                    pattern,
                    stepover,
                    resolution,
                    standoff_offset,
                    profile,
                    out,
                },
        } => {
            // Chosen by extension: `from_stl` sniffs ASCII vs binary itself, but an OBJ is text in a
            // different grammar and would otherwise be misread as an ASCII STL.
            let lower = mesh.to_ascii_lowercase();
            let tri_mesh = if lower.ends_with(".obj") {
                let text = fs::read_to_string(&mesh)
                    .unwrap_or_else(|e| die(format!("cannot read {mesh}: {e}")));
                dry_core::generate::drape::TriangleMesh::from_obj(&text)
                    .unwrap_or_else(|e| die(format!("cannot parse {mesh}: {e}")))
            } else if lower.ends_with(".stl") {
                let bytes =
                    fs::read(&mesh).unwrap_or_else(|e| die(format!("cannot read {mesh}: {e}")));
                dry_core::generate::drape::TriangleMesh::from_stl(&bytes)
                    .unwrap_or_else(|e| die(format!("cannot parse {mesh}: {e}")))
            } else {
                die(format!(
                    "unsupported mesh {mesh}: expected a .stl or .obj extension"
                ))
            };
            let pattern = serde_json::from_str(&format!("\"{pattern}\""))
                .unwrap_or_else(|e| die(format!("unknown drape pattern {pattern}: {e}")));
            // `DrapeOptions` has no `Default`, so every field is stated. The values below match
            // the defaults its own doc comments name.
            let options = dry_core::generate::drape::DrapeOptions {
                mesh: tri_mesh,
                pattern,
                x_range: None,
                y_range: None,
                stepover,
                resolution,
                standoff_offset,
                safe_z: None,
                feedrate: 1800.0,
                plunge_feed: 600.0,
                width: 0.45,
                height: 0.2,
            };
            let ops = dry_core::generate::drape::drape_ops(&options)
                .unwrap_or_else(|e| die(format!("cannot drape {mesh}: {e}")));
            write_generated_ir(ops, profile.as_deref(), out.as_deref(), "drape")
        }
        Cmd::Generate {
            what:
                GenerateCmd::LatheFacing {
                    stock_diameter,
                    target_z,
                    clearance_x,
                    clearance_z,
                    feedrate,
                    spindle_rpm,
                    passes,
                    depth_per_pass,
                    profile,
                    out,
                },
        } => {
            let params = dry_core::LatheFacingParams {
                stock_diameter,
                target_z,
                clearance_x,
                clearance_z,
                feedrate,
                spindle_rpm,
                passes,
                depth_per_pass,
            };
            let ops = dry_core::generate_lathe_facing_ops(&params)
                .unwrap_or_else(|e| die(format!("cannot generate lathe facing: {e}")));
            write_generated_ir(ops, profile.as_deref(), out.as_deref(), "lathe facing")
        }
        Cmd::Generate {
            what:
                GenerateCmd::LatheTurning {
                    raw_diameter,
                    target_diameter,
                    cut_length,
                    depth_of_cut,
                    finish_allowance,
                    clearance_x,
                    clearance_z,
                    rough_feedrate,
                    finish_feedrate,
                    spindle_rpm,
                    profile,
                    out,
                },
        } => {
            let params = dry_core::LatheTurningParams {
                raw_diameter,
                target_diameter,
                cut_length,
                depth_of_cut,
                finish_allowance,
                clearance_x,
                clearance_z,
                rough_feedrate,
                finish_feedrate,
                spindle_rpm,
            };
            let ops = dry_core::generate_lathe_od_turning_ops(&params)
                .unwrap_or_else(|e| die(format!("cannot generate lathe turning: {e}")));
            write_generated_ir(ops, profile.as_deref(), out.as_deref(), "lathe turning")
        }
        Cmd::Generate {
            what:
                GenerateCmd::Tpms {
                    options,
                    profile,
                    out,
                },
        } => {
            let bundle = if options == "-" {
                let mut buf = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
                    .unwrap_or_else(|e| die(format!("cannot read options from stdin: {e}")));
                buf
            } else {
                fs::read_to_string(&options)
                    .unwrap_or_else(|e| die(format!("cannot read {options}: {e}")))
            };
            let opts: TpmsOptions = serde_json::from_str(&bundle)
                .unwrap_or_else(|e| die(format!("invalid tpms options: {e}")));
            let ops =
                try_tpms_ops(&opts).unwrap_or_else(|e| die(format!("cannot generate tpms: {e}")));
            let params = load_profile(profile.as_deref())
                .map(|p| p.resolve_params())
                .unwrap_or_default();
            let toolpath = resolve_checked(&Design { ops }, &params)
                .unwrap_or_else(|e| die(format!("cannot resolve tpms design: {e}")));
            let json = toolpath.to_json();
            match out {
                Some(path) => fs::write(&path, json + "\n")
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => println!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::ImportPrinterCfg { file, out, name } => {
            let text = fs::read_to_string(&file)
                .unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let (mut profile, warnings) =
                import_klipper(&text).unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
            if let Some(n) = name {
                profile.name = Some(n);
            }
            for w in &warnings {
                eprintln!("warning: {} — {}", w.field, w.message);
            }
            let json = serde_json::to_string_pretty(&profile).unwrap() + "\n";
            match out {
                Some(path) => fs::write(&path, json)
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => print!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::ImportGcode {
            file,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            out,
        } => {
            let input =
                fs::File::open(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            let params = gcode_import_params(
                profile.as_ref(),
                filament_diameter,
                line_width,
                layer_height,
            );
            let imported = import_gcode_as(
                input,
                &params,
                profile.as_ref().and_then(Profile::stated_flavor),
            )
            .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
            note_unstated_e_mode(&file, &imported);
            warn_unmodeled(&imported);
            let json = imported.toolpath.to_json();
            match out {
                Some(path) => fs::write(&path, json + "\n")
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => println!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::ReviewGcode {
            file,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            max_flow,
            bounds,
            monotonic_z,
            min_temp,
            speed_range,
            max_retraction_distance,
            max_retraction_speed,
            max_travel_without_retract,
            first_layer_height_range,
            first_layer_speed_range,
            max_accel,
            junction_velocity,
            json,
        } => {
            let input =
                fs::File::open(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            let params = gcode_review_params(
                profile.as_ref(),
                filament_diameter,
                line_width,
                layer_height,
            );
            let imported = import_gcode_as(
                input,
                &params,
                profile.as_ref().and_then(Profile::stated_flavor),
            )
            .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
            note_unstated_e_mode(&file, &imported);
            let metrics = simulate(&imported.toolpath);
            let contracts = contracts_from_inputs(
                profile.as_ref(),
                ContractOverrides {
                    bounds: bounds.as_deref(),
                    max_flow,
                    speed_range: speed_range.as_deref(),
                    monotonic_z,
                    min_temp,
                    max_retraction_distance,
                    max_retraction_speed,
                    max_travel_without_retract,
                    first_layer_height_range: first_layer_height_range.as_deref(),
                    first_layer_speed_range: first_layer_speed_range.as_deref(),
                    max_accel,
                    junction_velocity,
                },
            );
            let report = imported.verify(&contracts);
            let mut review = dry_core::ReviewReport::build(
                Some(file.clone()),
                profile_label(profile.as_ref()),
                imported.toolpath.segments.len(),
                metrics.clone(),
                &report,
                |segment| imported.source_line_for_segment(segment),
            );
            review.add_unmodeled_gcode(&imported);
            review.license = Some(license_stamp(&license));
            license_notice(&license);

            if json {
                println!("{}", serde_json::to_string_pretty(&review).unwrap());
            } else {
                println!("review-gcode: {file}");
                if let Some(label) = profile_label(profile.as_ref()) {
                    println!("  profile:   {label}");
                }
                println!(
                    "  segments:  {} ({} moves with length)",
                    imported.toolpath.segments.len(),
                    metrics.segment_count
                );
                println!(
                    "  time:      {:.1}s (print {:.1}s, travel {:.1}s)",
                    metrics.total_time_s.value(),
                    metrics.print_time_s.value(),
                    metrics.travel_time_s.value()
                );
                println!(
                    "  material:  {:.4}mm filament, {:.3}mm^3 deposited",
                    metrics.filament_length.value(),
                    metrics.extruded_volume.value()
                );
                println!("  peak flow: {:.2}mm^3/s", metrics.max_flow_rate.value());
                // Say what was checked, not just that nothing was found. With no profile and no
                // override flags only the always-on structural rules run, so "OK (no findings)"
                // over a program with a 7653mm^3/s peak flow was true and useless. `dry verify`
                // already states its coverage; these two commands did not.
                println!(
                    "  checked:   {} segment(s) against {} rule(s){}",
                    review.segments_inspected,
                    review.rules_evaluated.len(),
                    if review.profile.is_some() {
                        ""
                    } else {
                        " (no profile: structural rules only)"
                    }
                );
                if review.findings.is_empty() {
                    println!("  verify:    OK (no findings)");
                } else {
                    for finding in &review.findings {
                        let seg = finding
                            .segment
                            .map(|i| format!(" seg {i}"))
                            .unwrap_or_default();
                        let line = finding
                            .source_line
                            .map(|line| format!(" line {line}"))
                            .unwrap_or_default();
                        println!(
                            "  [{:?}] {}{line}{seg}: {}",
                            finding.severity, finding.rule, finding.message
                        );
                    }
                    println!(
                        "  verify:    {} finding(s), {} error(s)",
                        review.findings.len(),
                        review.error_count
                    );
                }
            }

            if review.error_count == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Cmd::ImportApt {
            file,
            profile,
            assume_units,
            unknown_major_words,
            arc_tolerance_rel,
            out,
        } => {
            let input =
                fs::File::open(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let _profile = load_profile(profile.as_deref());
            let assume_units = assume_units.map(|u| match u.to_ascii_lowercase().as_str() {
                "mm" => AptUnits::Mm,
                "inches" | "inch" | "in" => AptUnits::Inches,
                _ => die(format!(
                    "invalid --assume-units: expected mm or inches, got {u}"
                )),
            });
            let unknown_major_words = match unknown_major_words.as_deref() {
                Some(w) => match w.to_ascii_lowercase().as_str() {
                    "refuse" => UnknownMajorWordPolicy::Refuse,
                    "preserve" => UnknownMajorWordPolicy::Preserve,
                    _ => die(format!(
                        "invalid --unknown-major-words: expected refuse or preserve, got {w}"
                    )),
                },
                None => UnknownMajorWordPolicy::Refuse,
            };
            let params = AptImportParams {
                version: 0,
                assume_units,
                unknown_major_words,
                arc_tolerance_rel: arc_tolerance_rel.unwrap_or(1e-6),
            };
            let tp = import_apt_reader_with_limits(input, &params, &AptImportLimits::default())
                .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")))
                .toolpath;
            let json = tp.to_json();
            match out {
                Some(path) => fs::write(&path, json + "\n")
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => println!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::ReviewApt {
            file,
            profile,
            json,
        } => {
            let input =
                fs::File::open(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            let params = AptImportParams::default();
            let imported = import_apt_reader_with_map(input, &params)
                .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
            let metrics = simulate(&imported.toolpath);
            let contracts = contracts_from_inputs(profile.as_ref(), ContractOverrides::default());
            let report = verify(&imported.toolpath, &contracts);
            let mut review = dry_core::ReviewReport::build(
                Some(file.clone()),
                profile_label(profile.as_ref()),
                imported.toolpath.segments.len(),
                metrics.clone(),
                &report,
                |segment| imported.segment_source_lines.get(segment).copied(),
            );
            // In APT-CL toolpaths, moves are cutting/milling feeds rather than plastic extrusion,
            // so FFF structural bead rules (requiring positive width/height) do not apply.
            review.findings.retain(|f| f.rule != "bead");
            review.error_count = review
                .findings
                .iter()
                .filter(|f| f.severity == dry_core::Severity::Error)
                .count();
            review.rules_evaluated.retain(|r| r != "bead");
            for unmodeled in &imported.unmodeled_statements {
                review.findings.push(dry_core::LocatedFinding {
                    rule: "unmodeled-apt".to_string(),
                    severity: dry_core::Severity::Warning,
                    segment: None,
                    source_line: Some(unmodeled.source_line),
                    message: format!(
                        "{} is preserved but not semantically verified: {}",
                        unmodeled.major, unmodeled.raw
                    ),
                });
            }
            for adv in &imported.advisories {
                review.findings.push(dry_core::LocatedFinding {
                    rule: adv.code.clone(),
                    severity: dry_core::Severity::Warning,
                    segment: None,
                    source_line: Some(adv.source_line),
                    message: adv.message.clone(),
                });
            }
            review.license = Some(license_stamp(&license));
            license_notice(&license);

            if json {
                println!("{}", serde_json::to_string_pretty(&review).unwrap());
            } else {
                println!("review-apt: {file}");
                if let Some(label) = profile_label(profile.as_ref()) {
                    println!("  profile:   {label}");
                }
                println!(
                    "  segments:  {} ({} moves with length)",
                    imported.toolpath.segments.len(),
                    metrics.segment_count
                );
                println!(
                    "  time:      {:.1}s (print {:.1}s, travel {:.1}s)",
                    metrics.total_time_s.value(),
                    metrics.print_time_s.value(),
                    metrics.travel_time_s.value()
                );
                println!(
                    "  checked:   {} segment(s) against {} rule(s){}",
                    review.segments_inspected,
                    review.rules_evaluated.len(),
                    if review.profile.is_some() {
                        ""
                    } else {
                        " (no profile: structural rules only)"
                    }
                );
                if review.findings.is_empty() {
                    println!("  verify:    OK (no findings)");
                } else {
                    for finding in &review.findings {
                        let seg = finding
                            .segment
                            .map(|i| format!(" seg {i}"))
                            .unwrap_or_default();
                        let line = finding
                            .source_line
                            .map(|line| format!(" line {line}"))
                            .unwrap_or_default();
                        println!(
                            "  [{:?}] {}{line}{seg}: {}",
                            finding.severity, finding.rule, finding.message
                        );
                    }
                    println!(
                        "  verify:    {} finding(s), {} error(s)",
                        review.findings.len(),
                        review.error_count
                    );
                }
            }

            if review.error_count == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Cmd::TraceGcode {
            file,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            window_s,
            analytics,
            flow_outlier_k,
            format,
        } => {
            // `--format layers-csv` is the only producer of layer rows, so it implies `--analytics`;
            // supplying `--flow-outlier-k` without either is a usage error rather than a silently
            // ignored flag.
            let analytics_requested = analytics || format == TraceFormatArg::LayersCsv;
            if flow_outlier_k.is_some() && !analytics_requested {
                die("--flow-outlier-k requires --analytics (or --format layers-csv)".to_string());
            }
            // Plain `--format csv` renders windows only — no layer rows, no analytics block — so
            // `--analytics` beside it would compute a whole statistical pass and discard it. Skipping
            // it is what keeps the two invocations byte-identical *and* equally cheap; `layers-csv`
            // and `json` both show something the pass produced, so they keep it.
            let compute_analytics = analytics_requested && format != TraceFormatArg::Csv;

            let input =
                fs::File::open(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            let params = gcode_import_params(
                profile.as_ref(),
                filament_diameter,
                line_width,
                layer_height,
            );
            let imported = import_gcode_as(
                input,
                &params,
                profile.as_ref().and_then(Profile::stated_flavor),
            )
            .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
            note_unstated_e_mode(&file, &imported);
            let source_lines: Vec<_> = imported
                .segment_source_lines
                .iter()
                .copied()
                .map(Some)
                .collect();
            let trace = if compute_analytics {
                let mut options = TraceAnalyticsOptions::default();
                if let Some(k) = flow_outlier_k {
                    options.flow_outlier_k = k;
                }
                trace_summary_with_analytics(&imported.toolpath, window_s, &source_lines, &options)
                    .unwrap_or_else(|e| die(format!("cannot trace {file}: {e}")))
            } else {
                trace_summary_with_sources(&imported.toolpath, window_s, &source_lines)
                    .unwrap_or_else(|e| die(format!("cannot trace {file}: {e}")))
            };

            match format {
                TraceFormatArg::Csv => print!("{}", trace.to_csv()),
                TraceFormatArg::LayersCsv => print!("{}", trace.layers_to_csv()),
                TraceFormatArg::Json => {
                    let report = dry_core::TraceReport {
                        file: Some(file.clone()),
                        profile: profile_label(profile.as_ref()),
                        trace,
                    };
                    println!("{}", serde_json::to_string_pretty(&report).unwrap());
                }
            }
            ExitCode::SUCCESS
        }
        Cmd::ReviewBatch {
            files,
            files_from,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            json,
            out,
        } => {
            let mut paths = files;
            if let Some(files_from) = files_from {
                let text = if files_from == "-" {
                    let mut buf = String::new();
                    std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
                        .unwrap_or_else(|e| die(format!("cannot read stdin: {e}")));
                    buf
                } else {
                    fs::read_to_string(&files_from)
                        .unwrap_or_else(|e| die(format!("cannot read {files_from}: {e}")))
                };
                paths.extend(
                    text.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_string),
                );
            }
            if paths.is_empty() {
                die("review-batch: no files given (pass paths, or --files-from)".to_string());
            }

            let profile = load_profile(profile.as_deref());
            let params = gcode_review_params(
                profile.as_ref(),
                filament_diameter,
                line_width,
                layer_height,
            );
            let profile_label = profile_label(profile.as_ref());

            let mut results = Vec::with_capacity(paths.len());
            for path in &paths {
                let result = (|| -> Result<BatchFileResult, String> {
                    let input =
                        fs::File::open(path).map_err(|e| format!("cannot read {path}: {e}"))?;
                    let imported = import_gcode_as(
                        input,
                        &params,
                        profile.as_ref().and_then(Profile::stated_flavor),
                    )
                    .map_err(|e| format!("cannot import {path}: {e}"))?;
                    note_unstated_e_mode(path, &imported);
                    let contracts =
                        contracts_from_inputs(profile.as_ref(), ContractOverrides::default());
                    let metrics = simulate(&imported.toolpath);
                    let verify_report = imported.verify(&contracts);
                    let mut review = dry_core::ReviewReport::build(
                        Some(path.clone()),
                        profile_label.clone(),
                        imported.toolpath.segments.len(),
                        metrics,
                        &verify_report,
                        |segment| imported.source_line_for_segment(segment),
                    );
                    review.add_unmodeled_gcode(&imported);
                    Ok(BatchFileResult::inspected(path.clone(), review))
                })()
                .unwrap_or_else(|e| BatchFileResult::errored(path.clone(), e));
                results.push(result);
            }

            let any_errored = results
                .iter()
                .any(|r| r.status == dry_core::BatchStatus::Errored);
            let mut batch = ReviewBatch::build(profile_label, results);
            batch.license = Some(license_stamp(&license));
            license_notice(&license);

            let rendered = if json {
                serde_json::to_string_pretty(&batch).unwrap()
            } else {
                render_batch_human(&batch)
            };
            match &out {
                Some(path) => fs::write(path, rendered + "\n")
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => println!("{rendered}"),
            }

            if any_errored {
                ExitCode::from(2)
            } else if batch.files_failed > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Cmd::ForensicsGcode {
            file,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            json,
        } => {
            let input =
                fs::File::open(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            let params = gcode_import_params(
                profile.as_ref(),
                filament_diameter,
                line_width,
                layer_height,
            );
            let imported = import_gcode_as(
                input,
                &params,
                profile.as_ref().and_then(Profile::stated_flavor),
            )
            .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
            note_unstated_e_mode(&file, &imported);
            let report = dry_core::forensics_analyze(&imported);
            if json {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!("forensics-gcode: {file}");
                println!("  slicer:    {}", report.slicer);
                println!(
                    "  layers:    {} (height ~{})",
                    report.layers.layer_count,
                    report
                        .layers
                        .layer_height_mm
                        .value
                        .map(|v| format!("{v:.3}mm"))
                        .unwrap_or_else(|| "unknown".into())
                );
                println!(
                    "  line width: ~{}",
                    report
                        .line_width_mm
                        .value
                        .map(|v| format!("{v:.3}mm (inferred)"))
                        .unwrap_or_else(|| "unknown".into())
                );
                if let Some(m) = report.extrusion_multiplier.value {
                    println!("  extrusion×: ~{m:.3} (inferred)");
                }
                if !report.infill_angles_deg.is_empty() {
                    let angles: Vec<String> = report
                        .infill_angles_deg
                        .iter()
                        .map(|a| format!("{a:.0}°"))
                        .collect();
                    println!("  infill angle: {} (inferred)", angles.join("/"));
                }
                if let Some(sp) = report.infill_spacing_mm.value {
                    println!("  infill spacing: ~{sp:.3}mm (inferred)");
                }
                println!(
                    "  seam:      {} ({} loops, inferred)",
                    report.seam.strategy, report.seam.loops
                );
                if report.declared.extrusion_width_mm.is_some()
                    || report.declared.infill_angle_deg.is_some()
                {
                    println!(
                        "  declared:  width {:?}mm, infill {:?}°, density {:?} (from-comment)",
                        report.declared.extrusion_width_mm,
                        report.declared.infill_angle_deg,
                        report.declared.infill_density
                    );
                }
                println!("  features:");
                for f in &report.features {
                    println!(
                        "    {:<12} {:>4} segs, {:.1}mm, {:.0}-{:.0} mm/min, peak {:.2} mm³/s [{}]",
                        f.feature,
                        f.segments,
                        f.extruding_distance_mm,
                        f.min_speed_mm_min,
                        f.max_speed_mm_min,
                        f.peak_flow_mm3_s,
                        match f.source {
                            dry_core::Confidence::FromComment => "from-comment",
                            dry_core::Confidence::Measured => "measured",
                            dry_core::Confidence::Inferred => "inferred",
                        }
                    );
                }
                println!(
                    "  travel:    {} moves, {:.1}mm, {} retractions",
                    report.travel.travel_moves,
                    report.travel.travel_distance_mm,
                    report.travel.retractions
                );
                println!(
                    "  travel strategy: {} ({} z-hops, retract ratio {:.2}, inferred)",
                    report.travel_strategy.hint,
                    report.travel_strategy.z_hops,
                    report.travel_strategy.retraction_ratio
                );
                for h in &report.hotspots {
                    println!("  hotspot:   {} ({}) — {}", h.kind, h.count, h.note);
                }
            }
            ExitCode::SUCCESS
        }
        Cmd::Explain {
            file,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            max_flow,
            bounds,
            monotonic_z,
            min_temp,
            speed_range,
            window_s,
            json,
            out,
            llm,
            model,
            max_applies,
        } => {
            if llm {
                return run_explain_llm(ExplainLlmArgs {
                    file,
                    profile,
                    filament_diameter,
                    line_width,
                    layer_height,
                    max_flow,
                    bounds,
                    monotonic_z,
                    min_temp,
                    speed_range,
                    window_s,
                    json,
                    out,
                    model,
                    max_applies,
                });
            }
            let mut a = assemble_explain(
                &file,
                profile.as_deref(),
                filament_diameter,
                line_width,
                layer_height,
                bounds.as_deref(),
                max_flow,
                speed_range.as_deref(),
                monotonic_z,
                min_temp,
                window_s,
            );
            a.bundle.license = Some(license_stamp(&license));
            license_notice(&license);
            let rendered = if json {
                serde_json::to_string_pretty(&a.bundle).unwrap() + "\n"
            } else {
                dry_core::render_markdown(&a.bundle)
            };
            match out {
                Some(path) => fs::write(&path, rendered)
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => print!("{rendered}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::Compare {
            file_a,
            file_b,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            window_s,
            json,
            out,
            llm,
            model,
        } => {
            if llm {
                return run_compare_llm(CompareLlmArgs {
                    file_a,
                    file_b,
                    profile,
                    filament_diameter,
                    line_width,
                    layer_height,
                    window_s,
                    json,
                    out,
                    model,
                });
            }
            let a = assemble_explain(
                &file_a,
                profile.as_deref(),
                filament_diameter,
                line_width,
                layer_height,
                None,
                None,
                None,
                false,
                None,
                window_s,
            );
            let b = assemble_explain(
                &file_b,
                profile.as_deref(),
                filament_diameter,
                line_width,
                layer_height,
                None,
                None,
                None,
                false,
                None,
                window_s,
            );
            let mut delta = dry_core::compare_reports(&a.bundle.reports, &b.bundle.reports);
            delta.license = Some(license_stamp(&license));
            license_notice(&license);
            let rendered = if json {
                serde_json::to_string_pretty(&delta).unwrap() + "\n"
            } else {
                dry_core::render_compare_markdown(&delta)
            };
            match out {
                Some(path) => fs::write(&path, rendered)
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                None => print!("{rendered}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::RewriteGcode {
            file,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            absolute_e,
            optimize,
            reorder_travel,
            mode,
            json,
            out,
        } => {
            let mode = mode.map(OptimizeMode::from);
            if json && out.is_none() {
                die(
                    "--json requires --out: the rewritten G-code is written to the --out file \
                     while the RewriteReport goes to stdout"
                        .into(),
                );
            }
            let input =
                fs::File::open(&file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            let params = gcode_import_params(
                profile.as_ref(),
                filament_diameter,
                line_width,
                layer_height,
            );
            let imported = import_gcode_as(
                input,
                &params,
                profile.as_ref().and_then(Profile::stated_flavor),
            )
            .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
            note_unstated_e_mode(&file, &imported);
            // cnc_frame is intentionally left None (not wired from `profile`) here: this path calls
            // `emit_source_preserving_spans`, which splices motion between source lines and never
            // writes a program frame. The source keeps its own preamble and postamble.
            let emit_params = EmitParams {
                relative_e: !absolute_e,
                travel_g1_e0: false,
                five_axis: false,
                kinematics: Kinematics::default(),
                flavor: profile
                    .as_ref()
                    .map(|p| p.emit_params().flavor)
                    .unwrap_or(FirmwareFlavor::Marlin),
                cnc_frame: None,
                // Unused on this path: `emit_source_preserving_spans` refuses a KRL flavor
                // outright, because a DEF/END module is not a spliceable motion span.
                krl_frame: KrlFrame::default(),
                irbcam_frame: IrbcamFrame::default(),
                apt_frame: AptFrame::default(),
                otp_frame: Default::default(),
            };

            let lifts = match mode {
                Some(mode) => mode == OptimizeMode::Max,
                None => optimize && reorder_travel,
            };
            if lifts {
                check_travel_lift(&file, &imported, profile.as_ref());
            }

            let spans = imported.rewrite_spans();
            let motion_lines = imported.toolpath.segments.len();
            let rewritten: usize = spans.iter().map(|span| span.span.segment_count).sum();
            if rewritten < motion_lines {
                eprintln!(
                    "rewrite-gcode: {} of {motion_lines} motion lines kept as written: they carry \
                     other words, run in a mode Dry does not rewrite, or start from a state the file \
                     does not establish",
                    motion_lines - rewritten
                );
            }

            if let Some(mode) = mode {
                // gated optimisation: rewrite each motion span only if it introduces no new verifier
                // error under the active profile contracts.
                let mode_label = optimize_mode_label(mode);
                let contracts =
                    contracts_from_inputs(profile.as_ref(), ContractOverrides::default());
                // `balanced` consumes the active profile's deterministic kinematic limits (max
                // acceleration / junction velocity); `safe`/`max` ignore them.
                let kinematics = profile.as_ref().and_then(|p| p.machine.kinematics.as_ref());
                if profile.is_none() {
                    eprintln!(
                        "warning: rewrite-gcode --mode {mode_label} with no --profile — the safety \
                         gate has no machine contracts, so only structural invariants (finite/bead/\
                         arc/travel-extrudes) are checked"
                    );
                }
                let mut span_toolpaths = Vec::new();
                let mut source_toolpaths = Vec::new();
                let mut span_results = Vec::new();
                for (index, span) in spans.into_iter().enumerate() {
                    let span_toolpath = span.toolpath;
                    let segment_count_before = span_toolpath.segments.len();
                    let result = apply_gated(&span_toolpath, &contracts, mode, kinematics);
                    span_results.push(RewriteSpanResult {
                        span_index: index,
                        accepted: result.accepted,
                        segment_count_before,
                        segment_count_after: result.toolpath.segments.len(),
                        new_error_rules: result.new_error_rules,
                    });
                    source_toolpaths.push(span_toolpath);
                    span_toolpaths.push(result.toolpath);
                }
                let rewritten_lines = imported
                    .emit_source_preserving_spans(&span_toolpaths, &emit_params)
                    .unwrap_or_else(|e| die(format!("cannot rewrite {file}: {e}")));
                let rewritten = rewritten_lines.join("\n");

                let before_tp = imported.with_rewritten_spans(&source_toolpaths);
                let after_tp = imported.with_rewritten_spans(&span_toolpaths);
                let mut report = RewriteReport::build(
                    Some(file.clone()),
                    profile_label(profile.as_ref()),
                    mode_label.to_string(),
                    &before_tp,
                    &after_tp,
                    span_results,
                );
                report.license = Some(license_stamp(&license));
                license_notice(&license);

                if json {
                    println!("{}", serde_json::to_string_pretty(&report).unwrap());
                    let path = out.expect("--out is required with --json (checked above)");
                    fs::write(&path, rewritten + "\n")
                        .unwrap_or_else(|e| die(format!("cannot write {path}: {e}")));
                } else {
                    eprintln!(
                        "{mode_label} mode: {} spans — {} accepted, {} rejected",
                        report.spans_total, report.spans_accepted, report.spans_rejected
                    );
                    for span in report.spans.iter().filter(|s| !s.accepted) {
                        eprintln!(
                            "  span {} rejected: would introduce {}",
                            span.span_index,
                            span.new_error_rules.join(", ")
                        );
                    }
                    match out {
                        Some(path) => fs::write(&path, rewritten + "\n")
                            .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                        None => println!("{rewritten}"),
                    }
                }
                ExitCode::SUCCESS
            } else {
                // No mode: passthrough, or the legacy ungated `--optimize` geometry pipeline.
                let span_toolpaths = spans
                    .into_iter()
                    .map(|span| {
                        let span_toolpath = span.toolpath;
                        if optimize {
                            if reorder_travel {
                                optimize_aggressive_pipeline(&span_toolpath)
                            } else {
                                optimize_pipeline(&span_toolpath)
                            }
                        } else {
                            span_toolpath
                        }
                    })
                    .collect::<Vec<_>>();
                let rewritten_lines = imported
                    .emit_source_preserving_spans(&span_toolpaths, &emit_params)
                    .unwrap_or_else(|e| die(format!("cannot rewrite {file}: {e}")));
                let rewritten = rewritten_lines.join("\n");
                match out {
                    Some(path) => fs::write(&path, rewritten + "\n")
                        .unwrap_or_else(|e| die(format!("cannot write {path}: {e}"))),
                    None => println!("{rewritten}"),
                }
                ExitCode::SUCCESS
            }
        }
        Cmd::Optimize {
            file,
            reorder_travel,
            out,
        } => {
            let tp = load(&file);
            let before = tp.segments.len();
            // The IR of an imported mill program: feed moves, and none of them deposits. It does not say
            // what machine it is for, so this can only be a warning. Rapids cut nothing, and arcs are
            // not raised.
            if reorder_travel
                && tp.segments.iter().any(|s| s.is_feed_travel())
                && tp
                    .segments
                    .iter()
                    .all(|s| s.travel || s.kind == dry_core::SegmentKind::Dwell)
            {
                eprintln!(
                    "warning: {file} deposits nothing. --reorder-travel raises its moves by 0.4 mm; if it \
                     is a CNC program, its cuts are among them (issue #382), so do not run the result and \
                     leave --reorder-travel out"
                );
            }
            let opt = if reorder_travel {
                optimize_aggressive_pipeline(&tp)
            } else {
                optimize_pipeline(&tp)
            };
            let after = opt.segments.len();
            let m0 = simulate(&tp);
            let m1 = simulate(&opt);
            // total travel distance (sum of `length` over travel segments), before → after.
            let travel = |t: &Toolpath| -> f64 {
                t.segments
                    .iter()
                    .filter(|s| s.travel)
                    .map(|s| s.length.value())
                    .sum()
            };
            let (travel_before, travel_after) = (travel(&tp), travel(&opt));
            // Signed, because `--reorder-travel` can *grow* the segment count: `z_hop` replaces one
            // travel with a lift/traverse/drop triple and `coasting` splits the tail off a run. The
            // `usize` subtraction this replaces panicked with "attempt to subtract with overflow" on
            // 20 of the 28 frozen gallery designs (and wrapped to ~1.8e19 in release).
            let delta = after as i64 - before as i64;
            eprintln!(
                "optimize: {file} — {before} → {after} segments ({delta:+}); \
                 travel {travel_before:.2}mm → {travel_after:.2}mm; \
                 volume {:.4}mm^3 (Δ{:.2e}), time {:.3}s (Δ{:.2e})",
                m1.extruded_volume.value(),
                (m1.extruded_volume.value() - m0.extruded_volume.value()).abs(),
                m1.total_time_s.value(),
                (m1.total_time_s.value() - m0.total_time_s.value()).abs(),
            );
            if let Some(path) = out {
                fs::write(&path, opt.to_json() + "\n")
                    .unwrap_or_else(|e| die(format!("cannot write {path}: {e}")));
            }
            ExitCode::SUCCESS
        }
        Cmd::Upload {
            file,
            moonraker,
            api_key_env,
            timeout_s,
            print,
            force,
            rewrite,
            profile,
            filament_diameter,
            line_width,
            layer_height,
            max_flow,
            bounds,
            monotonic_z,
            min_temp,
            speed_range,
            json,
        } => run_upload(
            UploadArgs {
                file,
                moonraker,
                api_key_env,
                timeout_s,
                print,
                force,
                rewrite,
                profile,
                filament_diameter,
                line_width,
                layer_height,
                max_flow,
                bounds,
                monotonic_z,
                min_temp,
                speed_range,
                json,
            },
            &license,
        ),
        Cmd::Verify {
            file,
            profile,
            max_flow,
            bounds,
            monotonic_z,
            min_temp,
            speed_range,
            max_retraction_distance,
            max_retraction_speed,
            max_travel_without_retract,
            first_layer_height_range,
            first_layer_speed_range,
            max_accel,
            junction_velocity,
            json,
        } => {
            let stream =
                load_streaming(&file).unwrap_or_else(|e| die(format!("cannot stream {file}: {e}")));
            let profile = load_profile(profile.as_deref());
            let contracts = contracts_from_inputs(
                profile.as_ref(),
                ContractOverrides {
                    bounds: bounds.as_deref(),
                    max_flow,
                    speed_range: speed_range.as_deref(),
                    monotonic_z,
                    min_temp,
                    max_retraction_distance,
                    max_retraction_speed,
                    max_travel_without_retract,
                    first_layer_height_range: first_layer_height_range.as_deref(),
                    first_layer_speed_range: first_layer_speed_range.as_deref(),
                    max_accel,
                    junction_velocity,
                },
            );
            let mut report = verify_stream(stream, &contracts)
                .unwrap_or_else(|e| die(format!("cannot verify {file}: {e}")));
            report.license = Some(license_stamp(&license));
            license_notice(&license);
            if json {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else if report.findings.is_empty() {
                // Say what the pass covered, not just that it found nothing: "OK" over zero segments,
                // or under the structural rules alone, is a much weaker statement than "OK" under a
                // full machine profile, and the two used to print identically.
                println!(
                    "verify: {file} — OK (no findings; {} segment(s) inspected, {} rule(s) in force)",
                    report.segments_inspected,
                    report.rules_evaluated.len()
                );
            } else {
                print!("{}", findings_text(&file, &report));
            }
            if report.ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Cmd::Fleet { cmd } => run_fleet_cmd(cmd),
    }
}

fn run_printer(command: PrinterCmd, source: &str) -> ExitCode {
    match command {
        PrinterCmd::Search {
            query,
            vendor,
            firmware,
            kinematics,
            material,
            nozzle,
            build_x,
            build_y,
            build_z,
            macro_ids,
            hardware_categories,
            first,
            json,
        } => {
            let connection = printer_registry::search(
                source,
                printer_registry::SearchFilter {
                    text: query,
                    vendor,
                    firmware,
                    kinematics,
                    material,
                    nozzle_diameter_mm: nozzle,
                    build_x_mm: build_x,
                    build_y_mm: build_y,
                    build_z_mm: build_z,
                    macro_ids,
                    hardware_categories,
                },
                first.into(),
            )
            .unwrap_or_else(|error| die(format!("printer search failed: {error}")));
            if json {
                println!("{}", serde_json::to_string_pretty(&connection).unwrap());
                return ExitCode::SUCCESS;
            }
            let total = connection
                .get("totalCount")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            let edges = connection
                .get("edges")
                .and_then(serde_json::Value::as_array)
                .cloned()
                .unwrap_or_default();
            println!("Printers ({total} matching):");
            if edges.is_empty() {
                println!("  (no matching printers)");
            } else {
                for edge in edges {
                    let node = edge.get("node").unwrap_or(&edge);
                    let id = node
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("?");
                    let name = node
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(id);
                    let kinematics = node
                        .get("kinematics")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("?");
                    let volume = node
                        .get("buildVolume")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("?");
                    let materials = strings_at(node, &["supportedMaterials"], "name");
                    println!(
                        "  {name} ({id}) — {} {} {} [{}]",
                        match node.get("vendor").and_then(serde_json::Value::as_str) {
                            Some(vendor) if !vendor.is_empty() => vendor,
                            _ => "generic",
                        },
                        kinematics,
                        volume,
                        if materials.is_empty() {
                            "materials ?".into()
                        } else {
                            materials.join(", ")
                        }
                    );
                }
            }
            ExitCode::SUCCESS
        }
        PrinterCmd::Inspect { id, version, json } => {
            let printer = printer_registry::inspect(source, &id, version.as_deref())
                .unwrap_or_else(|error| die(format!("printer inspect failed: {error}")))
                .unwrap_or_else(|| die(format!("printer not found: {id}")));
            if json {
                println!("{}", serde_json::to_string_pretty(&printer).unwrap());
                return ExitCode::SUCCESS;
            }
            let name = printer
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(&id);
            println!("{name} ({id})");
            for version in printer
                .get("versions")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
            {
                let ver_str = version
                    .get("version")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?");
                println!("  version:   {ver_str}");
            }
            if let Some(v) = first_version(&printer) {
                let kin = v
                    .get("kinematics")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?");
                let vol = v
                    .get("buildVolume")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?");
                println!("  motion:    {kin} ({vol})");
                let nozzles = strings_at(v, &["nozzles"], "diameterMm");
                if !nozzles.is_empty() {
                    println!("  nozzles:   {} mm", nozzles.join(", "));
                }
                let mats = strings_at(v, &["materials"], "name");
                if !mats.is_empty() {
                    println!("  materials: {}", mats.join(", "));
                }
                let macros_count = array_len(v, "macros");
                let hw_count = array_len(v, "hardware");
                println!("  details:   {macros_count} macro(s), {hw_count} hardware item(s)");
            }
            ExitCode::SUCCESS
        }
        PrinterCmd::Resolve {
            id,
            version,
            material,
            nozzle,
            profile,
            out,
        } => {
            let resolved = printer_registry::resolve_profile(
                source,
                &id,
                &printer_registry::ProfileSelector {
                    version,
                    material_id: material,
                    nozzle_diameter_mm: nozzle,
                    profile_id: profile,
                },
            )
            .unwrap_or_else(|error| die(format!("profile resolution failed: {error}")))
            .unwrap_or_else(|| die(format!("no matching profile for printer {id}")));
            let bytes = printer_registry::download_profile(
                &resolved,
                out.as_deref().map(std::path::Path::new),
            )
            .unwrap_or_else(|error| die(format!("profile download failed: {error}")));
            if let Some(path) = out {
                eprintln!(
                    "resolved {} → {path} ({} bytes, SHA-256 verified)",
                    resolved
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("profile"),
                    bytes.len()
                );
            } else {
                std::io::stdout()
                    .write_all(&bytes)
                    .unwrap_or_else(|error| die(format!("cannot write stdout: {error}")));
                if !bytes.ends_with(b"\n") {
                    println!();
                }
            }
            ExitCode::SUCCESS
        }
    }
}

fn first_version(printer: &serde_json::Value) -> Option<&serde_json::Value> {
    printer
        .get("versions")
        .and_then(serde_json::Value::as_array)
        .and_then(|versions| versions.first())
}

fn array_len(value: &serde_json::Value, key: &str) -> usize {
    value
        .get(key)
        .and_then(serde_json::Value::as_array)
        .map(Vec::len)
        .unwrap_or(0)
}

fn strings_at(value: &serde_json::Value, path: &[&str], field: &str) -> Vec<String> {
    let mut current = value;
    for key in path {
        let Some(next) = current.get(key) else {
            return Vec::new();
        };
        current = next;
    }
    current
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.get(field).and_then(serde_json::Value::as_str))
        .map(str::to_owned)
        .collect()
}

/// The file that a path names, whether it exists or not.
fn place(path: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(path);
    let folder = match path.parent() {
        Some(folder) if folder != std::path::Path::new("") => folder,
        _ => std::path::Path::new("."),
    };
    fs::canonicalize(path)
        .or_else(|_| Ok(fs::canonicalize(folder)?.join(path.file_name().unwrap_or_default())))
        .unwrap_or_else(|_: std::io::Error| path.to_path_buf())
}

/// The `temperature` and `fan` operations that stand behind every operation that makes a segment, so no segment of the
/// `segments` of the design carries them. Each with its index in `ops`.
fn not_written(design: &Design, params: &ResolveParams, segments: usize) -> Vec<(usize, String)> {
    // The shortest start of the design that makes all of its segments.
    let (mut short, mut long) = (0, design.ops.len());
    while short < long {
        let middle = (short + long) / 2;
        let head = Design::from_ops(design.ops[..middle].to_vec());
        match resolve_checked(&head, params) {
            Ok(head) if head.segments.len() == segments => long = middle,
            _ => short = middle + 1,
        }
    }
    let behind = design.ops.iter().enumerate().skip(long);
    behind
        .filter_map(|(n, op)| match op {
            dry_core::Op::Temperature { nozzle } => Some((n, format!("`temperature` {nozzle}"))),
            dry_core::Op::Fan { speed } => Some((n, format!("`fan` {speed}"))),
            _ => None,
        })
        .collect()
}

/// The findings of a report and their count, as `verify` prints them.
fn findings_text(file: &str, report: &dry_core::Report) -> String {
    let mut text = String::new();
    for f in &report.findings {
        let seg = f.segment.map(|i| format!(" seg {i}")).unwrap_or_default();
        text += &format!("  [{:?}] {}{seg}: {}\n", f.severity, f.rule, f.message);
    }
    text + &format!(
        "verify: {file} — {} finding(s), {} error(s); {} segment(s) inspected, {} rule(s) in force\n",
        report.findings.len(),
        report.error_count(),
        report.segments_inspected,
        report.rules_evaluated.len()
    )
}

/// A design, and the parameters it is to be resolved with if the file has them.
fn load_design(path: &str) -> (Design, Option<ResolveParams>) {
    let text = fs::read_to_string(path).unwrap_or_else(|e| die(format!("cannot read {path}: {e}")));
    let json: serde_json::Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| die(format!("{path} is no design JSON: {e}")));
    let Some(ops) = json.get("ops").or_else(|| json.pointer("/l1/ops")) else {
        if json.get("segments").is_some() || json.get("ir").is_some() {
            die(format!(
                "{path} is a resolved Dry IR and not a design. `dry emit` writes the motion of one"
            ));
        }
        die(format!(
            "{path} has no design operations at `ops` or `l1.ops`"
        ));
    };
    let bad = |what: &str, e: serde_json::Error| -> ! { die(format!("bad {what} in {path}: {e}")) };
    let ops = serde_json::from_value(ops.clone()).unwrap_or_else(|e| bad("design operations", e));
    let params = json.get("resolve_params").map(|params| {
        serde_json::from_value(params.clone()).unwrap_or_else(|e| bad("`resolve_params`", e))
    });
    (Design { ops }, params)
}

fn load_profile(path: Option<&str>) -> Option<Profile> {
    path.map(|path| {
        let text =
            fs::read_to_string(path).unwrap_or_else(|e| die(format!("cannot read {path}: {e}")));
        Profile::from_json(&text).unwrap_or_else(|e| die(format!("bad --profile {path}: {e}")))
    })
}

fn profile_label(profile: Option<&Profile>) -> Option<String> {
    profile.map(|profile| {
        profile
            .name
            .clone()
            .or_else(|| {
                profile
                    .firmware
                    .flavor
                    .as_ref()
                    .map(|flavor| format!("{flavor} profile"))
            })
            .unwrap_or_else(|| "unnamed profile".to_string())
    })
}

/// Import G-code as the firmware `flavor` runs it. Without one a review checks how each may.
fn import_gcode_as(
    input: impl std::io::Read,
    params: &GcodeImportParams,
    flavor: Option<FirmwareFlavor>,
) -> Result<ImportedGcode, dry_core::GcodeImportError> {
    let mut imported = import_gcode_reader_with_map(input, params)?;
    imported.read_as(flavor);
    Ok(imported)
}

/// Say on what the filament rests if the file does not state the mode of `E`. Every rule judges the amount of
/// absolute `E` only, so a printer in `M83` may break a limit that none of them reports. It is no finding,
/// because nothing in the file is wrong; `upload --print` stops on it by itself.
fn note_unstated_e_mode(file: &str, imported: &ImportedGcode) {
    if let Some(line) = imported.unstated_e_mode() {
        eprintln!(
            "note: {file} has no M82 or M83 before line {line}, so E is taken as absolute, as it is from \
             power-on. If the printer has M83 in force there, it pushes another amount: put M83 into the file"
        );
    }
}

fn gcode_import_params(
    profile: Option<&Profile>,
    filament_diameter: Option<f64>,
    line_width: Option<f64>,
    layer_height: Option<f64>,
) -> GcodeImportParams {
    let mut params = profile
        .map(Profile::gcode_import_params)
        .unwrap_or_default();
    if let Some(filament_diameter) = filament_diameter {
        params.filament_diameter = filament_diameter;
    }
    if let Some(line_width) = line_width {
        params.line_width = Some(line_width);
    }
    if let Some(layer_height) = layer_height {
        params.layer_height = Some(layer_height);
    }
    params
}

/// Human-readable `review-batch` output, rendered **once** from the finished envelope: one line per
/// file in input order, then the aggregate footer — `dry_core::BatchStatus`/`ReviewBatch` carry the
/// same numbers `--json` does. Not streamed: nothing is printed until every file has been reviewed, so
/// a long batch shows no progress. Per-file progress would mean printing from the review loop instead,
/// which is a change to the loop rather than to this function.
fn render_batch_human(batch: &dry_core::ReviewBatch) -> String {
    use dry_core::BatchStatus;

    let mut out = String::new();
    out.push_str(&format!("review-batch: {} file(s)", batch.files_total));
    if let Some(label) = &batch.profile {
        out.push_str(&format!(", profile {label}"));
    }
    out.push('\n');

    for result in &batch.results {
        match &result.status {
            BatchStatus::Errored => {
                let error = result.error.as_deref().unwrap_or("unknown error");
                out.push_str(&format!("  ERROR  {:<12} {error}\n", result.file));
            }
            status => {
                let review = result
                    .review
                    .as_ref()
                    .expect("passed/failed results carry a review");
                let tag = if *status == BatchStatus::Passed {
                    "PASS"
                } else {
                    "FAIL"
                };
                let warnings = review.findings.len() - review.error_count;
                // "no findings" alone does not distinguish a clean file from an unchecked one, so
                // a PASS states how many rules were actually in force.
                let detail = if review.findings.is_empty() {
                    format!(
                        "no findings against {} rule(s)",
                        review.rules_evaluated.len()
                    )
                } else {
                    format!("{} error(s), {warnings} warning(s)", review.error_count)
                };
                out.push_str(&format!(
                    "  {tag:<6} {:<12} {} segments, {detail}\n",
                    result.file, review.segments
                ));
            }
        }
    }

    out.push_str("  --\n");
    out.push_str(&format!(
        "  {} file(s): {} passed, {} failed, {} errored\n",
        batch.files_total, batch.files_passed, batch.files_failed, batch.files_errored
    ));
    if !batch.findings_by_rule.is_empty() {
        let parts: Vec<String> = batch
            .findings_by_rule
            .iter()
            .map(|tally| {
                let mut segments = Vec::new();
                if tally.errors > 0 {
                    segments.push(format!("{} error(s)", tally.errors));
                }
                if tally.warnings > 0 {
                    segments.push(format!("{} warning(s)", tally.warnings));
                }
                format!(
                    "{} {} in {} file(s)",
                    tally.rule,
                    segments.join(", "),
                    tally.files
                )
            })
            .collect();
        out.push_str(&format!("  by rule: {}\n", parts.join("; ")));
    }
    out.trim_end().to_string()
}

fn gcode_review_params(
    profile: Option<&Profile>,
    filament_diameter: Option<f64>,
    line_width: Option<f64>,
    layer_height: Option<f64>,
) -> GcodeImportParams {
    let mut params = gcode_import_params(profile, filament_diameter, line_width, layer_height);
    params.line_width = params.line_width.or(Some(0.45));
    params.layer_height = params.layer_height.or(Some(0.2));
    params
}

/// CLI overrides for the verifier [`Contracts`]. Each set field overrides the corresponding
/// profile-sourced value — mirroring how `--max-flow`/`--bounds` already compose with `--profile`:
/// the profile supplies the baseline, a set flag wins. Unset fields leave the profile value intact.
/// The kinematic flags override only their sub-field, preserving the profile's other kinematic limit.
#[derive(Default)]
struct ContractOverrides<'a> {
    bounds: Option<&'a str>,
    max_flow: Option<f64>,
    speed_range: Option<&'a str>,
    monotonic_z: bool,
    min_temp: Option<f64>,
    max_retraction_distance: Option<f64>,
    max_retraction_speed: Option<f64>,
    max_travel_without_retract: Option<f64>,
    first_layer_height_range: Option<&'a str>,
    first_layer_speed_range: Option<&'a str>,
    max_accel: Option<f64>,
    junction_velocity: Option<f64>,
}

fn contracts_from_inputs(profile: Option<&Profile>, overrides: ContractOverrides) -> Contracts {
    let mut contracts = profile.map(Profile::contracts).unwrap_or_default();
    if let Some(bounds) = overrides.bounds {
        contracts.bounds = Some(parse_bounds(bounds));
    }
    if let Some(max_flow) = overrides.max_flow {
        contracts.max_flow = Some(checked_ceiling("max-flow", max_flow));
    }
    if let Some(speed_range) = overrides.speed_range {
        contracts.speed_range = Some(parse_speed_range(speed_range));
    }
    if overrides.monotonic_z {
        contracts.monotonic_z = true;
    }
    if let Some(min_temp) = overrides.min_temp {
        contracts.min_temp = Some(checked_ceiling("min-temp", min_temp));
    }
    if let Some(max_retraction_distance) = overrides.max_retraction_distance {
        contracts.max_retraction_distance = Some(checked_ceiling(
            "max-retraction-distance",
            max_retraction_distance,
        ));
    }
    if let Some(max_retraction_speed) = overrides.max_retraction_speed {
        contracts.max_retraction_speed = Some(checked_ceiling(
            "max-retraction-speed",
            max_retraction_speed,
        ));
    }
    if let Some(max_travel_without_retract) = overrides.max_travel_without_retract {
        contracts.max_travel_without_retract = Some(checked_ceiling(
            "max-travel-without-retract",
            max_travel_without_retract,
        ));
    }
    if let Some(range) = overrides.first_layer_height_range {
        contracts.first_layer_height_range = Some(parse_range("first-layer-height-range", range));
    }
    if let Some(range) = overrides.first_layer_speed_range {
        contracts.first_layer_speed_range = Some(parse_range("first-layer-speed-range", range));
    }
    // Kinematics: a set flag overrides only its sub-field, keeping any profile-sourced limit for the
    // other. Build a fresh `KinematicContracts` when the profile carried none.
    if overrides.max_accel.is_some() || overrides.junction_velocity.is_some() {
        let mut kinematics = contracts.kinematics.unwrap_or_default();
        if let Some(max_accel) = overrides.max_accel {
            kinematics.max_acceleration_mm_s2 = Some(checked_ceiling("max-accel", max_accel));
        }
        if let Some(junction_velocity) = overrides.junction_velocity {
            kinematics.max_junction_velocity_mm_s =
                Some(checked_ceiling("junction-velocity", junction_velocity));
        }
        contracts.kinematics = Some(kinematics);
    }
    contracts
}

/// Refuse a contract ceiling that cannot decide anything; exits 2.
///
/// Rust parses `NaN`, `inf` and `1e400` as perfectly good `f64`s, so a typo reaches the verifier as
/// a contract. Every ordering comparison against NaN is false, so the rule it belongs to can never
/// fire — and the report would still list it as evaluated. Refusing here means an operator learns
/// about the typo instead of receiving a clean report for a check that never ran.
fn checked_ceiling(flag: &str, value: f64) -> f64 {
    if !value.is_finite() {
        die(format!(
            "bad --{flag}: must be a finite number, got {value}"
        ));
    }
    value
}

/// Parse `x0,x1,y0,y1,z0,z1` into a build volume; exits 2 on a malformed value.
fn parse_bounds(s: &str) -> [[f64; 2]; 3] {
    parse_bounds_csv(s).unwrap_or_else(|e| die(format!("bad --bounds: {e}")))
}

/// Parse `min,max` into a speed range; exits 2 on a malformed value.
fn parse_speed_range(s: &str) -> [f64; 2] {
    parse_speed_range_csv(s).unwrap_or_else(|e| die(format!("bad --speed-range: {e}")))
}

/// Parse `min,max` into a two-element range, attributing a malformed value to `--{flag}`; exits 2.
fn parse_range(flag: &str, s: &str) -> [f64; 2] {
    parse_speed_range_csv(s).unwrap_or_else(|e| die(format!("bad --{flag}: {e}")))
}

/// Assembled inputs needed by the offline `explain` renderer and the LLM handler.
// Fields `imported`, `contracts`, `profile`, `profiled` are consumed only by the
// `#[cfg(feature = "llm")]` handler; suppress the dead-code lint in default builds.
#[cfg_attr(not(feature = "llm"), allow(dead_code))]
struct ExplainAssembly {
    imported: dry_core::ImportedGcode,
    contracts: Contracts,
    profile: Option<Profile>,
    profiled: bool,
    bundle: dry_core::ExplainBundle,
}

/// Import, simulate, verify, trace, forensics, and build the explain bundle.
/// Shared by the offline `Cmd::Explain` arm and `run_explain_llm`.
#[allow(clippy::too_many_arguments)]
fn assemble_explain(
    file: &str,
    profile_path: Option<&str>,
    filament_diameter: Option<f64>,
    line_width: Option<f64>,
    layer_height: Option<f64>,
    bounds: Option<&str>,
    max_flow: Option<f64>,
    speed_range: Option<&str>,
    monotonic_z: bool,
    min_temp: Option<f64>,
    window_s: f64,
) -> ExplainAssembly {
    let input = fs::File::open(file).unwrap_or_else(|e| die(format!("cannot read {file}: {e}")));
    let profile = load_profile(profile_path);
    let params = gcode_review_params(
        profile.as_ref(),
        filament_diameter,
        line_width,
        layer_height,
    );
    let imported = import_gcode_as(
        input,
        &params,
        profile.as_ref().and_then(Profile::stated_flavor),
    )
    .unwrap_or_else(|e| die(format!("cannot import {file}: {e}")));
    note_unstated_e_mode(file, &imported);

    // verify against the profile's contracts (+ any CLI overrides).
    let metrics = simulate(&imported.toolpath);
    let profiled = profile.is_some();
    let contracts = contracts_from_inputs(
        profile.as_ref(),
        ContractOverrides {
            bounds,
            max_flow,
            speed_range,
            monotonic_z,
            min_temp,
            ..ContractOverrides::default()
        },
    );
    let report = imported.verify(&contracts);
    let label = profile_label(profile.as_ref());
    let mut review = dry_core::ReviewReport::build(
        Some(file.to_string()),
        label.clone(),
        imported.toolpath.segments.len(),
        metrics,
        &report,
        |segment| imported.source_line_for_segment(segment),
    );
    review.add_unmodeled_gcode(&imported);

    // trace (carrying source-line ranges) + forensics.
    let source_lines: Vec<_> = imported
        .segment_source_lines
        .iter()
        .copied()
        .map(Some)
        .collect();
    let trace = trace_summary_with_sources(&imported.toolpath, window_s, &source_lines)
        .unwrap_or_else(|e| die(format!("cannot trace {file}: {e}")));
    let trace_report = dry_core::TraceReport {
        file: Some(file.to_string()),
        profile: label.clone(),
        trace,
    };
    let forensics = dry_core::forensics_analyze(&imported);

    let bundle = dry_core::build_explain_bundle(
        Some(file.to_string()),
        label,
        profiled,
        dry_core::ExplainReports {
            trace: trace_report,
            forensics,
            verify: review,
        },
    );

    ExplainAssembly {
        imported,
        contracts,
        profile,
        profiled,
        bundle,
    }
}

fn main() -> ExitCode {
    run(Cli::parse())
}

// Fields are consumed by `run_explain_llm`; suppress dead-code in non-llm builds.
#[cfg_attr(not(feature = "llm"), allow(dead_code))]
struct ExplainLlmArgs {
    file: String,
    profile: Option<String>,
    filament_diameter: Option<f64>,
    line_width: Option<f64>,
    layer_height: Option<f64>,
    max_flow: Option<f64>,
    bounds: Option<String>,
    monotonic_z: bool,
    min_temp: Option<f64>,
    speed_range: Option<String>,
    window_s: f64,
    json: bool,
    out: Option<String>,
    model: Option<String>,
    max_applies: usize,
}

#[cfg(not(feature = "llm"))]
fn run_explain_llm(_args: ExplainLlmArgs) -> std::process::ExitCode {
    die(
        "this build was compiled without --llm support; rebuild with `cargo build --features llm`"
            .into(),
    )
}

#[cfg(feature = "llm")]
fn run_explain_llm(args: ExplainLlmArgs) -> std::process::ExitCode {
    use dry_core::{apply_executable, classify_for_program, Classified};

    let model = args.model.unwrap_or_else(|| {
        die("--llm requires --model <id> (e.g. --model claude-sonnet-4-6)".into())
    });
    let api_key = std::env::var("ANTHROPIC_API_KEY")
        .unwrap_or_else(|_| die("set ANTHROPIC_API_KEY to use --llm".into()));

    // 1. Build the bundle exactly as the offline path does.
    let a = assemble_explain(
        &args.file,
        args.profile.as_deref(),
        args.filament_diameter,
        args.line_width,
        args.layer_height,
        args.bounds.as_deref(),
        args.max_flow,
        args.speed_range.as_deref(),
        args.monotonic_z,
        args.min_temp,
        args.window_s,
    );

    // 2. Call Claude.
    let cfg = dry_llm::ClientConfig {
        api_key,
        model: model.clone(),
        max_tokens: 8192,
    };
    let analysis = dry_llm::analyze(&cfg, &a.bundle).unwrap_or_else(|e| die(e.to_string()));

    // 3. Cost readout (stderr).
    match dry_llm::cost_usd(&model, &analysis.usage) {
        Some(c) => eprintln!(
            "{model} · in {} tok / out {} tok · ~${c:.4}",
            analysis.usage.input_tokens, analysis.usage.output_tokens
        ),
        None => eprintln!(
            "{model} · in {} tok / out {} tok · (pricing unknown for {model})",
            analysis.usage.input_tokens, analysis.usage.output_tokens
        ),
    }

    // 4. Classify, then apply executable recommendations (highest priority first, capped).
    let kinematics = a
        .profile
        .as_ref()
        .and_then(|p| p.machine.kinematics.as_ref());
    let flavor = a.profile.as_ref().and_then(|p| p.stated_flavor());
    let mut recs: Vec<_> = analysis.recommendations.iter().collect();
    recs.sort_by_key(|r| r.priority);
    let mut results: Vec<(String, dry_core::ExecutionResult)> = Vec::new();
    let mut advisories: Vec<(String, String)> = Vec::new();
    let mut applied = 0usize;
    let mut skipped = 0usize;
    for rec in &recs {
        match classify_for_program(rec, &a.imported, flavor) {
            Classified::Executable(action) => {
                if applied >= args.max_applies {
                    skipped += 1;
                    continue;
                }
                let result = apply_executable(
                    &action,
                    &a.imported,
                    &a.contracts,
                    kinematics,
                    args.window_s,
                );
                results.push((rec.title.clone(), result));
                applied += 1;
            }
            Classified::Advisory(reason) => advisories.push((rec.title.clone(), reason)),
        }
    }
    if skipped > 0 {
        eprintln!(
            "note: {skipped} executable recommendation(s) skipped (over --max-applies {})",
            args.max_applies
        );
    }

    // 5. Render.
    let rendered = if args.json {
        let envelope = serde_json::json!({
            "meta": { "file": args.file, "model": model, "profiled": a.profiled },
            "analysis": {
                "summary": analysis.summary,
                "time_analysis": analysis.time_analysis,
                "risks": analysis.risks,
            },
            "recommendations": analysis.recommendations,
            "advisories": advisories.iter().map(|(title, reason)| serde_json::json!({ "title": title, "reason": reason })).collect::<Vec<_>>(),
            "results": results.iter().map(|(title, r)| serde_json::json!({ "title": title, "result": r })).collect::<Vec<_>>(),
            "usage": {
                "input_tokens": analysis.usage.input_tokens,
                "output_tokens": analysis.usage.output_tokens,
            },
            "cost_usd": dry_llm::cost_usd(&model, &analysis.usage),
        });
        serde_json::to_string_pretty(&envelope).unwrap() + "\n"
    } else {
        render_llm_markdown(&args.file, &model, &analysis, &results, &advisories)
    };
    match args.out {
        Some(path) => {
            fs::write(&path, rendered).unwrap_or_else(|e| die(format!("cannot write {path}: {e}")))
        }
        None => print!("{rendered}"),
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(feature = "llm")]
fn render_llm_markdown(
    file: &str,
    model: &str,
    analysis: &dry_llm::AnalysisResponse,
    results: &[(String, dry_core::ExecutionResult)],
    advisories: &[(String, String)],
) -> String {
    use std::fmt::Write as _;
    let mut md = String::new();
    let _ = writeln!(md, "# Dry explain --llm — {file}  (model {model})\n");
    let _ = writeln!(md, "## Summary\n\n{}\n", analysis.summary);
    let _ = writeln!(md, "## Time analysis\n\n{}\n", analysis.time_analysis);
    let _ = writeln!(md, "## Risks\n\n{}\n", analysis.risks);
    let _ = writeln!(md, "## Results — measured by dry\n");
    let _ = writeln!(md, "| Change | Status | Measured |");
    let _ = writeln!(md, "|---|---|---|");
    for (title, r) in results {
        let _ = writeln!(
            md,
            "| {title} | {} ({:?}) | {} |",
            r.action, r.verdict, r.note
        );
    }
    for (title, reason) in advisories {
        let _ = writeln!(
            md,
            "| {title} | advisory — unverified | {reason}; apply in your slicer |"
        );
    }
    md
}

// Fields are consumed by `run_compare_llm`; suppress dead-code in non-llm builds.
#[cfg_attr(not(feature = "llm"), allow(dead_code))]
struct CompareLlmArgs {
    file_a: String,
    file_b: String,
    profile: Option<String>,
    filament_diameter: Option<f64>,
    line_width: Option<f64>,
    layer_height: Option<f64>,
    window_s: f64,
    json: bool,
    out: Option<String>,
    model: Option<String>,
}

#[cfg(not(feature = "llm"))]
fn run_compare_llm(_args: CompareLlmArgs) -> std::process::ExitCode {
    die(
        "this build was compiled without --llm support; rebuild with `cargo build --features llm`"
            .into(),
    )
}

// Fields are consumed by the `#[cfg(feature = "moonraker")]` `run_upload`; without the feature the
// stub ignores them, so suppress dead-code only in that build.
#[cfg_attr(not(feature = "moonraker"), allow(dead_code))]
struct UploadArgs {
    file: String,
    moonraker: String,
    api_key_env: String,
    timeout_s: u64,
    print: bool,
    force: bool,
    rewrite: Option<OptimizeModeArg>,
    profile: Option<String>,
    filament_diameter: Option<f64>,
    line_width: Option<f64>,
    layer_height: Option<f64>,
    max_flow: Option<f64>,
    bounds: Option<String>,
    monotonic_z: bool,
    min_temp: Option<f64>,
    speed_range: Option<String>,
    json: bool,
}

#[cfg(not(feature = "moonraker"))]
fn run_upload(_: UploadArgs, _license: &LicenseResolution) -> std::process::ExitCode {
    die(
        "this build was compiled without moonraker support; rebuild with `cargo build --features moonraker`"
            .into(),
    )
}

#[cfg(feature = "moonraker")]
fn run_upload(args: UploadArgs, license: &LicenseResolution) -> std::process::ExitCode {
    use std::io::Cursor;
    use std::path::Path;
    use std::time::Duration;

    // License gate: refuse BEFORE any network contact, on parsed args alone.
    if matches!(license, LicenseResolution::Eval { .. }) {
        die("dry upload requires a license — see https://dry-public-docs.pages.dev/pricing".into());
    }
    license_notice(license);

    let api_key = std::env::var(&args.api_key_env).ok();
    let profile = load_profile(args.profile.as_deref());
    if profile.is_none() {
        eprintln!(
            "warning: dry upload with no --profile — only structural invariants are checked \
             (no flow/bounds/speed contracts); the gate will accept most files"
        );
    }
    // Moonraker belongs to Klipper, whatever the profile says.
    let flavor = Some(FirmwareFlavor::Klipper);
    let stated = profile.as_ref().and_then(Profile::stated_flavor);
    if stated.is_some() && stated != flavor {
        eprintln!(
            "note: the profile names another firmware than Klipper, but Moonraker sends the file to \
             Klipper, so its filament is checked as Klipper counts it"
        );
    }
    let params = gcode_review_params(
        profile.as_ref(),
        args.filament_diameter,
        args.line_width,
        args.layer_height,
    );
    let contracts = contracts_from_inputs(
        profile.as_ref(),
        ContractOverrides {
            bounds: args.bounds.as_deref(),
            max_flow: args.max_flow,
            speed_range: args.speed_range.as_deref(),
            monotonic_z: args.monotonic_z,
            min_temp: args.min_temp,
            ..ContractOverrides::default()
        },
    );

    // The bytes we will upload: rewritten in memory when --rewrite, else the original file verbatim.
    let rewrite_note;
    let bytes_to_upload: Vec<u8> = if let Some(modearg) = args.rewrite {
        let mode = OptimizeMode::from(modearg);
        let input = fs::File::open(&args.file)
            .unwrap_or_else(|e| die(format!("cannot read {}: {e}", args.file)));
        let imported = import_gcode_as(input, &params, flavor)
            .unwrap_or_else(|e| die(format!("cannot import {}: {e}", args.file)));
        note_unstated_e_mode(&args.file, &imported);
        // cnc_frame is intentionally left None here for the same reason as the `RewriteGcode` arm:
        // the source keeps its own preamble and postamble.
        let emit_params = EmitParams {
            relative_e: true,
            travel_g1_e0: false,
            five_axis: false,
            kinematics: Kinematics::default(),
            flavor: profile
                .as_ref()
                .map(|p| p.emit_params().flavor)
                .unwrap_or(FirmwareFlavor::Marlin),
            cnc_frame: None,
            // Unused on this path: `emit_source_preserving_spans` refuses a KRL flavor outright,
            // because a DEF/END module is not a spliceable motion span.
            krl_frame: KrlFrame::default(),
            irbcam_frame: IrbcamFrame::default(),
            apt_frame: AptFrame::default(),
            otp_frame: Default::default(),
        };
        if mode == OptimizeMode::Max {
            check_travel_lift(&args.file, &imported, profile.as_ref());
        }
        let kinematics = profile.as_ref().and_then(|p| p.machine.kinematics.as_ref());
        let mut span_toolpaths = Vec::new();
        for span in imported.rewrite_spans() {
            span_toolpaths.push(apply_gated(&span.toolpath, &contracts, mode, kinematics).toolpath);
        }
        let lines = imported
            .emit_source_preserving_spans(&span_toolpaths, &emit_params)
            .unwrap_or_else(|e| die(format!("cannot rewrite {}: {e}", args.file)));
        rewrite_note = format!(" (rewritten --mode {})", optimize_mode_label(mode));
        // Trailing newline mirrors `rewrite-gcode`'s on-disk output (some firmware expects a final \n).
        (lines.join("\n") + "\n").into_bytes()
    } else {
        rewrite_note = String::new();
        fs::read(&args.file).unwrap_or_else(|e| die(format!("cannot read {}: {e}", args.file)))
    };

    // Gate on exactly the bytes we will upload (re-import so findings + source lines match the upload).
    let gate = import_gcode_as(Cursor::new(bytes_to_upload.as_slice()), &params, flavor)
        .unwrap_or_else(|e| die(format!("cannot import g-code for verification: {e}")));
    if args.rewrite.is_none() {
        note_unstated_e_mode(&args.file, &gate);
    }
    let metrics = simulate(&gate.toolpath);
    let report = gate.verify(&contracts);
    let mut review = dry_core::ReviewReport::build(
        Some(args.file.clone()),
        profile_label(profile.as_ref()),
        gate.toolpath.segments.len(),
        metrics,
        &report,
        |segment| gate.source_line_for_segment(segment),
    );
    review.add_unmodeled_gcode(&gate);

    let errors = review.error_count;
    let warnings = review
        .findings
        .iter()
        .filter(|f| f.severity == dry_core::Severity::Warning)
        .count();
    for f in &review.findings {
        let tag = if f.severity == dry_core::Severity::Error {
            "Error"
        } else {
            "Warning"
        };
        let line = f
            .source_line
            .map(|l| format!(" line {l}"))
            .unwrap_or_default();
        eprintln!("  [{tag}] {}{line}: {}", f.rule, f.message);
    }

    let basename = Path::new(&args.file)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("upload.gcode")
        .to_string();
    let rewrite_note = rewrite_note.trim().to_string();
    let print_gate_reason = if args.print && !args.force && profile.is_none() {
        Some("auto-print requires --profile")
    } else if args.print && !args.force && warnings > 0 {
        Some("auto-print blocked because warning findings are present")
    } else if args.print && !args.force && gate.unstated_e_mode().is_some() {
        Some(
            "auto-print blocked because the file pushes filament before it states M82 or M83, and the \
             printer may still be in M83 from the job before",
        )
    } else {
        None
    };
    if !args.force && (errors > 0 || print_gate_reason.is_some()) {
        if args.json {
            let env = serde_json::json!({
                "gate": "reject",
                "uploaded": false,
                "printed": false,
                "error_count": errors,
                "warning_count": warnings,
                "moonraker_url": args.moonraker,
                "filename": basename,
                "rewrite": rewrite_note,
                "reason": print_gate_reason,
            });
            println!("{}", serde_json::to_string_pretty(&env).unwrap());
        } else {
            let reason = print_gate_reason
                .map(str::to_owned)
                .unwrap_or_else(|| format!("upload blocked by {errors} error finding(s)"));
            eprintln!("error: {reason} (pass --force to override)");
        }
        return std::process::ExitCode::from(1);
    }
    let warn_mode = warnings > 0;

    let cfg = dry_moonraker::MoonrakerConfig {
        base_url: args.moonraker.clone(),
        api_key,
        timeout: Duration::from_secs(args.timeout_s),
    };
    let uploaded = dry_moonraker::upload_file(&cfg, &basename, &bytes_to_upload)
        .unwrap_or_else(|e| die(e.to_string()));

    let mut printed = false;
    if args.print {
        let response = dry_moonraker::start_print(&cfg, &uploaded.filename)
            .unwrap_or_else(|e| die(e.to_string()));
        printed = response.job_started;
    }

    if args.json {
        let gate_verdict = if errors > 0 {
            "reject-forced"
        } else if warn_mode {
            "warn"
        } else {
            "accept"
        };
        let env = serde_json::json!({
            "gate": gate_verdict,
            "uploaded": true,
            "printed": printed,
            "error_count": errors,
            "warning_count": warnings,
            "moonraker_url": args.moonraker,
            "filename": uploaded.filename,
            "rewrite": rewrite_note,
        });
        println!("{}", serde_json::to_string_pretty(&env).unwrap());
    } else {
        eprintln!("upload: {} → {}{}", args.file, args.moonraker, rewrite_note);
        eprintln!(
            "  verify: {} finding(s), {errors} error(s) — uploaded as {}",
            review.findings.len(),
            uploaded.filename
        );
        if printed {
            eprintln!("  printing: started");
        }
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(feature = "moonraker"))]
fn run_fleet_cmd(_cmd: FleetCmd) -> std::process::ExitCode {
    die("this build was compiled without moonraker support; rebuild with `cargo build --features moonraker`".into());
}

#[cfg(feature = "moonraker")]
fn run_fleet_cmd(cmd: FleetCmd) -> std::process::ExitCode {
    match cmd {
        FleetCmd::Status {
            url,
            api_key_env,
            json,
        } => {
            let api_key = std::env::var(&api_key_env).ok();
            let cfg = dry_moonraker::MoonrakerConfig {
                base_url: url.clone(),
                api_key,
                timeout: std::time::Duration::from_secs(15),
            };
            match dry_moonraker::get_printer_status(&cfg) {
                Ok(status) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&status).unwrap());
                    } else {
                        println!("Printer Fleet Telemetry ({url}):");
                        println!("  State:       {}", status.state);
                        println!("  Progress:    {:.1}%", status.progress * 100.0);
                        println!("  Nozzle Temp: {:.1}°C", status.nozzle_temp_c);
                        println!("  Bed Temp:    {:.1}°C", status.bed_temp_c);
                    }
                    std::process::ExitCode::SUCCESS
                }
                Err(e) => die(format!("failed to query printer status at {url}: {e}")),
            }
        }
        FleetCmd::Tune {
            url,
            pressure_advance,
            api_key_env,
        } => {
            let api_key = std::env::var(&api_key_env).ok();
            let cfg = dry_moonraker::MoonrakerConfig {
                base_url: url.clone(),
                api_key,
                timeout: std::time::Duration::from_secs(15),
            };
            match dry_moonraker::set_pressure_advance(&cfg, pressure_advance) {
                Ok(_) => {
                    println!(
                        "Tuned printer at {url}: pressure_advance set to {pressure_advance:.5}"
                    );
                    std::process::ExitCode::SUCCESS
                }
                Err(e) => die(format!("failed to set pressure advance at {url}: {e}")),
            }
        }
    }
}

#[cfg(feature = "llm")]
fn run_compare_llm(args: CompareLlmArgs) -> std::process::ExitCode {
    let model = args.model.unwrap_or_else(|| {
        die("--llm requires --model <id> (e.g. --model claude-sonnet-4-6)".into())
    });
    let api_key = std::env::var("ANTHROPIC_API_KEY")
        .unwrap_or_else(|_| die("set ANTHROPIC_API_KEY to use --llm".into()));
    let a = assemble_explain(
        &args.file_a,
        args.profile.as_deref(),
        args.filament_diameter,
        args.line_width,
        args.layer_height,
        None,
        None,
        None,
        false,
        None,
        args.window_s,
    );
    let b = assemble_explain(
        &args.file_b,
        args.profile.as_deref(),
        args.filament_diameter,
        args.line_width,
        args.layer_height,
        None,
        None,
        None,
        false,
        None,
        args.window_s,
    );
    let delta = dry_core::compare_reports(&a.bundle.reports, &b.bundle.reports);
    let cfg = dry_llm::ClientConfig {
        api_key,
        model: model.clone(),
        max_tokens: 4096,
    };
    let narrative = dry_llm::narrate_compare(&cfg, &delta).unwrap_or_else(|e| die(e.to_string()));
    match dry_llm::cost_usd(&model, &narrative.usage) {
        Some(c) => eprintln!(
            "{model} · in {} tok / out {} tok · ~${c:.4}",
            narrative.usage.input_tokens, narrative.usage.output_tokens
        ),
        None => eprintln!(
            "{model} · in {} tok / out {} tok · (pricing unknown for {model})",
            narrative.usage.input_tokens, narrative.usage.output_tokens
        ),
    }
    let rendered = if args.json {
        serde_json::to_string_pretty(&serde_json::json!({
            "delta": delta,
            "narrative": {
                "summary": narrative.summary,
                "what_changed": narrative.what_changed,
                "why_it_matters": narrative.why_it_matters,
                "better": narrative.better,
                "better_rationale": narrative.better_rationale,
            },
            "usage": {
                "input_tokens": narrative.usage.input_tokens,
                "output_tokens": narrative.usage.output_tokens,
            },
            "cost_usd": dry_llm::cost_usd(&model, &narrative.usage),
        }))
        .unwrap()
            + "\n"
    } else {
        let mut md = dry_core::render_compare_markdown(&delta);
        use std::fmt::Write as _;
        let _ = write!(
            md,
            "\n## LLM narrative ({model})\n\n**Summary:** {}\n\n**What changed:** {}\n\n**Why it matters:** {}\n\n**Better:** {} — {}\n",
            narrative.summary,
            narrative.what_changed,
            narrative.why_it_matters,
            narrative.better,
            narrative.better_rationale
        );
        md
    };
    match args.out {
        Some(path) => {
            fs::write(&path, rendered).unwrap_or_else(|e| die(format!("cannot write {path}: {e}")))
        }
        None => print!("{rendered}"),
    }
    std::process::ExitCode::SUCCESS
}
