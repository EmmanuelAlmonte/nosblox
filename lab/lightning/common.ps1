# Shared by the lab scripts. Dot-source it; it is not run on its own.
# Works in Windows PowerShell 5.1 and PowerShell 7.

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# ---- The fixed contract of the lab ------------------------------------------

$LabHost = 'pay.nosblox-lab.test'
$LabAddress = 'tips@pay.nosblox-lab.test'
$LabHttpsPort = 443
$LabRelayPort = 7447
$LabComposeProject = 'nosblox-lab'
$LabComposeFile = Join-Path $PSScriptRoot 'docker-compose.yml'
$LabRepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$LabBitcoind = 'nosblox-lab-bitcoind'
$LabRecipient = 'nosblox-lab-lnd-recipient'
$LabPayer = 'nosblox-lab-lnd-payer'
# Regtest only. The same pair is in docker-compose.yml; it guards nothing.
$LabRpcUser = 'lab'
$LabRpcPassword = 'nosblox-lab-regtest'
$LabWallet = 'lab'
$LabCertFiles = @('ca.der', 'provider.cert.der', 'provider.key.der')

# The lab folder: NOSBLOX_LAB_DIR when set, else %LOCALAPPDATA%\nosblox-lab.
function Get-LabDir {
    $dir = $env:NOSBLOX_LAB_DIR
    if ([string]::IsNullOrWhiteSpace($dir)) {
        if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
            throw 'LOCALAPPDATA is not set, and NOSBLOX_LAB_DIR is not set either.'
        }
        return (Join-Path $env:LOCALAPPDATA 'nosblox-lab')
    }
    if (-not [System.IO.Path]::IsPathRooted($dir)) {
        throw "NOSBLOX_LAB_DIR must be an absolute path: $dir"
    }
    $full = [System.IO.Path]::GetFullPath($dir)
    # No trailing backslash: the path is put inside quotes on command lines.
    if ($full.Length -gt 3) { $full = $full.TrimEnd('\') }
    return $full
}

# ---- Native commands --------------------------------------------------------

# Quotes one argument the way Windows programs split their command line.
function ConvertTo-NativeArgument {
    param([Parameter(Mandatory = $true)][AllowEmptyString()][string]$Value)
    if ($Value -ne '' -and $Value -notmatch '[\s"]') {
        return $Value
    }
    $escaped = $Value -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

# Runs a program with no shell and returns ExitCode, Out and Err. Stdout and
# stderr are captured apart, so stderr text is never mistaken for an error by
# PowerShell. A non-zero exit throws unless -AllowFailure is given.
function Invoke-Native {
    param(
        [Parameter(Mandatory = $true)][string]$File,
        [string[]]$Arguments = @(),
        [int]$TimeoutSeconds = 120,
        [string]$WorkingDirectory = '',
        [switch]$AllowFailure
    )
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $File
    $info.Arguments = (@($Arguments | ForEach-Object { ConvertTo-NativeArgument $_ }) -join ' ')
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.CreateNoWindow = $true
    if ($WorkingDirectory -ne '') {
        $info.WorkingDirectory = $WorkingDirectory
    }
    $process = New-Object System.Diagnostics.Process
    $process.StartInfo = $info
    try {
        [void]$process.Start()
    }
    catch {
        throw "$File could not be started: $($_.Exception.Message)"
    }
    try {
        $outTask = $process.StandardOutput.ReadToEndAsync()
        $errTask = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
            try { $process.Kill() } catch { }
            throw "$File did not finish in $TimeoutSeconds seconds."
        }
        $process.WaitForExit()
        $result = [pscustomobject]@{
            ExitCode = $process.ExitCode
            Out      = [string]$outTask.Result
            Err      = [string]$errTask.Result
        }
    }
    finally {
        $process.Dispose()
    }
    if ($result.ExitCode -ne 0 -and -not $AllowFailure) {
        $text = ($result.Err.Trim() + ' ' + $result.Out.Trim()).Trim()
        if ($text.Length -gt 400) { $text = $text.Substring(0, 400) }
        throw "$File failed (exit $($result.ExitCode)): $text"
    }
    return $result
}

# Runs a program and shows its output as it comes. For long steps (a build,
# docker compose). Stderr lines are shown as plain text.
function Invoke-Live {
    param(
        [Parameter(Mandatory = $true)][string]$File,
        [string[]]$Arguments = @()
    )
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $File @Arguments 2>&1 | ForEach-Object { Write-Host "  $_" }
        $code = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $previous
    }
    if ($code -ne 0) {
        throw "$File failed (exit $code)."
    }
}

# The value of a property, or the default when the object has none. With
# Set-StrictMode a missing property would throw.
function Get-Prop {
    param($Object, [Parameter(Mandatory = $true)][string]$Name, $Default = $null)
    if ($null -eq $Object) { return $Default }
    $property = $Object.PSObject.Properties[$Name]
    if ($null -eq $property -or $null -eq $property.Value) { return $Default }
    return $property.Value
}

# lncli prints 64-bit numbers as strings.
function ConvertTo-Int64 {
    param($Value)
    $number = [long]0
    if ($null -ne $Value -and [long]::TryParse([string]$Value, [ref]$number)) {
        return $number
    }
    return [long]0
}

function Get-UnixTime {
    return [long][Math]::Floor(([DateTime]::UtcNow - [DateTime]'1970-01-01').TotalSeconds)
}

function Test-TcpPort {
    param([Parameter(Mandatory = $true)][int]$Port)
    $client = New-Object System.Net.Sockets.TcpClient
    try {
        $pending = $client.BeginConnect('127.0.0.1', $Port, $null, $null)
        if (-not $pending.AsyncWaitHandle.WaitOne(1000)) { return $false }
        $client.EndConnect($pending)
        return $true
    }
    catch {
        return $false
    }
    finally {
        $client.Close()
    }
}

# ---- Docker -----------------------------------------------------------------

function Assert-Docker {
    if ($null -eq (Get-Command docker -ErrorAction SilentlyContinue)) {
        throw 'docker was not found. Install and start Docker Desktop.'
    }
    $info = Invoke-Native docker @('info', '--format', '{{.ServerVersion}}') -TimeoutSeconds 30 -AllowFailure
    if ($info.ExitCode -ne 0) {
        throw 'Docker is not running. Start Docker Desktop and try again.'
    }
}

function Get-ComposeArguments {
    return @('compose', '-p', $LabComposeProject, '-f', $LabComposeFile)
}

# The images the compose file names, and which of them are not on this PC.
function Get-MissingImages {
    $listed = Invoke-Native docker ((Get-ComposeArguments) + @('config', '--images'))
    $missing = @()
    foreach ($image in @($listed.Out -split "`r?`n" | Where-Object { $_.Trim() -ne '' } | Sort-Object -Unique)) {
        $found = Invoke-Native docker @('image', 'inspect', '--format', '{{.Id}}', $image.Trim()) -AllowFailure
        if ($found.ExitCode -ne 0) { $missing += $image.Trim() }
    }
    return , $missing
}

# bitcoin-cli inside the bitcoind container.
function Invoke-BitcoinCli {
    param(
        [Parameter(Mandatory = $true)][string[]]$Arguments,
        [switch]$Wallet,
        [switch]$AllowFailure
    )
    $all = @('exec', '--user', 'bitcoin', $LabBitcoind, 'bitcoin-cli', '-regtest',
        "-rpcuser=$LabRpcUser", "-rpcpassword=$LabRpcPassword")
    if ($Wallet) { $all += "-rpcwallet=$LabWallet" }
    return Invoke-Native docker ($all + $Arguments) -AllowFailure:$AllowFailure
}

# lncli inside one of the two LND containers.
function Invoke-Lncli {
    param(
        [Parameter(Mandatory = $true)][string]$Container,
        [Parameter(Mandatory = $true)][string[]]$Arguments,
        [int]$TimeoutSeconds = 120,
        [switch]$AllowFailure
    )
    $all = @('exec', $Container, 'lncli', '--network=regtest') + $Arguments
    return Invoke-Native docker $all -TimeoutSeconds $TimeoutSeconds -AllowFailure:$AllowFailure
}

# lncli output as an object, or $null when the call failed or printed no JSON.
function Get-LncliJson {
    param(
        [Parameter(Mandatory = $true)][string]$Container,
        [Parameter(Mandatory = $true)][string[]]$Arguments
    )
    $result = Invoke-Lncli -Container $Container -Arguments $Arguments -AllowFailure
    if ($result.ExitCode -ne 0 -or $result.Out.Trim() -eq '') { return $null }
    try {
        return ($result.Out | ConvertFrom-Json)
    }
    catch {
        return $null
    }
}

function Get-BlockHeight {
    $result = Invoke-BitcoinCli -Arguments @('getblockcount') -AllowFailure
    $height = 0
    if ($result.ExitCode -eq 0 -and [int]::TryParse($result.Out.Trim(), [ref]$height)) {
        return $height
    }
    return -1
}

# Mines blocks to a new address of the lab wallet.
function Add-Blocks {
    param([Parameter(Mandatory = $true)][int]$Count)
    $address = (Invoke-BitcoinCli -Wallet -Arguments @('getnewaddress')).Out.Trim()
    [void](Invoke-BitcoinCli -Wallet -Arguments @('generatetoaddress', "$Count", $address))
}

# ---- The provider -----------------------------------------------------------

function Get-ProviderCargoArguments {
    return @('run', '--quiet', '-p', 'nosblox-social', '--example', 'lab-provider', '--offline', '--locked', '--')
}

# Runs `lab-provider init`: makes keys.json when it is missing (it is never
# overwritten) and returns the public values it prints, by name.
function Get-LabIdentity {
    param([Parameter(Mandatory = $true)][string]$LabDir)
    $arguments = (Get-ProviderCargoArguments) + @('init', '--dir', $LabDir)
    $result = Invoke-Native cargo $arguments -TimeoutSeconds 1800 -WorkingDirectory $LabRepoRoot
    $values = @{}
    foreach ($line in ($result.Out -split "`r?`n")) {
        $index = $line.IndexOf('=')
        if ($index -gt 0) { $values[$line.Substring(0, $index)] = $line.Substring($index + 1).Trim() }
    }
    foreach ($name in @('recipient_npub', 'provider_pubkey')) {
        if (-not $values.ContainsKey($name)) { throw "lab-provider init did not print $name." }
    }
    return $values
}

# The provider process when it is running and really ours: the pid in
# run\provider.pid (written by the provider itself once it listens) must
# belong to a process named lab-provider.
function Get-ProviderProcess {
    param([Parameter(Mandatory = $true)][string]$LabDir)
    $pidFile = Join-Path (Join-Path $LabDir 'run') 'provider.pid'
    if (-not (Test-Path -LiteralPath $pidFile)) { return $null }
    $text = ([System.IO.File]::ReadAllText($pidFile)).Trim()
    $id = 0
    if (-not [int]::TryParse($text, [ref]$id) -or $id -le 0) { return $null }
    $process = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($null -eq $process -or $process.ProcessName -ne 'lab-provider') { return $null }
    return $process
}

# Stops the provider. Returns $true when a process was stopped.
function Stop-LabProvider {
    param([Parameter(Mandatory = $true)][string]$LabDir)
    $pidFile = Join-Path (Join-Path $LabDir 'run') 'provider.pid'
    $process = Get-ProviderProcess -LabDir $LabDir
    $stopped = $false
    if ($null -ne $process) {
        Stop-Process -Id $process.Id -Force
        [void]$process.WaitForExit(10000)
        $stopped = $true
    }
    if (Test-Path -LiteralPath $pidFile) {
        Remove-Item -LiteralPath $pidFile -Force
    }
    return $stopped
}

# The newest READY line of the provider log, as name -> value.
function Get-ProviderReady {
    param([Parameter(Mandatory = $true)][string]$LabDir)
    $log = Join-Path (Join-Path $LabDir 'logs') 'provider.log'
    $values = @{}
    if (-not (Test-Path -LiteralPath $log)) { return $values }
    $line = Get-Content -LiteralPath $log -ErrorAction SilentlyContinue |
        Where-Object { $_ -match '^\d+ READY ' } | Select-Object -Last 1
    if ($null -eq $line) { return $values }
    foreach ($part in ([string]$line -split ' ')) {
        $index = $part.IndexOf('=')
        if ($index -gt 0) { $values[$part.Substring(0, $index)] = $part.Substring($index + 1) }
    }
    return $values
}

# ---- OpenSSL (the one that ships with Git for Windows) ------------------------

function Find-OpenSsl {
    $git = Get-Command git -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -eq $git) {
        throw 'git was not found. The lab uses the OpenSSL that ships with Git for Windows.'
    }
    $roots = @()
    $dir = Split-Path -Parent $git.Source
    for ($level = 0; $level -lt 4 -and $dir; $level++) {
        $roots += $dir
        $dir = Split-Path -Parent $dir
    }
    foreach ($root in $roots) {
        foreach ($relative in @('mingw64\bin\openssl.exe', 'usr\bin\openssl.exe')) {
            $candidate = Join-Path $root $relative
            if (Test-Path -LiteralPath $candidate) { return $candidate }
        }
    }
    throw "openssl.exe was not found next to git ($($git.Source))."
}

# ---- Starting the provider --------------------------------------------------

# Builds and starts the provider with a hidden window. Its stdout and stderr
# go to logs\provider.log; the provider writes run\provider.pid itself once it
# listens. Returns $false when it was already running.
function Start-LabProvider {
    param([Parameter(Mandatory = $true)][string]$LabDir)
    if ($null -ne (Get-ProviderProcess -LabDir $LabDir)) { return $false }
    if (Test-TcpPort -Port $LabHttpsPort) {
        throw "Another program already listens on 127.0.0.1:$LabHttpsPort. The lab provider needs that port."
    }
    if (Test-TcpPort -Port $LabRelayPort) {
        throw "Another program already listens on 127.0.0.1:$LabRelayPort. The lab relay needs that port."
    }
    $logs = Join-Path $LabDir 'logs'
    $run = Join-Path $LabDir 'run'
    foreach ($dir in @($logs, $run)) { [void](New-Item -ItemType Directory -Force -Path $dir) }
    $pidFile = Join-Path $run 'provider.pid'
    if (Test-Path -LiteralPath $pidFile) { Remove-Item -LiteralPath $pidFile -Force }
    $log = Join-Path $logs 'provider.log'

    # Built here first, so a compile error is shown and not hidden.
    Push-Location -LiteralPath $LabRepoRoot
    try {
        Invoke-Live cargo @('build', '--quiet', '-p', 'nosblox-social', '--example', 'lab-provider', '--offline', '--locked')
    }
    finally {
        Pop-Location
    }

    $serve = ((Get-ProviderCargoArguments) -join ' ') +
        (' serve --dir "{0}" --container {1} --relay-port {2}' -f $LabDir, $LabRecipient, $LabRelayPort)
    $command = 'cargo {0} >> "{1}" 2>&1' -f $serve, $log
    $starter = Start-Process -FilePath $env:ComSpec -ArgumentList ('/d /s /c "{0}"' -f $command) `
        -WorkingDirectory $LabRepoRoot -WindowStyle Hidden -PassThru

    $deadline = (Get-Date).AddSeconds(90)
    while ((Get-Date) -lt $deadline) {
        if ($null -ne (Get-ProviderProcess -LabDir $LabDir) -and
            (Test-TcpPort -Port $LabHttpsPort) -and (Test-TcpPort -Port $LabRelayPort)) {
            return $true
        }
        if ($starter.HasExited) { break }
        Start-Sleep -Milliseconds 300
    }
    $tail = ''
    if (Test-Path -LiteralPath $log) {
        $tail = (@(Get-Content -LiteralPath $log -Tail 5) -join ' | ')
    }
    [void](Stop-LabProvider -LabDir $LabDir)
    throw "The provider did not start. Last log lines: $tail"
}

# ---- LND and the 2-hour rule ------------------------------------------------

# Waits until an LND node reports synced_to_chain. LND calls itself synced
# only while the newest block is less than 2 hours old, and when it starts it
# waits for that before it serves anything. So a lab that sat idle needs one
# new block: it is mined here on a timer, whether or not the node answers yet.
function Wait-LndSynced {
    param(
        [Parameter(Mandatory = $true)][string]$Container,
        [int]$Seconds = 180,
        [int]$FirstBlockAfter = 8
    )
    $deadline = (Get-Date).AddSeconds($Seconds)
    $nextBlock = (Get-Date).AddSeconds($FirstBlockAfter)
    while ((Get-Date) -lt $deadline) {
        $info = Get-LncliJson -Container $Container -Arguments @('getinfo')
        if ((Get-Prop $info 'synced_to_chain' $false) -eq $true) { return }
        if ((Get-Date) -ge $nextBlock) {
            Add-Blocks -Count 1
            $nextBlock = (Get-Date).AddSeconds(15)
        }
        Start-Sleep -Seconds 1
    }
    throw "Timed out waiting for $Container to sync to the chain."
}
