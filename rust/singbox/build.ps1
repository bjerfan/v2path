$ErrorActionPreference = 'Stop'
$env:HTTP_PROXY = $env:HTTPS_PROXY = $env:ALL_PROXY = 'socks5h://127.0.0.1:10807'
$env:NO_PROXY = 'localhost,127.0.0.1'
$env:GOENV = 'off'
$env:GOTOOLCHAIN = 'local'
$env:GOPROXY = 'https://proxy.golang.org'
$env:CGO_ENABLED = '0'
$env:GOMAXPROCS = '6'
$target = Join-Path $PSScriptRoot '../target'
$null = New-Item -ItemType Directory -Force "$target/v2path-core"
if (Test-Path "$target/go/bin/go.exe") { $env:PATH = "$target/go/bin;$env:PATH" }
$archive = "$target/sb.tar.gz"
if (!(Test-Path $archive)) {
    curl.exe -q -fsSL --proxy $env:HTTPS_PROXY --retry 2 https://codeload.github.com/SagerNet/sing-box/tar.gz/b5576563db0e9cd475f2140d40c269e99dab0085 -o $archive
    if ($LASTEXITCODE) {throw 'Source download failed'}
}
if ((Get-FileHash $archive).Hash -ne '766FF83A923C7A436CEBC475374D626CDB41959BBE394AE41134105CD9A2E68E') {throw 'Unexpected sing-box source checksum'}
$source = New-Item -ItemType Directory "$target/sb-$([guid]::NewGuid().ToString('N'))"
Push-Location $source.FullName
try {
    tar -xzf $archive --strip-components=1
    if ($LASTEXITCODE) {throw 'Extraction failed'}
    git apply --no-index "$PSScriptRoot/peer.patch"
    if ($LASTEXITCODE) {throw 'Patch failed'}
    # Work on private copies, never the shared module cache.
    foreach($module in 'sing-quic','quic-go') {
        $id="github.com/sagernet/$module"
        $dep=go mod download -json $id | ConvertFrom-Json
        if ($LASTEXITCODE -or !$dep.Dir) {throw "Cannot load $module"}
        Copy-Item -LiteralPath $dep.Dir -Destination $module -Recurse
        go mod edit "-replace=$id=./$module"
        if ($LASTEXITCODE) {throw "Cannot select local $module"}
    }
    git apply --no-index "$PSScriptRoot/media.patch"
    if ($LASTEXITCODE) {throw 'Media patch failed'}
    Copy-Item "$PSScriptRoot/v2path*.go" common/tls
    Copy-Item "$PSScriptRoot/session.go" cmd/sing-box
    Copy-Item "$PSScriptRoot/selection.go" protocol/group
    go test -mod=readonly -tags with_quic ./common/tls -run '^TestV2Path'
    if ($LASTEXITCODE) {throw 'Peer verification tests failed'}
    go build -buildvcs=false -mod=readonly -trimpath -tags with_quic -ldflags '-s -w -X github.com/sagernet/sing-box/constant.Version=1.14.8-v2path.3' -o "$target/v2path-core/sing-box.exe" ./cmd/sing-box
    if ($LASTEXITCODE) {throw 'Build failed'}
} finally {
    Pop-Location
}
