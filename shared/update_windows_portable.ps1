$ErrorActionPreference = 'Stop'
$exe = $env:SL_UPDATE_EXE
$stage = $env:SL_UPDATE_STAGE
$directory = [IO.Path]::GetDirectoryName($exe)
$loader = [IO.Path]::Combine($directory, 'WebView2Loader.dll')
$stagedLoader = [IO.Path]::Combine($stage, 'WebView2Loader.dll')
$stagedExe = [IO.Path]::Combine($stage, 'server_launcher_windows.exe')
$exeBackup = [IO.Path]::Combine($stage, 'previous.exe')
$loaderBackup = [IO.Path]::Combine($stage, 'previous.dll')
$addedLoader = $false
$oldProcess = Get-Process -Id $env:SL_UPDATE_PID -ErrorAction SilentlyContinue

try {
    if ($null -ne $oldProcess -and -not $oldProcess.WaitForExit(60000)) {
        throw 'The previous Server Launcher process did not exit in time.'
    }
    if ([IO.File]::Exists($stagedLoader)) {
        if ([IO.File]::Exists($loader)) {
            [IO.File]::Replace($stagedLoader, $loader, $loaderBackup)
        } else {
            [IO.File]::Move($stagedLoader, $loader)
            $addedLoader = $true
        }
    }
    [IO.File]::Replace($stagedExe, $exe, $exeBackup)
    Start-Process -FilePath $exe -WorkingDirectory $directory
} catch {
    $message = "Server Launcher could not apply the update: " + $_.Exception.Message
    try {
        if ([IO.File]::Exists($exeBackup)) {
            [IO.File]::Replace($exeBackup, $exe, [NullString]::Value)
        }
        if ([IO.File]::Exists($loaderBackup)) {
            [IO.File]::Replace($loaderBackup, $loader, [NullString]::Value)
        } elseif ($addedLoader) {
            [IO.File]::Delete($loader)
        }
        if ($null -eq $oldProcess -or $oldProcess.HasExited) {
            Start-Process -FilePath $exe -WorkingDirectory $directory
        }
    } catch {
        $message += "`nRecovery failed: " + $_.Exception.Message + "`nStaging folder: " + $stage
        Add-Type -AssemblyName System.Windows.Forms
        [void][Windows.Forms.MessageBox]::Show($message, 'Server Launcher update')
        exit 1
    }
    Add-Type -AssemblyName System.Windows.Forms
    [void][Windows.Forms.MessageBox]::Show($message, 'Server Launcher update')
}

# Remove only known staging files. The installation folder is never recursively removed.
foreach ($file in @($stagedExe, $stagedLoader, $exeBackup, $loaderBackup)) {
    [IO.File]::Delete($file)
}
[IO.Directory]::Delete($stage)
