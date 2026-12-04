param(
    [ValidateSet("Native","WSL")] [string]$Mode = "Native",
    [string]$Repo = "",
    [string]$Distro = "octanode",
    [int]$Port = 8765
)
$ErrorActionPreference = "Stop"
if (-not (Get-Command dotnet -ErrorAction SilentlyContinue)) { throw ".NET 8 SDK is required to build the Windows shell." }
if (-not $Repo) {
    if ($Mode -eq "WSL") { throw "Pass -Repo with the absolute WSL checkout path, e.g. /root/umbra." }
    $Repo = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
}
if ($Mode -eq "Native" -and -not (Get-Command py -ErrorAction SilentlyContinue)) { throw "Python 3 (Windows py launcher) is required." }
if ($Mode -eq "WSL" -and -not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) { throw "WSL2 is required for this execution mode." }
$Project = Join-Path $PSScriptRoot "desktop/UMBRA.Console.csproj"
& dotnet run --configuration Release --project $Project -- --mode $Mode.ToLowerInvariant() --repo $Repo --distro $Distro --port $Port
if ($LASTEXITCODE -ne 0) { throw "UMBRA desktop exited with code $LASTEXITCODE" }
