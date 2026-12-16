param(
    [string]$Exe = ".\target\release\greywrite.exe"
)

$ErrorActionPreference = 'Stop'
$exePath = (Resolve-Path $Exe).Path

function Invoke-Greywrite {
    param([string[]]$Arguments, [string]$Stdin = '')
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $exePath
    foreach ($a in $Arguments) { $psi.ArgumentList.Add($a) }
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $p = [System.Diagnostics.Process]::Start($psi)
    if ($Stdin) { $p.StandardInput.Write($Stdin) }
    $p.StandardInput.Close()
    $out = $p.StandardOutput.ReadToEnd()
    $err = $p.StandardError.ReadToEnd()
    if (-not $p.WaitForExit(20000)) {
        $p.Kill()
        throw "greywrite timed out: $($Arguments -join ' ')"
    }
    [pscustomobject]@{ ExitCode = $p.ExitCode; StdOut = $out; StdErr = $err }
}

function Trim-Newlines([string]$s) {
    return $s.TrimEnd([char[]]"`r`n")
}

$probeListener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
$probeListener.Start()
$port = ([System.Net.IPEndPoint]$probeListener.LocalEndpoint).Port
$probeListener.Stop()
$baseUrl = "http://127.0.0.1:$port/v1"

$token = [guid]::NewGuid().ToString('N')
$readyFile = Join-Path $env:TEMP "greywrite-mock-$token.ready"
$stopFile = Join-Path $env:TEMP "greywrite-mock-$token.stop"

$job = Start-Job -ArgumentList $port, $readyFile, $stopFile -ScriptBlock {
    param($Port, $ReadyFile, $StopFile)
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $Port)
    $listener.Start()
    Set-Content -Path $ReadyFile -Value 'ready'
    try {
        $deadline = (Get-Date).AddSeconds(60)
        while ((Get-Date) -lt $deadline -and -not (Test-Path $StopFile)) {
            if (-not $listener.Pending()) {
                Start-Sleep -Milliseconds 20
                continue
            }
            $client = $listener.AcceptTcpClient()
            try {
                $stream = $client.GetStream()
                $reader = [System.IO.StreamReader]::new(
                    $stream, [System.Text.Encoding]::ASCII, $false, 8192, $true)
                $requestLine = $reader.ReadLine()
                $contentLength = 0
                while ($true) {
                    $line = $reader.ReadLine()
                    if ([string]::IsNullOrEmpty($line)) { break }
                    if ($line -match '^(?i)content-length:\s*(\d+)') {
                        $contentLength = [int]$Matches[1]
                    }
                }
                if ($contentLength -gt 0) {
                    $buf = [char[]]::new($contentLength)
                    $read = 0
                    while ($read -lt $contentLength) {
                        $n = $reader.Read($buf, $read, $contentLength - $read)
                        if ($n -le 0) { break }
                        $read += $n
                    }
                }
                $status = '200 OK'
                if ($requestLine -match '^GET /v1/models ') {
                    $body = '{"data":[{"id":"mock-model"},{"id":"auto"}]}'
                } elseif ($requestLine -match '^POST /v1/chat/completions ') {
                    $body = '{"choices":[{"message":{"content":" world. How are you?"}}]}'
                } else {
                    $status = '404 Not Found'
                    $body = '{"error":{"message":"not found"}}'
                }
                $bytes = [System.Text.Encoding]::UTF8.GetBytes($body)
                $header = "HTTP/1.1 $status`r`nContent-Type: application/json`r`nContent-Length: $($bytes.Length)`r`nConnection: close`r`n`r`n"
                $hb = [System.Text.Encoding]::ASCII.GetBytes($header)
                $stream.Write($hb, 0, $hb.Length)
                $stream.Write($bytes, 0, $bytes.Length)
                $stream.Flush()
            } finally {
                $client.Close()
            }
        }
    } finally {
        $listener.Stop()
    }
}

try {
    $deadline = (Get-Date).AddSeconds(10)
    while (-not (Test-Path $readyFile)) {
        if ((Get-Date) -gt $deadline) { throw 'mock server did not start' }
        Start-Sleep -Milliseconds 50
    }

    Write-Host 'e2e: completion (max-words 8)'
    $r = Invoke-Greywrite @('--complete', 'Hello', '--base-url', $baseUrl, '--model', 'mock', '--max-words', '8')
    if ($r.ExitCode -ne 0) { throw "complete failed: $($r.StdErr)" }
    $got = Trim-Newlines $r.StdOut
    if ($got -ne ' world. How are you?') {
        throw "unexpected completion: '$got' (stderr: $($r.StdErr))"
    }

    Write-Host 'e2e: completion respects max-words'
    $r = Invoke-Greywrite @('--complete', 'Hello', '--base-url', $baseUrl, '--model', 'mock', '--max-words', '1')
    if ($r.ExitCode -ne 0) { throw "complete failed: $($r.StdErr)" }
    $got = Trim-Newlines $r.StdOut
    if ($got -ne ' world.') {
        throw "unexpected capped completion: '$got'"
    }

    Write-Host 'e2e: completion via stdin'
    $r = Invoke-Greywrite -Arguments @('--complete', '-', '--base-url', $baseUrl, '--model', 'mock', '--max-words', '8') -Stdin 'Hello'
    if ($r.ExitCode -ne 0) { throw "complete stdin failed: $($r.StdErr)" }
    $got = Trim-Newlines $r.StdOut
    if ($got -ne ' world. How are you?') {
        throw "unexpected stdin completion: '$got'"
    }

    Write-Host 'e2e: probe lists models'
    $r = Invoke-Greywrite @('--probe', '--base-url', $baseUrl, '--model', 'mock')
    if ($r.ExitCode -ne 0) { throw "probe failed: $($r.StdErr)" }
    $lines = $r.StdOut -split "`r?`n" | Where-Object { $_ -ne '' }
    if (($lines -notcontains 'mock-model') -or ($lines -notcontains 'auto')) {
        throw "probe output missing models: $($r.StdOut)"
    }

    Write-Host 'e2e: connection failure exits nonzero'
    $r = Invoke-Greywrite @('--complete', 'Hello', '--base-url', 'http://127.0.0.1:1/v1', '--model', 'mock', '--timeout-ms', '800')
    if ($r.ExitCode -eq 0) {
        throw 'expected nonzero exit for unreachable endpoint'
    }

    Write-Host 'e2e: all checks passed'
} finally {
    Set-Content -Path $stopFile -Value 'stop' -ErrorAction SilentlyContinue
    Stop-Job -Job $job -ErrorAction SilentlyContinue | Out-Null
    Remove-Job -Job $job -Force -ErrorAction SilentlyContinue | Out-Null
    Remove-Item -Path $readyFile, $stopFile -Force -ErrorAction SilentlyContinue
}
