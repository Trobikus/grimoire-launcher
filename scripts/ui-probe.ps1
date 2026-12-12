# Entwicklungs-Hilfsmittel für manuelle UI-Prüfung: startet den Launcher und führt eine
# Aktionsliste aus (Klicks, Warten, Screenshots). Aufruf:
#   powershell -ExecutionPolicy Bypass -File scripts\ui-probe.ps1 -Actions "wait:5;click:465,456;wait:2;shot:bib.png"
# Aktionen: wait:<sek> | click:<x>,<y> (Bildschirmkoordinaten) | shot:<datei> | kill:<prozessname> | text:<text>
param(
  [string]$Exe = 'src-tauri\target\debug\grimoire-launcher.exe',
  [string]$ErrLog = '',
  [Parameter(Mandatory = $true)][string]$Actions
)
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
}
"@
function Save-Shot($p, $path) {
  $h = $p.MainWindowHandle
  [Win]::SetForegroundWindow($h) | Out-Null
  Start-Sleep -Milliseconds 500
  $r = New-Object Win+RECT
  [Win]::GetWindowRect($h, [ref]$r) | Out-Null
  $bmp = New-Object System.Drawing.Bitmap ($r.Right - $r.Left), ($r.Bottom - $r.Top)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.Left, $r.Top, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path (Get-Location) $path), [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
  "shot $path (window $($r.Left),$($r.Top) $($r.Right - $r.Left)x$($r.Bottom - $r.Top))"
}
function Invoke-Click([int]$x, [int]$y) {
  [Win]::SetCursorPos($x, $y) | Out-Null
  Start-Sleep -Milliseconds 150
  [Win]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)  # left down
  Start-Sleep -Milliseconds 60
  [Win]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)  # left up
  "click $x,$y"
}

if ($ErrLog) { $p = Start-Process -FilePath $Exe -PassThru -RedirectStandardError $ErrLog -RedirectStandardOutput "$ErrLog.out" } else { $p = Start-Process -FilePath $Exe -PassThru }
Start-Sleep -Seconds 3
$p.Refresh()
if ($p.HasExited) { "EXITED early, code $($p.ExitCode)"; exit 1 }
[Win]::ShowWindow($p.MainWindowHandle, 9) | Out-Null

foreach ($action in $Actions.Split(';')) {
  $parts = $action.Split(':', 2)
  switch ($parts[0]) {
    'wait' { Start-Sleep -Seconds ([int]$parts[1]) }
    'click' { $xy = $parts[1].Split(','); Invoke-Click ([int]$xy[0]) ([int]$xy[1]) }
    'shot' { Save-Shot $p $parts[1] }
    'kill' { Get-Process -Name $parts[1] -ErrorAction SilentlyContinue | ForEach-Object { $parent = (Get-CimInstance Win32_Process -Filter "ProcessId = $($_.Id)").ParentProcessId; "killed $parts[1] pid $($_.Id) parent $parent (launcher $($p.Id))"; Stop-Process -Id $_.Id -Force } }
    'text' { [System.Windows.Forms.SendKeys]::SendWait($parts[1]); "typed" }
    default { "unknown action $action" }
  }
}
$p.Refresh()
if ($p.HasExited) { "launcher EXITED, code $($p.ExitCode)" } else { Stop-Process -Id $p.Id -Force; "launcher stopped" }
