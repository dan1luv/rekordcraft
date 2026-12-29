param($exe, $name, $view = '', $script = '')
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class U {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
}
"@
function Shot($n) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $m = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($m).CopyFromScreen(0, 0, 0, 0, $m.Size)
  $m.Save("$PWD\shots\$name-$n.png")
}
function Click($x, $y, $right) {
  [U]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 300
  if ($right) { [U]::mouse_event(8, 0, 0, 0, 0); Start-Sleep -Milliseconds 80; [U]::mouse_event(16, 0, 0, 0, 0) }
  else { [U]::mouse_event(2, 0, 0, 0, 0); Start-Sleep -Milliseconds 80; [U]::mouse_event(4, 0, 0, 0, 0) }
  Start-Sleep -Milliseconds 700
}
New-Item -ItemType Directory -Force shots | Out-Null
"================ $name"
Remove-Item "$env:APPDATA\rekordcraft", 'R:\*' -Recurse -Force -ErrorAction SilentlyContinue
$log = "$PWD\$name.txt"
$env:RC_DRIVE = 'R:\'; $env:RC_LOG = $log; $env:RC_MUSIC = "$PWD\music"; $env:RC_VIEW = $view
if ($script) { $env:RC_MANUAL = '1' } else { Remove-Item Env:RC_MANUAL -ErrorAction SilentlyContinue }
$p = Start-Process $exe -PassThru -RedirectStandardError "$name.err"
if ($script) { Start-Sleep 12; $p.Refresh(); [U]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; Shot 0; . $script }
for ($i = 0; $i -lt 300; $i++) {
  Start-Sleep 1
  if ($i -eq 8) { Shot early }
  if ($p.HasExited) { "exited with $($p.ExitCode)"; break }
  $t = Get-Content $log -Tail 2 -ErrorAction SilentlyContinue
  if ($t -cmatch 'FINISHED') { break }
  if ($script -and ($t -match 'Export to .* (finished|failed)|errors')) { break }
  if ($script -and $i -gt 90) { break }
  if (-not $env:RC_HANG -and $t -match 'STUCK') {
    Start-Sleep 15
    Shot stuck
    "set pagination off`nthread apply all bt 45" | Set-Content gdb.txt
    & C:\mingw64\bin\gdb.exe -p $p.Id -batch -x gdb.txt 2>&1 | Where-Object { $_ -notmatch 'New Thread' }
    break
  }
}
Shot end
Get-Content $log | Where-Object { $_ -notmatch 'phase .* age \d{1,3} ' }; Get-Content $log -Tail 2
Get-Content "$name.err"
if (-not $p.HasExited) { Stop-Process $p.Id -Force }
Start-Sleep 1
