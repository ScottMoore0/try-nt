/// Best-effort refresh if LiberNT retains a stale DNS entry instead of QEMU SLIRP (10.0.2.3).
pub fn ensure_slirp_dns() {
    #[cfg(windows)]
    {
        use std::net::ToSocketAddrs;
        if ("github.com", 443).to_socket_addrs().is_ok() {
            return;
        }
        // Fallback: non-fatal if netsh/adapter naming differs across LiberNT builds.
        let _ = std::process::Command::new("netsh.exe")
            .args(["interface", "ip", "set", "dns", "Local Area Connection", "static", "10.0.2.3"])
            .output();
    }
}
