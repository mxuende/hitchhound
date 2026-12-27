# A real .NET window with two buttons. Each does its work on the window's own thread, as countless small tools do.
param([string]$One, [string]$Two)
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object Windows.Forms.Form
$form.Text = 'Form'; $form.Width = 520; $form.Height = 300
$label = New-Object Windows.Forms.Label
$label.Top = 120; $label.Left = 20; $label.Width = 460; $label.Text = 'ready'
$form.Controls.Add($label)
$left = 20
foreach ($s in $One, $Two) {
  $b = New-Object Windows.Forms.Button
  $b.Text = 'Go'; $b.Left = $left; $b.Top = 30; $left += 120
  $b.Tag = [scriptblock]::Create($s)
  $b.Add_Click({
    $w = [Diagnostics.Stopwatch]::StartNew(); $said = 'done'
    try { & $this.Tag | Out-Null } catch { $said = $_.Exception.Message }
    $label.Text = "$said after $($w.ElapsedMilliseconds) ms"
  })
  $form.Controls.Add($b)
}
[Windows.Forms.Application]::Run($form)
