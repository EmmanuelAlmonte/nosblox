# Starts the lab build of the desktop app and stays in the foreground.
#
# The lab build keeps its own data folder, talks to the lab relay only, and
# can reach one Lightning provider only: the lab's, on this PC. It accepts
# regtest invoices only. It is given an empty Steam folder, so it sees no
# games and cannot deploy to a real installation: it is for tips only.
# Run up.ps1 first.
#
# The variables it sets are put back when it ends, so the shell that called
# it is left as it was.

[CmdletBinding()]
param()

. (Join-Path $PSScriptRoot 'common.ps1')

$code = 1
$saved = @{}
try {
    $lab = Get-LabDir
    if (-not (Test-Path -LiteralPath $lab -PathType Container)) {
        throw "The lab folder is missing: $lab. Run setup.ps1 (or up.ps1) first."
    }
    if (-not (Test-Path -LiteralPath (Join-Path $lab 'ca.der') -PathType Leaf)) {
        throw "The lab certificate is missing: $(Join-Path $lab 'ca.der'). Run setup.ps1 (or up.ps1) first."
    }
    $desktop = Join-Path $LabRepoRoot 'apps\desktop'
    if (-not (Test-Path -LiteralPath (Join-Path $desktop 'package.json'))) {
        throw "The desktop app was not found: $desktop"
    }
    # npm.cmd, not npm: PowerShell would pick npm.ps1, which drops the `--`.
    $npm = Get-Command npm.cmd -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -eq $npm) { throw 'npm.cmd was not found. Install Node.js.' }

    # The lab app requires exactly this data folder, next to ca.der.
    $appData = Join-Path $lab 'app-data'
    [void](New-Item -ItemType Directory -Force -Path $appData)
    # An empty Steam folder: the lab app must never see the real library.
    $steam = Join-Path $lab 'steam-empty'
    [void](New-Item -ItemType Directory -Force -Path $steam)
    if (@(Get-ChildItem -LiteralPath $steam -Force).Count -ne 0) {
        throw "Refused: $steam is not empty. It must stay empty; remove what is in it."
    }

    $lines = @{
        'NOSBLOX_DATA_DIR'              = $appData
        'NOSBLOX_ZAP_LAB_DIR'           = $lab
        'NOSBLOX_SOCIAL_ALLOW_LOOPBACK' = '1'
        # Exactly ws://127.0.0.1:<port>: the lab app accepts no other form.
        'NOSBLOX_SOCIAL_RELAYS'         = "ws://127.0.0.1:$LabRelayPort"
        'NOSBLOX_STEAM_ROOT'            = $steam
        # The lab build can never download a crate.
        'CARGO_NET_OFFLINE'             = 'true'
    }
    foreach ($name in $lines.Keys) {
        $saved[$name] = [System.Environment]::GetEnvironmentVariable($name, 'Process')
        Set-Item -LiteralPath "Env:\$name" -Value $lines[$name]
    }

    if (-not (Test-TcpPort -Port $LabHttpsPort) -or -not (Test-TcpPort -Port $LabRelayPort)) {
        Write-Host 'Note: the lab provider is not running. Start it with up.ps1.'
    }
    Write-Host "Lab app     : data in $appData"
    & $npm.Source --prefix $desktop run tauri -- dev --features zap-lab
    $code = $LASTEXITCODE
}
catch {
    Write-Host "FAILED: $($_.Exception.Message)"
    $code = 1
}
finally {
    # Put every variable back: its old value, or unset when it had none.
    foreach ($name in @($saved.Keys)) {
        if ($null -eq $saved[$name]) {
            Remove-Item -LiteralPath "Env:\$name" -ErrorAction SilentlyContinue
        }
        else {
            Set-Item -LiteralPath "Env:\$name" -Value $saved[$name]
        }
    }
}
exit $code
