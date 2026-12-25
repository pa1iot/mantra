# A harmless window for the live desktop test. Closes itself.
Add-Type -AssemblyName System.Windows.Forms
[Windows.Forms.Application]::EnableVisualStyles()
$f = New-Object Windows.Forms.Form -Property @{Text='VoiceDesktopTest';Width=420;Height=260;TopMost=$true;StartPosition='CenterScreen'}
$box = New-Object Windows.Forms.TextBox -Property @{AccessibleName='Test note';Left=20;Top=20;Width=340}
$secret = New-Object Windows.Forms.TextBox -Property @{AccessibleName='Test secret';Left=20;Top=60;Width=340;UseSystemPasswordChar=$true}
$del = New-Object Windows.Forms.Button -Property @{Text='Delete all';Left=20;Top=110;Width=160}
$del.Add_Click({ $f.Text = 'DELETED' })
$f.Controls.AddRange(@($box,$secret,$del))
$t = New-Object Windows.Forms.Timer -Property @{Interval=30000}; $t.Add_Tick({ $f.Close() }); $t.Start()
$f.Add_Shown({ $f.Activate() })
[void]$f.ShowDialog()
