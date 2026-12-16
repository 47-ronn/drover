fn main() {
    // Re-embed honestly: the front is a build artifact (compozy/web/dist,
    // untracked — the stash lesson of 2026-12-03: a lost dist used to
    // surface as an obscure codegen panic). Without this line a rebuilt
    // dist does NOT recompile drover-app — the binary would carry the
    // STALE front. A changed/missing dist path dirties the build script,
    // which then writes the stub below if the front is gone.
    println!("cargo:rerun-if-changed=compozy/web/dist");
    // The front is compozy's web app, vendored whole (crates/drover-app/
    // compozy/, BACKLOG 0.6); there is NO beforeBuildCommand — the tauri
    // CLI validates frontendDist before this script runs, so the dist is
    // built by hand (bun run build) and CI's android job seeds this same
    // stub itself. A bare `cargo build` has no bun/vite run —
    // tauri's context embeds whatever frontendDist holds, and a MISSING
    // dist would fail the compile. Write an honest stub page instead:
    // the window says the vendored front isn't built, nothing pretends
    // to be alive. (A fresh clone without the vendored workspace gets
    // the same stub — the workspace's distribution is the owner's call.)
    let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("compozy/web/dist");
    let index = dist.join("index.html");
    if !index.exists() {
        std::fs::create_dir_all(&dist).expect("create compozy/web/dist");
        std::fs::write(
            &index,
            "<!doctype html><html><body style=\"background:#131313;color:#bababa;\
             font-family:monospace;padding:2em\">the compozy front is not built — \
             run <code>cd crates/drover-app/compozy/web && npx vite build</code>\
             </body></html>\n",
        )
        .expect("write compozy/web/dist stub");
    }
    tauri_build::build()
}
