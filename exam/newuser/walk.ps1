# The whole way of a new user on real Windows, with pictures: double-click, install, first freeze, second start, newer file, older
# file, quit, start again, remove, install again without a restart, another user, an account without administrator rights.
# Every check prints "CHECK name PASS|FAIL numbers", every step "STEP": what he sees, what he clicks, how long it took.
# Pictures go into the job log as text ("PIC name part base64"). Changes the computer it runs on: for throw-away machines only.
param([string]$Exe, [string]$Newer, [string]$Freeze, [string]$Handles)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class U {
  delegate bool F(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(F f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct I { public int size; public IntPtr h; public uint id; public Guid g; }
  [DllImport("shell32.dll")] public static extern int Shell_NotifyIconGetRect(ref I i, out R r);
  [DllImport("shell32.dll")] public static extern int SHQueryUserNotificationState(out int state);
  [DllImport("wtsapi32.dll")] public static extern bool WTSDisconnectSession(IntPtr server, int session, bool wait);
  public static List<string> All() {
    var all = new List<string>();
    EnumWindows((h, l) => { if (IsWindowVisible(h)) { var t = new StringBuilder(200); var c = new StringBuilder(200); int p;
      GetWindowTextW(h, t, 200); GetClassNameW(h, c, 200); GetWindowThreadProcessId(h, out p);
      if (t.Length > 0) all.Add(h + "|" + p + "|" + c + "|" + t); } return true; }, IntPtr.Zero);
    return all; }
}
'@
[void][U]::SetProcessDPIAware()
$begin = Get-Date
$script:bad = 0
$script:clicks = 0
$script:class = 'HitchhoundHub'
$installed = "$env:ProgramFiles\Hitchhound\hitchhound.exe"
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value

function Say($t) { Write-Host ("[{0,4:0} s] {1}" -f ((Get-Date) - $begin).TotalSeconds, $t) }
function Check($name, [bool]$ok, $more) { if (!$ok) { $script:bad++ }; Write-Host "CHECK $name $(if ($ok) {'PASS'} else {'FAIL'}) $more" }
function Picture($name) {
  $s = [Windows.Forms.SystemInformation]::VirtualScreen
  $b = New-Object Drawing.Bitmap $s.Width, $s.Height
  $g = [Drawing.Graphics]::FromImage($b)
  try { $g.CopyFromScreen($s.X, $s.Y, 0, 0, $b.Size) } catch { Say "no picture ${name}: $_"; return }
  $m = New-Object IO.MemoryStream
  $c = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'
  $q = New-Object Drawing.Imaging.EncoderParameters 1
  $q.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality), 45L
  $b.Save($m, $c, $q)
  $t = [Convert]::ToBase64String($m.ToArray())
  for ($i = 0; $i -lt $t.Length; $i += 6000) { Write-Host "PIC $name $($i / 6000) $($t.Substring($i, [Math]::Min(6000, $t.Length - $i)))" }
}
# The windows that were not there before.
function News($before) { @([U]::All() | Where-Object { ($_ -split '\|')[0] -notin @($before | ForEach-Object { ($_ -split '\|')[0] }) }) }
function Await($before, $match, $seconds) {
  $t = Get-Date
  while (((Get-Date) - $t).TotalSeconds -lt $seconds) {
    $w = News $before | Where-Object { $_ -match $match } | Select-Object -First 1
    if ($w) { return @{ h = [IntPtr][int64]($w -split '\|')[0]; text = $w; s = ((Get-Date) - $t).TotalSeconds } }
    Start-Sleep -Milliseconds 100
  }
}
function Parts($h) {
  try { [Windows.Automation.AutomationElement]::FromHandle($h).FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) | Select-Object -First 80 } catch {}
}
function Words($h) { (@(Parts $h | ForEach-Object { $_.Current.Name }) | Where-Object { $_ } | Select-Object -Unique) -join ' / ' -replace '\s+', ' ' }
function Click($h, $button) {
  $p = Parts $h | Where-Object { $_.Current.Name -match $button } | Select-Object -First 1 # by name only: buttons of old windows do not say here that they are buttons
  if (!$p) { Say "no button '$button'"; return $false }
  $r = $p.Current.BoundingRectangle
  [void][U]::SetCursorPos([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); Start-Sleep -Milliseconds 150
  [U]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); [U]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
  $script:clicks++; return $true
}
# Puts the window of the program that freezes in front, as somebody who works in it does: a click on its title.
function UseIt {
  Start-Sleep 2; [void][U]::SetCursorPos(250, 64); Start-Sleep -Milliseconds 150
  [U]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); [U]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 500
  Say "in front: $([U]::All() | Where-Object { ($_ -split '\|')[0] -eq [string][U]::GetForegroundWindow() })"
}
# Something on Windows 11 ARM at GitHub opens a console for Linux again and again, on top of everything. As a person would: close it.
function CloseConsoles { [U]::All() | Where-Object { $_ -match '\\wsl\.exe' } | ForEach-Object { Say "closed: $_"; [void][U]::PostMessageW([IntPtr][int64]($_ -split '\|')[0], 16, [IntPtr]::Zero, [IntPtr]::Zero) }; Start-Sleep 1 }
function Ours { [U]::FindWindowW($script:class, [NullString]::Value) }
function Quit { [void][U]::PostMessageW((Ours), 16, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep 4 } # as Quit in the menu does
function Pending { @((Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager').PendingFileRenameOperations | Where-Object { $_ -match 'hitchhound' }) }
function Tasks { @(schtasks /query /fo csv /nh 2>$null | Where-Object { $_ -match 'Hitchhound' }) }
# A real double-click with the mouse in the window of the folder: who is clicked may come to the front, who is only started may not.
function DoubleClick($file) {
  $folder = Split-Path $file; $name = [IO.Path]::GetFileNameWithoutExtension($file); $before = [U]::All()
  Start-Process explorer "/select,`"$file`"" # opens the folder and scrolls to the file
  $w = Await $before "CabinetWClass" 15
  if (!$w) { Say "the folder does not open: $folder"; return }
  Start-Sleep 2; CloseConsoles; [void][U]::SetForegroundWindow($w.h); $script:folder = $w.h
  $all = [Windows.Automation.AutomationElement]::FromHandle($w.h)
  $i = $all.FindFirst('Descendants', (New-Object Windows.Automation.OrCondition (New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty, $name)), (New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty, (Split-Path -Leaf $file)))))
  if (!$i) { Say "not found in the folder: $name"; return }
  try { $i.GetCurrentPattern([Windows.Automation.ScrollItemPattern]::Pattern).ScrollIntoView(); Start-Sleep -Milliseconds 300 } catch {}
  $r = $i.Current.BoundingRectangle
  [void][U]::SetCursorPos([int]($r.X + [Math]::Min(60, $r.Width / 2)), [int]($r.Y + $r.Height / 2)); Start-Sleep -Milliseconds 200
  $script:was = [U]::All() # what comes from now on comes from this double-click
  Say "in front: $([U]::All() | Where-Object { ($_ -split '\|')[0] -eq [string][U]::GetForegroundWindow() })"
  foreach ($n in 1, 2) { [U]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); [U]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 60 }
}
$page = 'Hitchhound.*(Edge|Chrome|Firefox|Internet Explorer|Mozilla)|freezes'

# As most people start a program: the Windows key, its name, Enter.
$startMenu = {
  [Windows.Forms.SendKeys]::SendWait('^{ESC}'); Start-Sleep 2
  [Windows.Forms.SendKeys]::SendWait('Hitchhound'); Start-Sleep 5; Picture 'start-menu-search'
  $script:was = [U]::All(); [Windows.Forms.SendKeys]::SendWait('{ENTER}')
}

# One double-click on a file and all that follows: Windows' own questions, ours, until our page is there.
function Walk($name, $file, $expect) {
  $script:clicks = 1; $script:warned = 0; $box = $null; $hidden = 0
  $script:was = @(); if ($file -is [scriptblock]) { & $file } else { DoubleClick $file }; $before = @($script:was); $t = Get-Date
  while (((Get-Date) - $t).TotalSeconds -lt 60) {
    # Windows may have made the window of its warning long before, unseen: then it is not a new one.
    $w = @(News $before) + @([U]::All() | Where-Object { $_ -match 'SmartScreen|Windows protected' }) | Where-Object { $_ -notmatch '\|System Properties' -and $_ -match '\|#32770\||SmartScreen|Windows protected|Security Warning|\|Shell_Dialog' -and ($_ -notmatch 'SmartScreen|Windows protected' -or (Words ([IntPtr][int64]($_ -split '\|')[0])) -match 'More info|Run anyway') } | Select-Object -First 1
    if ($w) {
      Start-Sleep -Milliseconds 700
      $h = [IntPtr][int64]($w -split '\|')[0]; $words = Words $h
      # Windows shows its warning in one and the same window each time. On Windows 11 it comes a second time, before the administrator question.
      if ($w -match 'SmartScreen|Windows protected') { $script:warned++ }
      Say "STEP $name, a window after $([int]((Get-Date) - $t).TotalSeconds) s: $(($w -split '\|')[2..3] -join ' | '): $words"
      Picture "$name-question-$($script:clicks)"
      if ($w -match '#32770\|Hitchhound') { $box = $words; if ([U]::GetForegroundWindow() -ne $h) { $hidden++ } }
      if ($w -notmatch 'SmartScreen|Windows protected') { $before += $w }
      foreach ($b in 'More info', 'Run anyway', '^Run$', '^OK$', '^Yes$') { if (Click $h $b) { if ($b -ne 'More info') { break }; Start-Sleep -Milliseconds 700 } }
    }
    $p = News $before | Where-Object { $_ -match $page } | Select-Object -First 1
    if ($p) { break }
    Start-Sleep -Milliseconds 200
  }
  $s = ((Get-Date) - $t).TotalSeconds
  Say ("STEP {0}: {1} clicks, warned by Windows {4} times, {2:0.0} s until our page: {3}" -f $name, $script:clicks, $s, $p, $script:warned)
  Start-Sleep 3; Picture "$name-page"
  if ($p -and [U]::GetForegroundWindow() -ne [IntPtr][int64]($p -split '\|')[0]) { $hidden++ }
  Check "$name-in-front" ($hidden -eq 0) "windows of ours that came up behind others=$hidden"
  if ($p) { $w = Words ([IntPtr][int64]($p -split '\|')[0]); Say "the page says: $($w.Substring(0, [Math]::Min(1500, $w.Length)))" }
  # He reads it and closes it, and the folder too.
  foreach ($h in @($script:folder) + @(if ($p) { [IntPtr][int64]($p -split '\|')[0] })) { [void][U]::PostMessageW($h, 16, [IntPtr]::Zero, [IntPtr]::Zero) }
  Start-Sleep 2
  return @{ page = [bool]$p; box = $box; s = $s }
}

Say "Windows $([Environment]::OSVersion.Version), $([Runtime.InteropServices.RuntimeInformation]::OSArchitecture), $((Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System) | ForEach-Object { "administrators must confirm: EnableLUA=$($_.EnableLUA) ConsentPromptBehaviorAdmin=$($_.ConsentPromptBehaviorAdmin)" })"
$v = (Get-Item $Exe).VersionInfo
Check 'file-says-who-it-is' ($v.FileDescription -eq 'Hitchhound' -and $v.ProductVersion -eq '0.1.0' -and $v.OriginalFilename -eq 'hitchhound.exe') "$($v.FileDescription) | $($v.ProductVersion) | $($v.CompanyName) | $($v.LegalCopyright) | $([Math]::Round((Get-Item $Exe).Length / 1MB, 2)) MB"
$icon = [Drawing.Icon]::ExtractAssociatedIcon($Exe).ToBitmap()
$colours = @(0..31 | ForEach-Object { $x = $_; 0..31 | ForEach-Object { $icon.GetPixel($x, $_).ToArgb() } } | Select-Object -Unique).Count
Check 'file-has-an-icon' ($colours -gt 8) "colours=$colours"
# When the running programs were started: Windows says it for every program we may ask. All but a few, and none in the future.
$r = & $Exe record --seconds 2 --out $env:TEMP\r.etl | Where-Object { $_ -match '^\{' } | Select-Object -First 1 | ConvertFrom-Json
$born = @(Get-Content $env:TEMP\r.etl.names -ErrorAction SilentlyContinue | Where-Object { $_ -match "^b`t" } | ForEach-Object { [int64]($_ -split "`t")[2] })
$late = @($born | Where-Object { $_ -gt $r.to_qpc + $r.qpc_per_second }).Count; $new = @($born | Where-Object { $_ -gt $r.from_qpc - 60 * $r.qpc_per_second }).Count
Check 'start-of-every-program' ($r.started -ge 0.9 * $r.processes -and $late -eq 0 -and $new -ge 1) "programs=$($r.processes) started=$($r.started) in_the_last_minute=$new in_the_future=$late"
Remove-Item $env:TEMP\r.etl* -ErrorAction SilentlyContinue

# Nobody has ever used the browser on these computers, and its own welcome would cover everything.
foreach ($k in 'Microsoft\Edge', 'Google\Chrome') {
  New-Item -Force "HKLM:\SOFTWARE\Policies\$k" | Out-Null
  Set-ItemProperty "HKLM:\SOFTWARE\Policies\$k" HideFirstRunExperience 1 -Type DWord
}
# Windows 11 asks a new account about privacy, over the whole screen. Nobody has answered on this throw-away computer; a user has.
if (Get-Process WWAHost -ErrorAction SilentlyContinue) { Picture 'windows-own-welcome'; Get-Process WWAHost | Stop-Process -Force; Start-Sleep 3 }
$down = "$env:USERPROFILE\Downloads"; New-Item -Force -ItemType Directory $down | Out-Null
Copy-Item $Exe "$down\Hitchhound.exe"
Set-Content "$down\Hitchhound.exe" -Stream Zone.Identifier "[ZoneTransfer]`r`nZoneId=3`r`nHostUrl=https://github.com/mxuende/hitchhound/releases"

$r = Walk 'install' "$down\Hitchhound.exe"
Start-Sleep 2
$run = Get-Process hitchhound -ErrorAction SilentlyContinue
Check 'install' ((Test-Path $installed) -and $run -and $r.page) "file=$(Test-Path $installed) running=$(@($run).Count) page=$($r.page) seconds=$([int]$r.s) tasks=$((Tasks).Count)"
$lnk = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Hitchhound.lnk"
$to = if (Test-Path $lnk) { (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath }
Check 'start-menu' ($to -eq $installed) "target=$to"

Say 'STEP a program freezes for 3 s'
$before = [U]::All()
$f = Start-Process $Freeze -ArgumentList '--ms', '3000', '--every', '15000', '--count', '1', '--input' -PassThru; UseIt
$t = Get-Date; $note = $null
while (((Get-Date) - $t).TotalSeconds -lt 60 -and !$note) { $note = News $before | Where-Object { $_ -match '\|Hitchhound[^|\\]*\|' -or ($_ -match '\|[^|]*Note[^|]*\|') } | Select-Object -First 1; Start-Sleep -Milliseconds 200 }
$quiet = 0; [void][U]::SHQueryUserNotificationState([ref]$quiet) # 6: Windows keeps the first hour of a new account quiet, and so do we; 5: notes are welcome
Start-Sleep 1; Picture 'note'
Say ("STEP the note after {0:0.0} s: {1}: {2}" -f ((Get-Date) - $t).TotalSeconds, $note, $(if ($note) { Words ([IntPtr][int64]($note -split '\|')[0]) }))
$data = "$env:ProgramFiles\Hitchhound\data\$sid"
Start-Sleep 3
Check 'first-freeze' (Test-Path "$data\history.txt") "history=$(if (Test-Path "$data\history.txt") { (Get-Content "$data\history.txt" | Measure-Object -Line).Lines }) note=$([bool]$note)"
Stop-Process $f -Force -ErrorAction SilentlyContinue
Get-Content "$data\history.txt" -ErrorAction SilentlyContinue | ForEach-Object { Say "history: $_" }
if (!$note -and $quiet -eq 6) {
  # Windows keeps the first hour of a new account quiet, and so do we. Three hours later by its clock:
  Stop-Service w32time -Force -ErrorAction SilentlyContinue; Set-Date (Get-Date).AddHours(3) | Out-Null; Start-Sleep 5
  [void][U]::SHQueryUserNotificationState([ref]$quiet); $before = [U]::All()
  $f = Start-Process $Freeze -ArgumentList '--ms', '3000', '--every', '15000', '--count', '1', '--input' -PassThru; UseIt
  $note = Await $before 'HitchhoundNote' 60
  Start-Sleep 1; Picture 'note-by-itself'
  if ($note) { Say "STEP the note by itself: $(Words $note.h)" }
  Get-Content "$data\history.txt" | Select-Object -Last 2 | ForEach-Object { Say "history: $_" }; Get-Content "$data\settings.txt" -ErrorAction SilentlyContinue | ForEach-Object { Say "settings: $_" }
  Stop-Process $f -Force -ErrorAction SilentlyContinue; Set-Date (Get-Date).AddHours(-3) | Out-Null
  if ($note) { [void][U]::PostMessageW($note.h, 16, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep 2 } # the next one must be a new one
}
Check 'note-by-itself' ([bool]$note) "note=$([bool]$note) windows_says=$quiet"
# The menu of our icon, first line: show the last one again.
$before = [U]::All(); [void][U]::SetCursorPos(500, 300)
[void][U]::PostMessageW((Ours), 0x8003, [IntPtr]::Zero, [IntPtr]0x205); Start-Sleep 1; Picture 'menu'
[void][U]::SetCursorPos(560, 314); Start-Sleep -Milliseconds 300; [U]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); [U]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
$note = Await $before 'HitchhoundNote' 8
Start-Sleep 1; Picture 'note-from-the-menu'
Check 'note-from-the-menu' ([bool]$note) "$(if ($note) { $note.text; Words $note.h })"

$noted = [bool]$note; $r = Walk 'started-again' "$down\Hitchhound.exe"
$covered = @([U]::All() | Where-Object { $_ -match 'HitchhoundNote' }).Count
Check 'started-again-shows-the-page' ($r.page -and !$r.box) "question=$($r.box) seconds=$([int]$r.s)"
Check 'the-page-closes-the-note' ($covered -eq 0 -and $noted) "a note was there before=$([bool]$noted), over the page=$covered"

Copy-Item $Newer "$down\Hitchhound (1).exe"
$r = Walk 'newer' "$down\Hitchhound (1).exe"
Start-Sleep 2; $now = (Get-Item $installed).VersionInfo.ProductVersion
Check 'newer-file-replaces' ($r.box -match '0\.1\.0' -and $r.box -match '0\.2\.0' -and $now -eq '0.2.0' -and (Get-Process hitchhound -ErrorAction SilentlyContinue)) "installed=$now question=$($r.box)"
Check 'history-stays' (Test-Path "$data\history.txt") ''
$r = Walk 'older' "$down\Hitchhound.exe"
$now = (Get-Item $installed).VersionInfo.ProductVersion
Check 'older-file-asks-nothing' (!$r.box -and $r.page -and $now -eq '0.2.0') "installed=$now question=$($r.box)"

Quit
Check 'quit' (!(Get-Process hitchhound -ErrorAction SilentlyContinue)) "still running: $(@(Get-Process hitchhound -ErrorAction SilentlyContinue).Count)"
$r = Walk 'start-menu' $startMenu
Check 'started-from-the-start-menu' ($r.page -and !$r.box -and (Get-Process hitchhound -ErrorAction SilentlyContinue)) "question=$($r.box) seconds=$([int]$r.s)"

function Remove($name) {
  $u = (Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Hitchhound').UninstallString
  $t = Get-Date; Start-Process cmd -ArgumentList '/c', "`"$u`"" -WindowStyle Hidden -Wait
  Start-Sleep 3
  $left = @()
  if (Test-Path "$env:ProgramFiles\Hitchhound") { $left += Get-ChildItem -Recurse "$env:ProgramFiles\Hitchhound" | ForEach-Object FullName; $left += "$env:ProgramFiles\Hitchhound" }
  if (Test-Path $lnk) { $left += $lnk }
  $left += Tasks; $left += @(Get-Process hitchhound -ErrorAction SilentlyContinue | ForEach-Object { "running $($_.Id)" })
  if (Test-Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Hitchhound') { $left += 'entry in Settings > Apps' }
  $left += @(logman query -ets | Where-Object { $_ -match 'Hitchhound' })
  Check $name ($left.Count -eq 0) "left=[$($left -join ', ')] deleted_at_the_next_start=[$((Pending) -join ', ')]"
}
Remove 'remove-leaves-nothing'
# The worst one: what Windows deletes at its next start must not be the program that was installed again meanwhile.
$r = Walk 'again' "$down\Hitchhound.exe"
$doomed = @(Pending | Where-Object { $_ -match 'Program Files' })
Check 'installed-again-survives-a-restart' ($r.page -and (Test-Path $installed) -and $doomed.Count -eq 0) "page=$($r.page) deleted_at_the_next_start=[$((Pending) -join ', ')]"

$word = ConvertTo-SecureString ('Aa1!' + [Guid]::NewGuid()) -AsPlainText -Force
New-Item -Force -ItemType Directory C:\walk | Out-Null; Copy-Item $Exe C:\walk\Hitchhound.exe; icacls C:\walk /grant '*S-1-5-32-545:(OI)(CI)RX' | Out-Null
foreach ($who in 'walkguest', 'walksecond') { New-LocalUser $who -Password $word | Out-Null; Add-LocalGroupMember -SID S-1-5-32-545 -Member $who -ErrorAction SilentlyContinue }
Add-LocalGroupMember -SID S-1-5-32-544 -Member walksecond
Quit # or he would be shown the page of the one that is running on the same screen
$before = [U]::All()
$p = Start-Process C:\walk\Hitchhound.exe -Credential (New-Object pscredential 'walkguest', $word) -WorkingDirectory C:\walk -PassThru
$w = Await $before '#32770' 20; Start-Sleep 1; Picture 'no-rights'
$words = if ($w) { Words $w.h }
Check 'no-administrator-rights' ($words -match 'administrator' -and $words -notmatch 'permission') "says: $words"
if ($w) { [void](Click $w.h '^OK$') }
Start-Sleep 1; if (!$p.HasExited) { Stop-Process $p -Force }

$mine = Tasks
$before = [U]::All()
$p = Start-Process C:\walk\Hitchhound.exe -Credential (New-Object pscredential 'walksecond', $word) -WorkingDirectory C:\walk -PassThru
$w = Await $before '#32770' 20
if ($w) { Start-Sleep 1; Picture 'second-user'; Say "the second user is asked: $(Words $w.h)"; [void](Click $w.h '^OK$') }
Start-Sleep 20; Picture 'second-user-after'
Say "windows then: $((News $before) -join ' ;; ')" # his task cannot start here, because he is not logged in: only that it is there counts
Get-Process hitchhound -ErrorAction SilentlyContinue | Stop-Process -Force
$both = Tasks
Check 'second-user-keeps-his-own' ($mine.Count -eq 1 -and $both.Count -eq 2) "before=$($mine.Count) after=$($both.Count)"
Remove 'remove-for-all-users'

# Two users at one computer. Another user takes the screen: our recording must end, and begin again when we have it back.
function Recording { @(logman query -ets | Where-Object { $_ -match 'Hitchhound Recorder' }).Count }
function As-System($name, $program, $arguments) {
  Register-ScheduledTask -Force -TaskName $name -User 'SYSTEM' -RunLevel Highest -Action (New-ScheduledTaskAction -Execute $program -Argument $arguments) | Out-Null
  Start-ScheduledTask $name
}
$r = Walk 'for-two-users' "$down\Hitchhound.exe"; Start-Sleep 3; $with = Recording
$my = (Get-Process -Id $PID).SessionId
# GitHub's machines log their user on again at once, unless this is 0.
$logon = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'; $auto = (Get-ItemProperty $logon).AutoAdminLogon
Set-ItemProperty $logon AutoAdminLogon '0'
function Away { [bool](query session 2>$null | Where-Object { $_ -match "\s$my\s+Disc" }) }
Say "screens: $((query session 2>&1) -join ' ;; ')"; Say "taking it away: $([U]::WTSDisconnectSession([IntPtr]::Zero, $my, $false)) $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"; Start-Sleep 4; Say "screens: $((query session 2>&1) -join ' ;; ')"; $gone = Recording; $away = Away
As-System 'walk back' "$env:WINDIR\System32\tscon.exe" "$my /dest:console"; Start-Sleep 6; $back = Recording
Check 'another-user-takes-the-screen' ($with -eq 1 -and $away -and $gone -eq 0 -and $back -eq 1) "switched=$away recordings: before=$with meanwhile=$gone afterwards=$back"
# Does every switch cost something that is never given back? Which kinds of handles, before and after each.
$id = (Get-Process hitchhound | Select-Object -First 1).Id; $counts = @(); $left = 0
foreach ($n in 0..10) {
  if ($n) { [void][U]::WTSDisconnectSession([IntPtr]::Zero, $my, $false); Start-Sleep 3; $left += (Away) -and (Recording) -eq 0; As-System 'walk back' "$env:WINDIR\System32\tscon.exe" "$my /dest:console"; Start-Sleep 5 }
  $line = & $Handles $id; $counts += [int]($line | ConvertFrom-Json).all; Say "handles after $n switches: $line"
}
Set-ItemProperty $logon AutoAdminLogon $auto
Check 'switching-costs-nothing' ($left -eq 10 -and $counts[10] -le $counts[6] -and $counts[10] - $counts[1] -le 6) "switched=$left of 10 handles=[$($counts -join ', ')]"
Quit
# Two users with a screen each, as on a server: the second program must not make the first one deaf.
$one = Start-Process $Exe -ArgumentList 'watch', '--log', 'C:\walk\one.jsonl', '--detector', 'win32k', '--seconds', '50', '--always' -PassThru -WindowStyle Hidden
Start-Sleep 6
As-System 'walk two' 'C:\walk\Hitchhound.exe' 'watch --log C:\walk\two.jsonl --seconds 40 --always'
Start-Sleep 14
$f = Start-Process $Freeze -ArgumentList '--ms', '1500', '--count', '3', '--every', '5000', '--input' -PassThru; UseIt
[void]$one.WaitForExit(60000); Start-Sleep 2; Stop-Process $f -Force -ErrorAction SilentlyContinue
$heard = @(Get-Content C:\walk\one.jsonl | Where-Object { $_ -match '"by":"win32k"' }).Count
$right = @(Get-Content C:\walk\one.jsonl | Where-Object { $_ -match '"by":"win32k"' -and $_ -match '"culprit":"itself"' }).Count
$wrong = @(Get-Content C:\walk\two.jsonl | Where-Object { $_ -match '"t":"stall"' }).Count
Check 'two-screens-at-once' ($heard -ge 2 -and (Test-Path C:\walk\two.jsonl) -and $wrong -eq 0) "heard by the first one=$heard of 3, explained=$right; told by the second one, whose windows they are not=$wrong"
Get-Content C:\walk\one.jsonl | Select-Object -Last 6 | ForEach-Object { Say "one: $($_.Substring(0, [Math]::Min(300, $_.Length)))" }
Remove 'remove-at-the-end'
Write-Host "WALK $($script:bad) of the checks failed"
exit [Math]::Min($script:bad, 1)
