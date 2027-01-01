$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$icon = [IO.File]::ReadAllBytes((Resolve-Path 'assets/img/ra-velocity-send.ico'))
$sizes = for ($i=0; $i -lt [BitConverter]::ToUInt16($icon,4); $i++) {
    $width = $icon[6+16*$i]
    if ($width -eq 0) { 256 } else { $width }
}
foreach ($size in 16,32,48,64,256) {
    if ($size -notin $sizes) { throw "Missing icon size $size" }
}
$version = (Get-Content Cargo.toml | Select-String '^version = "([^"]+)"').Matches.Groups[1].Value
$master = [Drawing.Icon]::new((Resolve-Path 'assets/img/ra-velocity-send.ico').Path,32,32).ToBitmap()
$dumpbin = Get-ChildItem 'C:\Program Files*\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' | Select-Object -Last 1
if (!$dumpbin) { throw 'MSVC dumpbin not found' }
foreach ($program in 'portable','uninstall','setup') {
    $file = Get-Item "target/release/ra-velocity-send-$program.exe"
    $imports = & $dumpbin.FullName /dependents $file.FullName
    if ($LASTEXITCODE) { throw "Cannot inspect $program imports" }
    if ($imports -match '(VCRUNTIME|MSVCP|CONCRT|VCOMP)14.*[.]dll') { throw "$program needs the VC++ redistributable" }
    if ($file.VersionInfo.ProductVersion -ne $version) { throw "$program version mismatch" }
    $bitmap = [Drawing.Icon]::ExtractAssociatedIcon($file.FullName).ToBitmap()
    if ($bitmap.Width -ne 32) { throw "Unexpected $program icon size" }
    foreach ($x in 0..31) {
        foreach ($y in 0..31) {
            if ($master.GetPixel($x,$y).ToArgb() -ne $bitmap.GetPixel($x,$y).ToArgb()) {
                throw "$program does not use the master icon"
            }
        }
    }
    Get-FileHash $file.FullName
}
