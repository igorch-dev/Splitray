param([Parameter(Mandatory=$true)][string]$SetupPath)
$ErrorActionPreference = 'Stop'
# GitHub-hosted disposable Windows runner only, never on a user's workstation.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not $env:RUNNER_TEMP) {
    throw 'Installer smoke test is restricted to GitHub-hosted runners.'
}
$setup = (Resolve-Path -LiteralPath $SetupPath).Path
$scratch = Join-Path $env:RUNNER_TEMP ('splitray-installer-smoke-' + [guid]::NewGuid().ToString('N'))
$dir = Join-Path $scratch 'install'
$reg = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{B6F3C1E2-7A4D-4E8B-9C1F-2D5A8E7B3C41}_is1'
if ((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $dir)) {
    throw 'Expected a clean runner.'
}
$null = New-Item -ItemType Directory -Path $scratch

function Invoke-SmokeProcess([string]$File, [string]$Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru -WindowStyle Hidden
    try {
        if (!$process.WaitForExit(30000)) {
            $process.Kill()
            throw "Installer smoke process timed out: $File"
        }
        return $process.ExitCode
    } finally { $process.Dispose() }
}

# Exercise the real compiled Setup executable. An exit code by itself is not
# sufficient: we need the policy rejection marker and no filesystem/ARP change.
foreach ($mode in @('SILENT','VERYSILENT')) {
    $log = Join-Path $scratch "$mode.log"
    $arguments = "/$mode /SUPPRESSMSGBOXES /NORESTART /DIR=`"$dir`" /LOG=`"$log`""
    $exitCode = Invoke-SmokeProcess $setup $arguments
    if ($exitCode -ne 1 -or
        !(Test-Path -LiteralPath $log -PathType Leaf) -or
        !(Select-String -LiteralPath $log -Pattern 'Splitray: unattended installation refused' -Quiet)) {
        throw "$mode did not reach explicit installer refusal (exit $exitCode)."
    }
    if ((Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath $dir)) {
        throw "$mode installer refusal left registry or installation files."
    }
    Write-Host "$mode was refused before installation."
}
