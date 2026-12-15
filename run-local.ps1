#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$exe = Get-Command rbx-headless -CommandType Application -ErrorAction Stop
$start = [System.Diagnostics.ProcessStartInfo]::new($exe.Source)
$start.UseShellExecute = $false
$start.WorkingDirectory = $PWD.ProviderPath
foreach ($name in Get-Content -LiteralPath "$PSScriptRoot/src/credential-env.txt") {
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
