param(
    [string]$QemuDir = "C:\Program Files\qemu",
    [string]$OutDir = (Join-Path (Split-Path $PSScriptRoot -Parent) "dist\TryNT\qemu")
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $OutDir | Out-Null
New-Item -ItemType Directory -Force (Join-Path $OutDir "share") | Out-Null

$rootBins = @("qemu-system-x86_64.exe", "qemu-img.exe")
$firmware = @(
    "edk2-x86_64-code.fd",
    "edk2-i386-vars.fd",
    "bios-256k.bin",
    "efi-e1000.rom",
    "efi-e1000e.rom",
    "efi-virtio.rom",
    "vgabios-bochs-display.bin",
    "vgabios-stdvga.bin",
    "kvmvapic.bin"
)

$py = @"
import os, struct, shutil, collections, sys

qemu_dir = r'$QemuDir'
out_dir = r'$OutDir'
roots = ['qemu-system-x86_64.exe', 'qemu-img.exe']

def pe_imports(path):
    with open(path, 'rb') as f:
        data = f.read()
    if data[:2] != b'MZ':
        return []
    pe_off = struct.unpack_from('<I', data, 0x3c)[0]
    if data[pe_off:pe_off+4] != b'PE\0\0':
        return []
    num_sec = struct.unpack_from('<H', data, pe_off + 6)[0]
    opt_sz = struct.unpack_from('<H', data, pe_off + 20)[0]
    opt_off = pe_off + 24
    magic = struct.unpack_from('<H', data, opt_off)[0]
    dd_off = opt_off + (112 if magic == 0x20b else 96)
    imp_rva, imp_sz = struct.unpack_from('<II', data, dd_off + 8)
    if imp_rva == 0:
        return []
    sec_off = opt_off + opt_sz
    secs = []
    for i in range(num_sec):
        so = sec_off + i * 40
        vsz, va, rsz, ra = struct.unpack_from('<IIII', data, so + 8)
        secs.append((va, max(vsz, rsz), ra))
    def rva_to_off(rva):
        for va, sz, ra in secs:
            if va <= rva < va + sz:
                return ra + (rva - va)
        return None
    off = rva_to_off(imp_rva)
    if off is None:
        return []
    out = []
    while True:
        ilt, ts, fc, name_rva, iat = struct.unpack_from('<IIIII', data, off)
        if ilt == 0 and name_rva == 0 and iat == 0:
            break
        noff = rva_to_off(name_rva)
        if noff is not None:
            end = data.find(b'\0', noff)
            out.append(data[noff:end].decode('ascii', 'ignore'))
        off += 20
    return out

avail = {f.lower(): f for f in os.listdir(qemu_dir) if f.lower().endswith('.dll')}
seen = set()
queue = collections.deque()

for r in roots:
    src = os.path.join(qemu_dir, r)
    shutil.copy2(src, os.path.join(out_dir, r))
    queue.append(src)

dll_count = 0
dll_bytes = 0
while queue:
    cur = queue.popleft()
    for imp in pe_imports(cur):
        key = imp.lower()
        if key in avail and key not in seen:
            seen.add(key)
            fname = avail[key]
            src = os.path.join(qemu_dir, fname)
            dst = os.path.join(out_dir, fname)
            shutil.copy2(src, dst)
            dll_count += 1
            dll_bytes += os.path.getsize(dst)
            queue.append(src)

print(f'COPIED_DLLS={dll_count} DLL_MB={dll_bytes/(1024*1024):.1f}')
"@

$py | python -
if ($LASTEXITCODE -ne 0) { throw "PE DLL closure failed" }

foreach ($fw in $firmware) {
    $src = Join-Path (Join-Path $QemuDir "share") $fw
    if (Test-Path $src) {
        Copy-Item $src (Join-Path (Join-Path $OutDir "share") $fw) -Force
    }
}

$total = (Get-ChildItem -Recurse -File $OutDir | Measure-Object -Property Length -Sum).Sum
Write-Host ("TRIMMED_QEMU_READY: {0} ({1:N1} MB uncompressed)" -f $OutDir, ($total / 1MB))
