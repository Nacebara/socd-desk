param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WindowCapture {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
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
        $image.Save([IO.Path]::GetFullPath($Out),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $image.Dispose() }
} finally {
    # This process and its input observer belong to an isolated build runner.
    if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
}
