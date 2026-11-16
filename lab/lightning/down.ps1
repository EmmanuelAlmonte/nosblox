# Stops the lab: the provider process and the three containers.
# Nothing is deleted: the chain, the channel and the lab folder stay.

[CmdletBinding()]
param()

. (Join-Path $PSScriptRoot 'common.ps1')

try {
    $lab = Get-LabDir
    if (Stop-LabProvider -LabDir $lab) { Write-Host 'Provider    : stopped' }
    else { Write-Host 'Provider    : was not running' }

    Assert-Docker
    Invoke-Live docker ((Get-ComposeArguments) + @('stop'))
    Write-Host 'Containers  : stopped (volumes kept)'
    exit 0
}
catch {
    Write-Host "FAILED: $($_.Exception.Message)"
    exit 1
}
