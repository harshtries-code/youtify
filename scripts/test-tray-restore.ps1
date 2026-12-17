# Exercise Close to tray in an isolated, muted offscreen profile.
param([Parameter(Mandatory)][string] $Executable)
$ErrorActionPreference = 'Stop'
if (!('YoutifyTrayCheck' -as [type])) { Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class YoutifyTrayCheck {
    public delegate bool Walker(IntPtr w, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(Walker callback, IntPtr param);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint id);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr w, out Box r);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr w, uint message, IntPtr wp, IntPtr lp);
    struct Box { public int Left, Top, Width, Height; }
    public static IntPtr Visible(uint pid) {
        IntPtr main = IntPtr.Zero;
        EnumWindows((w,p) => {
            uint id;
            Box r;
            GetWindowThreadProcessId(w,out id);
            if(id==pid && IsWindowVisible(w) && GetClientRect(w,out r) && r.Width>500 && r.Height>300) main=w;
            return true;
        },IntPtr.Zero);
        return main;
    }
    public static bool Close(uint pid) {
        IntPtr w=Visible(pid);
        return w!=IntPtr.Zero && PostMessage(w,0x10,IntPtr.Zero,IntPtr.Zero);
    }
}
'@
}
$run = (New-Item -ItemType Directory -Path (Join-Path $PSScriptRoot ("../target/tour-ytm-dark-" + [guid]::NewGuid().ToString('N')))).FullName
Write-Output $run
@{close_to_tray='1';active_service='ytm';language='en-US';volume='0'} | ConvertTo-Json -Compress |
    Set-Content -LiteralPath (Join-Path $run 'app.ron') -Encoding ASCII -NoNewline
$info = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).Path)
$info.UseShellExecute = $false
$info.WindowStyle = 'Hidden'
$info.EnvironmentVariables['YOUTIFY_DATA_DIR'] = $run
$info.EnvironmentVariables['YTM_SCRIPT_DIR'] = $run
$info.EnvironmentVariables['YTM_LOG'] = Join-Path $run 'trace.log'
$info.EnvironmentVariables['YTM_SCRIPT'] = '3:s:before;13:s:after;17:q'
$info.EnvironmentVariables['YTM_BACKGROUND'] = '1'
$info.EnvironmentVariables['YTM_MUTE'] = '1'
$first = [Diagnostics.Process]::Start($info)
Start-Sleep -Seconds 5
if ($first.HasExited -or ![YoutifyTrayCheck]::Close($first.Id)) { throw 'No main window for this profile.' }
Start-Sleep -Seconds 2
if ($first.HasExited -or [YoutifyTrayCheck]::Visible($first.Id) -ne [intptr]::Zero) { throw 'Close did not hide the original process.' }
$second = [Diagnostics.Process]::Start($info)
if (!$second.WaitForExit(4000) -or $second.ExitCode -ne 0) { throw 'Second launch did not hand off.' }
Start-Sleep -Seconds 2
if ($first.HasExited -or [YoutifyTrayCheck]::Visible($first.Id) -eq [intptr]::Zero) { throw 'Original window did not return.' }
if (!$first.WaitForExit(20000) -or $first.ExitCode -ne 0) { throw 'Scripted quit failed.' }
foreach ($frame in 'before','after') {
    if (!(Test-Path -LiteralPath (Join-Path $run "$frame.png"))) { throw "Missing $frame frame." }
}
Write-Output "PASS. Close hid PID $($first.Id), relaunch restored it and timed quit exited normally."
