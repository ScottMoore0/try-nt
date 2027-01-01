use std::process::Command;

/// Uses `shutdown /s /t 0` (NOT `/p`, which can hang in LiberNT).
pub fn shutdown_guest() {
    let _ = Command::new("shutdown.exe").args(["/s", "/t", "0"]).spawn();
}
