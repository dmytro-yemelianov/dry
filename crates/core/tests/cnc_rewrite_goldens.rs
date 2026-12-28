//! `rewrite-gcode --mode safe` on CNC programs, frozen in `conformance/cnc-rewrite`.
//!
//! `NAME.ngc` is a program and `NAME.safe.ngc` its rewrite. This test keeps the rewrites current;
//! `tools/linuxcnc_motion_diff.py` runs both files through the LinuxCNC interpreter and compares
//! the motion, so a wrong rewrite accepted here still fails there.
//! Update with `UPDATE_GOLDEN=1 cargo test -p dry-core --test cnc_rewrite_goldens`.

use dry_core::{
    apply_gated, import_gcode_with_map, Contracts, EmitParams, FirmwareFlavor, GcodeImportParams,
    OptimizeMode, Toolpath,
};
use std::path::PathBuf;

fn rewrite(source: &str) -> String {
    let imported =
        import_gcode_with_map(source, &GcodeImportParams::default()).expect("the program imports");
    let spans: Vec<Toolpath> = imported
        .rewrite_spans()
        .into_iter()
        .map(|span| {
            apply_gated(
                &span.toolpath,
                &Contracts::default(),
                OptimizeMode::Safe,
                None,
            )
            .toolpath
        })
        .collect();
    let params = EmitParams {
        flavor: FirmwareFlavor::Rs274,
        ..EmitParams::default()
    };
    let lines = imported
        .emit_source_preserving_spans(&spans, &params)
        .expect("the program is rewritten");
    lines.join("\n") + "\n"
}

#[test]
fn cnc_rewrites_match_their_goldens() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cnc-rewrite");
    let mut sources: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("conformance/cnc-rewrite")
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.ends_with(".ngc") && !name.ends_with(".safe.ngc")
        })
        .collect();
    sources.sort();
    assert!(sources.len() >= 15, "programs are missing: {sources:?}");

    let mut changed = 0;
    for path in sources {
        let source = std::fs::read_to_string(&path).unwrap();
        let rewritten = rewrite(&source);
        changed += usize::from(rewritten != source);
        let golden = path.with_extension("safe.ngc");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&golden, &rewritten).unwrap();
        }
        let expected = std::fs::read_to_string(&golden)
            .unwrap_or_else(|e| panic!("{}: {e}; run with UPDATE_GOLDEN=1", golden.display()));
        assert_eq!(rewritten, expected, "{}", golden.display());
    }
    // A rewriter that copies everything would pass the motion comparison without being tested.
    assert!(changed >= 8, "only {changed} programs were rewritten");
}
