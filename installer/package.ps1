# Makes everything a release consists of, out of a finished build:
#
#   pwsh installer/package.ps1 -Build target/release -Out dist -Repo owner/hiddenpool
#
# The files are the installer, the portable folder as a ZIP, their sums and the list for updates.
# The list still has to be signed: see docs/release.md.
param(
    # The folder with hiddenpool.exe and hiddenpool-console.exe.
    [Parameter(Mandatory)] [string] $Build,
    [Parameter(Mandatory)] [string] $Out,
    [Parameter(Mandatory)] [string] $Repo,
    [Parameter(Mandatory)] [string] $Licenses,
    [string] $MakeNsis = 'makensis',
    # Another name for a try on a computer that has the program already.
    [string] $Product = 'HiddenPool'
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = Split-Path $PSScriptRoot
$manifest = Get-Content (Join-Path $root 'Cargo.toml') -Raw
if ($manifest -notmatch '(?m)^version = "(\d+\.\d+\.\d+)"$') { throw 'Cargo.toml has no version' }
$version = $Matches[1]
$name = "HiddenPool-$version-windows-x64"

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$stage = Join-Path $Out 'stage'
$folder = Join-Path $stage 'HiddenPool'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory $folder | Out-Null
Copy-Item (Join-Path $Build 'hiddenpool.exe'), (Join-Path $Build 'hiddenpool-console.exe') $folder
Copy-Item (Join-Path $root 'LICENSE-MIT'), (Join-Path $root 'LICENSE-APACHE'), (Join-Path $root 'NOTICE') $folder
# The libraries, then what is not a library: the typeface, the icons and the logos of systems.
$assets = Join-Path $root 'crates/hp-ui/assets'
$texts = @($Licenses, "$assets/fonts/OFL.txt", "$assets/icons/LICENSE-LUCIDE.txt", "$assets/logos/LICENSE-DEVICON.txt", "$assets/logos/LICENSE-HERMES.txt", "$assets/logos/LICENSE-OPENCLAW.txt") | ForEach-Object { Get-Content $_ -Raw }
Set-Content (Join-Path $folder 'THIRD_PARTY_LICENSES.txt') ($texts -join "`n$('=' * 80)`n") -NoNewline

$setup = Join-Path $Out "$name-setup.exe"
& $MakeNsis -V2 "-DVERSION=$version" "-DSOURCE=$folder" "-DOUTPUT=$setup" "-DPRODUCT=$Product" (Join-Path $PSScriptRoot 'hiddenpool.nsi')

# Beside this file the program keeps its data in its own folder (08 §1.4).
New-Item -ItemType File (Join-Path $folder 'portable.flag') | Out-Null
$portable = Join-Path $Out "$name-portable.zip"
if (Test-Path $portable) { Remove-Item $portable }
Compress-Archive -Path $folder -DestinationPath $portable -CompressionLevel Optimal
Remove-Item -Recurse -Force $stage

function Get-Artifact([string] $path) {
    $file = Get-Item $path
    [ordered]@{
        name   = $file.Name
        url    = "https://github.com/$Repo/releases/download/v$version/$($file.Name)"
        size   = $file.Length
        sha256 = (Get-FileHash $path -Algorithm SHA256).Hash.ToLower()
    }
}
# What crates/hp-core/src/updates.rs reads.
$list = [ordered]@{
    schema      = 1
    product     = 'hiddenpool'
    version     = $version
    released_at = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    notes_url   = "https://github.com/$Repo/releases/tag/v$version"
    artifacts   = [ordered]@{
        'windows-x64' = [ordered]@{
            installer = Get-Artifact $setup
            portable  = Get-Artifact $portable
        }
    }
}
$list | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $Out 'update-manifest.json') -Encoding utf8NoBOM

$sums = foreach ($path in $setup, $portable) {
    '{0}  {1}' -f (Get-FileHash $path -Algorithm SHA256).Hash.ToLower(), (Split-Path $path -Leaf)
}
# `sha256sum -c` takes a line end of Windows for a part of the name.
($sums -join "`n") + "`n" | Set-Content (Join-Path $Out 'SHA256SUMS.txt') -Encoding utf8NoBOM -NoNewline
Get-ChildItem $Out | Select-Object Name, Length
