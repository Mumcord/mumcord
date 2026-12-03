# Portable Windows build (#181): the Mumcord.exe the installer carries, taken out of the
# installer itself together with the Mumble plugin helper next to it (spec 19; Mumcord looks for
# the helper beside its own exe) and the remote control console helper mumcord-rpc.exe (spec 23), with the `portable` marker that keeps its data in MumcordData next to it, a
# short readme and the licences. No single-file portable exe: it could not carry the marker or
# the licences (docs/windows-portable.md). Writes <name>-portable.zip next to the NSIS installer.
# Called by the build job (test builds) and the sign job (releases) of build-and-smoke.yml.
#
# Not target/release/mumcord.exe: Tauri patches the bundle type into that file, signs it, packs
# it into the installer and then restores the unpatched, unsigned original. Unpacking the
# installer (7-Zip reads NSIS installers) gives the exact program users install, and checking its
# signature proves the installed Mumcord.exe is signed in a signed release
# (MUMCORD_WINDOWS_SIGNED=true).
$ErrorActionPreference = 'Stop'

$setup = @(Get-ChildItem target/release/bundle/nsis/*-setup.exe)
if ($setup.Count -ne 1) { throw "expected one NSIS installer, found $($setup.Count)" }
$zip = $setup[0].FullName -replace '-setup\.exe$', '-portable.zip'
$sevenZip = (Get-Command 7z.exe -ErrorAction SilentlyContinue).Source
if (-not $sevenZip) { $sevenZip = "$env:ProgramFiles\7-Zip\7z.exe" }
if (-not (Test-Path $sevenZip)) { throw '7-Zip not found: it is needed to unpack the NSIS installer.' }
$unpacked = "$env:RUNNER_TEMP\installer-contents"
& $sevenZip x $setup[0].FullName "-o$unpacked" -y | Out-Null
if ($LASTEXITCODE -ne 0) { throw "7-Zip could not unpack the installer (exit code $LASTEXITCODE)." }
$found = @(Get-ChildItem $unpacked -Recurse -File -Filter Mumcord.exe)
if ($found.Count -ne 1) { throw "expected one Mumcord.exe in the installer, found $($found.Count)" }
$exe = $found[0].FullName
$pluginHost = Join-Path (Split-Path $exe) 'mumcord-mumble-plugin-host.exe'
if (-not (Test-Path $pluginHost)) { throw 'mumcord-mumble-plugin-host.exe is missing from the installer.' }
$rpcHelper = Join-Path (Split-Path $exe) 'mumcord-rpc.exe'
if (-not (Test-Path $rpcHelper)) { throw 'mumcord-rpc.exe is missing from the installer.' }
if ($env:MUMCORD_WINDOWS_SIGNED -eq 'true') {
    foreach ($program in $exe, $pluginHost, $rpcHelper) {
        $name = Split-Path $program -Leaf
        $signature = Get-AuthenticodeSignature $program
        if ($signature.Status -ne 'Valid') { throw "The installer's $name is not signed: $($signature.Status)" }
        Write-Host "The installer's $name is signed by $($signature.SignerCertificate.Subject)."
    }
}
$dir = "$env:RUNNER_TEMP\portable"
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item $exe "$dir\Mumcord.exe"
Copy-Item $pluginHost $dir
Copy-Item $rpcHelper $dir
# ONNX Runtime and the Visual C++ runtime it needs, installed next to Mumcord.exe.
$dlls = @(Get-ChildItem (Split-Path $exe) -File -Filter *.dll)
if (-not ($dlls.Name -contains 'onnxruntime.dll')) { throw 'onnxruntime.dll is missing from the installer.' }
$dlls | Copy-Item -Destination $dir
New-Item -ItemType File "$dir\portable" | Out-Null
Copy-Item packaging/windows/README-portable.txt, LICENSE, NOTICE, THIRD_PARTY_NOTICES $dir
Compress-Archive -Path "$dir\*" -DestinationPath $zip
Get-Item $zip | Format-Table Name, Length
