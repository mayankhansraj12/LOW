# Install LOW's terminal command, `low`, on Windows (PowerShell 5.1 or 7):
#
#   irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1 | iex
#
# It downloads the `low-lite` .zip of a release for Windows x64 and the release's
# SHA256SUMS, checks the .zip's SHA-256 against it, puts low.exe in
# %LOCALAPPDATA%\Programs\low and adds that folder to your user PATH (HKCU only; no
# administrator). LOW's settings and sessions are never touched. docs/install.md says more.
#
# With options, save it first:  .\install.ps1 [-Version v0.2.0] [-Uninstall]
# or:  & ([scriptblock]::Create((irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1))) -Version v0.2.0
#
# Environment: LOW_VERSION (the release, default the latest), LOW_INSTALL_DIR (another
# folder), LOW_MODIFY_PATH=0 (leave the user PATH alone); LOW_API_BASE and
# LOW_RELEASES_BASE (another releases API and download address, for tests and mirrors).

param(
    [string]$Version = $env:LOW_VERSION,
    [switch]$Uninstall,
    [switch]$Help
)

# `irm | iex` runs this in the user's own session: settings below stay inside functions.

function Install-Low {
    param([string]$Version, [bool]$Uninstall)
    $ErrorActionPreference = 'Stop'
    Set-StrictMode -Version 2

    $repo = 'mayankhansraj12/LOW'
    $apiBase = if ($env:LOW_API_BASE) { $env:LOW_API_BASE.TrimEnd('/') } else { "https://api.github.com/repos/$repo/releases" }
    $releasesBase = if ($env:LOW_RELEASES_BASE) { $env:LOW_RELEASES_BASE.TrimEnd('/') } else { "https://github.com/$repo/releases" }
    $dir = if ($env:LOW_INSTALL_DIR) { $env:LOW_INSTALL_DIR.TrimEnd('\') } else { Join-Path $env:LOCALAPPDATA 'Programs\low' }
    $target = 'x86_64-pc-windows-msvc'
    $exe = Join-Path $dir 'low.exe'

    if ($Uninstall) {
        if (Test-Path -LiteralPath (Join-Path $dir 'uninstall.exe')) {
            throw "LOW in $dir was installed with LOW's Windows installer: remove it in Settings > Apps instead."
        }
        $removed = $false
        foreach ($name in @('low.exe', 'low.exe.old')) {
            $p = Join-Path $dir $name
            if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force; $removed = $true }
        }
        if ($env:LOW_MODIFY_PATH -ne '0') { Set-UserPath -Dir $dir -Remove }
        if ((Test-Path -LiteralPath $dir) -and -not (Get-ChildItem -LiteralPath $dir -Force)) {
            Remove-Item -LiteralPath $dir -Force
        }
        if ($removed) { Write-Host "Removed low from $dir and took the folder off your user PATH." }
        else { Write-Host "LOW is not installed in $dir; nothing was removed." }
        Write-Host "Your settings and sessions stay; remove them yourself if you want: %APPDATA%\low, %LOCALAPPDATA%\low."
        return
    }

    # Windows on Arm runs the x64 build; 32-bit Windows has no release.
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'LOW has no release for 32-bit Windows; build it from source (docs/install.md).'
    }
    if (Test-Path -LiteralPath (Join-Path $dir 'uninstall.exe')) {
        throw "LOW in $dir was installed with LOW's Windows installer: run the new LOW-<version>-windows-x64-setup.exe instead."
    }

    # TLS 1.2 for Windows PowerShell 5.1, which may default to older protocols.
    try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch { }
    $headers = @{ 'User-Agent' = 'low-install' }

    $tag = Resolve-Tag -Version $Version -ApiBase $apiBase -ReleasesBase $releasesBase -Headers $headers -Repo $repo
    $name = "low-lite-$tag-$target.zip"
    $stage = "low-lite-$tag-$target"
    $base = "$releasesBase/download/$tag"

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("low-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    $staged = $null
    try {
        if (Test-Path -LiteralPath $exe) { Write-Host "Updating LOW in $dir to $tag..." }
        else { Write-Host "Installing LOW $tag in $dir..." }

        $sumsFile = Join-Path $tmp 'SHA256SUMS'
        $code = Get-File -Url "$base/SHA256SUMS" -OutFile $sumsFile -Headers $headers
        if ($code -eq 404) { throw "There is no release $tag (no SHA256SUMS at $base); see https://github.com/$repo/releases" }
        if ($code -ne 200) { throw "Could not download SHA256SUMS of $tag (HTTP $code)." }
        $want = $null
        foreach ($line in Get-Content -LiteralPath $sumsFile) {
            $parts = $line.Trim() -split '\s+', 2
            if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $name) { $want = $parts[0].ToLowerInvariant(); break }
        }
        if (-not $want) { throw "Release $tag has no $name for Windows (SHA256SUMS does not list it)." }

        $zip = Join-Path $tmp $name
        $code = Get-File -Url "$base/$name" -OutFile $zip -Headers $headers
        if ($code -eq 404) { throw "Release $tag has no $name (404)." }
        if ($code -ne 200) { throw "Could not download $name (HTTP $code)." }
        $got = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($got -ne $want) { throw "$name does not match SHA256SUMS (expected $want, got $got); nothing was installed." }
        Write-Host "Checked $name against SHA256SUMS."

        $unpacked = Join-Path $tmp 'x'
        Expand-Archive -LiteralPath $zip -DestinationPath $unpacked -Force
        $new = Join-Path $unpacked "$stage\low.exe"
        if (-not (Test-Path -LiteralPath $new)) { throw "$name has no $stage\low.exe." }

        New-Item -ItemType Directory -Path $dir -Force | Out-Null
        # Written beside the old one, tried, then renamed into place. A running low.exe
        # cannot be replaced but can be renamed: it moves aside to low.exe.old first.
        $staged = Join-Path $dir ".low-install-$PID.exe"
        Copy-Item -LiteralPath $new -Destination $staged -Force
        & $staged --version *> $null
        if ($LASTEXITCODE -ne 0) { throw 'The downloaded low.exe does not run on this computer; nothing was installed.' }
        $old = "$exe.old"
        if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue }
        if (Test-Path -LiteralPath $exe) { Move-Item -LiteralPath $exe -Destination $old -Force }
        Move-Item -LiteralPath $staged -Destination $exe -Force
        $staged = $null
    } finally {
        if ($staged -and (Test-Path -LiteralPath $staged)) { Remove-Item -LiteralPath $staged -Force }
        Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    $userPath = [string][Environment]::GetEnvironmentVariable('Path', 'User')
    $onPath = @(($userPath -split ';') | Where-Object { $_ -and ($_.TrimEnd('\') -ieq $dir) }).Count -gt 0
    if ($env:LOW_MODIFY_PATH -eq '0') {
        if (-not $onPath) { Write-Host "$dir is not on your PATH (LOW_MODIFY_PATH=0): add it yourself to run ``low`` by name." }
    } elseif (-not $onPath) {
        Set-UserPath -Dir $dir
        Write-Host "Added $dir to your user PATH; open a new terminal to use it."
    }
    if (-not (@(($env:Path -split ';') | Where-Object { $_ -and ($_.TrimEnd('\') -ieq $dir) }).Count -gt 0)) {
        $env:Path = "$dir;$env:Path"
    }
    & $exe --version
    Write-Host 'Run `low` to start.'
}

# Add $Dir to the user's PATH (HKCU\Environment), or take it off with -Remove. The value
# keeps its type and its %VARIABLES%; other entries stay as they are.
function Set-UserPath {
    param([string]$Dir, [switch]$Remove)
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
        $old = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $want = $Dir.TrimEnd('\')
        $parts = @($old -split ';' | Where-Object { $_ -and ($_.TrimEnd('\') -ne $want) })
        if (-not $Remove) { $parts += $want }
        $new = $parts -join ';'
        if ($new -ne $old) {
            $key.SetValue('Path', $new, [Microsoft.Win32.RegistryValueKind]::ExpandString)
            # Tell running programs (Explorer, new terminals) that the environment changed.
            [Environment]::SetEnvironmentVariable('LOW_INSTALL_PATH_CHANGED', '1', 'User')
            [Environment]::SetEnvironmentVariable('LOW_INSTALL_PATH_CHANGED', $null, 'User')
        }
    } finally {
        $key.Close()
    }
}

# Download $Url to $OutFile; the HTTP status (0 when nothing answered: no network).
function Get-File {
    param([string]$Url, [string]$OutFile, [hashtable]$Headers)
    $old = $ProgressPreference
    $ProgressPreference = 'SilentlyContinue'   # Windows PowerShell 5.1 is slow with it.
    try {
        Invoke-WebRequest -Uri $Url -OutFile $OutFile -Headers $Headers -UseBasicParsing
        return 200
    } catch {
        $resp = $null
        if ($_.Exception.PSObject.Properties['Response']) { $resp = $_.Exception.Response }
        if ($resp) { return [int]$resp.StatusCode }
        return 0
    } finally {
        $ProgressPreference = $old
    }
}

function Resolve-Tag {
    param([string]$Version, [string]$ApiBase, [string]$ReleasesBase, [hashtable]$Headers, [string]$Repo)
    if ($Version -and $Version -ne 'latest') {
        if ($Version.StartsWith('v')) { return $Version } else { return "v$Version" }
    }
    $apiCode = 0
    try {
        $r = Invoke-RestMethod -Uri "$ApiBase/latest" -Headers $Headers -UseBasicParsing
        if ($r -and $r.PSObject.Properties['tag_name'] -and $r.tag_name) { return [string]$r.tag_name }
        $apiCode = 200
    } catch {
        if ($_.Exception.PSObject.Properties['Response'] -and $_.Exception.Response) {
            $apiCode = [int]$_.Exception.Response.StatusCode
        }
    }
    # GitHub's API allows 60 requests an hour without a token; the releases page's
    # `latest` redirects to the latest tag without a limit.
    $location = $null
    try {
        $req = [Net.HttpWebRequest]::Create("$ReleasesBase/latest")
        $req.AllowAutoRedirect = $false
        $req.UserAgent = 'low-install'
        $resp = $req.GetResponse()
        $location = $resp.Headers['Location']
        $resp.Close()
    } catch {
        if ($_.Exception.InnerException -and $_.Exception.InnerException.PSObject.Properties['Response'] -and $_.Exception.InnerException.Response) {
            $location = $_.Exception.InnerException.Response.Headers['Location']
        }
    }
    if ($location -and $location -match '/tag/([^/?#]+)') { return $Matches[1] }
    if ($apiCode -eq 0 -and -not $location) {
        throw "Could not reach $ApiBase (check your network, or your proxy settings)."
    }
    if ($apiCode -eq 403 -or $apiCode -eq 429) {
        throw "GitHub's API limit was reached and the releases page named no release; try again later, or choose one with -Version vX.Y.Z."
    }
    throw "LOW has no published release yet; see https://github.com/$Repo/releases, or build it from source (docs/install.md)."
}

if ($Help) {
    Write-Host @'
Install LOW's terminal command, `low`, for Windows x64.

  -Version VERSION  install this release (e.g. v0.2.0) instead of the latest
  -Uninstall        remove low.exe and take its folder off your user PATH;
                    settings and sessions stay

Environment: LOW_VERSION, LOW_INSTALL_DIR. See docs/install.md.
'@
    return
}

try {
    Install-Low -Version $Version -Uninstall $Uninstall.IsPresent
} catch {
    Write-Host "low install: $($_.Exception.Message)" -ForegroundColor Red
    # Run as a file: exit with 1. Under `irm | iex`, `exit` would close the user's window.
    if ($PSCommandPath) { exit 1 }
}
