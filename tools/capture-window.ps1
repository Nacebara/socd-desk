param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WindowCapture {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr wp, IntPtr lp);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr p, uint flags);
}
'@
[WindowCapture]::SetProcessDPIAware() | Out-Null
$p = Start-Process -FilePath $Exe -PassThru
try {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 100
        $p.Refresh()
        if ($p.HasExited) { throw 'Application exited during startup' }
        $h = $p.MainWindowHandle
    } until ($h -ne 0 -or $timer.Elapsed.TotalSeconds -ge 10)
    if ($h -eq 0) { throw 'No visible main window' }
    function Capture([string]$Destination) {
    $r = New-Object WindowCapture+Rect
    if (![WindowCapture]::GetWindowRect($h, [ref]$r)) { throw 'GetWindowRect failed' }
    $image = New-Object Drawing.Bitmap ($r.Right-$r.Left),($r.Bottom-$r.Top)
    try {
        $graphics = [Drawing.Graphics]::FromImage($image)
        try {
            $dc = $graphics.GetHdc()
            try { if (![WindowCapture]::PrintWindow($h,$dc,2)) { throw 'PrintWindow failed' } }
            finally { $graphics.ReleaseHdc($dc) }
        } finally { $graphics.Dispose() }
        $image.Save([IO.Path]::GetFullPath($Destination),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $image.Dispose() }
    }
    function Press([int]$Id) {
        $button=[WindowCapture]::GetDlgItem($h,$Id)
        if ($button -eq 0) { throw "Missing UI control $Id" }
        [WindowCapture]::SendMessage($button,0xF5,[IntPtr]::Zero,[IntPtr]::Zero) | Out-Null
    }
    function MemorySample([string]$View) {
        $p.Refresh()
        $cpu=$p.TotalProcessorTime.TotalMilliseconds
        $elapsed=[Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds 2
        $p.Refresh()
        [pscustomobject]@{view=$View; interval_ms=$elapsed.Elapsed.TotalMilliseconds; ui_process_cpu_ms=$p.TotalProcessorTime.TotalMilliseconds-$cpu; working_set=$p.WorkingSet64; private_bytes=$p.PrivateMemorySize64; handles=$p.HandleCount; gdi_objects=[WindowCapture]::GetGuiResources($p.Handle,0)}
    }
    $dir=Split-Path -Parent $Out
    $samples=@()
    Capture $Out
    if ([WindowCapture]::GetDlgItem($h,72) -ne 0) {
        Press 72
        Press 72
        Press 72
    }
    if ([WindowCapture]::GetDlgItem($h,20) -eq 0) { throw 'Onboarding did not reach Home' }
    Capture (Join-Path $dir live-home.png)
    Press 11
    Start-Sleep -Milliseconds 180
    Capture (Join-Path $dir live-check.png)
    Press 12
    Start-Sleep -Milliseconds 180
    Capture (Join-Path $dir live-settings.png)
    Add-Type -AssemblyName UIAutomationClient
    $auto=[Windows.Automation.AutomationElement]::FromHandle($h)
    $tree=$auto.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
    $names=@($tree | ForEach-Object { $_.Current.Name })
    $names | Set-Content (Join-Path $dir accessible-names.txt) -Encoding UTF8
    if ($names -notcontains 'Применить' -and $names -notcontains 'Apply') {
        throw 'Apply inaccessible by name'
    }
    $samples+=MemorySample 'settings'
    for ($i=0;$i -lt 12;$i++) { Press 10; Press 12 }
    Start-Sleep -Milliseconds 180
    $samples+=MemorySample 'settings-after-12-cycles'
    if ($samples[1].gdi_objects -gt ($samples[0].gdi_objects + 4)) {
        throw 'GDI objects accumulated during navigation'
    }
    Press 14
    if ([WindowCapture]::IsWindowVisible($h)) {throw 'Close did not hide to tray'}
    $samples+=MemorySample 'tray'
    $samples | Export-Csv (Join-Path $dir ui-resources.csv) -NoTypeInformation
    $second=Start-Process -FilePath $Exe -PassThru
    if (-not $second.WaitForExit(5000) -or $second.ExitCode -ne 0) {throw 'Second instance failed'}
    Start-Sleep -Milliseconds 250
    if (-not [WindowCapture]::IsWindowVisible($h)) { throw 'Second instance did not restore window' }
    if ($p.HasExited) {throw 'Main process unexpectedly exited'}

} finally {
    # This process and its input observer belong to an isolated build runner.
    if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
}
