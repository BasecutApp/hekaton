# Install or update Hekaton on Windows from a GitHub release. No Rust, no build. In PowerShell:
#
#   irm https://github.com/basecutapp/hekaton/releases/latest/download/install-windows.ps1 | iex
#
# It downloads hekaton-windows-x64.zip, checks it against SHA256SUMS.txt (and against
# $env:HEKATON_SHA256 when you set it to the hash published in the README), unpacks it into
# %LOCALAPPDATA%\Programs\Hekaton, puts that folder on your PATH, and registers the MCP server with
# Claude Code when the `claude` command is there. $env:HEKATON_VERSION = 'v0.5.1' picks a release
# (default: the latest). hekaton.exe starts hekatond.exe (the daemon, no console window) from the
# same folder when it is first needed, so there is nothing else to set up.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = 'basecutapp/hekaton'
$version = if ($env:HEKATON_VERSION) { $env:HEKATON_VERSION } else { 'latest' }
$base = if ($version -eq 'latest') { "https://github.com/$repo/releases/latest/download" }
        else { "https://github.com/$repo/releases/download/$version" }
$dest = Join-Path $env:LOCALAPPDATA 'Programs\Hekaton'
$work = Join-Path ([IO.Path]::GetTempPath()) ("hekaton-install-" + [guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null

try {
    Write-Host "==> Downloading Hekaton ($version)"
    $zip = Join-Path $work 'hekaton-windows-x64.zip'
    Invoke-WebRequest "$base/hekaton-windows-x64.zip" -OutFile $zip -UseBasicParsing
    # Saved to a file and read as text: GitHub serves release assets as bytes, not a string.
    $sumsFile = Join-Path $work 'SHA256SUMS.txt'
    Invoke-WebRequest "$base/SHA256SUMS.txt" -OutFile $sumsFile -UseBasicParsing

    Write-Host '==> Checking the download'
    $line = Get-Content $sumsFile | Where-Object { $_ -match '\shekaton-windows-x64\.zip\s*$' } | Select-Object -First 1
    $want = if ($line) { ($line.Trim() -split '\s+')[0] } else { '' }
    $got = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    if (-not $want -or $want.Trim().ToLower() -ne $got) {
        throw 'The download does not match SHA256SUMS.txt; nothing was installed.'
    }
    # SHA256SUMS.txt comes from the same release as the zip, so it only catches a broken download.
    # The README publishes each release's hash separately; HEKATON_SHA256 checks against that one.
    if ($env:HEKATON_SHA256) {
        if ($env:HEKATON_SHA256.Trim().ToLower() -ne $got) {
            throw 'The download does not match HEKATON_SHA256; nothing was installed.'
        }
        Write-Host '==> The download matches HEKATON_SHA256'
    } else {
        Write-Host "==> SHA-256 of the download: $got"
        Write-Host '    Compare it with the hash for this release in the README before you use it.'
    }

    $exe = Join-Path $dest 'hekaton.exe'
    if (Test-Path $exe) {
        Write-Host '==> Stopping the running Hekaton daemon for the update'
        & $exe stop 2>&1 | Out-Null
        Start-Sleep -Seconds 1
    }
    New-Item -ItemType Directory -Force $dest | Out-Null
    Expand-Archive -Path $zip -DestinationPath $dest -Force
    # 0.5.0: the Windows "downloaded from the internet" mark is no longer removed. The program is not
    # code-signed yet, so Windows may warn the first time you start hekaton.exe yourself.

    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (($path -split ';') -contains $dest)) {
        [Environment]::SetEnvironmentVariable('Path', ($path.TrimEnd(';') + ";$dest").TrimStart(';'), 'User')
        Write-Host "==> Added $dest to your PATH (new terminals pick it up)"
    }

    if (Get-Command claude -ErrorAction SilentlyContinue) {
        Write-Host '==> Registering Hekaton with Claude Code'
        & claude mcp remove hekaton -s user 2>&1 | Out-Null
        & claude mcp add -s user hekaton -- $exe mcp
    }

    Write-Host ''
    Write-Host "Hekaton is installed: $exe"
    Write-Host ''
    Write-Host 'Still to do, once:'
    Write-Host "  1. Read and accept the safety notice:   & `"$exe`" acknowledge"
    Write-Host "  2. Any other MCP client: add this server   { `"command`": `"$($exe -replace '\\', '\\')`", `"args`": [`"mcp`"] }"
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
