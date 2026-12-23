# Installs dz, the Dazzle compiler, from a GitHub release (Windows):
#
#     irm https://dazzle-lang.github.io/install.ps1 | iex
#
# Settings, all optional, read from the environment:
#   DAZZLE_HOME            where it goes (default %USERPROFILE%\.dazzle; dz ends up in its bin\).
#                          Other files in it are left alone, and one in the way stops the install
#   DAZZLE_VERSION         a release tag such as v0.1.0 (default: the latest)
#   DAZZLE_NO_MODIFY_PATH  set to 1 to leave the user's PATH alone
#
# Everything is in one function called on the last line, so a download cut short runs
# nothing at all.

# Moves the unpacked release $new, which is on the same drive, into $to. The files it puts there
# are listed in $to\.dazzle-files, and only what an earlier install listed is ever deleted: $to may
# hold other programs. A file in the way that is not an earlier install's stops it before anything
# has changed. An install older than the list is known by its bin\dz.exe: its files are replaced one
# by one, and what a release no longer has stays.
# The old files are renamed into $was, which Windows allows of a program that is running (VS Code
# runs `dz lsp`) where it refuses to delete it, and a file that cannot be replaced puts every one
# back, so there is a whole `dz` whatever happens (T-0853).
function Move-DazzleFiles($new, $to, $was) {
    $list = Join-Path $to '.dazzle-files'
    # .NET's, whose paths start with $new as it is written, in a short 8.3 form too.
    $files = @([IO.Directory]::GetFiles($new, '*', 'AllDirectories') |
            ForEach-Object { $_.Substring($new.Length).TrimStart('\') })
    $old = @()
    if (Test-Path -LiteralPath $list) { $old = @(Get-Content -LiteralPath $list) }
    if ((Test-Path -LiteralPath $list) -or -not (Test-Path -LiteralPath (Join-Path $to 'bin\dz.exe'))) {
        foreach ($f in $files) {
            $at = Join-Path $to $f
            if (($old -notcontains $f) -and (Test-Path -LiteralPath $at)) {
                throw "$at is not from an earlier install of dz, so it is left alone and nothing was installed; set DAZZLE_HOME to a folder of its own"
            }
        }
    }
    New-Item -ItemType Directory -Force -Path $to | Out-Null
    # Both, until it is done, so that one cut short is still known for what it is.
    Set-Content -LiteralPath $list -Value @($old + $files | Sort-Object -Unique)
    $away = @()
    $put = @()
    try {
        foreach ($f in @($files + $old | Sort-Object -Unique)) {
            $at = Join-Path $to $f
            if (Test-Path -LiteralPath $at) {
                $to_ = Join-Path $was $f
                New-Item -ItemType Directory -Force -Path (Split-Path -Parent $to_) | Out-Null
                Move-Item -LiteralPath $at -Destination $to_ -Force
                $away += $f
            }
        }
        foreach ($f in $files) {
            $at = Join-Path $to $f
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $at) | Out-Null
            Move-Item -LiteralPath (Join-Path $new $f) -Destination $at -Force
            $put += $f
        }
    } catch {
        foreach ($f in $put) { Remove-Item -Force -LiteralPath (Join-Path $to $f) }
        foreach ($f in $away) { Move-Item -LiteralPath (Join-Path $was $f) -Destination (Join-Path $to $f) -Force }
        if ($old) { Set-Content -LiteralPath $list -Value $old } else { Remove-Item -LiteralPath $list }
        throw "$_ (the dz that was there is back)"
    }
    Set-Content -LiteralPath $list -Value $files
}

# What `dz --version` says, or stops: a `dz` that does not run is never installed.
function Get-DazzleVersion($dz) {
    $said = $null
    try { $said = & $dz --version } catch { $why = "$_" }
    if ($said -and $LASTEXITCODE -eq 0) { return $said }
    if (-not $why) { $why = "it exited with $LASTEXITCODE" }
    throw "the dz of this release does not run here, so nothing was installed: $why"
}

function Install-Dazzle {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'   # the progress bar makes Invoke-WebRequest crawl
    $repo = 'https://github.com/dazzle-lang/Dazzle'

    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($arch -ne 'AMD64') {
        throw "no release for $arch Windows yet; build from source: https://dazzle-lang.github.io/start/install/#build-from-source"
    }
    $archive = 'dazzle-x86_64-windows.zip'
    $home_ = if ($env:DAZZLE_HOME) { $env:DAZZLE_HOME } else { Join-Path $env:USERPROFILE '.dazzle' }
    $base = if ($env:DAZZLE_VERSION) {
        "$repo/releases/download/$env:DAZZLE_VERSION"
    } else {
        "$repo/releases/latest/download"
    }

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("dazzle-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $tmp | Out-Null
    # Unpacked where it goes, on the same drive, so that each file is put in place by a rename.
    $stage = Join-Path $home_ (".dazzle-new-" + [Guid]::NewGuid())
    $made = -not (Test-Path -LiteralPath $home_)
    try {
        $version = if ($env:DAZZLE_VERSION) { $env:DAZZLE_VERSION } else { 'latest release' }
        Write-Host "downloading $archive ($version)"
        Invoke-WebRequest -UseBasicParsing "$base/$archive" -OutFile (Join-Path $tmp $archive)
        Invoke-WebRequest -UseBasicParsing "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS')
        $want = (Get-Content (Join-Path $tmp 'SHA256SUMS') |
                Where-Object { $_ -match " $([regex]::Escape($archive))$" }) -replace ' .*', ''
        $got = (Get-FileHash (Join-Path $tmp $archive) -Algorithm SHA256).Hash.ToLower()
        if ($want -ne $got) { throw "$archive does not match its checksum; try again" }

        # What an upgrade could not delete, since it was running then.
        Get-ChildItem -LiteralPath $home_ -Filter '.dazzle-new-*' -Force -ErrorAction SilentlyContinue |
            Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force -Path $stage | Out-Null
        Expand-Archive (Join-Path $tmp $archive) -DestinationPath $stage
        $new = Join-Path $stage 'dazzle-x86_64-windows'
        $installed = Get-DazzleVersion (Join-Path $new 'bin\dz.exe')
        Move-DazzleFiles $new $home_ (Join-Path $stage 'was')
    } finally {
        Remove-Item -Recurse -Force $tmp, $stage -ErrorAction SilentlyContinue
        if ($made -and (Test-Path -LiteralPath $home_) -and -not (Get-ChildItem -LiteralPath $home_ -Force)) {
            Remove-Item -LiteralPath $home_
        }
    }

    $bin = Join-Path $home_ 'bin'
    Write-Host "installed $installed in $home_"

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $onPath = ($userPath -split ';') -contains $bin
    if (-not $onPath) {
        if ($env:DAZZLE_NO_MODIFY_PATH -eq '1') {
            Write-Host ""
            Write-Host "dz is not on your PATH. Add $bin to it."
        } else {
            $new = if ($userPath) { "$bin;$userPath" } else { $bin }
            [Environment]::SetEnvironmentVariable('Path', $new, 'User')
            $env:Path = "$bin;$env:Path"
            Write-Host "added $bin to your PATH; open a new terminal for other windows to see it"
        }
    }

    # dz writes C and has a C compiler build it. A release brings one, TCC, for debug builds, so
    # only an optimised one needs another. Say so now rather than at the first.
    $cc = 'cc', 'clang', 'gcc' | Where-Object { Get-Command $_ -ErrorAction SilentlyContinue }
    $vs = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not $cc -and -not (Test-Path -LiteralPath $vs)) {
        Write-Host ""
        Write-Host "dz brings a C compiler for debug builds. An optimised build (--release) needs another,"
        Write-Host "such as LLVM's clang:"
        Write-Host "    winget install LLVM.LLVM"
        Write-Host "which uses the Visual Studio Build Tools' C library:"
        Write-Host "    winget install Microsoft.VisualStudio.2022.BuildTools --override `"--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive`""
    }

    Write-Host ""
    Write-Host "Start a project:  dz new hello; cd hello; dz run"
}

Install-Dazzle
