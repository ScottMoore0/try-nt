param(
    [string]$BaseImg = (Join-Path (Split-Path $PSScriptRoot -Parent) "LiberNT.img"),
    [string]$WorkDir = (Join-Path $env:TEMP "trynt-spike-run"),
    [string]$QemuDir = "C:\Program Files\qemu",
    [string]$Cpu = "EPYC-Genoa-v2",
    [int]$RamMib = 2048,
    [ValidateSet("bochs-display", "std")]
    [string]$Display = "bochs-display",
    [ValidateSet("ahci", "nvme")]
    [string]$Storage = "ahci",
    [ValidateSet("uefi", "bios")]
    [string]$Firmware = "uefi",
    [int]$BootSeconds = 35,
    [string]$ToolsDir = "",
    [int]$QmpPort = 14447,
    [switch]$Headless
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $WorkDir | Out-Null
$qemu = Join-Path $QemuDir "qemu-system-x86_64.exe"
$qemuImg = Join-Path $QemuDir "qemu-img.exe"
$ovmfCode = Join-Path $QemuDir "share\edk2-x86_64-code.fd"
$ovmfVarsSrc = Join-Path $QemuDir "share\edk2-i386-vars.fd"

$overlay = Join-Path $WorkDir "overlay.qcow2"
$ovmfVars = Join-Path $WorkDir "ovmf_vars.fd"
$com1 = Join-Path $WorkDir "serial-com1.log"
$stderrLog = Join-Path $WorkDir "qemu-stderr.log"
$ppm = Join-Path $WorkDir "screen.ppm"

Remove-Item -Force -ErrorAction SilentlyContinue $overlay, $ovmfVars, $com1, $stderrLog, $ppm
& $qemuImg create -f qcow2 -F raw -b $BaseImg $overlay | Out-Null
if ($LASTEXITCODE -ne 0) { throw "qemu-img create failed" }
Copy-Item $ovmfVarsSrc $ovmfVars -Force

$argsList = @(
    "-machine", "q35",
    "-accel", "whpx",
    "-cpu", $Cpu,
    "-smp", "2",
    "-m", "$RamMib",
    "-rtc", "base=localtime",
    "-drive", "id=sys,file=$overlay,format=qcow2,if=none"
)

if ($Firmware -eq "uefi") {
    $argsList += @(
        "-drive", "if=pflash,format=raw,readonly=on,file=$ovmfCode",
        "-drive", "if=pflash,format=raw,file=$ovmfVars"
    )
}

if ($Storage -eq "nvme") {
    $argsList += @("-device", "nvme,drive=sys,serial=trynt0")
} else {
    $argsList += @("-device", "ich9-ahci,id=ahci", "-device", "ide-hd,drive=sys,bus=ahci.0")
}

if ($Display -eq "bochs-display") {
    $argsList += @("-vga", "none", "-device", "bochs-display,edid=on,xres=1280,yres=720")
} else {
    $argsList += @("-vga", "std")
}

if ($Headless) {
    $argsList += @("-display", "none")
} else {
    $argsList += @("-display", "sdl,window-close=off")
}

$argsList += @(
    "-device", "qemu-xhci,id=xhci",
    "-device", "usb-tablet,bus=xhci.0",
    "-device", "usb-kbd,bus=xhci.0",
    "-netdev", "user,id=net0",
    "-device", "e1000,netdev=net0",
    "-serial", "file:$com1",
    "-qmp", "tcp:127.0.0.1:$QmpPort,server,nowait"
)

if ($ToolsDir -and (Test-Path $ToolsDir)) {
    $argsList += @("-drive", "file=fat:ro:$ToolsDir,format=raw,if=none,id=tools")
    if ($Storage -eq "ahci") {
        $argsList += @("-device", "ide-hd,drive=tools,bus=ahci.1")
    } else {
        $argsList += @("-device", "ich9-ahci,id=ahci", "-device", "ide-hd,drive=tools,bus=ahci.0")
    }
}

$quotedArgs = $argsList | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }
Write-Host "SPAWN: cpu=$Cpu ram=$RamMib display=$Display storage=$Storage fw=$Firmware"
$proc = Start-Process -FilePath $qemu -ArgumentList $quotedArgs -PassThru -NoNewWindow -RedirectStandardError $stderrLog

$deadline = (Get-Date).AddSeconds($BootSeconds)
while ((Get-Date) -lt $deadline -and -not $proc.HasExited) {
    Start-Sleep -Milliseconds 500
}

$alive = -not $proc.HasExited
Write-Host "AFTER ${BootSeconds}s: alive=$alive exit=$($proc.ExitCode)"

if ($alive) {
    $py = @"
import socket, json, time, sys
s = socket.create_connection(('127.0.0.1', $QmpPort), timeout=5)
f = s.makefile('rwb', buffering=0)
print('QMP_GREET:', f.readline().decode().strip()[:120])
f.write(b'{"execute":"qmp_capabilities"}\n')
print('QMP_CAPS:', f.readline().decode().strip())
f.write(json.dumps({'execute':'screendump','arguments':{'filename':r'$ppm'}}).encode() + b'\n')
print('QMP_DUMP:', f.readline().decode().strip())
f.write(b'{"execute":"query-status"}\n')
print('QMP_STAT:', f.readline().decode().strip())
f.write(b'{"execute":"system_powerdown"}\n')
print('QMP_PWR:', f.readline().decode().strip())
s.close()
"@
    $py | python -
    $pwrWait = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $pwrWait -and -not $proc.HasExited) {
        Start-Sleep -Milliseconds 500
    }
    Write-Host "AFTER_POWERDOWN: exited=$($proc.HasExited) code=$($proc.ExitCode)"
    if (-not $proc.HasExited) {
        $proc.Kill()
        $proc.WaitForExit(3000) | Out-Null
    }
}

if (Test-Path $ppm) {
    $pyPpm = @"
with open(r'$ppm','rb') as f:
    magic = f.readline().strip()
    line = f.readline()
    while line.startswith(b'#'): line = f.readline()
    w, h = map(int, line.split())
    maxv = int(f.readline().strip())
    data = f.read()
nonzero = sum(1 for i in range(0, len(data), 99) if data[i] != 0)
print(f'SCREEN: {w}x{h} bytes={len(data)} nonzero_samples={nonzero}')
"@
    $pyPpm | python -
}

if (Test-Path $stderrLog) {
    $err = Get-Content $stderrLog -Raw
    if ($err) { Write-Host "STDERR: $($err.Trim())" }
}
if (Test-Path $com1) {
    $lines = Get-Content $com1
    Write-Host "COM1_LINES: $($lines.Count)"
    $bug = $lines | Select-String -Pattern "BugCheck|KeBugCheck|STOP:|ASSERT|HalAllocateAdapterChannel|Assertion" | Select-Object -First 8
    if ($bug) { Write-Host "COM1_BUGS:"; $bug | ForEach-Object { Write-Host "  $_" } }
    Write-Host "COM1_TAIL:"
    $lines | Select-Object -Last 20 | ForEach-Object { Write-Host "  $_" }
}
