<#
.SYNOPSIS
  Builds the development installer and checks what an update and the
  hand-over rely on: install folder, Add/Remove Programs entry, vendor key,
  URL scheme, Start menu shortcut, updating in place (Tauri's /P /UPDATE
  flags), honouring a recorded install folder, and a clean uninstall.

.DESCRIPTION
  For CI runners (.github/workflows/next.yml): it installs into the current
  user's profile and changes HKCU. Do not run it on a machine you use.
  Expects `cargo build -p drifting` (debug) to have run, or an installer of
  the development identity in -Installer (one made elsewhere, in a VM).
#>
param(
  [string]$Target = '',
  [string]$Installer = ''
)
$ErrorActionPreference = 'Stop'
$next = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

if (-not $Installer) {
  if (-not (Get-Command makensis -ErrorAction SilentlyContinue) -and
      -not (Test-Path "${env:ProgramFiles(x86)}\NSIS\makensis.exe")) {
    choco install nsis --no-progress -y | Out-Null
  }

  $bundleArgs = @{
    BuildProfile = 'debug'
    SkipBuild    = $true
  }
  if ($Target) { $bundleArgs['Target'] = $Target }
  $result = & (Join-Path $PSScriptRoot 'bundle-windows.ps1') @bundleArgs
  $installer = ($result | Select-String '^installer=(.*)$').Matches[0].Groups[1].Value
  $expectedArch = if ($Target -like 'aarch64*' -or (-not $Target -and $env:PROCESSOR_ARCHITECTURE -eq 'ARM64')) { 'arm64' } else { 'x64' }
  if ($installer -notlike "*_windows_${expectedArch}-setup.exe") {
    throw "expected installer for $expectedArch, got $installer"
  }
}
$expectFonts = Test-Path (Join-Path $next '.cache\fonts\DriftingSerif-Regular.ttf')
$product = 'Drifting Next'
$scheme = 'drifting-next-dev'
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
$vendorKey = "HKCU:\Software\drifting\$product"
$schemeKey = "HKCU:\Software\Classes\$scheme"

function Invoke-Installer([string[]]$Arguments) {
  $process = Start-Process -FilePath $installer -ArgumentList $Arguments -Wait -PassThru
  if ($process.ExitCode -ne 0) { throw "installer $Arguments exited with $($process.ExitCode)" }
}
function Assert([bool]$Condition, [string]$Message) {
  if (-not $Condition) { throw "check failed: $Message" }
  Write-Output "ok: $Message"
}
function Assert-Installed([string]$Dir) {
  Assert (Test-Path "$Dir\drifting.exe") "drifting.exe in $Dir"
  Assert (-not (Test-Path "$Dir\drifting.new")) 'nothing left beside it'
  $info = (Get-Item "$Dir\drifting.exe").VersionInfo
  Assert ($info.ProductName -eq $product) 'the executable names the product'
  Assert ([bool]$info.ProductVersion) 'the executable has a version'
  Assert (Test-Path "$Dir\uninstall.exe") "uninstall.exe in $Dir"
  Assert (Select-String -Quiet -SimpleMatch 'Apache License' "$Dir\THIRD_PARTY_LICENSES.txt") "the third-party licences in $Dir"
  if ($expectFonts) {
    Assert (Test-Path "$Dir\fonts\DriftingSans-Regular.ttf") "bundled DriftingSans-Regular.ttf in $Dir\fonts"
    Assert (Test-Path "$Dir\fonts\DriftingSerif-Regular.ttf") "bundled DriftingSerif-Regular.ttf in $Dir\fonts"
    Assert (Test-Path "$Dir\fonts\SarasaMonoSC-Regular.ttf") "bundled SarasaMonoSC-Regular.ttf in $Dir\fonts"
    Assert (Test-Path "$Dir\fonts\OFL-1.1.txt") "OFL-1.1.txt in $Dir\fonts"
  }
  $entry = Get-ItemProperty $uninstallKey
  Assert ($entry.DisplayName -eq $product) 'Add/Remove Programs names the product'
  Assert ($entry.UninstallString -eq "`"$Dir\uninstall.exe`"") 'the uninstall command points at the folder'
  Assert ($entry.MainBinaryName -eq 'drifting.exe') 'MainBinaryName matches the Tauri installer'
  Assert ((Get-ItemProperty $vendorKey).'(default)' -eq $Dir) 'the vendor key records the folder'
  $command = (Get-ItemProperty "$schemeKey\shell\open\command").'(default)'
  Assert ($command -eq "`"$Dir\drifting.exe`" `"%1`"") "$scheme`: opens the installed executable"
  Assert ($null -ne (Get-ItemProperty $schemeKey).'URL Protocol') "$scheme`: is a URL protocol"
}
function Invoke-Uninstall([string]$Dir) {
  $process = Start-Process -FilePath "$Dir\uninstall.exe" -ArgumentList @('/S', "_?=$Dir") -Wait -PassThru
  if ($process.ExitCode -ne 0) { throw "uninstaller exited with $($process.ExitCode)" }
  # Run in place (_?=, so that -Wait covers the whole uninstall) the
  # uninstaller can remove neither itself nor its folder. Nothing else may
  # be left.
  $left = @()
  if (Test-Path -LiteralPath $Dir) {
    $left = @(Get-ChildItem -Force -LiteralPath $Dir |
        ForEach-Object { $_.Name } |
        Where-Object { $_ -ne 'uninstall.exe' })
  }
  if ($left.Count -gt 0) { throw "check failed: uninstall left $($left -join ', ') in $Dir" }
  Write-Output 'ok: uninstall leaves nothing but itself in the folder'
  Assert (-not (Test-Path "$Dir\drifting.exe")) 'uninstall removes the executable'
  Assert (-not (Test-Path $uninstallKey)) 'uninstall removes the Add/Remove Programs entry'
  Assert (-not (Test-Path $vendorKey)) 'uninstall removes the vendor key'
  Assert (-not (Test-Path $schemeKey)) "uninstall removes $scheme`:"
  # Housekeeping, not a check: Windows may keep a program's file busy for a
  # moment after it exits. -Recurse because Remove-Item asks before removing
  # a folder that still has something in it, and a runner cannot answer.
  Remove-Item -Force -Recurse -LiteralPath $Dir -ErrorAction SilentlyContinue
}

# A first install goes where Tauri put Drifting: %LOCALAPPDATA%\<product>.
$default = Join-Path $env:LOCALAPPDATA $product
Invoke-Installer @('/S')
Assert-Installed $default
Assert (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\$product.lnk") 'a Start menu shortcut'

# An update as Tauri's updater starts it (without /R: nothing to relaunch).
$before = (Get-Item "$default\drifting.exe").LastWriteTimeUtc
Invoke-Installer @('/P', '/UPDATE', '/ARGS')
Assert-Installed $default
Assert ((Get-Item "$default\drifting.exe").LastWriteTimeUtc -ge $before) 'the update rewrote the executable'

# An update that cannot go in leaves the old executable as it was: first one
# something else holds (an antivirus), then one whose installer is ended
# while it writes.
$whole = (Get-FileHash "$default\drifting.exe").Hash
$held = [IO.File]::Open("$default\drifting.exe", 'Open', 'Read', 'Read')
try {
  $process = Start-Process -FilePath $installer -ArgumentList @('/P', '/UPDATE', '/ARGS') -Wait -PassThru
  Assert ($process.ExitCode -eq 2) 'an update that could not replace the executable says so'
} finally {
  $held.Close()
}
Assert ((Get-FileHash "$default\drifting.exe").Hash -eq $whole) 'the old executable stays'
Assert (-not (Test-Path "$default\drifting.new")) 'the new one is not left beside it'
$process = Start-Process -FilePath $installer -ArgumentList @('/P', '/UPDATE', '/ARGS') -PassThru
$deadline = (Get-Date).AddMinutes(2)
while (-not (Test-Path "$default\drifting.new") -and -not $process.HasExited -and (Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 20
}
Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
$process.WaitForExit()
Assert ((Get-FileHash "$default\drifting.exe").Hash -eq $whole) 'an update cut short leaves the old executable whole'
Invoke-Installer @('/P', '/UPDATE', '/ARGS')
Assert-Installed $default
Invoke-Uninstall $default

# A folder an earlier installer recorded wins over the default.
$temp = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { $env:TEMP }
$custom = Join-Path $temp 'Drifting Custom'
New-Item -Force -Path $vendorKey | Out-Null
Set-ItemProperty -Path $vendorKey -Name '(default)' -Value $custom
Invoke-Installer @('/S')
Assert-Installed $custom
Invoke-Uninstall $custom
Write-Output 'check-windows-installer: all checks passed'
