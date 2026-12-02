# Test install.ps1 against a fake release on 127.0.0.1, on Windows (PowerShell 5.1 or 7),
# without Pester and without network: LOW_API_BASE and LOW_RELEASES_BASE point the
# installer at an HttpListener serving a temporary folder, LOW_INSTALL_DIR at a temporary
# folder, and LOW_MODIFY_PATH=0 keeps the user PATH as it is.
#
#   pwsh -NoProfile -File tests/install/run.ps1 [-Exe target\release\low.exe]
#
# The fake release's low.exe must answer `--version`: a built low.exe (the default looks
# in target\debug and target\release).

param([string]$Exe)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$script = Join-Path $repo 'install.ps1'
if (-not $IsWindows -and $PSVersionTable.PSEdition -eq 'Core') {
    Write-Host 'skip: install.ps1 is for Windows'
    exit 0
}
if (-not $Exe) {
    foreach ($c in @('target\debug\low.exe', 'target\release\low.exe')) {
        $p = Join-Path $repo $c
        if (Test-Path $p) { $Exe = $p; break }
    }
}
if (-not $Exe) {
    Write-Host 'skip: build low.exe first (cargo build -p low) or pass -Exe'
    exit 0
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('low-install-ps-' + [Guid]::NewGuid().ToString('N'))
$root = Join-Path $work 'root'
$target = 'x86_64-pc-windows-msvc'
$script:fail = 0
$script:pass = 0

function Expect([bool]$cond, [string]$what) {
    if ($cond) { $script:pass++ } else { $script:fail++; Write-Host "  FAIL: $what" }
}

function Release([string]$tag) {
    $dir = Join-Path $root "releases\download\$tag"
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $stage = "low-lite-$tag-$target"
    $s = Join-Path $work "stage\$stage"
    New-Item -ItemType Directory -Force -Path $s | Out-Null
    Copy-Item $Exe (Join-Path $s 'low.exe')
    Set-Content (Join-Path $s 'README.md') "LOW $tag"
    Compress-Archive -Path $s -DestinationPath (Join-Path $dir "$stage.zip") -Force
    $hash = (Get-FileHash (Join-Path $dir "$stage.zip") -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content (Join-Path $dir 'SHA256SUMS') "$hash  $stage.zip"
}

function Latest([string]$tag) {
    New-Item -ItemType Directory -Force -Path (Join-Path $root 'api\releases') | Out-Null
    Set-Content (Join-Path $root 'api\releases\latest') "{`"tag_name`": `"$tag`", `"html_url`": `"https://example.invalid/$tag`"}"
}

Release 'v9.9.9'
Release 'v9.9.10'
Latest 'v9.9.10'

# The server: files under $root by path, 404 otherwise.
$listener = [Net.HttpListener]::new()
$port = Get-Random -Minimum 20000 -Maximum 60000
$listener.Prefixes.Add("http://127.0.0.1:$port/")
$listener.Start()
$ps = [powershell]::Create()
[void]$ps.AddScript({
    param($listener, $root)
    while ($listener.IsListening) {
        try { $ctx = $listener.GetContext() } catch { break }
        $path = Join-Path $root ($ctx.Request.Url.AbsolutePath.TrimStart('/') -replace '/', '\')
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            $bytes = [IO.File]::ReadAllBytes($path)
            $ctx.Response.StatusCode = 200
        } else {
            $bytes = [Text.Encoding]::UTF8.GetBytes('{"message":"Not Found"}')
            $ctx.Response.StatusCode = 404
        }
        $ctx.Response.ContentLength64 = $bytes.Length
        $ctx.Response.OutputStream.Write($bytes, 0, $bytes.Length)
        $ctx.Response.Close()
    }
}).AddArgument($listener).AddArgument($root)
$handle = $ps.BeginInvoke()

$bin = Join-Path $work 'bin'
$env:LOW_API_BASE = "http://127.0.0.1:$port/api/releases"
$env:LOW_RELEASES_BASE = "http://127.0.0.1:$port/releases"
$env:LOW_INSTALL_DIR = $bin
$env:LOW_MODIFY_PATH = '0'
$shell = if ($PSVersionTable.PSEdition -eq 'Core') { 'pwsh' } else { 'powershell' }

function Run([string[]]$Arguments) {
    $out = & $shell -NoProfile -ExecutionPolicy Bypass -File $script @Arguments 2>&1 | Out-String
    return @{ Code = $LASTEXITCODE; Out = $out }
}

try {
    $env:LOW_VERSION = ''
    $r = Run @()
    Expect ($r.Code -eq 0) "fresh install exits 0: $($r.Out)"
    Expect (Test-Path (Join-Path $bin 'low.exe')) 'low.exe is installed'
    Expect ($r.Out -match 'Checked low-lite-v9.9.10-') "the zip is checked: $($r.Out)"
    Expect ($r.Out -match 'Run `low` to start') 'says how to start'

    $r = Run @('-Version', 'v9.9.9')
    Expect ($r.Code -eq 0) "update in place exits 0: $($r.Out)"
    Expect ($r.Out -match 'Updating LOW') 'says it updates'
    Expect (-not (Get-ChildItem $bin -Filter '.low-install-*')) 'no staged file is left'

    $sums = Join-Path $root 'releases\download\v9.9.10\SHA256SUMS'
    $good = Get-Content $sums
    Set-Content $sums ('0' * 64 + "  low-lite-v9.9.10-$target.zip")
    $before = (Get-FileHash (Join-Path $bin 'low.exe')).Hash
    $r = Run @()
    Expect ($r.Code -ne 0) 'a checksum mismatch fails'
    Expect ($r.Out -match 'does not match SHA256SUMS') "it says why: $($r.Out)"
    Expect ((Get-FileHash (Join-Path $bin 'low.exe')).Hash -eq $before) 'low.exe is unchanged'
    Set-Content $sums $good

    $r = Run @('-Version', 'v1.0.0')
    Expect ($r.Code -ne 0) 'a missing release fails'
    Expect ($r.Out -match 'There is no release v1.0.0') "it says why: $($r.Out)"

    Set-Content $sums '0000  other.zip'
    $r = Run @()
    Expect ($r.Out -match 'SHA256SUMS does not list it') "an unlisted zip is refused: $($r.Out)"
    Set-Content $sums $good

    $r = Run @('-Uninstall')
    Expect ($r.Code -eq 0) "uninstall exits 0: $($r.Out)"
    Expect (-not (Test-Path (Join-Path $bin 'low.exe'))) 'low.exe is removed'
} finally {
    $listener.Stop()
    $ps.Dispose()
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
    foreach ($v in 'LOW_API_BASE', 'LOW_RELEASES_BASE', 'LOW_INSTALL_DIR', 'LOW_MODIFY_PATH', 'LOW_VERSION') {
        Remove-Item "Env:$v" -ErrorAction SilentlyContinue
    }
}

Write-Host "$($script:pass) checks passed, $($script:fail) failed ($shell)"
if ($script:fail -gt 0) { exit 1 }
