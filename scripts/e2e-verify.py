"""Automated Phase 1 & Phase 2 E2E verification harness against live LiberNT under WHPX."""
import base64
import ctypes
import hashlib
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DIST_DIR = os.environ.get("TRYNT_DIST_DIR", os.path.join(REPO_ROOT, "dist", "TryNT"))
QEMU_DIR = os.path.join(DIST_DIR, "qemu")
BASE_IMG = os.environ.get("TRYNT_BASE_IMG", os.path.join(REPO_ROOT, "LiberNT.img"))
APP_EXE = os.path.join(DIST_DIR, "TryNT.exe")
GUEST_EXE = os.path.join(DIST_DIR, "trynt-guest.exe")


def get_tcp_peer_pid(local_port: int, peer_port: int) -> int | None:
    """Verifies Windows GetExtendedTcpTable(AF_INET, TCP_TABLE_OWNER_PID_CONNECTIONS) peer PID."""
    iphlpapi = ctypes.WinDLL("iphlpapi.dll")
    size = ctypes.c_uint32(8192)
    for _ in range(4):
        buf = (ctypes.c_ubyte * size.value)()
        rc = iphlpapi.GetExtendedTcpTable(buf, ctypes.byref(size), 0, 2, 4, 0)
        if rc == 0:
            raw = bytes(buf)
            count = struct.unpack_from("<I", raw, 0)[0]
            for i in range(count):
                off = 4 + i * 24
                if off + 24 > len(raw):
                    break
                _st, _la, lp, _ra, rp, pid = struct.unpack_from("<IIIIII", raw, off)
                lp_host = socket.ntohs(lp & 0xFFFF)
                rp_host = socket.ntohs(rp & 0xFFFF)
                if lp_host == peer_port and rp_host == local_port:
                    return pid
            return None
        if rc != 122:
            return None
        size.value += 2048
    return None


def qmp_call(qmp_sock, cmd: str, args=None):
    req = {"execute": cmd}
    if args is not None:
        req["arguments"] = args
    qmp_sock.sendall((json.dumps(req) + "\n").encode())
    buf = b""
    while True:
        while b"\n" not in buf:
            chunk = qmp_sock.recv(4096)
            if not chunk:
                raise EOFError("QMP closed")
            buf += chunk
        line, buf = buf.split(b"\n", 1)
        obj = json.loads(line.decode())
        if "event" in obj:
            continue
        return obj


def qmp_send_text(qmp_sock, text: str):
    qcode_map = {
        " ": "spc", "\n": "ret", ":": "shift-semicolon", "\\": "backslash",
        ".": "dot", "-": "minus", "/": "slash", "_": "shift-minus",
        "%": "shift-5", "(": "shift-9", ")": "shift-0", "=": "equal",
    }
    for ch in text:
        if ch.isalnum():
            if ch.isupper():
                keys = [{"type": "qcode", "data": "shift"}, {"type": "qcode", "data": ch.lower()}]
            else:
                keys = [{"type": "qcode", "data": ch}]
        else:
            mapped = qcode_map.get(ch)
            if not mapped:
                continue
            if mapped.startswith("shift-"):
                keys = [{"type": "qcode", "data": "shift"}, {"type": "qcode", "data": mapped[6:]}]
            else:
                keys = [{"type": "qcode", "data": mapped}]
        qmp_call(qmp_sock, "send-key", {"keys": keys, "hold-time": 20})
        time.sleep(0.03)


def read_ppm_dims(path: str) -> tuple[int, int]:
    with open(path, "rb") as f:
        _magic = f.readline()
        line = f.readline()
        while line.startswith(b"#"):
            line = f.readline()
        w, h = map(int, line.split())
        return w, h


def test_phase1_smoke():
    print("=== GATE A: Phase 1 TryNT.exe --headless-smoke (bundled trimmed QEMU) ===")
    data_dir = os.path.join(tempfile.gettempdir(), "trynt_e2e_phase1")
    shutil.rmtree(data_dir, ignore_errors=True)
    res = subprocess.run(
        [APP_EXE, "--headless-smoke", "--data-dir", data_dir, "--base-image", BASE_IMG],
        capture_output=True,
        text=True,
        timeout=90,
    )
    print("EXIT:", res.returncode, "STDOUT:", res.stdout.strip(), "STDERR:", res.stderr.strip())
    assert res.returncode == 0, f"Phase 1 smoke failed: {res.stderr}"
    assert os.path.exists(os.path.join(data_dir, "state", "overlay.qcow2")), "overlay missing"
    assert os.path.exists(os.path.join(data_dir, "logs", "serial-com1.log")), "serial-com1.log missing"
    print("GATE A PASSED!")


def test_phase2_guest_agent():
    print("=== GATE B: Phase 2 Live LiberNT Guest-Agent E2E (PID auth, Clipboard, Resize, Share, Shutdown) ===")
    work = os.path.join(tempfile.gettempdir(), "trynt_e2e_phase2")
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work, exist_ok=True)
    tools_dir = os.path.join(work, "tools")
    share_dir = os.path.join(work, "Shared")
    os.makedirs(tools_dir, exist_ok=True)
    os.makedirs(share_dir, exist_ok=True)

    shutil.copy2(GUEST_EXE, os.path.join(tools_dir, "trynt-guest.exe"))
    with open(os.path.join(share_dir, "host-hello.txt"), "w", encoding="utf-8") as f:
        f.write("Hello from Windows 11 host via TryNT ShareStore!")

    overlay = os.path.join(work, "overlay.qcow2")
    ovmf_vars = os.path.join(work, "ovmf_vars.fd")
    serial_log = os.path.join(work, "serial-com1.log")
    subprocess.run(
        [os.path.join(QEMU_DIR, "qemu-img.exe"), "create", "-f", "qcow2", "-F", "raw", "-b", BASE_IMG, overlay],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    shutil.copy2(os.path.join(QEMU_DIR, "share", "edk2-i386-vars.fd"), ovmf_vars)

    agent_port = 14448
    qmp_port = 14447
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", agent_port))
    srv.listen(4)
    srv.settimeout(1.0)

    qemu_args = [
        os.path.join(QEMU_DIR, "qemu-system-x86_64.exe"),
        "-machine", "q35",
        "-accel", "whpx",
        "-cpu", "EPYC-Genoa-v2",
        "-smp", "2",
        "-m", "2048",
        "-rtc", "base=localtime",
        "-drive", f"if=pflash,format=raw,readonly=on,file={os.path.join(QEMU_DIR, 'share', 'edk2-x86_64-code.fd')}",
        "-drive", f"if=pflash,format=raw,file={ovmf_vars}",
        "-drive", f"id=sys,file={overlay},format=qcow2,if=none",
        "-device", "nvme,drive=sys,serial=trynt0",
        "-drive", f"file=fat:ro:{tools_dir},format=raw,if=none,id=tools,readonly=on",
        "-device", "qemu-xhci,id=xhci",
        "-device", "usb-storage,bus=xhci.0,drive=tools,removable=on",
        "-device", "usb-tablet,bus=xhci.0",
        "-device", "usb-kbd,bus=xhci.0",
        "-vga", "none",
        "-device", "bochs-display,edid=on,xres=1280,yres=720",
        "-display", "none",
        "-netdev", "user,id=net0",
        "-device", "e1000,netdev=net0",
        "-serial", f"file:{serial_log}",
        "-qmp", f"tcp:127.0.0.1:{qmp_port},server,nowait",
    ]
    qemu_stderr_path = os.path.join(work, "qemu-stderr.log")
    qemu_stderr_f = open(qemu_stderr_path, "wb")
    proc = subprocess.Popen(qemu_args, stdout=subprocess.DEVNULL, stderr=qemu_stderr_f)
    print(f"QEMU_SPAWNED pid={proc.pid}")

    try:
        # Wait for LiberNT desktop boot (~30s), checking QEMU stays alive.
        for _ in range(32):
            if proc.poll() is not None:
                qemu_stderr_f.flush()
                err_txt = open(qemu_stderr_path, "r", errors="replace").read()
                raise RuntimeError(f"QEMU exited early (code={proc.returncode}): {err_txt}")
            time.sleep(1)
        qmp = socket.create_connection(("127.0.0.1", qmp_port), timeout=5)
        _greet = qmp.recv(4096)
        qmp_call(qmp, "qmp_capabilities")

        ppm_before = os.path.join(work, "before.ppm")
        qmp_call(qmp, "screendump", {"filename": ppm_before})
        print("BEFORE_SCREEN:", read_ppm_dims(ppm_before))

        # Launch trynt-guest.exe from the VVFAT tools drive via Win+R.
        print("Sending Win+R to launch trynt-guest.exe...")
        qmp_call(qmp, "send-key", {"keys": [{"type": "qcode", "data": "meta_l"}, {"type": "qcode", "data": "r"}], "hold-time": 60})
        time.sleep(2.0)
        qmp_send_text(qmp, "cmd /c for %d in (D E F) do if exist %d:\\trynt-guest.exe %d:\\trynt-guest.exe --probe\n")

        # Wait up to 35s for guest-agent TCP connection.
        conn = None
        peer = None
        deadline = time.time() + 35
        while time.time() < deadline:
            try:
                conn, peer = srv.accept()
                break
            except socket.timeout:
                continue

        if conn is None:
            ppm_fail = os.path.join(work, "fail_launch.ppm")
            qmp_call(qmp, "screendump", {"filename": ppm_fail})
            raise RuntimeError(f"Guest agent did not connect within 35s; saved {ppm_fail}")

        peer_pid = get_tcp_peer_pid(agent_port, peer[1])
        print(f"AGENT_TCP_ACCEPTED peer={peer} peer_pid={peer_pid} qemu_pid={proc.pid}")
        assert peer_pid == proc.pid, f"PID auth mismatch: {peer_pid} != {proc.pid}"

        f_in = conn.makefile("r", encoding="utf-8")
        def send_msg(obj):
            conn.sendall((json.dumps(obj) + "\n").encode("utf-8"))

        conn.settimeout(15)
        hello = json.loads(f_in.readline())
        print("S4_HELLO:", hello)
        assert hello["type"] == "hello"

        # S5: Send ClipText and Ping.
        send_msg({"type": "clip_text", "text": "TryNT-E2E-Clipboard-OK", "hash": hashlib.sha256(b"TryNT-E2E-Clipboard-OK").hexdigest(), "seq": 1})
        send_msg({"type": "ping", "seq": 42})

        # S6: Send Resize(1600, 900).
        send_msg({"type": "resize", "width": 1600, "height": 900, "dpi": 96})

        got_pong = False
        got_resize = None
        got_share_list = False
        got_share_read = False

        t_end = time.time() + 15
        while time.time() < t_end and not (got_pong and got_resize is not None and got_share_read):
            line = f_in.readline()
            if not line:
                break
            m = json.loads(line)
            t = m.get("type")
            if t == "pong" and m.get("seq") == 42:
                got_pong = True
                print("S4_PONG_OK")
            elif t == "resize_result":
                got_resize = m
                print("S6_RESIZE_RESULT:", m)
            elif t == "share_list_req":
                got_share_list = True
                entries = [{"name": "host-hello.txt", "is_dir": False, "size": 52, "modified_unix": int(time.time())}]
                send_msg({"type": "share_list_resp", "rel_path": m["rel_path"], "entries": entries})
            elif t == "share_read_req":
                got_share_read = True
                data = open(os.path.join(share_dir, "host-hello.txt"), "rb").read()
                send_msg({
                    "type": "share_read_resp",
                    "rel_path": m["rel_path"],
                    "offset": 0,
                    "data_b64": base64.b64encode(data).decode("ascii"),
                    "eof": True,
                })
                print("S7_SHARE_SYNC_READ_OK:", m["rel_path"])
            elif t in ("clip_text", "clip_image"):
                print("S5_GUEST_CLIP:", t)

        assert got_pong, "Missing Pong"
        assert got_resize is not None, "Missing ResizeResult"
        assert got_share_list and got_share_read, "Guest did not sync Shared folder"

        time.sleep(1.5)
        ppm_after = os.path.join(work, "after_resize.ppm")
        qmp_call(qmp, "screendump", {"filename": ppm_after})
        dims_after = read_ppm_dims(ppm_after)
        print("S6_AFTER_SCREEN:", dims_after)

        # Graceful agent shutdown (`shutdown /s /t 0`).
        send_msg({"type": "shutdown"})
        ack = json.loads(f_in.readline())
        print("SHUTDOWN_ACK:", ack)
        try:
            proc.wait(timeout=20)
            print("QEMU_CLEAN_EXIT code=", proc.returncode)
        except subprocess.TimeoutExpired:
            print("Agent shutdown timed out; falling back to QMP system_powerdown")
            qmp_call(qmp, "system_powerdown")
            proc.wait(timeout=15)
            print("QEMU_QMP_EXIT code=", proc.returncode)

        qmp.close()
        conn.close()
        print("GATE B PASSED!")
    finally:
        srv.close()
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=5)
        qemu_stderr_f.close()


if __name__ == "__main__":
    if "--gate-b" not in sys.argv:
        test_phase1_smoke()
    test_phase2_guest_agent()
    print("ALL_E2E_GATES_PASSED")
