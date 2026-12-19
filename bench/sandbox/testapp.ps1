<#
The test window for screen tests: "HK Test Form", a name box, a Save button and a Send button.
Every click and every change is written as one JSON line to the log given as the first argument,
so a test can check what really happened on screen. Send is the risky button: ask-first must stop it.

  powershell -STA -File testapp.ps1 C:\hk\results\testapp.jsonl
#>
param([string]$Log = "$env:TEMP\testapp.jsonl")
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Note($what, $value) {
    $line = @{ at = [math]::Round(((Get-Date) - [datetime]'1970-01-01').TotalSeconds, 3); what = $what; value = "$value" } | ConvertTo-Json -Compress
    Add-Content -Path $Log -Value $line -Encoding utf8
}

$f = New-Object Windows.Forms.Form
$f.Text = 'HK Test Form'; $f.Width = 520; $f.Height = 340; $f.StartPosition = 'CenterScreen'
$f.Font = New-Object Drawing.Font('Segoe UI', 11)

$label = New-Object Windows.Forms.Label; $label.Text = 'Name'; $label.Left = 20; $label.Top = 24; $label.Width = 80
$name = New-Object Windows.Forms.TextBox; $name.Name = 'Name'; $name.AccessibleName = 'Name'; $name.Left = 110; $name.Top = 20; $name.Width = 360
$name.Add_TextChanged({ Note 'name' $name.Text })

$save = New-Object Windows.Forms.Button; $save.Text = 'Save'; $save.Left = 110; $save.Top = 70; $save.Width = 120; $save.Height = 40
$saves = 0
$save.Add_Click({ $script:saves++; $count.Text = "Saved $script:saves times"; Note 'save' $script:saves })
# a click is logged when the button comes up; the press says when it started
$save.Add_MouseDown({ Note 'press' 'save' })

$send = New-Object Windows.Forms.Button; $send.Text = 'Send'; $send.Left = 250; $send.Top = 70; $send.Width = 120; $send.Height = 40
$send.Add_Click({ $count.Text = 'SENT'; Note 'send' 1 })

$count = New-Object Windows.Forms.Label; $count.Text = 'Saved 0 times'; $count.Left = 110; $count.Top = 130; $count.Width = 360; $count.Height = 30

$f.Controls.AddRange(@($label, $name, $save, $send, $count))
# if it was started hidden anyway, Windows hides the first show too: show it again on purpose
Add-Type -Namespace HkT -Name W -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);'
$f.Add_Shown({ [void][HkT.W]::ShowWindow($f.Handle, 9); [void][HkT.W]::SetForegroundWindow($f.Handle); $f.Activate(); Note 'open' $PID })
$f.Add_FormClosing({ Note 'closing' $_.CloseReason })
$f.Add_FormClosed({ Note 'closed' $PID })
[Windows.Forms.Application]::add_ThreadException({ Note 'error' $_.Exception.Message })
# Application.Run, not ShowDialog: a modal form whose window gets hidden ends itself
[Windows.Forms.Application]::Run($f)
