# Starts `tauri dev` in an elevated PowerShell window.
# The app manifest requires administrator, and a normal terminal cannot start
# it (os error 740). Already elevated: runs here. Otherwise: one UAC prompt.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Set-Location -LiteralPath $root
    npm run tauri dev
    exit $LASTEXITCODE
}
$command = "Set-Location -LiteralPath '$($root.Replace("'", "''"))'; npm run tauri dev"
Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" `
    -Verb RunAs -ArgumentList @('-NoProfile', '-NoExit', '-Command', $command)
