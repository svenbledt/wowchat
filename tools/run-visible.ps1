<#
.SYNOPSIS
  Runs a build or test command in a new, visible terminal window so it can be watched live.
.DESCRIPTION
  All output is also written to logs/<Name>.log; the last line is "EXIT <code>".
  Chain several commands with && so the first failure stops the run and sets the exit code.
  With -Wait the caller blocks until the run ends, gets the log tail and the same exit code.
.EXAMPLE
  pwsh tools/run-visible.ps1 -Name test -Command "cargo test" -Wait
#>
param(
    [Parameter(Mandatory)] [string] $Name,
    [Parameter(Mandatory)] [string] $Command,
    [switch] $Wait,
    [int] $Tail = 40,
    [int] $TimeoutMinutes = 60
)

$root = Split-Path -Parent $PSScriptRoot
$logs = Join-Path $root 'logs'
New-Item -ItemType Directory -Force $logs | Out-Null
$log = Join-Path $logs "$Name.log"
$runner = Join-Path $logs "$Name.run.ps1"
if (Test-Path $log) { Remove-Item $log -Force }

$escapedLog = $log.Replace("'", "''")
@"
`$Host.UI.RawUI.WindowTitle = 'wowchat: $Name'
`$env:CARGO_TERM_COLOR = 'always'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
`$OutputEncoding = [Text.Encoding]::UTF8
Set-Location '$($root.Replace("'", "''"))'
Write-Host '>>> $($Command.Replace("'", "''"))' -ForegroundColor Cyan
& { $Command } 2>&1 | Tee-Object -FilePath '$escapedLog'
`$code = if (`$null -eq `$LASTEXITCODE) { if (`$?) { 0 } else { 1 } } else { `$LASTEXITCODE }
"EXIT `$code" | Tee-Object -FilePath '$escapedLog' -Append
Write-Host "Finished with exit code `$code. This window can be closed." -ForegroundColor (@('Green','Red')[[int](`$code -ne 0)])
"@ | Set-Content -Path $runner -Encoding utf8

Start-Process pwsh -ArgumentList @('-NoLogo', '-NoExit', '-ExecutionPolicy', 'Bypass', '-File', $runner) -WorkingDirectory $root | Out-Null

if (-not $Wait) {
    Write-Output "Started '$Name' in a new window; log: $log"
    exit 0
}

$deadline = (Get-Date).AddMinutes($TimeoutMinutes)
$last = ''
while ((Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 700
    if (Test-Path $log) {
        $last = (Get-Content $log -Tail 1 -ErrorAction SilentlyContinue)
        if ($last -match '^EXIT (-?\d+)$') { break }
    }
}
$ansi = "`e\[[0-9;?]*[ -/]*[@-~]"
Get-Content $log -Tail $Tail | ForEach-Object { $_ -replace $ansi, '' }
if ($last -match '^EXIT (-?\d+)$') { exit [int]$Matches[1] }
Write-Output "TIMEOUT after $TimeoutMinutes minutes"
exit 124
