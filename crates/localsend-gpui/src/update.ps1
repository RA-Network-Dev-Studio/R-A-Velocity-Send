# Invoked only for a publisher-verified package. Paths are never interpolated into code.
$ErrorActionPreference = 'Stop'
$app = $env:VELOCITY_TARGET
$root = Split-Path -LiteralPath $app
$backup = "$app.velocity-rollback"
$marker = Join-Path $backup 'pending'
$guard = $null
$child = $null
$lock = $null
$recover = $env:VELOCITY_RECOVER -eq 'yes'
$targets = @($app)
$started = $false
function Restore-Originals {
    # The existence of each atomically-created backup is its own undo record.
    # Consuming it with Replace also makes a second recovery idempotent.
    foreach ($target in $targets) {
        $original = Join-Path $backup ([IO.Path]::GetFileName($target))
        if ([IO.File]::Exists($original)) {
            [IO.File]::Replace($original,$target,"$original.failed")
        }
    }
    [IO.File]::Delete($marker)
}
try {
    $parent = Get-Process -Id $env:VELOCITY_PARENT -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(30000)) { throw 'App still running' }
    $lock = [IO.File]::Open((Join-Path $env:VELOCITY_DATA 'instance.lock'), 'Open', 'ReadWrite', 'None')
    if ($recover) {
        if (![IO.File]::Exists($marker)) { exit 0 }
        $guard = [IO.File]::Open($marker,'Open','ReadWrite','None')
        $installed = $guard.ReadByte() -eq 1
    } else {
        $installed = $env:VELOCITY_INSTALLED -eq 'yes'
    }
    if ($installed) {
        $targets += @((Join-Path $root 'ra-velocity-send.ico'), (Join-Path $root 'ra-velocity-send-uninstall.exe'))
    }
    if ($recover) {
        $guard.Dispose()
        Restore-Originals
        $lock.Dispose()
        Remove-Item Env:VELOCITY_RECOVER
        Start-Process -FilePath $app
        exit 0
    }
    $package = $env:VELOCITY_PACKAGE
    $work = Split-Path -LiteralPath $package
    $handle = [IO.File]::OpenRead($package)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $digest = [BitConverter]::ToString($sha.ComputeHash($handle)).Replace('-','') }
    finally { $sha.Dispose() }
    if ($digest -ne $env:VELOCITY_DIGEST) { throw 'Package changed' }
    if ([IO.File]::Exists($marker)) { throw 'Pending rollback' }
    if ([IO.Directory]::Exists($backup)) {
        [IO.Directory]::Move($backup,"$backup.$env:VELOCITY_ACK")
    }
    $null = New-Item -ItemType Directory -Path $backup
    $files = [ordered]@{}
    if ($env:VELOCITY_INSTALLED -eq 'yes') {
        $setup = Start-Process -FilePath $package -ArgumentList '--stage-verified-update' -PassThru -Wait
        if ($setup.ExitCode) { throw 'Staging failed' }
        foreach ($name in 'ra-velocity-send-uninstall.exe','ra-velocity-send.ico','ra-velocity-send-portable.exe') {
            $files[(Join-Path $root $name)] = Join-Path $work "payload\$name"
        }
    } else { $files[$app] = $package }
    $guard = [IO.File]::Open($marker,'CreateNew','Write','None')
    $guard.WriteByte([byte]$installed)
    $guard.Flush($true)
    $started = $true
    foreach ($target in $files.Keys) {
        $name = [IO.Path]::GetFileName($target)
        $part = Join-Path $backup "$name.new"
        [IO.File]::Copy($files[$target],$part)
        [IO.File]::Replace($part,$target,(Join-Path $backup $name))
    }
    $lock.Dispose()
    $child = Start-Process -FilePath $app -PassThru
    $stamp = Join-Path $env:VELOCITY_DATA $env:VELOCITY_ACK
    for ($i=0; $i -lt 300; $i++) {
        if ($child.HasExited) { throw 'Failed restart' }
        if ([IO.File]::Exists($stamp) -and [IO.File]::ReadAllText($stamp) -eq $env:VELOCITY_VERSION) {
            # Confirmation commits the transaction. Cleanup failure must never trigger rollback.
            $guard.Dispose()
            [IO.File]::Delete($marker)
            $started = $false
            $child = $null
            try {
            [IO.File]::Delete($stamp)
            foreach ($target in $files.Keys) { [IO.File]::Delete((Join-Path $backup ([IO.Path]::GetFileName($target)))) }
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
    if ($recover) { exit 2 }
    if ($guard) { $guard.Dispose() }
    if ($started) {
        if ($child) { $lock = [IO.File]::Open((Join-Path $env:VELOCITY_DATA 'instance.lock'), 'Open', 'ReadWrite', 'None') }
        Restore-Originals
    }
    if ($lock) { $lock.Dispose() }
    Remove-Item Env:VELOCITY_ACK -ErrorAction SilentlyContinue
    Start-Process -FilePath $app
    exit 1
} finally {
    if ($guard) { $guard.Dispose() }
    if ($lock) { $lock.Dispose() }
    if ($handle) { $handle.Dispose() }
}
