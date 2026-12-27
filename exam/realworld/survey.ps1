# What is there to test with on this machine? Prints facts, changes only this throw-away machine.
$ErrorActionPreference = 'Continue'
function Section($t) { "== $t" }
function Try-It($t, [scriptblock]$b) { try { $w = [Diagnostics.Stopwatch]::StartNew(); $r = (& $b 2>&1 | Out-String).Trim(); "$t [$($w.ElapsedMilliseconds) ms]: $r" } catch { "$t failed: $($_.Exception.Message)" } }
Section 'machine'
Try-It 'windows' { $v = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'; "$($v.ProductName) $($v.DisplayVersion) $($v.CurrentBuild).$($v.UBR) $env:PROCESSOR_ARCHITECTURE, $env:NUMBER_OF_PROCESSORS processors, elevated " + ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators') + ", session $((Get-Process -Id $PID).SessionId)" }
Try-It 'memory' { $o = Get-CimInstance Win32_OperatingSystem; "$([int]($o.TotalVisibleMemorySize/1024)) MB, free $([int]($o.FreePhysicalMemory/1024)); " + ((Get-CimInstance Win32_PageFileUsage | % { "$($_.Name) $($_.AllocatedBaseSize) MB" }) -join ', ') }
Try-It 'disks' { (Get-Volume | ? DriveLetter | % { "$($_.DriveLetter): $([int]($_.SizeRemaining/1GB)) of $([int]($_.Size/1GB)) GB free" }) -join ', ' }
Try-It 'physical disks' { (Get-PhysicalDisk | % { "$($_.DeviceId) $($_.FriendlyName) $($_.BusType) $($_.MediaType)" }) -join ', ' }
Section 'services'
foreach ($s in 'WinDefend','WdNisSvc','WSearch','Spooler','wuauserv','TrustedInstaller','Winmgmt','SysMain','BITS','Dnscache','msiserver','VSS','Themes','AudioSrv','uxsms','DiagTrack') { $x = Get-Service $s -ErrorAction SilentlyContinue; if ($x) { "$s $($x.Status) $($x.StartType)" } else { "$s missing" } }
Section 'defender'
Try-It 'before' { Get-MpComputerStatus | select AMRunningMode, RealTimeProtectionEnabled, OnAccessProtectionEnabled, BehaviorMonitorEnabled, IoavProtectionEnabled, AntivirusSignatureLastUpdated, IsTamperProtected | Format-List }
Try-It 'preferences' { Get-MpPreference | select DisableRealtimeMonitoring, DisableBehaviorMonitoring, DisableIOAVProtection, ExclusionPath, ExclusionProcess, ScanAvgCPULoadFactor, EnableLowCpuPriority, RealTimeScanDirection | Format-List }
Try-It 'policies' { Get-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows Defender','HKLM:\SOFTWARE\Policies\Microsoft\Windows Advanced Threat Protection' -ErrorAction SilentlyContinue | Out-String }
Try-It 'turn on' { Set-MpPreference -DisableRealtimeMonitoring $false -DisableBehaviorMonitoring $false -DisableIOAVProtection $false; foreach ($p in (Get-MpPreference).ExclusionPath) { Remove-MpPreference -ExclusionPath $p }; Start-Sleep 8; $s = Get-MpComputerStatus; "real-time $($s.RealTimeProtectionEnabled), on access $($s.OnAccessProtectionEnabled), exclusions '$((Get-MpPreference).ExclusionPath)'" }
$d = "$env:RUNNER_TEMP\survey"; New-Item -ItemType Directory -Force $d | Out-Null
function Many-Files($tag) { $exe = "$env:windir\System32\where.exe"; $b = [IO.File]::ReadAllBytes($exe); $w = [Diagnostics.Stopwatch]::StartNew(); foreach ($i in 1..60) { $c = $b + [byte[]](1..16 | % { Get-Random -Maximum 256 }); $f = "$d\$tag$i.exe"; [IO.File]::WriteAllBytes($f, $c); $null = [IO.File]::ReadAllBytes($f) }; "$tag`: 60 new programs written and read in $($w.ElapsedMilliseconds) ms" }
Try-It 'files with protection' { Many-Files on }
Try-It 'turn off' { Set-MpPreference -DisableRealtimeMonitoring $true; Start-Sleep 5; "real-time $((Get-MpComputerStatus).RealTimeProtectionEnabled)" }
Try-It 'files without' { Many-Files off }
Section 'programs'
foreach ($p in 'notepad','mspaint','regedit','mmc','taskmgr','explorer','msinfo32','wordpad','write','charmap','cleanmgr','dfrgui','perfmon','eventvwr','powershell_ise','robocopy','tar','7z','dism','msiexec','fsutil','vssadmin','defrag','cl','cargo','python','node','git','java','go','dotnet','docker','ffmpeg','blender','gimp') { $c = Get-Command $p -CommandType Application -ErrorAction SilentlyContinue | select -First 1; if ($c) { "$p $($c.Source) $($c.Version)" } else { "$p -" } }
foreach ($p in "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe","$env:ProgramFiles\Google\Chrome\Application\chrome.exe","$env:ProgramFiles\Mozilla Firefox\firefox.exe","$env:ProgramFiles\Windows Defender\MpCmdRun.exe","$env:ProgramFiles\Microsoft Visual Studio","${env:ProgramFiles(x86)}\Windows Kits\10\Windows Performance Toolkit\wpr.exe") { "$p $(Test-Path $p)" }
Section 'installers kept by Windows'
Try-It 'msi' { (Get-ChildItem $env:windir\Installer\*.msi -ErrorAction SilentlyContinue | sort Length -Descending | select -First 12 | % { "$($_.Name) $([int]($_.Length/1MB)) MB" }) -join ', ' }
Try-It 'products' { (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{*' -ErrorAction SilentlyContinue | sort EstimatedSize -Descending | select -First 14 | % { "$($_.DisplayName) $($_.PSChildName) $([int]($_.EstimatedSize/1024)) MB" }) -join '; ' }
Section 'desktop'
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class U { public delegate bool E(IntPtr h, IntPtr l);
[DllImport("user32")] public static extern bool EnumWindows(E e, IntPtr l); [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n); [DllImport("user32", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
[DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p); [DllImport("user32")] public static extern IntPtr GetForegroundWindow(); [DllImport("user32")] public static extern bool EnumChildWindows(IntPtr h, E e, IntPtr l);
public static string One(IntPtr h) { var t = new StringBuilder(80); var c = new StringBuilder(80); GetWindowText(h, t, 80); GetClassName(h, c, 80); uint p; uint q = GetWindowThreadProcessId(h, out p); string n = "?"; try { n = System.Diagnostics.Process.GetProcessById((int)p).ProcessName; } catch {} return n + " pid " + p + " tid " + q + " [" + c + "] '" + t + "'"; }
public static string All() { var b = new StringBuilder(); EnumWindows((h, l) => { if (IsWindowVisible(h)) b.AppendLine("  " + One(h)); return true; }, IntPtr.Zero); return b.ToString(); }
public static string Kids(IntPtr h) { var b = new StringBuilder(); EnumChildWindows(h, (k, l) => { b.AppendLine("    " + One(k)); return true; }, IntPtr.Zero); return b.ToString(); } }
'@
Try-It 'windows now' { "`n" + [U]::All() + "front: " + [U]::One([U]::GetForegroundWindow()) }
Set-Content "$d\a.txt" 'hello'
foreach ($p in @(@('notepad.exe',"$d\a.txt"),@('mspaint.exe',''),@('regedit.exe',''),@('mmc.exe','services.msc'),@('taskmgr.exe',''),@('explorer.exe',$d),@('msinfo32.exe',''),@('powershell_ise.exe',''))) {
  Try-It "start $($p[0])" { $a = @{ FilePath = $p[0] }; if ($p[1]) { $a.ArgumentList = $p[1] }; Start-Process @a; Start-Sleep 5; $f = [U]::GetForegroundWindow(); "front: " + [U]::One($f) + "`n" + (([U]::Kids($f) -split "`n" | select -First 14) -join "`n") }
}
Try-It 'windows then' { "`n" + [U]::All() }
Section 'network'
Try-It 'unreachable share' { Test-Path '\\192.0.2.1\share\x.txt' }
Try-It 'unreachable share again' { Test-Path '\\192.0.2.1\share\x.txt' }
Try-It 'web' { (Invoke-WebRequest -UseBasicParsing https://github.com -TimeoutSec 20).StatusCode }
Section 'busiest and newest'
Try-It 'busiest' { (Get-Process | sort CPU -Descending | select -First 15 | % { "$($_.ProcessName) $([int]$_.CPU)s $([int]($_.WorkingSet64/1MB))MB" }) -join ', ' }
Try-It 'updates' { (Get-ScheduledTask | ? State -eq Running | % TaskName) -join ', ' }
