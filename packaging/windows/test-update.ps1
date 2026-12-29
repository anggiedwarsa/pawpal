# Tests that the installer updates a running PawPal silently and opens it again, the way src/data/updater.rs asks
# it to. Uses small stand-ins for PawPal that note that they ran, so nothing has to be compiled first.
# Needs Windows PowerShell and Inno Setup; the test workflow runs it. It installs for real, so not on your own PC.
$ErrorActionPreference = 'Stop'
$work = Join-Path $env:TEMP 'pawpal-update-test'
$ran = Join-Path $work 'ran.txt'
New-Item -ItemType Directory -Force $work | Out-Null

function New-Installer($version) {
    $dist = Join-Path $work $version
    New-Item -ItemType Directory -Force $dist | Out-Null
    $code = @"
public class Pet {
    public static void Main(string[] args) {
        System.IO.File.AppendAllText(@"$ran", "$version " + string.Join(" ", args) + "\n");
        System.Threading.Thread.Sleep(4000);
    }
}
"@
    Add-Type -TypeDefinition $code -OutputAssembly "$dist\pawpal.exe" -OutputType ConsoleApplication
    Add-Type -AssemblyName System.Drawing
    $icon = [System.IO.File]::Create("$dist\pawpal.ico")
    [System.Drawing.SystemIcons]::Application.Save($icon)
    $icon.Close()
    iscc /Q "/DVersion=$version" "/DSource=$dist" "/O$work" "$PSScriptRoot\pawpal.iss"
    if ($LASTEXITCODE -ne 0) { throw "The installer for $version wasn't built" }
    Join-Path $work "PawPal-$version-Windows-Setup.exe"
}

function Install($setup, $options) {
    $done = Start-Process $setup $options -Wait -PassThru
    if ($done.ExitCode -ne 0) { throw "$setup ended with $($done.ExitCode)" }
}

$old = New-Installer '1.0.0'
$new = New-Installer '2.0.0'
$app = Join-Path $env:LOCALAPPDATA 'Programs\PawPal'

Install $old '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
if (Test-Path $ran) { throw 'A silent install by itself should not open PawPal' }
if (-not (Test-Path "$app\unins000.exe")) { throw 'The updater looks for unins000.exe next to PawPal' }

# Still running when the installer starts, as PawPal may be for a moment.
Start-Process "$app\pawpal.exe"
Start-Sleep 1
Install $new '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /REOPEN'
Start-Sleep 2

$found = (Get-Content $ran | ForEach-Object { $_.Trim() }) -join ', '
if ($found -ne '1.0.0, 2.0.0 --updated') { throw "Expected the old one and then the new one, but these ran: $found" }
Write-Output 'Updated and opened again'
