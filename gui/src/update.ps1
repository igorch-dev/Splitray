$ErrorActionPreference = 'Stop'
$restart = $false
$backup = $null
$restoreFailed = $false
$downloadLock = $null
try {
    $old = Get-Process -Id $parentId -ErrorAction SilentlyContinue
    if ($old -and -not $old.WaitForExit(30000)) {
        throw 'Close Splitray before installing the update.'
    }
    $restart = $true
    # Keep a read handle that denies writers and renames while verifying and
    # consuming the downloaded asset.
    $downloadLock = [IO.File]::Open($package, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    if ((Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash -ne $sha256) {
        throw 'The downloaded file no longer matches GitHub.'
    }

    if (-not $portable) {
        # The installer owns the uninstall confirmation; do not skip it.
        # Restart manager must not launch another copy alongside this helper.
        $setupArguments = '/NORESTART /NORESTARTAPPLICATIONS /SPLITRAYFROMAPP=1 /RESTARTEXITCODE=3010 /DIR="' + $root.TrimEnd('\') + '"'
        $setup = Start-Process -FilePath $package -ArgumentList $setupArguments -Wait -PassThru
        if ($setup.ExitCode -eq 3010) {
            $restart = $false
            throw 'The Splitray update requires a Windows restart.'
        }
        if ($setup.ExitCode -ne 0) {
            # No success claim; only relaunch if the previous executable is available.
            if ($setup.ExitCode -notin 2, 5) { throw ('Installer exit code: ' + $setup.ExitCode) }
        }
        # The installer skips its optional launch when started by this helper.
    } else {
        $stage = Join-Path $work 'stage'
        Expand-Archive -LiteralPath $package -DestinationPath $stage
        $source = Join-Path $stage 'Splitray'
        $names = @('app','README.md','LICENSE','Noto-OFL.txt','splitray.ico','Splitray.exe')
        $required = @('app\xray.exe','app\wintun.dll','app\geoip.dat','app\geosite.dat','Splitray.exe')
        foreach ($name in $required) {
            $file = Get-Item -LiteralPath (Join-Path $source $name)
            if ($file.PSIsContainer -or $file.Length -eq 0) { throw ('Incomplete archive: ' + $name) }
        }
        foreach ($name in $names) {
            $null = Get-Item -LiteralPath (Join-Path $source $name)
        }
        # Only publisher-owned entries move. The user's config and portable marker
        # stay untouched. Keep renamed originals on the same volume for rollback.
        $backup = Join-Path $root ('.splitray-backup-' + [Guid]::NewGuid().ToString('N'))
        $null = New-Item -ItemType Directory -Path $backup
        $moved = [Collections.Generic.List[string]]::new()
        $placed = [Collections.Generic.List[string]]::new()
        try {
            foreach ($name in $names) {
                $destination = Join-Path $root $name
                if (Test-Path -LiteralPath $destination) {
                    Move-Item -LiteralPath $destination -Destination (Join-Path $backup $name)
                    $moved.Add($name)
                }
                $placed.Add($name)
                Copy-Item -LiteralPath (Join-Path $source $name) -Destination $destination -Recurse
            }
        } catch {
            $cause = $_
            foreach ($name in $placed) {
                $destination = Join-Path $root $name
                try { if (Test-Path -LiteralPath $destination) { Remove-Item -LiteralPath $destination -Recurse -Force } }
                catch { $restoreFailed = $true }
            }
            foreach ($name in $moved) {
                try { Move-Item -LiteralPath (Join-Path $backup $name) -Destination (Join-Path $root $name) }
                catch { $restoreFailed = $true }
            }
            if ($restoreFailed) {
                $restart = $false
                throw ('Automatic rollback was incomplete. Original files are in: ' + $backup)
            }
            throw $cause
        }
    }
} catch {
    try {
        $null = (New-Object -ComObject WScript.Shell).Popup($_.Exception.Message, 0, 'Splitray', 16)
    } catch {}
} finally {
    if ($downloadLock) { $downloadLock.Dispose() }
    if ($backup -and -not $restoreFailed) {
        Remove-Item -LiteralPath $backup -Recurse -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    if ($restart -and (Test-Path -LiteralPath $exe -PathType Leaf)) {
        Start-Process -FilePath $exe -WorkingDirectory $root
    }
}
