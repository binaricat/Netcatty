param([int]$AppPid)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$AppPid) { throw 'Not hosted' }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class Input5150 {
    [DllImport("user32.dll")] public static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out System.Drawing.Rectangle rect);
}
'@ -ReferencedAssemblies System.Drawing
$desktop = [Input5150]::OpenInputDesktop(0,$false,1)
if (!$desktop.ToInt64()) { throw 'No input desktop' }
[void][Input5150]::CloseDesktop($desktop)
$app = Get-Process -Id $AppPid
$h = $app.MainWindowHandle
if (!$h.ToInt64() -or $app.Path -ne $env:QA5150_EXE) { throw 'Missing application window' }
[void][Input5150]::SetForegroundWindow($h)
Start-Sleep -Milliseconds 300
if ([Input5150]::GetForegroundWindow() -ne $h) { throw 'No foreground ownership' }
$r = [Drawing.Rectangle]::Empty
if (![Input5150]::GetWindowRect($h,[ref]$r)) { throw 'No window bounds' }
# Win32 RECT stores right and bottom in the final two fields. Capture only the test marker.
$bitmap = [Drawing.Bitmap]::new(8,8)
$g = [Drawing.Graphics]::FromImage($bitmap)
$g.CopyFromScreen([int](($r.X+$r.Width)/2),[int](($r.Y+$r.Height)/2),0,0,$bitmap.Size)
$rgb = $bitmap.GetPixel(2,2)
$g.Dispose(); $bitmap.Dispose()
if ([math]::Abs($rgb.R-21)+[math]::Abs($rgb.G-162)+[math]::Abs($rgb.B-107) -gt 10) { throw "Unexpected screen marker: $rgb" }
if ([Input5150]::GetForegroundWindow() -ne $h) { throw 'Lost foreground' }
[Windows.Forms.SendKeys]::SendWait('5150124')
