#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$exe = Get-Command rbx-headless -CommandType Application -TotalCount 1 -ErrorAction Stop
$start = [System.Diagnostics.ProcessStartInfo]::new($exe.Source)
$start.UseShellExecute = $false
$start.WorkingDirectory = $PWD.ProviderPath
# Keep filtering even if the checkout is incomplete when the launcher runs.
$exact = [System.Collections.Generic.HashSet[string]]::new(
    [string[]]@(
        'ROBLOX_OPENCLOUD_KEY', 'ROBLOX_PUBLISH_KEY', 'ROBLOSECURITY',
        'GH_TOKEN', 'GITHUB_TOKEN', 'GH_ENTERPRISE_TOKEN', 'GITHUB_ENTERPRISE_TOKEN',
        'AWS_ACCESS_KEY_ID', 'AWS_SECRET_ACCESS_KEY', 'AWS_SESSION_TOKEN',
        'GOOGLE_APPLICATION_CREDENTIALS', 'SSH_AUTH_SOCK', 'DOCKER_AUTH_CONFIG',
        'KUBECONFIG', 'DATABASE_URL', 'REDIS_URL'
    ),
    [System.StringComparer]::OrdinalIgnoreCase
)
$pattern = '(?i)(?:^|_)(?:TOKEN|SECRET|SECRETS|PASSWORD|PASSWD|CREDENTIAL|CREDENTIALS|COOKIE|COOKIES|ROBLOSECURITY|APIKEY|AUTHKEY|PRIVATEKEY|ACCESSKEY|SECRETKEY|CLIENTSECRET|AUTHTOKEN|(?:API|ACCESS|SECRET|PRIVATE|SIGNING|AUTH|PUBLISH|OPENCLOUD|CLIENT|ENCRYPTION|MASTER|APP|BOT|SERVICE)_KEY)(?:_|$)'
foreach ($name in @($start.Environment.Keys)) {
    if ($exact.Contains($name) -or $name -match $pattern) {
        [void]$start.Environment.Remove($name)
    }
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
