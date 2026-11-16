# Shows the state of the lab, one line each. Changes nothing.

[CmdletBinding()]
param()

. (Join-Path $PSScriptRoot 'common.ps1')

function Write-Line {
    param([string]$Name, [string]$Text)
    Write-Host ('{0,-12}: {1}' -f $Name, $Text)
}

try {
    $lab = Get-LabDir
    Write-Line 'Lab folder' $lab

    # Containers.
    $dockerUp = $false
    try {
        Assert-Docker
        $dockerUp = $true
    }
    catch {
        Write-Line 'Containers' $_.Exception.Message
    }
    $running = @{}
    if ($dockerUp) {
        $listed = Invoke-Native docker @('ps', '-a', '--filter', 'name=nosblox-lab-', '--format', '{{.Names}}={{.State}}') -AllowFailure
        foreach ($line in ($listed.Out -split "`r?`n")) {
            $index = $line.IndexOf('=')
            if ($index -gt 0) { $running[$line.Substring(0, $index)] = $line.Substring($index + 1).Trim() }
        }
        $parts = @()
        foreach ($name in @($LabBitcoind, $LabRecipient, $LabPayer)) {
            $state = 'not created'
            if ($running.ContainsKey($name)) { $state = $running[$name] }
            $parts += ('{0} {1}' -f $name.Replace('nosblox-lab-', ''), $state)
        }
        Write-Line 'Containers' ($parts -join ', ')
    }
    $nodesUp = $dockerUp
    foreach ($name in @($LabBitcoind, $LabRecipient, $LabPayer)) {
        if (-not $running.ContainsKey($name) -or $running[$name] -ne 'running') { $nodesUp = $false }
    }

    # Chain, channel and balances.
    if ($nodesUp) {
        $height = Get-BlockHeight
        if ($height -ge 0) { Write-Line 'Chain' "regtest, height $height" }
        else { Write-Line 'Chain' 'bitcoind does not answer yet' }

        $channels = Get-LncliJson -Container $LabPayer -Arguments @('listchannels')
        $pending = Get-LncliJson -Container $LabPayer -Arguments @('pendingchannels')
        $list = @(Get-Prop $channels 'channels' @())
        $opening = @(Get-Prop $pending 'pending_open_channels' @())
        if ($null -eq $channels) {
            Write-Line 'Channel' 'the payer node does not answer yet'
        }
        elseif ($list.Count -gt 0) {
            $channel = $list[0]
            $state = 'not active'
            if ((Get-Prop $channel 'active' $false) -eq $true) { $state = 'active' }
            Write-Line 'Channel' ('{0}, capacity {1} sat (payer -> recipient)' -f $state, (ConvertTo-Int64 (Get-Prop $channel 'capacity' 0)))
        }
        elseif ($opening.Count -gt 0) {
            Write-Line 'Channel' 'opening (waiting for blocks)'
        }
        else {
            Write-Line 'Channel' 'none'
        }

        $balances = @()
        foreach ($node in @(@('payer', $LabPayer), @('recipient', $LabRecipient))) {
            $balance = Get-LncliJson -Container $node[1] -Arguments @('channelbalance')
            if ($null -eq $balance) {
                $balances += ('{0} unknown' -f $node[0])
            }
            else {
                $sat = ConvertTo-Int64 (Get-Prop (Get-Prop $balance 'local_balance') 'sat' 0)
                $balances += ('{0} {1} sat' -f $node[0], $sat)
            }
        }
        Write-Line 'Balances' (($balances -join ', ') + ' (spendable in the channel)')
    }
    elseif ($dockerUp) {
        Write-Line 'Chain' 'not running (start the lab with up.ps1)'
        Write-Line 'Channel' 'unknown'
        Write-Line 'Balances' 'unknown'
    }

    # Provider.
    $https = Test-TcpPort -Port $LabHttpsPort
    $relay = Test-TcpPort -Port $LabRelayPort
    $process = Get-ProviderProcess -LabDir $lab
    $state = 'down'
    if ($null -ne $process -and $https -and $relay) { $state = "up (pid $($process.Id))" }
    elseif ($null -ne $process) { $state = "starting or stuck (pid $($process.Id))" }
    $word = @{ $true = 'open'; $false = 'closed' }
    Write-Line 'Provider' ('{0}; https 127.0.0.1:{1} {2}, relay ws://127.0.0.1:{3} {4}' -f $state, $LabHttpsPort, $word[$https], $LabRelayPort, $word[$relay])

    # The test account. The provider prints it when it starts.
    $ready = Get-ProviderReady -LabDir $lab
    if ($ready.ContainsKey('recipient')) {
        Write-Line 'Test account' $ready['recipient']
    }
    else {
        Write-Line 'Test account' 'not known yet (run setup.ps1 or up.ps1 to see it)'
    }
    Write-Line 'Address' $LabAddress
    exit 0
}
catch {
    Write-Host "FAILED: $($_.Exception.Message)"
    exit 1
}
