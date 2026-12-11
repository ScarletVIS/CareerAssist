param(
    [Parameter(Mandatory)]
    [string]$Executable
)

$ErrorActionPreference = 'Stop'

$localData = [Environment]::GetFolderPath('LocalApplicationData')
$profileDir = Join-Path $localData 'app.careerassist.desktop'
if (Test-Path -LiteralPath $profileDir) {
    throw "First launch requires a clean test account. Existing profile: $profileDir"
}
$database = Join-Path $profileDir 'careerassist.sqlite3'

$process = Start-Process -FilePath $Executable -PassThru
try {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $process.Refresh()
        if ($process.HasExited) {
            throw "CareerAssist exited during startup (code $($process.ExitCode))."
        }
        $windowReady = $process.MainWindowHandle -ne [IntPtr]::Zero -and $process.MainWindowTitle -ceq 'CareerAssist'
        $databaseReady = (Test-Path -LiteralPath $database -PathType Leaf) -and (Get-Item -LiteralPath $database).Length -gt 0
        if ($windowReady -and $databaseReady) {
            Write-Host "CareerAssist opened its main window and created $database (PID $($process.Id))."
            break
        }
        if ($timer.Elapsed.TotalSeconds -ge 60) {
            throw "CareerAssist startup timed out. Window ready: $windowReady. Database ready: $databaseReady."
        }
        Start-Sleep -Milliseconds 250
    } while ($true)
} finally {
    try {
        if (-not $process.HasExited) {
            $requestedClose = $process.CloseMainWindow()
            if (-not $requestedClose -or -not $process.WaitForExit(5000)) {
                if (-not $process.HasExited) {
                    $process.Kill($true)
                }
                if (-not $process.WaitForExit(5000)) {
                    throw 'CareerAssist did not stop after the launch check.'
                }
            }
        }
    } finally {
        $process.Dispose()
    }
}
