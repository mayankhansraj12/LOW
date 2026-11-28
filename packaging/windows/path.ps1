# Add a folder to the current user's PATH, or take it off with -Remove. The LOW installer
# runs this for its optional "Add the low command to PATH" part, and the uninstaller with
# -Remove. Only HKCU\Environment changes, and its other entries stay as they are,
# %VARIABLES% included (the value keeps its REG_EXPAND_SZ type).
param(
    [Parameter(Mandatory = $true)][string]$Dir,
    [switch]$Remove
)
$ErrorActionPreference = 'Stop'
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
try {
    $old = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    $want = $Dir.TrimEnd('\')
    # PowerShell compares strings without regard to case, as Windows paths are.
    $parts = @($old -split ';' | Where-Object { $_ -and ($_.TrimEnd('\') -ne $want) })
    if (-not $Remove) { $parts += $want }
    $new = $parts -join ';'
    if ($new -ne $old) {
        $key.SetValue('Path', $new, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    }
} finally {
    $key.Close()
}
