# Win32 UI driver for checking Buffer on Windows (counterpart of the macOS scripts/ui/*.swift).
# Coordinates are physical screen pixels (process is DPI aware).
#   win.ps1 state PID                 window rect, maximized/minimized/visible, foreground
#   win.ps1 top X Y                   PID + exe of the top-level window under a point
#   win.ps1 move PID X Y W H          place the window (restores it first)
#   win.ps1 front PID                 bring to the foreground
#   win.ps1 click X Y [PID]           left click (refused unless the window at X Y belongs to PID)
#   win.ps1 dclick X Y [PID] / rclick X Y [PID]
#   win.ps1 drag X Y X2 Y2 [PID]
#   win.ps1 key "ctrl+n" | text "abc" type into the foreground window
#   win.ps1 shot PID OUT.png          capture the window (front it first)
#   win.ps1 show PID restore|minimize|maximize
param([Parameter(Position = 0)] [string]$Action, [Parameter(Position = 1, ValueFromRemainingArguments)] [string[]]$Rest)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
if (-not ('UiW' -as [type])) {
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public class UiW {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool r);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, int d, IntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint f, IntPtr e);
  [DllImport("user32.dll")] public static extern short VkKeyScan(char c);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  public static IntPtr MainWindow(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) { var sb = new StringBuilder(256); GetWindowText(h, sb, 256);
        if (sb.Length > 0) { found = h; return false; } } return true; }, IntPtr.Zero);
    return found;
  }
}
"@
}
[void][UiW]::SetProcessDpiAwarenessContext([IntPtr]-4)  # per-monitor v2

function Get-Hwnd([uint32]$procId) {
    $h = [UiW]::MainWindow($procId)
    if ($h -eq [IntPtr]::Zero) { throw "no visible window for PID $procId" }
    $h
}
function Get-TopAt([int]$x, [int]$y) {
    $p = New-Object UiW+POINT; $p.X = $x; $p.Y = $y
    $h = [UiW]::GetAncestor([UiW]::WindowFromPoint($p), 2)  # GA_ROOT
    $procId = [uint32]0; [void][UiW]::GetWindowThreadProcessId($h, [ref]$procId)
    $name = try { (Get-Process -Id $procId).Path } catch { '?' }
    [pscustomobject]@{ pid = $procId; exe = $name }
}
function Assert-Owner([int]$x, [int]$y, $procId) {
    if (-not $procId) { return }
    $top = Get-TopAt $x $y
    if ($top.pid -ne [uint32]$procId) { throw "refusing: window at $x,$y is PID $($top.pid) ($($top.exe)), not $procId" }
}
function Send-Mouse([int]$x, [int]$y, [uint32]$down, [uint32]$up, [int]$times = 1) {
    # Glide in and dwell like a hand would: GPUI hit-tests caption buttons from the last move.
    [void][UiW]::SetCursorPos($x - 12, $y + 6); Start-Sleep -Milliseconds 40
    for ($i = 1; $i -le 6; $i++) { [void][UiW]::SetCursorPos($x - 12 + 2 * $i, $y + 6 - $i); Start-Sleep -Milliseconds 25 }
    Start-Sleep -Milliseconds 250
    for ($i = 0; $i -lt $times; $i++) {
        [UiW]::mouse_event($down, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 70
        [UiW]::mouse_event($up, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 110
    }
}
$vk = @{ ctrl = 0x11; shift = 0x10; alt = 0x12; win = 0x5B; enter = 0x0D; esc = 0x1B; tab = 0x09; backspace = 0x08; delete = 0x2E;
    up = 0x26; down = 0x28; left = 0x25; right = 0x27; home = 0x24; end = 0x23; space = 0x20; f4 = 0x73; ',' = 0xBC; '[' = 0xDB; ']' = 0xDD; '\' = 0xDC }
function Get-Vk([string]$k) {
    if ($vk.ContainsKey($k)) { return [byte]$vk[$k] }
    if ($k.Length -eq 1) { return [byte]([UiW]::VkKeyScan($k.ToUpper()[0]) -band 0xFF) }
    throw "unknown key $k"
}

switch ($Action) {
    'state' {
        $h = Get-Hwnd $Rest[0]; $r = New-Object UiW+RECT; [void][UiW]::GetWindowRect($h, [ref]$r)
        [pscustomobject]@{ x = $r.L; y = $r.T; w = $r.R - $r.L; h = $r.B - $r.T; maximized = [UiW]::IsZoomed($h);
            minimized = [UiW]::IsIconic($h); foreground = ([UiW]::GetForegroundWindow() -eq $h) } | ConvertTo-Json -Compress
    }
    'top' { Get-TopAt $Rest[0] $Rest[1] | ConvertTo-Json -Compress }
    'move' { $h = Get-Hwnd $Rest[0]; [void][UiW]::ShowWindow($h, 9); [void][UiW]::MoveWindow($h, $Rest[1], $Rest[2], $Rest[3], $Rest[4], $true) }
    'front' {
        $h = Get-Hwnd $Rest[0]
        # Foreground lock: a tapped Alt lets a background process take the foreground.
        [UiW]::keybd_event(0x12, 0, 0, [IntPtr]::Zero); [UiW]::keybd_event(0x12, 0, 2, [IntPtr]::Zero)
        [void][UiW]::BringWindowToTop($h); [void][UiW]::SetForegroundWindow($h); Start-Sleep -Milliseconds 300
        "foreground=$([UiW]::GetForegroundWindow() -eq $h)"
    }
    'show' { $h = Get-Hwnd $Rest[0]; $c = @{ restore = 9; minimize = 6; maximize = 3 }[$Rest[1]]; [void][UiW]::ShowWindow($h, $c) }
    'click' { Assert-Owner $Rest[0] $Rest[1] $Rest[2]; Send-Mouse $Rest[0] $Rest[1] 0x2 0x4 }
    'dclick' { Assert-Owner $Rest[0] $Rest[1] $Rest[2]; Send-Mouse $Rest[0] $Rest[1] 0x2 0x4 2 }
    'rclick' { Assert-Owner $Rest[0] $Rest[1] $Rest[2]; Send-Mouse $Rest[0] $Rest[1] 0x8 0x10 }
    'drag' {
        Assert-Owner $Rest[0] $Rest[1] $Rest[4]
        [int]$x = $Rest[0]; [int]$y = $Rest[1]; [int]$x2 = $Rest[2]; [int]$y2 = $Rest[3]
        for ($i = 0; $i -le 6; $i++) { [void][UiW]::SetCursorPos($x - 12 + 2 * $i, $y + 6 - $i); Start-Sleep -Milliseconds 25 }
        Start-Sleep -Milliseconds 300
        [UiW]::mouse_event(0x2, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 120
        for ($i = 1; $i -le 20; $i++) { [void][UiW]::SetCursorPos($x + ($x2 - $x) * $i / 20, $y + ($y2 - $y) * $i / 20); Start-Sleep -Milliseconds 20 }
        Start-Sleep -Milliseconds 80; [UiW]::mouse_event(0x4, 0, 0, 0, [IntPtr]::Zero)
    }
    'key' {
        $keys = $Rest[0].ToLower() -split '\+'; $codes = $keys | ForEach-Object { Get-Vk $_ }
        foreach ($c in $codes) { [UiW]::keybd_event($c, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 20 }
        [array]::Reverse($codes); foreach ($c in $codes) { [UiW]::keybd_event($c, 0, 2, [IntPtr]::Zero); Start-Sleep -Milliseconds 20 }
    }
    'text' {
        foreach ($ch in $Rest[0].ToCharArray()) {
            $s = [UiW]::VkKeyScan($ch); $code = [byte]($s -band 0xFF); $shift = ($s -band 0x100) -ne 0
            if ($shift) { [UiW]::keybd_event(0x10, 0, 0, [IntPtr]::Zero) }
            [UiW]::keybd_event($code, 0, 0, [IntPtr]::Zero); [UiW]::keybd_event($code, 0, 2, [IntPtr]::Zero)
            if ($shift) { [UiW]::keybd_event(0x10, 0, 2, [IntPtr]::Zero) }
            Start-Sleep -Milliseconds 25
        }
    }
    'shot' {
        $h = Get-Hwnd $Rest[0]; $r = New-Object UiW+RECT; [void][UiW]::GetWindowRect($h, [ref]$r)
        $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
        $g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size); $g.Dispose()
        $bmp.Save($Rest[1]); "saved $($Rest[1]) ($($bmp.Width)x$($bmp.Height))"
    }
    default { throw "unknown action $Action" }
}
