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
$ts = 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server'
$rdp = Get-Service -Name TermService
Set-ItemProperty -LiteralPath $ts -Name fDenyTSConnections -Value 1
if ($rdp.Status -ne 'Stopped') {
    Stop-Service -Name TermService
    $rdp.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(25))
}
Set-Service -Name TermService -StartupType Disabled
Write-Output 'Remote Desktop connections disabled and TermService stopped.'
