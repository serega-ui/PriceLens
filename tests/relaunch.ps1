# Run after cargo build on an interactive desktop with PriceLens closed.
param([string]$Exe = "$PSScriptRoot\..\target\debug\pricelens.exe")
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
if (Get-Process pricelens -ErrorAction SilentlyContinue) { throw 'Close PriceLens before testing' }

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class PriceLensTest {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindow(string name, IntPtr title);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessageW(IntPtr window, int message, int command, int data);
}
"@

$original = $env:LOCALAPPDATA
$env:LOCALAPPDATA = Join-Path $env:TEMP "PriceLens-test-$([guid]::NewGuid())"
$window = [IntPtr]::Zero
try {
    $primary = Start-Process $Exe -ArgumentList '--background' -PassThru
    $owner = 0
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 20
        $candidate = [PriceLensTest]::FindWindow('PriceLensWindow', [IntPtr]::Zero)
        $null = [PriceLensTest]::GetWindowThreadProcessId($candidate, [ref]$owner)
        if ($primary.HasExited -or $timer.ElapsedMilliseconds -gt 5000) { throw 'No settings window' }
    } until ($owner -eq $primary.Id)
    $window = $candidate

    # Reproduce the startup wait with the real background instance as the recipient.
    $gate = [Threading.Mutex]::OpenExisting('Local\PriceLens.Instance')
    if (!$gate.WaitOne(5000)) { throw 'Background instance never became ready' }
    try {
        $manual = Start-Process $Exe -PassThru
        $background = Start-Process $Exe -ArgumentList '--background' -PassThru
        if (!$background.WaitForExit(3000)) { throw 'Background launch blocked' }
        if ($manual.WaitForExit(300)) { throw 'Manual launch did not wait for readiness' }
        if ([PriceLensTest]::IsWindowVisible($window)) { throw 'Settings opened too early' }
    } finally {
        $gate.ReleaseMutex()
        $gate.Dispose()
    }
    if (!$manual.WaitForExit(3000)) { throw 'Manual launch blocked' }
    $timer.Restart()
    while (![PriceLensTest]::IsWindowVisible($window)) {
        if ($timer.ElapsedMilliseconds -gt 3000) { throw 'Manual request lost' }
        Start-Sleep -Milliseconds 20
    }
} finally {
    $env:LOCALAPPDATA = $original
    if ($window -and !$primary.HasExited) {
        $null = [PriceLensTest]::SendMessageW($window, 0x10, 0, 0) # WM_CLOSE
        $null = [PriceLensTest]::SendMessageW($window, 0x111, 22, 0) # WM_COMMAND, QUIT
    }
    if ($primary -and !$primary.WaitForExit(3000)) { $primary.Kill() }
}
