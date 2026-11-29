$ErrorActionPreference = 'Stop'
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'An elevated SSH session is required.'
}
$policyPath = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services'
if (Test-Path -LiteralPath $policyPath) {
    $policy = Get-ItemProperty -LiteralPath $policyPath
    if ($null -ne $policy.fDenyTSConnections) {
        throw 'Group Policy manages the Remote Desktop connection setting.'
    }
}
$rdpPath = 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp'
if ((Get-ItemProperty -LiteralPath $rdpPath -Name UserAuthentication).UserAuthentication -ne 1) {
    throw 'Network Level Authentication must already be enabled.'
}
Set-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server' -Name fDenyTSConnections -Value 0
Set-Service -Name TermService -StartupType Automatic
Start-Service -Name TermService
$service = Get-Service -Name TermService
$service.WaitForStatus('Running', [TimeSpan]::FromSeconds(25))
Write-Output 'Remote Desktop enabled with Network Level Authentication. Firewall settings were not changed.'
