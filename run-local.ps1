#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$exe = Get-Command rbx-headless -CommandType Application -TotalCount 1 -ErrorAction Stop
$start = [System.Diagnostics.ProcessStartInfo]::new($exe.Source)
$start.UseShellExecute = $false
$start.WorkingDirectory = $PWD.ProviderPath
# Keep filtering even if the checkout is incomplete when the launcher runs.
foreach ($name in @(
    'ROBLOX_OPENCLOUD_KEY', 'ROBLOX_PUBLISH_KEY',
    'GH_TOKEN', 'GITHUB_TOKEN',
    'GH_ENTERPRISE_TOKEN', 'GITHUB_ENTERPRISE_TOKEN'
)) {
    [void]$start.Environment.Remove($name)
}
foreach ($argument in $args) {
    $start.ArgumentList.Add([string]$argument)
}
$child = [System.Diagnostics.Process]::Start($start)
try {
    $child.WaitForExit()
    exit $child.ExitCode
} finally {
    $child.Dispose()
}
