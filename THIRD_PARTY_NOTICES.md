# Third-Party Notices & License Attribution

Try NT (`crates/proto`, `crates/vm`, `crates/guest-agent`, `crates/app`, and scripts) is licensed under the **MIT License**.

Try NT is an independent project and is not affiliated with or endorsed by the LiberNT Project or Microsoft Corporation.

Third-party components downloaded or bundled:

1. **LiberNT Operating System** (downloaded unmodified directly from official Releases)
   - Source: https://github.com/LiberNT/LiberNT
   - License: GNU General Public License v3.0 (GPL-3.0-or-later)
   - Trademark: The LiberNT name and logo belong to the LiberNT Project.

2. **QEMU** (bundled trimmed runtime in release zip)
   - Source: https://www.qemu.org/
   - License: GNU General Public License v2.0 (GPL-2.0-only) and associated runtime libraries (SDL2 under zlib, GLib under LGPL-2.1, libslirp under BSD-3-Clause).

3. **TianoCore EDK II / OVMF UEFI Firmware**
   - Source: https://github.com/tianocore/edk2
   - License: BSD-2-Clause-Patent.

4. **Windows Pattern Attribution**
   - Single-window boot-curtain, close-guard, `GetExtendedTcpTable` PID auth, and clipboard privacy patterns informed by `omacom/try-omarchy-windows` (MIT License).
   - LiberNT WHPX/RAM findings informed by `anyvm-org/libernt-builder` and `anyvm`.
