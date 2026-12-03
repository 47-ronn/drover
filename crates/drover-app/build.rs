fn main() {
    // The front is compozy's web app, vendored whole (crates/drover-app/
    // compozy/, BACKLOG 0.6); `beforeBuildCommand` regenerates its dist
    // on `cargo tauri build`. A bare `cargo build` has no bun/vite run —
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
