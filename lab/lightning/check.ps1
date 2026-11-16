# Checks the running lab without the app, with nosblox's own client code.
#
#   check.ps1            asks the provider for its pay request, through the
#                        lab build's client (lab CA, TLS 1.3, 127.0.0.1 only)
#   check.ps1 -Sats 21   also: asks for a zap invoice of 21 sats, pays it from
#                        the payer node, and waits for a receipt that nosblox
#                        would accept
#
# The client side is an ignored test in the provider's source file
# (live_lab_check), built with the zap-lab feature. It pays nothing itself.

[CmdletBinding()]
param(
    # Whole sats, 1 to 1000000. 0 checks the pay request only.
    [ValidateRange(0, 1000000)][int]$Sats = 0,
    # How long to wait for the receipt, in seconds.
    [ValidateRange(5, 600)][int]$WaitSeconds = 60
)

. (Join-Path $PSScriptRoot 'common.ps1')

$checkProcess = $null
try {
    $lab = Get-LabDir
    if (-not (Test-Path -LiteralPath (Join-Path $lab 'ca.der'))) {
        throw 'The lab certificate is missing. Run up.ps1 first.'
    }
    if (-not (Test-TcpPort -Port $LabHttpsPort) -or -not (Test-TcpPort -Port $LabRelayPort)) {
        throw 'The lab provider is not running. Run up.ps1 first.'
    }

    $test = @('test', '-p', 'nosblox-social', '--example', 'lab-provider', '--features', 'zap-lab',
        '--offline', '--locked')
    Write-Host 'Check       : building (the first time takes a few minutes)'
    Push-Location -LiteralPath $LabRepoRoot
    try {
        Invoke-Live cargo ($test + @('--no-run', '--quiet'))
    }
    finally {
        Pop-Location
    }

    $logs = Join-Path $lab 'logs'
    [void](New-Item -ItemType Directory -Force -Path $logs)
    $out = Join-Path $logs 'check.log'
    $err = Join-Path $logs 'check.err.log'
    foreach ($file in @($out, $err)) {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Force }
    }

    $env:NOSBLOX_LAB_DIR = $lab
    $env:NOSBLOX_LAB_CHECK_WAIT = "$WaitSeconds"
    if ($Sats -gt 0) { $env:NOSBLOX_LAB_CHECK_SATS = "$Sats" }
    else { $env:NOSBLOX_LAB_CHECK_SATS = '' }
    $arguments = ($test + @('--quiet', '--', '--ignored', '--exact', 'tests::live_lab_check', '--nocapture')) -join ' '
    $checkProcess = Start-Process -FilePath 'cargo' -ArgumentList $arguments -WorkingDirectory $LabRepoRoot `
        -WindowStyle Hidden -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
    # Windows PowerShell 5.1 reports no exit code unless the handle is taken now.
    [void]$checkProcess.Handle

    $shown = 0
    $paid = $false
    $deadline = (Get-Date).AddSeconds($WaitSeconds + 120)
    while ($true) {
        $lines = @()
        if (Test-Path -LiteralPath $out) { $lines = @(Get-Content -LiteralPath $out -ErrorAction SilentlyContinue) }
        for (; $shown -lt $lines.Count; $shown++) {
            $line = [string]$lines[$shown]
            if ($line -match '^invoice ok: (lnbcrt[a-z0-9]+)$') {
                Write-Host 'Check       : invoice ok (regtest, amount and description hash match)'
                if (-not $paid) {
                    $paid = $true
                    & (Join-Path $PSScriptRoot 'pay.ps1') -Invoice $Matches[1]
                    if ($LASTEXITCODE -ne 0) { throw 'The payer node could not pay the invoice.' }
                }
            }
            elseif ($line -match '^(pay request ok|receipt ok)') {
                Write-Host "Check       : $line"
            }
        }
        if ($checkProcess.HasExited) {
            if ($shown -ge $lines.Count) { break }
        }
        elseif ((Get-Date) -ge $deadline) {
            throw 'The check did not finish in time.'
        }
        else {
            Start-Sleep -Milliseconds 500
        }
    }
    $checkProcess.WaitForExit()
    if ($checkProcess.ExitCode -ne 0) {
        $why = @()
        foreach ($file in @($out, $err)) {
            if (Test-Path -LiteralPath $file) {
                $why += @(Get-Content -LiteralPath $file |
                        Where-Object { $_ -match '^(pay request|invoice): |no valid receipt|^error' })
            }
        }
        throw "The check failed. $($why -join ' ') See $err"
    }
    if ($Sats -gt 0) { Write-Host 'Check       : PASSED (pay request, invoice, payment, receipt)' }
    else { Write-Host 'Check       : PASSED (pay request only; add -Sats 21 for the whole flow)' }
    exit 0
}
catch {
    if ($null -ne $checkProcess -and -not $checkProcess.HasExited) {
        # cargo and the test program it started.
        [void](Invoke-Native taskkill @('/PID', "$($checkProcess.Id)", '/T', '/F') -AllowFailure)
    }
    Write-Host "FAILED: $($_.Exception.Message)"
    exit 1
}
