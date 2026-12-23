# What make-key.ps1 and publish.ps1 share.

function Invoke-Tool([string]$Name) {
    & $Name @args
    if ($LASTEXITCODE -ne 0) { throw "$Name didn't work." }
}

$signer = "$PSScriptRoot/../tools/signer/Cargo.toml"
Invoke-Tool cargo build --quiet --release --locked --manifest-path $signer

# Hands the passphrase over in memory. It never stands in a file or in a command.
function Invoke-Signer([string]$Passphrase) {
    # As hexadecimal numbers, because each PowerShell passes on letters like é in its own way.
    $numbers = [BitConverter]::ToString([Text.Encoding]::UTF8.GetBytes($Passphrase))
    $numbers | & cargo run --quiet --release --locked --manifest-path $signer "--" @args
    if ($LASTEXITCODE -ne 0) { throw "The signer didn't work." }
}

# Says in a window how it went, because the console can be hidden.
# With -Ask it has the buttons Yes and No, and returns whether someone pressed Yes.
function Show-Message([string]$Text, [switch]$Ask) {
    Add-Type -AssemblyName System.Windows.Forms
    $front = New-Object Windows.Forms.Form -Property @{ TopMost = $true }
    $buttons = if ($Ask) { "YesNo" } else { "OK" }
    $answer = [Windows.Forms.MessageBox]::Show($front, $Text, "Hedgewren key", $buttons)
    $front.Dispose()
    if ($Ask) { $answer -eq "Yes" }
}

# Asks for the passphrase in a window. Returns nothing if someone closes it.
function Read-Passphrase([switch]$New) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $ground = [Drawing.ColorTranslator]::FromHtml("#D9EACE")
    $ink = [Drawing.ColorTranslator]::FromHtml("#142B22")
    $form = New-Object Windows.Forms.Form -Property @{
        Text = "Hedgewren key"; FormBorderStyle = "FixedDialog"; MaximizeBox = $false; MinimizeBox = $false
        StartPosition = "CenterScreen"; TopMost = $true; BackColor = $ground; ForeColor = $ink
        Font = New-Object Drawing.Font "Segoe UI", 11; AutoScaleMode = "Dpi"
        AutoSize = $true; AutoSizeMode = "GrowAndShrink"
    }
    $rows = New-Object Windows.Forms.FlowLayoutPanel -Property @{
        FlowDirection = "TopDown"; WrapContents = $false; AutoSize = $true; Padding = New-Object Windows.Forms.Padding 20
    }
    $form.Controls.Add($rows)
    function Add-Row($Control) { $Control.Margin = New-Object Windows.Forms.Padding 0, 0, 0, 12; $rows.Controls.Add($Control); $Control }
    function Add-Text($Text) { Add-Row (New-Object Windows.Forms.Label -Property @{ Text = $Text; AutoSize = $true; MaximumSize = New-Object Drawing.Size 440, 0 }) }
    function Add-Box { Add-Row (New-Object Windows.Forms.TextBox -Property @{ Width = 440; UseSystemPasswordChar = $true }) }

    if ($New) {
        [void](Add-Text "Choose a long passphrase that you use nowhere else, and write it on paper. You need it for every new version.")
    } else {
        [void](Add-Text "Your passphrase for the Hedgewren key:")
    }
    $first = Add-Box
    if ($New) {
        [void](Add-Text "The same again:")
        $second = Add-Box
    }
    $hint = Add-Text "Use at least 16 characters, such as five random words."
    $hint.Visible = [bool]$New
    $show = Add-Row (New-Object Windows.Forms.CheckBox -Property @{ Text = "Show what I type"; AutoSize = $true })
    $done = Add-Row (New-Object Windows.Forms.Button -Property @{
        Text = $(if ($New) { "Make the key" } else { "Sign" }); Width = 160; Height = 38; FlatStyle = "Flat"
        BackColor = [Drawing.ColorTranslator]::FromHtml("#C0DBB7")
    })
    $form.AcceptButton = $done
    # Says what is missing, or nothing if all is well.
    $missing = {
        $length = $first.Text.Length
        if (-not $New) {
            if ($length -eq 0) { "Type your passphrase first." }
        } elseif ($length -lt 16) {
            "Use at least 16 characters, such as five random words. You have $length."
        } elseif ($first.Text -cne $second.Text) { "The two boxes aren't the same yet." }
    }.GetNewClosure()
    $check = {
        $why = & $missing
        $hint.Text = if ($why) { $why } elseif ($New) { "Both are the same." } else { "" }
        $hint.ForeColor = $ink
    }.GetNewClosure()
    $boxes = @($first, $second) | Where-Object { $_ }
    foreach ($box in $boxes) { $box.Add_TextChanged($check) }
    $done.Add_Click({
        $why = & $missing
        if ($why) {
            $hint.Visible = $true
            $hint.Text = $why
            $hint.ForeColor = [Drawing.Color]::Firebrick
        } else { $form.DialogResult = "OK" }
    }.GetNewClosure())
    $show.Add_CheckedChanged({ foreach ($box in $boxes) { $box.UseSystemPasswordChar = -not $show.Checked } }.GetNewClosure())
    $form.Add_Shown({ $form.Activate(); $first.Select() }.GetNewClosure())
    $answer = $form.ShowDialog()
    $text = $first.Text
    $form.Dispose()
    if ($answer -eq "OK") { $text }
}
