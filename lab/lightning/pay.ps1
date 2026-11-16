# Pays a lab invoice from the payer node. nosblox itself never pays.
#
#   pay.ps1                 pays the newest unpaid invoice of the recipient
#                           node, whoever asked for it
#   pay.ps1 -Invoice <...>  pays that invoice
#   pay.ps1 -Show           prints what would be paid, and pays nothing
#
# The amount and the description hash are always printed before paying.
# Only regtest invoices (lnbcrt...) are accepted.

[CmdletBinding()]
param(
    # A BOLT 11 invoice. It must start with lnbcrt.
    [string]$Invoice = '',
    # Print the invoice that would be paid. Pay nothing and change nothing.
    [switch]$Show
)

. (Join-Path $PSScriptRoot 'common.ps1')

# Regtest only. A mainnet invoice starts with lnbc and then a digit, so the
# prefix lnbcrt can never be one.
function Assert-RegtestInvoice {
    param([string]$Text)
    if (-not $Text.StartsWith('lnbcrt')) {
        throw 'Refused: that is not a regtest invoice (it does not start with lnbcrt).'
    }
    if ($Text -notmatch '^[a-z0-9]+$' -or $Text.Length -gt 4096) {
        throw 'Refused: that is not an invoice.'
    }
}

try {
    $text = $Invoice.Trim()
    if ($text -match '^(?i)lightning:') { $text = $text.Substring(10) }
    $text = $text.ToLowerInvariant()
    # Checked before anything is contacted.
    if ($text -ne '') { Assert-RegtestInvoice -Text $text }

    Assert-Docker
    if (-not $Show) {
        # A lab that sat idle for 2 hours needs a new block before LND acts.
        try {
            Wait-LndSynced -Container $LabPayer -Seconds 60 -FirstBlockAfter 2
            Wait-LndSynced -Container $LabRecipient -Seconds 60 -FirstBlockAfter 2
        }
        catch {
            throw 'The lab nodes do not answer. Is the lab up? (up.ps1)'
        }
    }

    if ($text -eq '') {
        # The newest open invoice of the recipient node.
        $listed = Get-LncliJson -Container $LabRecipient -Arguments @('listinvoices', '--pending_only')
        if ($null -eq $listed) { throw 'The recipient node does not answer. Is the lab up? (up.ps1)' }
        $now = Get-UnixTime
        $open = @()
        foreach ($item in @(Get-Prop $listed 'invoices' @())) {
            $state = [string](Get-Prop $item 'state' 'OPEN')
            $created = ConvertTo-Int64 (Get-Prop $item 'creation_date' 0)
            $expiry = ConvertTo-Int64 (Get-Prop $item 'expiry' 0)
            $request = ([string](Get-Prop $item 'payment_request' '')).ToLowerInvariant()
            if ($state -eq 'OPEN' -and $request -ne '' -and ($created + $expiry) -gt $now) {
                $open += [pscustomobject]@{
                    Request = $request
                    Created = $created
                    Index   = ConvertTo-Int64 (Get-Prop $item 'add_index' 0)
                }
            }
        }
        if ($open.Count -eq 0) { throw 'No unpaid invoice was found. Ask for one in the app first.' }
        $text = @($open | Sort-Object -Property Created, Index)[-1].Request
        Assert-RegtestInvoice -Text $text
        Write-Host ('Open invoices on the recipient node: {0}. Taking the newest.' -f $open.Count)
    }

    # What the invoice says, read by the payer node itself. A node on regtest
    # does not decode an invoice of another network.
    $decoded = Get-LncliJson -Container $LabPayer -Arguments @('decodepayreq', $text)
    if ($null -eq $decoded) {
        throw 'The payer node could not read that invoice (or does not answer). Nothing was paid.'
    }
    $msat = ConvertTo-Int64 (Get-Prop $decoded 'num_msat' 0)
    $hash = [string](Get-Prop $decoded 'description_hash' '')
    if ($hash -eq '') { $hash = '(none; description: ' + [string](Get-Prop $decoded 'description' '') + ')' }
    Write-Host ('Invoice     : {0}...{1}' -f $text.Substring(0, [Math]::Min(24, $text.Length)), $text.Substring([Math]::Max(0, $text.Length - 8)))
    Write-Host ('Amount      : {0} msat ({1} sat)' -f $msat, [Math]::Floor($msat / 1000))
    Write-Host "Desc. hash  : $hash"
    Write-Host ('Payment hash: {0}' -f (Get-Prop $decoded 'payment_hash' ''))
    if ($Show) {
        Write-Host 'Result      : NOT PAID (-Show only prints)'
        exit 0
    }

    Write-Host 'Paying from the payer node...'
    $paid = Invoke-Lncli -Container $LabPayer -TimeoutSeconds 90 -AllowFailure -Arguments @(
        'payinvoice', '--force', '--json', '--timeout', '30s', $text)

    # With --json lncli prints the final payment as JSON, also when it failed.
    $payment = $null
    $start = $paid.Out.IndexOf('{')
    if ($start -ge 0) {
        try { $payment = ($paid.Out.Substring($start) | ConvertFrom-Json) } catch { $payment = $null }
    }
    $status = [string](Get-Prop $payment 'status' '')
    if ($paid.ExitCode -eq 0 -and $status -eq 'SUCCEEDED') {
        Write-Host ('Result      : PAID, {0} msat, fee {1} msat' -f (ConvertTo-Int64 (Get-Prop $payment 'value_msat' 0)), (ConvertTo-Int64 (Get-Prop $payment 'fee_msat' 0)))
        exit 0
    }
    $reason = [string](Get-Prop $payment 'failure_reason' '')
    if ($reason -eq '') { $reason = ($paid.Err.Trim() -split "`r?`n")[0] }
    if ($status -eq '') { $status = 'FAILED' }
    Write-Host "Result      : NOT PAID ($status) $reason"
    exit 1
}
catch {
    Write-Host "FAILED: $($_.Exception.Message)"
    exit 1
}
