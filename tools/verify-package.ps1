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
foreach ($program in 'portable','uninstall','setup') {
    $file = Get-Item "target/release/ra-velocity-send-$program.exe"
    if ($file.VersionInfo.ProductVersion -notlike "$version*") { throw "$program version mismatch" }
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
