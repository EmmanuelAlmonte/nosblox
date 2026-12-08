<#
.SYNOPSIS
  Shows whether Windows Firewall already allows a port's one launch path, and fails
  if any new nosblox or BO2Rust program path got a firewall rule (a new prompt).

.DESCRIPTION
  Windows Firewall keeps an app's inbound permission by its exact file path, never by
  its bytes (ports-m4.md P4.3, "Stable launch path"). nosblox starts every reachable
  lobby from %LOCALAPPDATA%\nosblox\ports\<package>\active\..., so a new build, repin
  or redeploy replaces bytes at that same path and needs no new permission.

  scripts/check.sh runs it before and after the Windows suite. For a standalone
  build, repin, deploy, or live test, use the same start time for both audits:
    powershell -NoProfile -File apps\desktop\scripts\firewall-path-check.ps1 -Since <time>

  Read-only: it reads firewall rules and the firewall's own event log. It never
  creates, changes or removes a rule and needs no elevation.

  Exit 0: no rule for another nosblox/BO2Rust path was added since -Since, and the
  launch path has no enabled Block rule. Exit 1 otherwise. A missing Allow rule is
  a warning only: Windows asks once on the first reachable lobby on a new PC.
#>
param(
    # Start of the window checked for new rules (default: 24 hours ago).
    [datetime]$Since = (Get-Date).AddHours(-24),
    [string]$Package = 'bo2rust',
    [string]$Output = 'release\t6-session.exe',
    [switch]$Json
)
$ErrorActionPreference = 'Stop'

$stable = Join-Path $env:LOCALAPPDATA "nosblox\ports\$Package\active\$Output"
$watched = '\\nosblox|\\bo2rust|\\t6-[a-z-]+\.exe$'
function Test-SamePath([string]$a, [string]$b) {
    $norm = { param($p) ([Environment]::ExpandEnvironmentVariables($p) -replace '^\\\\\?\\', '' -replace '/', '\').TrimEnd('\').ToLowerInvariant() }
    (& $norm $a) -eq (& $norm $b)
}

# Rules naming the launch path.
$filters = Get-NetFirewallApplicationFilter -All | Where-Object { $_.Program -and (Test-SamePath $_.Program $stable) }
$rules = foreach ($filter in $filters) {
    $rule = $filter | Get-NetFirewallRule
    [pscustomobject]@{
        Id       = $rule.Name
        Action   = "$($rule.Action)"
        Enabled  = "$($rule.Enabled)" -eq 'True'
        Profile  = "$($rule.Profile)"
        Protocol = ($rule | Get-NetFirewallPortFilter).Protocol
        Inbound  = "$($rule.Direction)" -eq 'Inbound'
    }
}

# Rule additions and changes the firewall logged since -Since, for watched programs.
$events = @()
try {
    $events = Get-WinEvent -FilterHashtable @{
        LogName   = 'Microsoft-Windows-Windows Firewall With Advanced Security/Firewall'
        Id        = 2004, 2005, 2006, 2052, 2097, 2099, 2100
        StartTime = $Since
    } -ErrorAction Stop | ForEach-Object {
        $message = $_.Message
        $app = ([regex]'Application Path:\s*(.+)').Match($message).Groups[1].Value.Trim()
        if ($app -match $watched) {
            [pscustomobject]@{
                Time    = $_.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss')
                EventId = $_.Id
                Added   = $_.Id -in 2004, 2097
                Action  = ([regex]'Action:\s*(.+)').Match($message).Groups[1].Value.Trim()
                Path    = $app
                Stable  = Test-SamePath $app $stable
            }
        }
    }
} catch [System.Exception] {
    if ($_.FullyQualifiedErrorId -notmatch 'NoMatchingEventsFound') { throw }
}

$sha = if (Test-Path -LiteralPath $stable) { (Get-FileHash -LiteralPath $stable -Algorithm SHA256).Hash.ToLowerInvariant() } else { $null }
$inboundAllow = @($rules | Where-Object { $_.Inbound -and $_.Enabled -and $_.Action -eq 'Allow' })
$inboundBlock = @($rules | Where-Object { $_.Inbound -and $_.Enabled -and $_.Action -eq 'Block' })
$newPaths = @($events | Where-Object { $_.Added -and -not $_.Stable })
$failures = @()
if ($newPaths.Count) { $failures += "a rule was added for another path since $($Since.ToString('s')): $(($newPaths.Path | Sort-Object -Unique) -join '; ')" }
if ($inboundBlock.Count) { $failures += "the launch path has an enabled Block rule" }
$warnings = @()
if (-not $inboundAllow.Count) { $warnings += "no enabled inbound Allow rule for the launch path yet: Windows asks once at the first reachable lobby on this PC" }

$report = [pscustomobject]@{
    LaunchPath = $stable
    Sha256     = $sha
    Rules      = @($rules)
    Events     = @($events)
    Since      = $Since.ToString('s')
    Failures   = $failures
    Warnings   = $warnings
}
if ($Json) {
    $report | ConvertTo-Json -Depth 4
} else {
    "Launch path: $stable"
    "SHA-256:     $(if ($sha) { $sha } else { '(not there yet)' })"
    "Rules:"
    if ($rules) { $rules | Format-Table Id, Action, Enabled, Profile, Protocol, Inbound -AutoSize | Out-String -Width 250 } else { "  (none)" }
    "Rule changes since $($Since.ToString('s')) for nosblox/BO2Rust programs: $(@($events).Count)"
    if ($events) { $events | Format-Table Time, EventId, Action, Stable, Path -AutoSize | Out-String -Width 250 }
    foreach ($w in $warnings) { "WARN $w" }
    foreach ($f in $failures) { "FAIL $f" }
    if (-not $failures) { "OK no new firewall path" }
}
if ($failures) { exit 1 }
exit 0
