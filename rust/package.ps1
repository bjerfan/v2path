$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release --locked --offline --features slint --bin V2Path
    if ($LASTEXITCODE) {throw 'Build failed'}
    $folder=Join-Path $PSScriptRoot ('target/stage-'+[guid]::NewGuid().ToString('N')+'/V2Path')
    $tools=Join-Path $folder 'tools'
    New-Item -ItemType Directory -Path $tools -Force | Out-Null
    Copy-Item -LiteralPath 'target/release/V2Path.exe' -Destination $folder
    Copy-Item 'target/v2path-core/sing-box.exe' -Destination $tools
    $src=New-Item -ItemType Directory -Path "$tools/singbox-source"
    Copy-Item 'target/sb.tar.gz' -Destination $src.FullName
    Copy-Item 'singbox/peer.patch','singbox/media.patch','singbox/v2path.go','singbox/v2path_test.go','singbox/session.go','singbox/selection.go','singbox/build.ps1' -Destination $src.FullName
    foreach($asset in 'xray.exe','SING-BOX-LICENSE.txt','geoip.dat','geosite.dat','Windows.Packet.Filter.x64.msi','WINDOWS-PACKET-FILTER-LICENSE.txt'){
        Copy-Item -LiteralPath "../tools/$asset" -Destination $tools
    }
    Copy-Item -LiteralPath '../assets/secondnet.ico' -Destination $tools
    New-Item -ItemType Directory -Path "$tools/proxifyre" | Out-Null
    Get-ChildItem '../tools/proxifyre' -File | Where-Object { $_.Extension -in '.dll','.exe','.config','.zip','.txt' } | Copy-Item -Destination "$tools/proxifyre"
    Copy-Item -LiteralPath '../licenses' -Destination $tools -Recurse
    Copy-Item -LiteralPath '../THIRD-PARTY-NOTICES.txt','WINDOWS.md' -Destination $tools
    New-Item -ItemType Directory -Force -Path '../release' | Out-Null
    $version=(Get-Item 'target/release/V2Path.exe').VersionInfo.ProductVersion
    $zip="../release/V2Path-V$version.zip"
    Compress-Archive -Path $folder -DestinationPath $zip -Force
    Get-FileHash $zip
} finally {
    Pop-Location
}
