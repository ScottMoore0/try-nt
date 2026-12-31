fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");

    #[cfg(target_os = "windows")]
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let res_path = out_dir.join("app.res");
        if let Some(rc) = find_rc_exe() {
            let status = std::process::Command::new(rc)
                .args(["/nologo", "/fo"])
                .arg(&res_path)
                .arg("app.rc")
                .status();
            if matches!(status, Ok(s) if s.success()) && res_path.exists() {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
                return;
            }
        }
        let manifest = std::path::Path::new("app.manifest")
            .canonicalize()
            .expect("app.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}

#[cfg(target_os = "windows")]
fn find_rc_exe() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::process::Command::new("where").arg("rc.exe").output()
        && p.status.success()
    {
        let s = String::from_utf8_lossy(&p.stdout);
        if let Some(first) = s.lines().next() {
            let pb = std::path::PathBuf::from(first.trim());
            if pb.exists() {
                return Some(pb);
            }
        }
    }
    let kits = std::path::Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut best: Option<std::path::PathBuf> = None;
    if let Ok(rd) = std::fs::read_dir(kits) {
        for ent in rd.flatten() {
            let cand = ent.path().join("x64").join("rc.exe");
            if cand.exists() {
                best = Some(cand);
            }
        }
    }
    best
}
