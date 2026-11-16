# Starts the lab: the three containers, a funded channel from the payer node
# to the recipient node, and the provider. Safe to run again: each step is
# skipped when it is already done.
#
# It never downloads on its own. When the two Docker images are not on this
# PC it stops; -Pull downloads them, and that download needs Emma's approval
# first (AGENTS.md, approval gate 1).

[CmdletBinding()]
param(
    # Download the Docker images the compose file pins. Approval gate 1.
    [switch]$Pull
)

. (Join-Path $PSScriptRoot 'common.ps1')

$ChannelSat = 1000000
$FundingBtc = '1'

function Wait-Until {
    param([scriptblock]$Condition, [int]$Seconds, [string]$What)
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        if (& $Condition) { return }
        Start-Sleep -Seconds 1
    }
    throw "Timed out after $Seconds s waiting for $What."
}

function Get-NodeInfo {
    param([string]$Container)
    return Get-LncliJson -Container $Container -Arguments @('getinfo')
}

function Get-ActiveChannel {
    param([string]$RemotePubkey)
    $channels = Get-LncliJson -Container $LabPayer -Arguments @('listchannels')
    foreach ($channel in @(Get-Prop $channels 'channels' @())) {
        if ((Get-Prop $channel 'remote_pubkey' '') -eq $RemotePubkey -and (Get-Prop $channel 'active' $false) -eq $true) {
            return $channel
        }
    }
    return $null
}

try {
    $lab = Get-LabDir

    # 1. Lab folder, certificate and keys.
    $ready = $true
    foreach ($name in ($LabCertFiles + @('keys.json'))) {
        if (-not (Test-Path -LiteralPath (Join-Path $lab $name))) { $ready = $false }
    }
    if (-not $ready) {
        & (Join-Path $PSScriptRoot 'setup.ps1')
        if ($LASTEXITCODE -ne 0) { throw 'setup.ps1 failed.' }
    }

    # 2. Containers.
    Assert-Docker
    $missing = Get-MissingImages
    if ($missing.Count -gt 0) {
        if (-not $Pull) {
            Write-Host 'These Docker images are not on this PC:'
            foreach ($image in $missing) { Write-Host "  $image" }
            Write-Host 'Downloading them needs approval first (AGENTS.md, gate 1). Then run: up.ps1 -Pull'
            exit 2
        }
        Write-Host 'Containers  : downloading the images'
        Invoke-Live docker ((Get-ComposeArguments) + @('pull'))
    }
    Write-Host 'Containers  : starting'
    Invoke-Live docker ((Get-ComposeArguments) + @('up', '-d', '--pull', 'never'))

    # 3. Chain: a wallet and 101 blocks, so the first block reward can be spent.
    Wait-Until -Seconds 120 -What 'bitcoind' -Condition {
        (Invoke-BitcoinCli -Arguments @('getblockchaininfo') -AllowFailure).ExitCode -eq 0
    }
    $wallets = (Invoke-BitcoinCli -Arguments @('listwallets')).Out
    if ($wallets -notmatch ('"' + [regex]::Escape($LabWallet) + '"')) {
        $loaded = Invoke-BitcoinCli -Arguments @('loadwallet', $LabWallet) -AllowFailure
        if ($loaded.ExitCode -ne 0) {
            [void](Invoke-BitcoinCli -Arguments @('-named', 'createwallet', "wallet_name=$LabWallet", 'load_on_startup=true'))
        }
    }
    $height = Get-BlockHeight
    if ($height -lt 101) {
        Add-Blocks -Count (101 - $height)
    }
    Write-Host "Chain       : height $(Get-BlockHeight)"

    # 4. Both LND nodes follow the chain (a new block is mined when the newest
    #    one is too old for LND; see Wait-LndSynced).
    Wait-LndSynced -Container $LabRecipient
    Wait-LndSynced -Container $LabPayer
    $recipientKey = [string](Get-Prop (Get-NodeInfo -Container $LabRecipient) 'identity_pubkey' '')
    if ($recipientKey -eq '') { throw 'The recipient node did not report its public key.' }

    # 5. Coins for the payer node, when it has none.
    $channels = Get-LncliJson -Container $LabPayer -Arguments @('listchannels')
    $pending = Get-LncliJson -Container $LabPayer -Arguments @('pendingchannels')
    if ($null -eq $channels -or $null -eq $pending) { throw 'The payer node did not list its channels.' }
    $hasChannel = (@(Get-Prop $channels 'channels' @()).Count -gt 0)
    $hasPending = (@(Get-Prop $pending 'pending_open_channels' @()).Count -gt 0)
    if (-not $hasChannel -and -not $hasPending) {
        $balance = Get-LncliJson -Container $LabPayer -Arguments @('walletbalance')
        if ($null -eq $balance) { throw 'The payer node did not report its balance.' }
        if ((ConvertTo-Int64 (Get-Prop $balance 'confirmed_balance' 0)) -lt ($ChannelSat * 2)) {
            if ((ConvertTo-Int64 (Get-Prop $balance 'unconfirmed_balance' 0)) -eq 0) {
                $address = Get-LncliJson -Container $LabPayer -Arguments @('newaddress', 'p2wkh')
                $payerAddress = [string](Get-Prop $address 'address' '')
                if (-not $payerAddress.StartsWith('bcrt1')) { throw 'The payer node gave no regtest address.' }
                [void](Invoke-BitcoinCli -Wallet -Arguments @('sendtoaddress', $payerAddress, $FundingBtc))
                Write-Host "Payer       : sent $FundingBtc regtest BTC"
            }
            Add-Blocks -Count 1
            Wait-Until -Seconds 90 -What 'the payer node to see its coins' -Condition {
                $now = Get-LncliJson -Container $LabPayer -Arguments @('walletbalance')
                (ConvertTo-Int64 (Get-Prop $now 'confirmed_balance' 0)) -ge ($ChannelSat * 2)
            }
            Wait-LndSynced -Container $LabPayer
        }

        # 6. The channel: all of it on the payer's side, so it can pay.
        $peer = '{0}@{1}:9735' -f $recipientKey, $LabRecipient
        [void](Invoke-Lncli -Container $LabPayer -Arguments @('connect', $peer) -AllowFailure)
        $opened = Invoke-Lncli -Container $LabPayer -AllowFailure -Arguments @(
            'openchannel', '--node_key', $recipientKey, '--local_amt', "$ChannelSat", '--push_amt', '0')
        if ($opened.ExitCode -ne 0) {
            throw "The channel could not be opened: $($opened.Err.Trim())"
        }
        Write-Host "Channel     : opening, $ChannelSat sat"
        $hasPending = $true
    }
    if ($null -eq (Get-ActiveChannel -RemotePubkey $recipientKey)) {
        if ($hasPending) { Add-Blocks -Count 6 }
        $peer = '{0}@{1}:9735' -f $recipientKey, $LabRecipient
        $deadline = (Get-Date).AddSeconds(120)
        $nextConnect = Get-Date
        while ($null -eq (Get-ActiveChannel -RemotePubkey $recipientKey)) {
            if ((Get-Date) -ge $deadline) { throw 'Timed out waiting for the channel to become active.' }
            if ((Get-Date) -ge $nextConnect) {
                # After a restart the two nodes may not have found each other yet.
                [void](Invoke-Lncli -Container $LabPayer -Arguments @('connect', $peer) -AllowFailure)
                $nextConnect = (Get-Date).AddSeconds(10)
            }
            Start-Sleep -Seconds 1
        }
    }
    Write-Host 'Channel     : active'

    # 7. The provider.
    if (Start-LabProvider -LabDir $lab) { Write-Host 'Provider    : started' }
    else { Write-Host 'Provider    : already running' }

    Write-Host ''
    & (Join-Path $PSScriptRoot 'status.ps1')
    exit $LASTEXITCODE
}
catch {
    Write-Host "FAILED: $($_.Exception.Message)"
    exit 1
}
