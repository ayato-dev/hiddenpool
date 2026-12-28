# Installs, installs once more, fails to, moves and removes, and looks each time at what is there:
#
#   pwsh installer/test.ps1 -Setup dist/HiddenPool-0.1.0-windows-x64-setup.exe
#
# On a computer that has the program already, give the installer another name (package.ps1
# -Product) and tell it here as well.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Product = 'HiddenPool'
)
$ErrorActionPreference = 'Stop'

$place = Join-Path $env:LOCALAPPDATA "Programs\$Product"
$new = Join-Path $place 'hiddenpool.new'
$another = "$place in another place"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$Product"
$shortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\$Product.lnk"
if ((Test-Path $place) -or (Test-Path $key)) { throw "$Product is installed here already" }
# The data of whoever runs this stay out of it, and no window appears.
$data = Join-Path ([IO.Path]::GetTempPath()) "hiddenpool-installer-$PID"
$elsewhere = "$data in another place"
$disk = 'P:'
$env:HIDDENPOOL_DATA_DIR = $data
$env:HIDDENPOOL_HEADLESS = '1'

function Assert([bool] $is, [string] $what) {
    if (-not $is) { throw "it is not so: $what" }
    Write-Output "ok: $what"
}
function Invoke-Setup([string] $file, [string[]] $arguments) {
    $done = Start-Process $file -ArgumentList $arguments -PassThru -Wait
    $done.ExitCode
}
function Invoke-Uninstall([string[]] $arguments) {
    # The uninstaller goes on from a copy of itself; with _?= it stays and can be waited for.
    $code = Invoke-Setup (Join-Path $place 'uninstall.exe') ($arguments + "_?=$place")
    $left = Get-ChildItem -Force $place | Where-Object Name -NE 'uninstall.exe'
    if ($left) { throw "it leaves $left" }
    Remove-Item -Recurse -Force $place
    $code
}
function Invoke-Program([string[]] $arguments) {
    & (Join-Path $place 'hiddenpool-console.exe') @arguments
}
function Wait-Program {
    foreach ($try in 1..60) {
        Invoke-Program @('cli', 'system_status') *> $null
        if ($LASTEXITCODE -eq 0) { return }
        Start-Sleep -Milliseconds 500
    }
    Invoke-Program @('cli', 'system_status') 2>&1 | Out-Host
    Get-ChildItem -Recurse -File (Join-Path $env:HIDDENPOOL_DATA_DIR 'logs') | Get-Content -Tail 60 | Out-Host
    throw 'the program does not start'
}
# Begins an installation and comes back as soon as the new file is beside its place.
function Start-Unpacking([string] $file) {
    $begun = Start-Process $Setup -ArgumentList '/S' -PassThru
    while (-not (Test-Path (Join-Path $new $file))) {
        if ($begun.HasExited) { throw 'it is over already' }
        Start-Sleep -Milliseconds 5
    }
    $begun
}

try {
    Assert ((Invoke-Setup $Setup @('/S')) -eq 0) 'it is installed'
    foreach ($file in 'hiddenpool.exe', 'hiddenpool-console.exe', 'uninstall.exe', 'NOTICE', 'THIRD_PARTY_LICENSES.txt') {
        Assert (Test-Path (Join-Path $place $file)) "$file is there"
    }
    Assert (Test-Path $shortcut) 'the shortcut is there'
    Assert ((Get-ItemProperty $key).DisplayName -eq $Product) 'Windows knows it'
    Assert ("$(Invoke-Program @('--version'))" -match '^hiddenpool \d') 'it tells its version'

    # As an update does: the program ends, and the installer starts it again.
    Start-Process (Join-Path $place 'hiddenpool.exe') -ArgumentList '--background'
    Wait-Program
    $update = Start-Process $Setup -ArgumentList '/S', '/R' -PassThru
    Start-Sleep -Seconds 3
    Assert (-not $update.HasExited) 'the installer waits for the end of the program'
    Invoke-Program @('cli', 'app_quit') *> $null
    $update.WaitForExit()
    Assert ($update.ExitCode -eq 0) 'it is installed over the old one'
    Wait-Program
    Assert $true 'the program runs again'
    Invoke-Program @('cli', 'app_quit') *> $null
    Start-Sleep -Seconds 3

    # It runs with data in another place, and the installer knows nothing of them.
    Start-Process (Join-Path $place 'hiddenpool.exe') -ArgumentList '--background', '--data-dir', "`"$elsewhere`""
    $env:HIDDENPOOL_DATA_DIR = $elsewhere
    Wait-Program
    $env:HIDDENPOOL_DATA_DIR = $data
    $update = Start-Process $Setup -ArgumentList '/S', '/R' -PassThru
    Start-Sleep -Seconds 3
    Assert (-not $update.HasExited) 'the installer waits for a program with other data too'
    # The one that has asked for the update is not left without a program.
    $update.WaitForExit()
    Assert ($update.ExitCode -eq 2) 'it does not wait for ever'
    Wait-Program
    Assert $true 'the program that has made room for it runs again'
    foreach ($folder in $data, $elsewhere) {
        $env:HIDDENPOOL_DATA_DIR = $folder
        Invoke-Program @('cli', 'app_quit') *> $null
    }
    $env:HIDDENPOOL_DATA_DIR = $data
    Start-Sleep -Seconds 3
    Remove-Item -Recurse -Force $elsewhere

    # A program with its data in another place comes back to them.
    # -Wait would wait for the program as well.
    (Start-Process $Setup -ArgumentList '/S', '/R', '/DATA', "`"$elsewhere`"" -PassThru).WaitForExit()
    $env:HIDDENPOOL_DATA_DIR = $elsewhere
    Wait-Program
    Assert (Test-Path (Join-Path $elsewhere 'hiddenpool.db')) 'it finds its data in another place'
    Invoke-Program @('cli', 'app_quit') *> $null
    Start-Sleep -Seconds 3
    $env:HIDDENPOOL_DATA_DIR = $data

    # They lie in the root of a disk.
    New-Item -ItemType Directory $elsewhere -Force > $null
    subst $disk $elsewhere
    (Start-Process $Setup -ArgumentList '/S', '/R', '/DATA', "$disk\" -PassThru).WaitForExit()
    $env:HIDDENPOOL_DATA_DIR = "$disk\"
    Wait-Program
    Assert $true 'it finds its data in the root of a disk'
    Invoke-Program @('cli', 'app_quit') *> $null
    Start-Sleep -Seconds 3
    subst $disk /D
    $env:HIDDENPOOL_DATA_DIR = $data

    # An update that cannot be finished: one of the files is held.
    $before = (Get-ChildItem -Force $place).Name
    $held = [IO.File]::Open((Join-Path $place 'NOTICE'), 'Open', 'Read', 'None')
    try {
        Assert ((Invoke-Setup $Setup @('/S')) -eq 2) 'the installer tells that it has failed'
        Assert (-not (Compare-Object $before (Get-ChildItem -Force $place).Name)) 'the old version is there as it was'
        (Start-Process $Setup -ArgumentList '/S', '/R' -PassThru).WaitForExit()
    } finally {
        $held.Close()
    }
    Wait-Program
    Assert $true 'the old version runs again'
    Invoke-Program @('cli', 'app_quit') *> $null
    Start-Sleep -Seconds 3

    # An update that is cut off, as when the computer is switched off.
    $update = Start-Unpacking 'hiddenpool.exe'
    $update.Kill()
    $update.WaitForExit()
    Start-Process (Join-Path $place 'hiddenpool.exe') -ArgumentList '--background'
    Wait-Program
    Assert $true 'the old version is whole and runs'
    Assert (-not (Test-Path $new)) 'what has come of the new one is swept'
    Invoke-Program @('cli', 'app_quit') *> $null
    Start-Sleep -Seconds 3

    # Somebody opens the program while a newer one is on its way.
    $update = Start-Unpacking 'hiddenpool.exe'
    Start-Process (Join-Path $place 'hiddenpool.exe') -ArgumentList '--background'
    Wait-Program
    Start-Sleep -Seconds 3
    Assert (-not $update.HasExited) 'the installer waits for this one too'
    Invoke-Program @('cli', 'app_quit') *> $null
    $update.WaitForExit()
    Assert ($update.ExitCode -eq 0) 'it is installed after that'

    # Into another folder and back again.
    Assert ((Invoke-Setup $Setup @('/S', '/FOLDER', "`"$another`"")) -eq 0) 'it is installed into another folder'
    Assert (Test-Path (Join-Path $another 'hiddenpool.exe')) 'it is in the other folder'
    Assert (-not (Test-Path $place)) 'the copy before is gone'
    Assert ((Invoke-Setup $Setup @('/S', '/FOLDER', "`"$place`"")) -eq 0) 'it is installed into the first folder'
    Assert (-not (Test-Path $another)) 'the copy in the other folder is gone'
    Assert ((Get-ItemProperty $key).InstallLocation -eq $place) 'Windows knows where it is'

    # The network of a browser that stayed open: here it waits to be told what to do.
    $network = [Diagnostics.ProcessStartInfo]::new((Join-Path $place 'hiddenpool.exe'), 'net-worker --route test')
    $network.RedirectStandardInput = $true
    $network = [Diagnostics.Process]::Start($network)
    $code = Invoke-Setup (Join-Path $place 'hiddenpool.exe') @('uninstall-cleanup')
    $network.StandardInput.Close()
    $network.WaitForExit()
    Assert ($code -eq 3) 'it is not removed while its network works for somebody'

    Assert ((Invoke-Uninstall @('/S')) -eq 0) 'it is removed'
    Assert (-not (Test-Path $key)) 'Windows does not know it any more'
    Assert (-not (Test-Path $shortcut)) 'the shortcut is gone'
    Assert (Test-Path (Join-Path $data 'hiddenpool.db')) 'the data are still there'

    # The person names a folder at the start, and nobody names it to the uninstaller.
    Assert ((Invoke-Setup $Setup @('/S')) -eq 0) 'it is installed once more'
    Start-Process (Join-Path $place 'hiddenpool.exe') -ArgumentList '--background', '--data-dir', "`"$elsewhere`""
    $env:HIDDENPOOL_DATA_DIR = $elsewhere
    Wait-Program
    Invoke-Program @('cli', 'app_quit') *> $null
    Start-Sleep -Seconds 3
    # A copy that was not installed goes with its own data.
    New-Item -ItemType Directory $another > $null
    Copy-Item (Join-Path $place 'hiddenpool.exe') $another
    $env:HIDDENPOOL_DATA_DIR = Join-Path $another 'data'
    $code = Invoke-Setup (Join-Path $another 'hiddenpool.exe') @('uninstall-cleanup', '--remove-data')
    Assert ($code -eq 0) 'another copy is taken away'
    Assert (Test-Path (Join-Path $elsewhere 'hiddenpool.db')) 'the data of the installed one are still there'
    $env:HIDDENPOOL_DATA_DIR = $data
    Assert ((Invoke-Uninstall @('/S', '/REMOVEDATA')) -eq 0) 'it is removed with its data'
    Assert (-not (Test-Path $data)) 'the data are gone'
    Assert (-not (Test-Path $elsewhere)) 'and so are those in the folder the person has named'

    # An antivirus has taken the program away.
    Assert ((Invoke-Setup $Setup @('/S')) -eq 0) 'it is installed for the last time'
    Remove-Item (Join-Path $place 'hiddenpool.exe')
    $autostart = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    Set-ItemProperty $autostart 'HiddenPool' (Join-Path $place 'hiddenpool.exe')
    Assert ((Invoke-Uninstall @('/S')) -eq 0) 'it is removed without its program'
    Assert (-not (Get-ItemProperty $autostart).HiddenPool) 'Windows does not start it any more'
    Assert (-not (Test-Path $key)) 'nothing of it is left'
} finally {
    if (Test-Path "$disk\") { subst $disk /D }
    foreach ($folder in $data, $elsewhere, $another) {
        if (Test-Path $folder) { Remove-Item -Recurse -Force $folder -ErrorAction SilentlyContinue }
    }
}
