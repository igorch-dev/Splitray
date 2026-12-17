[CmdletBinding()]
param([Parameter(Mandatory)][string]$SplitrayExe)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not $env:RUNNER_TEMP) {
    throw 'Run this smoke test only on an isolated GitHub Windows runner.'
}
if (Get-Process -Name Splitray -ErrorAction SilentlyContinue) {
    throw 'A Splitray process already exists; refusing to signal its window.'
}

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class SplitrayTraySmoke {
    private delegate void ShowProc(IntPtr hook, uint type, IntPtr hwnd,
                                  int obj, int child, uint thread, uint time);
    private delegate bool EnumProc(IntPtr hwnd, IntPtr param);
    [StructLayout(LayoutKind.Sequential)] private struct POINT { public int x, y; }
    [StructLayout(LayoutKind.Sequential)] private struct MSG {
        public IntPtr hwnd; public uint message; public UIntPtr wParam; public IntPtr lParam;
        public uint time; public POINT pt; public uint lPrivate;
    }
    [DllImport("user32.dll")] private static extern IntPtr SetWinEventHook(uint min, uint max,
        IntPtr module, ShowProc callback, uint process, uint thread, uint flags);
    [DllImport("user32.dll")] private static extern bool UnhookWinEvent(IntPtr hook);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindow(string className, string title);
    public static bool HasShellTray() { return FindWindow("Shell_TrayWnd", null) != IntPtr.Zero; }
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumProc callback, IntPtr param);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int max);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool PeekMessage(out MSG msg,IntPtr hwnd,uint min,uint max,uint flags);
    [DllImport("user32.dll")] private static extern IntPtr DispatchMessage(ref MSG msg);
    private const uint EVENT_OBJECT_SHOW = 0x8002;
    private static readonly HashSet<uint> Shown = new HashSet<uint>();
    private static readonly ShowProc Callback = OnShow;
    private static IntPtr hook;
    private static bool IsSplitray(IntPtr hwnd) {
        var title = new StringBuilder(32);
        return GetWindowText(hwnd, title, title.Capacity) != 0 && title.ToString() == "Splitray";
    }
    private static void OnShow(IntPtr unused, uint type, IntPtr hwnd, int obj, int child, uint thread, uint time) {
        uint pid;
        if (obj == 0 && child == 0 && hwnd != IntPtr.Zero && IsSplitray(hwnd) &&
            GetWindowThreadProcessId(hwnd, out pid) != 0) Shown.Add(pid);
    }
    public static void Begin() {
        Shown.Clear();
        hook = SetWinEventHook(EVENT_OBJECT_SHOW,EVENT_OBJECT_SHOW,IntPtr.Zero,Callback,0,0,0);
        if (hook == IntPtr.Zero) throw new InvalidOperationException("SetWinEventHook failed.");
    }
    public static void End() { if (hook != IntPtr.Zero) UnhookWinEvent(hook); hook = IntPtr.Zero; }
    public static bool ShowObserved(uint pid) {
        MSG msg;
        // Out-of-context WinEvents arrive on the thread that installed the hook.
        while (PeekMessage(out msg,IntPtr.Zero,0,0,1)) DispatchMessage(ref msg);
        return Shown.Contains(pid);
    }
    public static IntPtr FindMainWindow(uint pid) {
        IntPtr result = IntPtr.Zero;
        EnumWindows((hwnd, param) => {
            uint owner;
            if (GetWindowThreadProcessId(hwnd, out owner) != 0 && owner == pid && IsSplitray(hwnd)) {
                result = hwnd;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return result;
    }
}
'@

if (-not [Environment]::UserInteractive -or -not [SplitrayTraySmoke]::HasShellTray()) {
    Write-Host '::notice::Tray smoke skipped: no interactive Explorer notification area on this runner.'
    return
}

$fixture = Join-Path $env:RUNNER_TEMP ("splitray-tray-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path (Join-Path $fixture 'config') | Out-Null
$exe = Join-Path $fixture 'Splitray.exe'
Copy-Item -LiteralPath (Resolve-Path -LiteralPath $SplitrayExe).Path -Destination $exe
$statePath = Join-Path $fixture 'config\gui.json'
$dump = Start-Process -FilePath $exe -WorkingDirectory $fixture -ArgumentList '--dump-state' -WindowStyle Hidden -Wait -PassThru
if ($dump.ExitCode -ne 0) { throw "Splitray --dump-state exited $($dump.ExitCode)." }
$state = Get-Content -Raw -LiteralPath $statePath | ConvertFrom-Json
$state.settings.autostart = $false
$state.settings.vpn_on_start = $false
$state.settings.auto_update = $false
$state.settings.auto_install = $false

function Wait-Until([Diagnostics.Process]$App, [scriptblock]$Condition, [int]$Seconds, [string]$Failure) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($App.HasExited) { throw "Splitray exited prematurely: $($App.ExitCode)." }
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 75
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw $Failure
}

foreach ($minimized in @($true, $false)) {
    $state.settings.start_minimized = $minimized
    $state | ConvertTo-Json -Depth 20 | Set-Content -LiteralPath $statePath -Encoding utf8NoBOM
    $app = $null
    $stdoutPath = Join-Path $fixture "stdout-$minimized.txt"
    $stderrPath = Join-Path $fixture "stderr-$minimized.txt"
    [SplitrayTraySmoke]::Begin()
    try {
        # No shell visibility flag: eframe/Win32 must decide whether to show the window.
        $app = Start-Process -FilePath $exe -WorkingDirectory $fixture -ArgumentList '--no-elevate','--autostart' -RedirectStandardOutput $stdoutPath -RedirectStandardError $stderrPath -PassThru
        $id = [uint32]$app.Id
        Wait-Until $app {
            [void][SplitrayTraySmoke]::ShowObserved($id)
            [SplitrayTraySmoke]::FindMainWindow($id) -ne [IntPtr]::Zero
        } 25 'No Splitray eframe window was created.'
        if ($minimized) {
            $timer = [Diagnostics.Stopwatch]::StartNew()
            do {
                $hwnd = [SplitrayTraySmoke]::FindMainWindow($id)
                if ($app.HasExited -or $hwnd -eq [IntPtr]::Zero) { throw 'Splitray closed during tray startup.' }
                if ([SplitrayTraySmoke]::ShowObserved($id) -or [SplitrayTraySmoke]::IsWindowVisible($hwnd)) {
                    throw 'Start minimized produced a visible Splitray window.'
                }
                Start-Sleep -Milliseconds 75
            } until ($timer.Elapsed.TotalSeconds -ge 3)

            # The second-launch signal and tray Open both call show_window.
            $showEvent = [Threading.EventWaitHandle]::OpenExisting('Local\SplitrayShow')
            try { [void]$showEvent.Set() } finally { $showEvent.Dispose() }
        }
        Wait-Until $app {
            [void][SplitrayTraySmoke]::ShowObserved($id)
            [SplitrayTraySmoke]::IsWindowVisible([SplitrayTraySmoke]::FindMainWindow($id))
        } 12 "Splitray did not show its window (start_minimized=$minimized)."
        Write-Host "Splitray start_minimized=$minimized passed."
    } catch {
        foreach ($logPath in @($stderrPath, $stdoutPath)) {
            if (Test-Path -LiteralPath $logPath) {
                Write-Host "Splitray $(Split-Path -Leaf $logPath):"
                Get-Content -LiteralPath $logPath -Tail 30
            }
        }
        # The hosted runner's software OpenGL can be below egui's minimum.
        # The real Win32 tray-visibility test runs separately in cargo test.
        # Other initialization errors, a visible startup, and failures to reopen still fail CI.
        $stderr = if (Test-Path -LiteralPath $stderrPath) {
            ([string](Get-Content -LiteralPath $stderrPath -Raw)).Trim()
        } else { '' }
        if ($null -ne $app -and $app.HasExited -and $app.ExitCode -eq 1 -and
            -not [SplitrayTraySmoke]::ShowObserved($id) -and
            $stderr -match '^Error: OpenGL\(PainterError\("egui_glow requires opengl 2\.0\+\.\s*"\)\)$') {
            Write-Host '::notice::Full GUI smoke skipped: hosted runner lacks OpenGL 2.0+. Native Win32 tray test still required.'
            return
        }
        throw
    } finally {
        [SplitrayTraySmoke]::End()
        if ($null -ne $app -and -not $app.HasExited) {
            Stop-Process -InputObject $app -Force
            [void]$app.WaitForExit(5000)
        }
    }
}
