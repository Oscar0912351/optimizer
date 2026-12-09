$ErrorActionPreference = 'SilentlyContinue'
$installer = '__INSTALLER__'
$current   = '__CURRENT__'
$installed = '__INSTALLED__'
$stageFile = '__STAGE_FILE__'
$runDir    = '__RUN_DIR__'
$appPid    = __APP_PID__

function Set-Stage([string]$name) {
    try { [System.IO.File]::WriteAllText($stageFile, $name) } catch {}
}

try { Wait-Process -Id $appPid -Timeout 15 } catch {}
Start-Sleep -Milliseconds 450

Set-Stage 'installing'
$installedOk = $false
$process = $null
try { $process = Start-Process -FilePath $installer -ArgumentList '/S' -PassThru } catch {}
if ($process) {
    # Windows PowerShell only keeps the exit code once the handle has been read.
    $null = $process.Handle
    # A hung installer must never leave the window open for ever.
    try {
        if ($process.WaitForExit(180000)) {
            $installedOk = ($process.ExitCode -eq 0)
        } else {
            Stop-Process -Id $process.Id -Force
        }
    } catch {}
}

if ($installedOk) {
    Set-Stage 'relaunching'
    Start-Sleep -Milliseconds 250
} else {
    Set-Stage 'failed'
    Start-Sleep -Milliseconds 2600
}

# A build run from elsewhere is replaced by the installed one once it exists.
$target = if (Test-Path -LiteralPath $installed) { $installed } else { $current }
try { Start-Process -FilePath $target } catch {}

Set-Stage 'done'
# The window polls every 180 ms and closes on 'done'; give it time to see it.
Start-Sleep -Milliseconds 800
try { Remove-Item -LiteralPath $runDir -Recurse -Force } catch {}
