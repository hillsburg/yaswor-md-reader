param(
    [string]$Exe = "$PSScriptRoot\..\target\release\yaswor-md-reader.exe",
    [ValidateRange(1,30)][int]$Runs = 5
)
$ErrorActionPreference = "Stop"
$path = (Resolve-Path -LiteralPath $Exe).Path
$dir = [IO.Directory]::CreateDirectory("$PSScriptRoot\..\target\benchmark").FullName
if (!('ReaderBench' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ReaderBench {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll")]
    static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l,
        uint flags, uint timeout, out IntPtr result);
    public static IntPtr Window(int id) {
        IntPtr h = IntPtr.Zero;
        while ((h = FindWindowExW(IntPtr.Zero, h, "YasworMdReader", null)) != IntPtr.Zero) {
            int pid;
            GetWindowThreadProcessId(h, out pid);
            if (pid == id) return h;
        }
        throw new Exception("Reader window not found");
    }
    public static void Send(IntPtr h, uint msg, int key) {
        IntPtr result;
        if (SendMessageTimeoutW(h, msg, (IntPtr)key, IntPtr.Zero, 2, 15000, out result) == IntPtr.Zero)
            throw new Exception("Reader stopped responding");
    }
}
'@
}
$chunk = '## Station 07\n\nA **bold** note and [link](sample.md). Wind speed is 12 knots, visibility good. The next observation is scheduled at noon.\n\n- first item\n- second item\n\n'.Replace('\n', [string][char]10)
$size = 10 * 1024 * 1024
$doc = ($chunk * [Math]::Ceiling($size / $chunk.Length)).Substring(0, $size)
[IO.File]::WriteAllText("$dir\mixed.md", $doc, [Text.UTF8Encoding]::new($false))
foreach ($file in @('', 'mixed.md')) {
    for ($i = 1; $i -le $Runs; $i++) {
        $info = [Diagnostics.ProcessStartInfo]::new($path, $file)
        $info.WorkingDirectory = $dir
        $info.UseShellExecute = $false
        $info.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
        $info.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $dir ([guid]::NewGuid().ToString())
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $reader = [Diagnostics.Process]::Start($info)
        try {
            if (!$reader.WaitForInputIdle(15000)) { throw "Startup timeout" }
            $h = [ReaderBench]::Window($reader.Id)
            [ReaderBench]::Send($h, 15, 0) # WM_PAINT
            $open = $clock.Elapsed.TotalMilliseconds
            Start-Sleep -Milliseconds 200
            $reader.Refresh()
            $bytes = $reader.PrivateMemorySize64
            $working = $reader.WorkingSet64
            $scroll = 0
            if ($file) {
                $clock.Restart()
                for ($page = 0; $page -lt 30; $page++) {
                    [ReaderBench]::Send($h, 256, 34) # VK_NEXT
                    [ReaderBench]::Send($h, 15, 0)
                }
                $scroll = $clock.Elapsed.TotalMilliseconds / 30
                [ReaderBench]::Send($h, 256, 36) # VK_HOME
            }
            [ReaderBench]::Send($h, 16, 0)
            [void]$reader.WaitForExit(3000)
            [pscustomobject]@{
                Document = if ($file) { '10 MiB' } else { 'Empty' }
                Run = $i
                OpenMs = [Math]::Round($open, 1)
                PrivateMiB = [Math]::Round($bytes / 1MB, 1)
                WorkingMiB = [Math]::Round($working / 1MB, 1)
                PageMs = [Math]::Round($scroll, 2)
            }
        } finally {
            if (!$reader.HasExited) { $reader.Kill() }
            $reader.Dispose()
        }
    }
}
