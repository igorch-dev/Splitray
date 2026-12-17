param([Parameter(Mandatory=$true)][string]$SetupPath)
$ErrorActionPreference = 'Stop'
# GitHub-hosted disposable Windows runner only, never on a user's workstation.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Installer smoke test is restricted to GitHub-hosted runners.'
}
$setup = (Resolve-Path -LiteralPath $SetupPath).Path
$dir = Join-Path $env:RUNNER_TEMP 'splitray-installer-smoke'
$reg = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{B6F3C1E2-7A4D-4E8B-9C1F-2D5A8E7B3C41}_is1'
if ((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $dir)) {
    throw 'Expected a clean runner.'
}
$setupArgs = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR="' + $dir + '"'
function Invoke-SmokeProcess([string]$File, [string]$Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru -WindowStyle Hidden
    try {
        if (!$process.WaitForExit(90000)) {
            $process.Kill()
            throw "Installer smoke process timed out: $File"
        }
        return $process.ExitCode
    } finally { $process.Dispose() }
}
$uninstaller = $null
try {
    $fresh = Invoke-SmokeProcess $setup $setupArgs
    if ($fresh -ne 0) { throw "Fresh installation failed: $fresh" }
    $registered = Get-ItemProperty -LiteralPath $reg
    $uninstaller = [string]$registered.UninstallString -replace '^"|"$', ''
    if ((Split-Path -Parent $uninstaller) -ne $dir -or !(Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
        throw 'Fresh installation did not register the expected Inno uninstaller.'
    }
    $exe = Join-Path $dir 'Splitray.exe'
    $installed = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    if ($installed -ne (Get-FileHash -LiteralPath 'build\Splitray\Splitray.exe' -Algorithm SHA256).Hash) {
        throw 'Installed executable hash differs from the packaged app.'
    }
    $config = Join-Path $dir 'config'
    $null = New-Item -ItemType Directory -Path $config -Force
    $marker = Join-Path $config 'smoke-test.txt'
    Set-Content -LiteralPath $marker 'settings preserved'
    $repeated = Invoke-SmokeProcess $setup $setupArgs
    if ($repeated -eq 0) { throw 'Silent setup replaced an installation without user confirmation.' }
    if ((Get-ItemProperty -LiteralPath $reg).UninstallString -ne $registered.UninstallString -or
        (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $installed -or
        (Get-Content -LiteralPath $marker -Raw).Trim() -ne 'settings preserved') {
        throw 'Declined reinstall modified the existing installation.'
    }
} finally {
    if ($uninstaller -and (Split-Path -Parent $uninstaller) -eq $dir -and (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
        $remove = Invoke-SmokeProcess $uninstaller '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
        if ($remove -ne 0 -or (Test-Path -LiteralPath $reg)) { throw 'Smoke installation was not removed.' }
    }
}
