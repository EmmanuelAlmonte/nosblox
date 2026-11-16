# Removes the lab's state. Without -Yes it only lists what it would remove.
#
#   reset.ps1 -Yes            containers, volumes (chain and channel), the
#                             certificate files, logs and run files
#   reset.ps1 -Yes -AppData   also the lab app's data and the test keys
#
# The lab app's data and keys.json go together: the app's data names the test
# account as a friend, and keys.json is that account.

[CmdletBinding()]
param(
    # Really remove. Without it nothing is changed.
    [switch]$Yes,
    # Also remove app-data and keys.json.
    [switch]$AppData
)

. (Join-Path $PSScriptRoot 'common.ps1')

try {
    $lab = Get-LabDir
    # Only these names inside the lab folder are ever removed.
    $names = @('run', 'logs', 'steam-empty') + $LabCertFiles
    if ($AppData) { $names += @('app-data', 'keys.json') }
    $targets = @()
    foreach ($name in $names) {
        $path = Join-Path $lab $name
        if (Test-Path -LiteralPath $path) { $targets += $path }
    }
    # A folder that holds anything else is not a lab folder: touch nothing.
    $known = @('run', 'logs', 'app-data', 'steam-empty', 'keys.json') + $LabCertFiles
    if (Test-Path -LiteralPath $lab) {
        foreach ($entry in @(Get-ChildItem -LiteralPath $lab -Force)) {
            if ($known -notcontains $entry.Name) {
                throw "Refused: $lab does not look like a lab folder (it holds '$($entry.Name)')."
            }
        }
    }
    # The lab app is given an empty Steam folder (run-app.ps1), so it should
    # never deploy anything. If it did, its ledger is the only record of how
    # to undo a change to a real game folder: never reset over it, with or
    # without -AppData.
    foreach ($name in @('ledgers', 'transactions')) {
        $records = Join-Path (Join-Path $lab 'app-data') $name
        if ((Test-Path -LiteralPath $records) -and
            @(Get-ChildItem -LiteralPath $records -Recurse -Force -File).Count -gt 0) {
            throw ("Refused: a real deployment was made from the lab app (files in $records). " +
                'Uninstall it first, in the lab app (run-app.ps1). Nothing was changed.')
        }
    }
    $steam = Join-Path $lab 'steam-empty'
    if ((Test-Path -LiteralPath $steam) -and @(Get-ChildItem -LiteralPath $steam -Force).Count -gt 0) {
        throw "Refused: $steam is not empty. It must hold nothing. Nothing was changed."
    }

    if (-not $Yes) {
        Write-Host 'Nothing was removed. With -Yes this would remove:'
        Write-Host "  the containers and volumes of the compose project $LabComposeProject (chain, wallets, channel)"
        foreach ($path in $targets) { Write-Host "  $path" }
        if (-not $AppData) {
            Write-Host "Kept unless -AppData is given: $(Join-Path $lab 'app-data') and $(Join-Path $lab 'keys.json')"
        }
        exit 0
    }

    if (Stop-LabProvider -LabDir $lab) { Write-Host 'Provider    : stopped' }
    Assert-Docker
    Invoke-Live docker ((Get-ComposeArguments) + @('down', '-v', '--remove-orphans'))
    Write-Host 'Containers  : removed, with their volumes'
    foreach ($path in $targets) {
        Remove-Item -LiteralPath $path -Recurse -Force
        Write-Host "Removed     : $path"
    }
    if ((Test-Path -LiteralPath $lab) -and @(Get-ChildItem -LiteralPath $lab -Force).Count -eq 0) {
        Remove-Item -LiteralPath $lab -Force
        Write-Host "Removed     : $lab (it was empty)"
    }
    exit 0
}
catch {
    Write-Host "FAILED: $($_.Exception.Message)"
    exit 1
}
