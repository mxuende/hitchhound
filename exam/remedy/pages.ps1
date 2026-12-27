# Do the addresses and the menu paths in our advice exist on a real Windows 11, and what is written there?
$ErrorActionPreference = 'Continue'
"P windows $((Get-CimInstance Win32_OperatingSystem).Caption) $([Environment]::OSVersion.Version) language $((Get-WinSystemLocale).Name)"
"== Defender's own scan: when does it run?"
Get-ScheduledTask -TaskPath '\Microsoft\Windows\Windows Defender\' | ForEach-Object {
  $x = [xml](Export-ScheduledTask -TaskPath $_.TaskPath -TaskName $_.TaskName)
  "P task '$($_.TaskName)' state $($_.State), triggers $(@($_.Triggers | ? { $_ }).Count), maintenance '$($x.Task.Settings.MaintenanceSettings.OuterXml -replace ' xmlns=""[^""]*""','')', idle only $($x.Task.Settings.RunOnlyIfIdle), priority $($x.Task.Settings.Priority), $($x.Task.Actions.Exec.Arguments)"
}
Get-MpPreference | Select-Object ScanScheduleDay, ScanScheduleTime, ScanScheduleQuickScanTime, ScanOnlyIfIdleEnabled, ScanAvgCPULoadFactor, EnableLowCpuPriority, ThrottleForScheduledScanOnly, DisableCpuThrottleOnIdleScans, RemediationScheduleDay | Format-List | Out-String -Stream | ? { $_ } | % { "P $_" }
foreach ($n in 'ScheduledDefrag', 'SystemSoundsService', 'Scheduled Start') { Get-ScheduledTask -TaskName $n -ErrorAction SilentlyContinue | % { $x = [xml](Export-ScheduledTask -TaskPath $_.TaskPath -TaskName $n); "P task '$n' triggers $(@($_.Triggers | ? { $_ }).Count), maintenance '$($x.Task.Settings.MaintenanceSettings.Period)'" } }
"P OneDrive: $((Get-ChildItem "$env:LOCALAPPDATA\Microsoft\OneDrive\OneDrive.exe", "$env:ProgramFiles\Microsoft OneDrive\OneDrive.exe", "$env:SystemRoot\System32\OneDriveSetup.exe" -ErrorAction SilentlyContinue).FullName -join ', ')"
"== pages of the Settings program"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [Windows.Automation.AutomationElement]::RootElement
$all = [Windows.Automation.Condition]::TrueCondition
Get-Process WWAHost -ErrorAction SilentlyContinue | Stop-Process -Force   # the first-start page of this throw-away machine
foreach ($u in 'startupapps', 'cortana-windowssearch', 'search-permissions', 'windowsupdate', 'storagesense', 'storagepolicies', 'disksandvolumes', 'storagerecommendations', 'appsfeatures', 'printers', 'network-wifi', 'windowsdefender', 'powersleep', 'about', 'regionlanguage-chsime-pinyin', 'privacy-backgroundapps', 'backup', 'nonsense-page') {
  Get-Process SystemSettings -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 1
  try { Start-Process "ms-settings:$u" } catch { "P page $u : cannot be opened, $($_.Exception.Message)"; continue }
  $said = @()
  foreach ($try in 1..8) {
    Start-Sleep 1
    $w = $root.FindAll('Children', $all) | ? { $_.Current.ClassName -eq 'ApplicationFrameWindow' -and $_.Current.Name -match 'Settings' } | select -First 1
    if (-not $w) { continue }
    $said = @($w.FindAll('Descendants', $all) | ? { $_.Current.Name -and $_.Current.ControlType.ProgrammaticName -match 'Text|Button|Group|ListItem|Hyperlink' } | % { $_.Current.Name } | select -Unique)
    if ($said.Count -gt 25 -and $try -ge 4) { break }
  }
  "P page $u : $((($said | ? { $_ -notmatch '^(Minimize|Maximize|Restore|Close|Back|Home|Find a setting|Microsoft account|Sign in)' }) -join ' / ') -replace '\s+', ' ' | % { $_.Substring(0, [Math]::Min(1100, $_.Length)) })"
}
Get-Process SystemSettings -ErrorAction SilentlyContinue | Stop-Process -Force
"== a long wait: the startup page of Task Manager"
Start-Process taskmgr.exe '/0 /startup'; Start-Sleep 6
$w = $root.FindAll('Children', $all) | ? { $_.Current.ClassName -eq 'TaskManagerWindow' } | select -First 1
if ($w) { "P taskmgr: $((@($w.FindAll('Descendants', $all) | ? { $_.Current.Name } | % { $_.Current.Name } | select -Unique -First 60) -join ' / '))" } else { 'P taskmgr: no window' }
Get-Process Taskmgr -ErrorAction SilentlyContinue | Stop-Process -Force
exit 0
