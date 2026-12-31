# Invoked only for a publisher-verified package. Paths are never interpolated into code.
$ErrorActionPreference = 'Stop'
$app = $env:VELOCITY_TARGET
$root = Split-Path -LiteralPath $app
$package = $env:VELOCITY_PACKAGE
$work = Split-Path -LiteralPath $package
$backup = Join-Path $root ('.velocity-rollback-' + $env:VELOCITY_ACK)
$changed = @()
$child = $null
$lock = $null
try {
    $parent = Get-Process -Id $env:VELOCITY_PARENT -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(30000)) { throw 'App still running' }
    $lock = [IO.File]::Open((Join-Path $env:VELOCITY_DATA 'instance.lock'), 'Open', 'ReadWrite', 'None')
    $handle = [IO.File]::OpenRead($package)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $digest = [BitConverter]::ToString($sha.ComputeHash($handle)).Replace('-','') }
    finally { $sha.Dispose() }
    if ($digest -ne $env:VELOCITY_DIGEST) { throw 'Package changed' }
    $null = New-Item -ItemType Directory -Path $backup
    $files = [ordered]@{}
    if ($env:VELOCITY_INSTALLED -eq 'yes') {
        $setup = Start-Process -FilePath $package -ArgumentList '--stage-verified-update' -PassThru -Wait
        if ($setup.ExitCode) { throw 'Staging failed' }
        foreach ($name in 'ra-velocity-send-uninstall.exe','ra-velocity-send.ico','ra-velocity-send-portable.exe') {
            $files[(Join-Path $root $name)] = Join-Path $work "payload\$name"
        }
    } else { $files[$app] = $package }
    foreach ($target in $files.Keys) {
        $name = [IO.Path]::GetFileName($target)
        $part = Join-Path $backup "$name.new"
        [IO.File]::Copy($files[$target],$part)
        [IO.File]::Replace($part,$target,(Join-Path $backup $name))
        $changed += $target
    }
    $lock.Dispose()
    $child = Start-Process -FilePath $app -PassThru
    $stamp = Join-Path $env:VELOCITY_DATA $env:VELOCITY_ACK
    for ($i=0; $i -lt 300; $i++) {
        if ($child.HasExited) { throw 'Failed restart' }
        if ([IO.File]::Exists($stamp) -and [IO.File]::ReadAllText($stamp) -eq $env:VELOCITY_VERSION) {
            # Confirmation commits the transaction. Cleanup failure must never trigger rollback.
            $changedBeforeCommit = $changed
            $changed = @()
            $child = $null
            try {
            [IO.File]::Delete($stamp)
            foreach ($target in $changedBeforeCommit) { [IO.File]::Delete((Join-Path $backup ([IO.Path]::GetFileName($target)))) }
            [IO.Directory]::Delete($backup)
            } catch { Write-Warning $_ }
            exit 0
        }
        Start-Sleep -Milliseconds 100
    }
    throw 'Startup timed out'
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    if ($child -and !$child.HasExited) {
        $null = $child.CloseMainWindow()
        if (!$child.WaitForExit(15000)) { exit 2 }
    }
    [array]::Reverse($changed)
    foreach ($target in $changed) {
        [IO.File]::Replace((Join-Path $backup ([IO.Path]::GetFileName($target))),$target,(Join-Path $backup ([IO.Path]::GetFileName($target)+'.failed')))
    }
    if ($lock) { $lock.Dispose() }
    Remove-Item Env:VELOCITY_ACK -ErrorAction SilentlyContinue
    Start-Process -FilePath $app
    exit 1
} finally {
    if ($lock) { $lock.Dispose() }
    if ($handle) { $handle.Dispose() }
}
