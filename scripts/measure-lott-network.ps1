<#
Records TCP connections for one running LoTT process and its descendants.
Use synthetic audio and perform playback, transcription, editing and saving manually.
Polling can miss short connections and does not observe UDP/DNS or packet contents.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][int]$LottProcessId,
    [Parameter(Mandatory = $true)][string]$OutputFile,
    [ValidateRange(600, 86400)][int]$DurationSeconds = 600
)
$ErrorActionPreference = 'Stop'
$root = Get-Process -Id $LottProcessId
if ($root.ProcessName -ne 'lott') { throw 'Specify the PID of lott.exe.' }
$rootStarted = $root.StartTime
$resolvedOutput = [IO.Path]::GetFullPath($OutputFile)
if (Test-Path -LiteralPath $resolvedOutput) { throw 'Output file already exists. Choose a new file.' }
$writer = [IO.StreamWriter]::new($resolvedOutput, $false, [Text.UTF8Encoding]::new($false))
function Write-Record($record) {
    $writer.WriteLine(($record | ConvertTo-Json -Compress -Depth 5))
    $writer.Flush()
}
try {
    Write-Record @{ kind = 'start'; at = (Get-Date).ToString('o'); rootPid = $LottProcessId;
        windows = [Environment]::OSVersion.VersionString; rootStarted = $rootStarted.ToString('o');
        durationSeconds = $DurationSeconds; intervalSeconds = 1;
        limitations = 'TCP polling only; short connections and UDP/DNS may be missed. No packet contents.' }
    $seen = @{}
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt $DurationSeconds) {
        $sampleStartedMs = $timer.Elapsed.TotalMilliseconds
        $liveRoot = Get-Process -Id $LottProcessId -ErrorAction SilentlyContinue
        if (!$liveRoot -or $liveRoot.StartTime -ne $rootStarted) {
            Write-Record @{ kind = 'root-exited'; at = (Get-Date).ToString('o') }
            break
        }
        $processes = @(Get-CimInstance Win32_Process)
        $ids = [Collections.Generic.HashSet[int]]::new()
        [void]$ids.Add($LottProcessId)
        do {
            $added = $false
            foreach ($process in $processes) {
                if ($ids.Contains([int]$process.ParentProcessId)) {
                    if ($ids.Add([int]$process.ProcessId)) { $added = $true }
                }
            }
        } while ($added)
        foreach ($process in $processes) {
            if (!$ids.Contains([int]$process.ProcessId)) { continue }
            $key = "$($process.ProcessId):$($process.CreationDate)"
            if (!$seen.ContainsKey($key)) {
                $version = $null
                if ($process.ExecutablePath) {
                    $version = [Diagnostics.FileVersionInfo]::GetVersionInfo($process.ExecutablePath).FileVersion
                }
                Write-Record @{ kind = 'process'; at = (Get-Date).ToString('o');
                    pid = $process.ProcessId; parentPid = $process.ParentProcessId;
                    name = $process.Name; version = $version }
                $seen[$key] = $true
            }
        }
        $connections = @(Get-NetTCPConnection)
        $count = 0
        foreach ($connection in $connections) {
            if (!$ids.Contains([int]$connection.OwningProcess)) { continue }
            Write-Record @{ kind = 'tcp'; at = (Get-Date).ToString('o'); pid = $connection.OwningProcess;
                state = [string]$connection.State; localAddress = $connection.LocalAddress;
                localPort = $connection.LocalPort; remoteAddress = $connection.RemoteAddress;
                remotePort = $connection.RemotePort }
            $count++
        }
        Write-Record @{ kind = 'sample'; at = (Get-Date).ToString('o'); processCount = $ids.Count; tcpCount = $count }
        # Include collection time in the requested cadence. Slow system queries may
        # still exceed one second; the per-record timestamps show the actual gaps.
        $pauseMs = [int][Math]::Ceiling(1000 - ($timer.Elapsed.TotalMilliseconds - $sampleStartedMs))
        if ($pauseMs -gt 0) { Start-Sleep -Milliseconds $pauseMs }
    }
    Write-Record @{ kind = 'end'; at = (Get-Date).ToString('o'); elapsedSeconds = $timer.Elapsed.TotalSeconds }
} catch {
    Write-Record @{ kind = 'error'; at = (Get-Date).ToString('o'); message = $_.Exception.Message }
    throw
} finally {
    $writer.Dispose()
}
