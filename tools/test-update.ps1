# Exercise file transactions with locally compiled inert fixtures only.
$ErrorActionPreference = "Stop"
$base = Join-Path ([IO.Path]::GetTempPath()) ("Velocity בדיקה " + [guid]::NewGuid())
$null = New-Item -ItemType Directory -Path $base
@"
using System;
using System.IO;
class Fixture {
    static void Main(string[] args) {
        if (args.Length > 0) {
            var payload = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "payload");
            Directory.CreateDirectory(payload);
            foreach (var name in new[]{"ra-velocity-send-portable.exe","ra-velocity-send-uninstall.exe","ra-velocity-send.ico"})
                File.Copy(typeof(Fixture).Assembly.Location,Path.Combine(payload,name));
            return;
        }
        var token=Environment.GetEnvironmentVariable("VELOCITY_ACK");
        if (token==null || Environment.GetEnvironmentVariable("FAIL_START")=="yes") return;
        File.WriteAllText(Path.Combine(Environment.GetEnvironmentVariable("VELOCITY_DATA"),token),"2.3.0");
        System.Threading.Thread.Sleep(1400);
    }
}
"@ | Set-Content "$base\fixture.cs"
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$base\fixture.exe" "$base\fixture.cs"
if ($LASTEXITCODE) { throw 'Could not build fixture' }
foreach ($scenario in 'portable','installed','bad-digest','failed-restart','locked','stop1','stop2','stop3','portable-stop') {
    $dir = New-Item -ItemType Directory -Path "$base\$scenario"
    $work = New-Item -ItemType Directory -Path "$dir\staging"
    $env:VELOCITY_PARENT = '2147483647'
    $env:VELOCITY_ACK = [guid]::NewGuid().ToString()
    $env:VELOCITY_DATA = $dir.FullName
    $env:VELOCITY_PACKAGE = "$work\package.exe"
    $env:VELOCITY_TARGET = "$dir\ra-velocity-send-portable.exe"
    $env:VELOCITY_INSTALLED = if ($scenario -in 'installed','locked','stop1','stop2','stop3') { 'yes' } else { 'no' }
    $env:VELOCITY_VERSION = '2.3.0'
    $env:FAIL_START = if ($scenario -eq 'failed-restart') { 'yes' } else { 'no' }
    Copy-Item "$base\fixture.exe" $env:VELOCITY_PACKAGE
    Copy-Item "$base\fixture.exe" $env:VELOCITY_TARGET
    [IO.File]::AppendAllText($env:VELOCITY_TARGET,'old build')
    Set-Content "$dir\ra-velocity-send-uninstall.exe" 'original'
    Set-Content "$dir\ra-velocity-send.ico" 'original'
    Set-Content "$dir\instance.lock" ''
    $before = (Get-FileHash $env:VELOCITY_TARGET).Hash
    $env:VELOCITY_DIGEST = (Get-FileHash $env:VELOCITY_PACKAGE).Hash
    if ($scenario -eq 'bad-digest') { $env:VELOCITY_DIGEST = 'invalid' }
    $locked = $null
    try {
        if ($scenario -eq 'locked') { $locked = [IO.File]::OpenRead($env:VELOCITY_TARGET) }
        $worker = Get-Content "$PSScriptRoot\..\crates\localsend-gpui\src\update.ps1" -Raw
        $env:VELOCITY_RECOVER = 'no'
        $interrupt = $scenario -match 'stop'
        if ($interrupt) {
            $stage = if ($scenario -eq 'portable-stop') {1} else {[int]$scenario.Substring(4)}
            $original = $worker
            $line = '        [IO.File]::Replace($part,$target,(Join-Path $backup $name))'
            $worker = $worker.Replace($line, $line + '; if ((++$count) -eq ' + $stage + ') { [Environment]::Exit(77) }')
        }
        $result = Start-Process powershell.exe -RedirectStandardError "$dir/err.log" -RedirectStandardOutput "$dir/out.log" -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand',([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($worker)))
        if ($interrupt) {
            if ($result.ExitCode -ne 77) { throw "Did not interrupt $scenario" }
            $env:VELOCITY_RECOVER = 'yes'
            $recovery = Start-Process powershell.exe -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand',([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($original)))
            if ($recovery.ExitCode) { throw "Recovery failed for $scenario" }
        }
        if (Test-Path "$env:VELOCITY_TARGET.velocity-rollback\pending") { throw "Unresolved $scenario" }
    } finally { if ($locked) { $locked.Dispose() } }
    $success = $scenario -in 'installed','portable'
    $expected = if ($success) { $env:VELOCITY_DIGEST } else { $before }
    if (($result.ExitCode -eq 0) -ne $success -or (Get-FileHash $env:VELOCITY_TARGET).Hash -ne $expected) { Get-Content "$dir/err.log";throw "Unexpected result for $scenario $($result.ExitCode)" }
    if (!$success -and ((Get-Content "$dir\ra-velocity-send.ico") -ne 'original' -or (Get-Content "$dir\ra-velocity-send-uninstall.exe") -ne 'original')) { throw 'Partial upgrade' }
    Write-Output "Passed $scenario"
}
