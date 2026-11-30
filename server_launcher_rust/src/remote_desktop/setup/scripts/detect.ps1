$ErrorActionPreference = 'Stop'
function Field($scope, $key, $value) {
    $safe = ([string]$value).Replace('%', '%25') -replace '[\r\n\t]', ''
    "SLD/1`tfield`t$scope`t$key`t$safe"
}
function Flag($scope, $key, $value) { Field $scope $key ([int][bool]$value) }

$current = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$ts = 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server'
$rdp = Get-Service TermService -ErrorAction SilentlyContinue
$rdpService = Get-CimInstance Win32_Service -Filter "Name = 'TermService'" -ErrorAction SilentlyContinue
$services = @(Get-Service)
$sshd = $services | Where-Object Name -EQ 'sshd'
$vnc = @($services | Where-Object Name -Match '^(tvnserver|uvnc_service|vncserver|winvnc|TigerVNC)(?:$|[-_])')
$rdpTcp = Get-ItemProperty "$ts\WinStations\RDP-Tcp" -ErrorAction SilentlyContinue
$port = $rdpTcp.PortNumber
if (-not $port) { $port = 3389 }
$policy = Get-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services' -ErrorAction SilentlyContinue
$enabled = $policy.fDenyTSConnections
if ($null -eq $enabled) { $enabled = (Get-ItemProperty $ts -ErrorAction SilentlyContinue).fDenyTSConnections }
$nla = $policy.UserAuthentication
if ($null -eq $nla) { $nla = $rdpTcp.UserAuthentication }
$home = $current.EditionID -match '^(Core|Starter)'
"SLD/1`tbegin"
Field host os_id windows
Field host os_pretty_name "$($current.ProductName) ($($current.EditionID))"
Field host os_version $current.CurrentBuildNumber
if ($current.EditionID) { Flag host windows_home_edition $home }
if ($nla -eq 0 -or $nla -eq 1) { Flag host windows_rdp_nla ($nla -eq 1) }
if ($sshd) {
    Field host windows_sshd_state $sshd.Status
} else {
    Field host windows_sshd_state 'Not registered'
}
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
Flag host windows_admin ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator))
Field rdp configured_port $port
Flag rdp installed ($rdp -and -not $home)
Flag rdp unit_present $rdp
Flag rdp unit_active ($rdp.Status -eq 'Running')
if ($rdpService.StartMode -eq 'Auto') { Flag rdp unit_enabled $true }
elseif ($rdpService.StartMode -in @('Manual', 'Disabled')) { Flag rdp unit_enabled $false }
if ($null -ne $enabled) { Flag rdp connection_enabled (-not $home -and $enabled -eq 0) }
Flag vnc installed ($vnc.Count -gt 0)
Flag vnc unit_present ($vnc.Count -gt 0)
if ($vnc.Count -eq 1) {
    Field vnc windows_service $vnc[0].Name
    Flag vnc unit_active ($vnc[0].Status -eq 'Running')
}
if (Get-Command Get-NetTCPConnection -ErrorAction SilentlyContinue) {
    $vncPids = @(Get-CimInstance Win32_Service | Where-Object { $_.Name -in $vnc.Name -and $_.ProcessId } | ForEach-Object ProcessId)
    Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | ForEach-Object {
        $scope = if ($_.LocalPort -eq $port) { 'rdp' } elseif ($_.OwningProcess -in $vncPids -or $_.LocalPort -in (5900..5910)) { 'vnc' }
        if ($scope) { "SLD/1`tlistener`t$scope`t$($_.LocalAddress)`t$($_.LocalPort)`t-`t$($_.OwningProcess)`t-" }
    }
}
"SLD/1`tend"
