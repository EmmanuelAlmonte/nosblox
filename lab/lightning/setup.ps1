# Makes the lab folder, the lab's own TLS certificate and the test keys.
# Safe to run again: existing valid files are kept. -Renew makes new
# certificates. It never touches the Windows certificate store or the hosts
# file and needs no admin rights.

[CmdletBinding()]
param(
    # Make a new CA and provider certificate even when valid ones exist.
    [switch]$Renew
)

. (Join-Path $PSScriptRoot 'common.ps1')

function Invoke-OpenSsl {
    param([string[]]$Arguments, [switch]$AllowFailure)
    return Invoke-Native $script:OpenSsl $Arguments -AllowFailure:$AllowFailure
}

# Overwrites a file with zeros, then deletes it.
function Remove-Secret {
    param([string]$Path)
    if (Test-Path -LiteralPath $Path) {
        $length = (Get-Item -LiteralPath $Path).Length
        [System.IO.File]::WriteAllBytes($Path, (New-Object byte[] $length))
        Remove-Item -LiteralPath $Path -Force
    }
}

# True when the three DER files in $Dir are a CA, a leaf it signed for the lab
# host that stays valid for 30 more days, and the leaf's private key.
function Test-LabCertificates {
    param([string]$Dir, [string]$Work)
    foreach ($name in $LabCertFiles) {
        if (-not (Test-Path -LiteralPath (Join-Path $Dir $name))) { return $false }
    }
    $caPem = Join-Path $Work 'check-ca.pem'
    $leafPem = Join-Path $Work 'check-leaf.pem'
    $month = '2592000'
    $steps = @(
        @('x509', '-inform', 'DER', '-in', (Join-Path $Dir 'ca.der'), '-out', $caPem),
        @('x509', '-inform', 'DER', '-in', (Join-Path $Dir 'provider.cert.der'), '-out', $leafPem),
        @('x509', '-in', $caPem, '-noout', '-checkend', $month),
        @('x509', '-in', $leafPem, '-noout', '-checkend', $month),
        @('verify', '-x509_strict', '-purpose', 'sslserver', '-verify_hostname', $LabHost, '-CAfile', $caPem, $leafPem)
    )
    foreach ($step in $steps) {
        if ((Invoke-OpenSsl -Arguments $step -AllowFailure).ExitCode -ne 0) { return $false }
    }
    $fromCert = Invoke-OpenSsl -Arguments @('x509', '-in', $leafPem, '-noout', '-pubkey') -AllowFailure
    $fromKey = Invoke-OpenSsl -Arguments @('pkey', '-inform', 'DER', '-in', (Join-Path $Dir 'provider.key.der'), '-pubout') -AllowFailure
    if ($fromCert.ExitCode -ne 0 -or $fromKey.ExitCode -ne 0) { return $false }
    return ($fromCert.Out.Trim() -ne '' -and $fromCert.Out.Trim() -eq $fromKey.Out.Trim())
}

function New-LabCertificates {
    param([string]$Dir, [string]$Work)
    $caConfig = Join-Path $Work 'ca.cnf'
    $leafConfig = Join-Path $Work 'leaf.cnf'
    $caKey = Join-Path $Work 'ca.key.pem'
    $caPem = Join-Path $Work 'ca.pem'
    $leafKey = Join-Path $Work 'leaf.key.pem'
    $leafRequest = Join-Path $Work 'leaf.csr'
    $leafPem = Join-Path $Work 'leaf.pem'

    # The CA may sign for the lab host only (name constraint) and may not
    # make another CA (pathlen 0).
    [System.IO.File]::WriteAllLines($caConfig, @(
            '[req]',
            'prompt = no',
            'distinguished_name = dn',
            'x509_extensions = v3_ca',
            '[dn]',
            'CN = nosblox lab CA (regtest, this PC only)',
            '[v3_ca]',
            'basicConstraints = critical,CA:TRUE,pathlen:0',
            'keyUsage = critical,keyCertSign',
            "nameConstraints = critical,permitted;DNS:$LabHost",
            'subjectKeyIdentifier = hash'
        ))
    [System.IO.File]::WriteAllLines($leafConfig, @(
            '[req]',
            'prompt = no',
            'distinguished_name = dn',
            '[dn]',
            "CN = $LabHost",
            '[v3_leaf]',
            'basicConstraints = critical,CA:FALSE',
            'keyUsage = critical,digitalSignature',
            'extendedKeyUsage = serverAuth',
            "subjectAltName = DNS:$LabHost",
            'subjectKeyIdentifier = hash',
            'authorityKeyIdentifier = keyid'
        ))

    $serialBytes = New-Object byte[] 16
    $random = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    try { $random.GetBytes($serialBytes) } finally { $random.Dispose() }
    $serialBytes[0] = $serialBytes[0] -band 0x7f
    $serial = '0x' + (($serialBytes | ForEach-Object { $_.ToString('x2') }) -join '')

    $curve = @('-algorithm', 'EC', '-pkeyopt', 'ec_paramgen_curve:P-256', '-pkeyopt', 'ec_param_enc:named_curve')
    try {
        [void](Invoke-OpenSsl -Arguments (@('genpkey') + $curve + @('-out', $caKey)))
        [void](Invoke-OpenSsl -Arguments @('req', '-new', '-x509', '-config', $caConfig, '-extensions', 'v3_ca',
                '-key', $caKey, '-sha256', '-days', '3650', '-out', $caPem))
        [void](Invoke-OpenSsl -Arguments (@('genpkey') + $curve + @('-out', $leafKey)))
        [void](Invoke-OpenSsl -Arguments @('req', '-new', '-config', $leafConfig, '-key', $leafKey, '-sha256',
                '-out', $leafRequest))
        [void](Invoke-OpenSsl -Arguments @('x509', '-req', '-in', $leafRequest, '-CA', $caPem, '-CAkey', $caKey,
                '-set_serial', $serial, '-days', '3650', '-sha256', '-extfile', $leafConfig,
                '-extensions', 'v3_leaf', '-out', $leafPem))
    }
    finally {
        # The CA key is needed for one signature. Nothing can be signed with
        # this CA after this line.
        Remove-Secret -Path $caKey
    }

    $made = Join-Path $Work 'made'
    [void](New-Item -ItemType Directory -Force -Path $made)
    [void](Invoke-OpenSsl -Arguments @('x509', '-in', $caPem, '-outform', 'DER', '-out', (Join-Path $made 'ca.der')))
    [void](Invoke-OpenSsl -Arguments @('x509', '-in', $leafPem, '-outform', 'DER', '-out', (Join-Path $made 'provider.cert.der')))
    [void](Invoke-OpenSsl -Arguments @('pkcs8', '-topk8', '-nocrypt', '-in', $leafKey, '-outform', 'DER',
            '-out', (Join-Path $made 'provider.key.der')))
    Remove-Secret -Path $leafKey
    if (-not (Test-LabCertificates -Dir $made -Work $Work)) {
        throw 'The new certificates did not pass their own check. Nothing was changed.'
    }
    foreach ($name in $LabCertFiles) {
        Copy-Item -LiteralPath (Join-Path $made $name) -Destination (Join-Path $Dir $name) -Force
    }
    Remove-Secret -Path (Join-Path $made 'provider.key.der')
}

try {
    $lab = Get-LabDir
    foreach ($dir in @($lab, (Join-Path $lab 'app-data'), (Join-Path $lab 'logs'), (Join-Path $lab 'run'))) {
        [void](New-Item -ItemType Directory -Force -Path $dir)
    }
    Write-Host "Lab folder  : $lab"

    $script:OpenSsl = Find-OpenSsl
    $work = Join-Path (Join-Path $lab 'run') "setup-$PID"
    [void](New-Item -ItemType Directory -Force -Path $work)
    try {
        if (-not $Renew -and (Test-LabCertificates -Dir $lab -Work $work)) {
            Write-Host 'Certificates: kept (valid)'
        }
        else {
            if ($null -ne (Get-ProviderProcess -LabDir $lab)) {
                throw 'The provider is running with the current certificate. Run down.ps1 first.'
            }
            New-LabCertificates -Dir $lab -Work $work
            Write-Host "Certificates: made (CA and $LabHost, 3650 days; the CA key is deleted)"
        }
    }
    finally {
        Get-ChildItem -LiteralPath $work -Recurse -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -like '*.key.*' } |
            ForEach-Object { Remove-Secret -Path $_.FullName }
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }

    Write-Host 'Test keys   : checking (the first build of the provider takes a few minutes)'
    $identity = Get-LabIdentity -LabDir $lab
    Write-Host "Test keys   : $($identity['keys']) (keys.json)"
    Write-Host "Test account: $($identity['recipient_npub'])"
    Write-Host "Address     : $LabAddress"
    exit 0
}
catch {
    Write-Host "FAILED: $($_.Exception.Message)"
    exit 1
}
