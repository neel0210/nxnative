<#
.SYNOPSIS
    Builds win\dist\nxnative-builder\nxnative-builder.exe (the NXNative Windows GUI) with PyInstaller.

.DESCRIPTION
    Checks for Python 3.12-3.14 with tkinter, creates/reuses a build venv at win\build\venv,
    installs the pinned dependencies from win\requirements-build.txt, import-checks them, runs
    PyInstaller with win\nxnative-builder.spec (onedir, windowed, no UPX), then smoke-checks the
    exe with --version and --help. Every step fails loudly: a non-zero exit means no usable exe.

    The exe is the GUI only. It drives a repository checkout found beside/above it and runs the
    pipeline under the PC's own Python 3.12+; see "Windows executable" in win\README.md.

.PARAMETER Clean
    Delete the previous dist folder, PyInstaller work folder and build venv first (full rebuild).

.PARAMETER Python
    The Python to build with (path to python.exe). Default: the first of python, python3, py -3
    on PATH that is 3.12-3.14 with tkinter.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File win\build_exe.ps1
    powershell -ExecutionPolicy Bypass -File win\build_exe.ps1 -Clean
#>
[CmdletBinding()]
param(
    [switch]$Clean,
    [string]$Python
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$WinDir  = $PSScriptRoot
$RepoDir = Split-Path -Parent $WinDir
$Spec    = Join-Path $WinDir 'nxnative-builder.spec'
$Reqs    = Join-Path $WinDir 'requirements-build.txt'
$DistDir = Join-Path $WinDir 'dist'
$AppDir  = Join-Path $DistDir 'nxnative-builder'
$Exe     = Join-Path $AppDir 'nxnative-builder.exe'
$WorkDir = Join-Path $WinDir 'build\pyinstaller'
$VenvDir = Join-Path $WinDir 'build\venv'
$VenvPy  = Join-Path $VenvDir 'Scripts\python.exe'

function Fail([string]$Message) { throw "build_exe: $Message" }

function Invoke-Checked([string]$What, [string]$ExePath, [string[]]$Arguments) {
    Write-Host "==> $What"
    & $ExePath @Arguments
    if ($LASTEXITCODE -ne 0) { Fail "$What failed (exit code $LASTEXITCODE)" }
}

function Rest-Args([string[]]$Command) {
    # $Command[1..0] is @(1, 0), not empty, so a one-word command needs this guard
    if ($Command.Count -gt 1) { return $Command[1..($Command.Count - 1)] }
    return @()
}

function Test-Python([string[]]$Command) {
    # Prints "major.minor" when the command is a Python 3.12-3.14 with tkinter, else nothing.
    # 3.15+ is refused for now: several pinned dependencies have no cp315 wheels yet.
    try {
        $probe = 'import sys, tkinter; print("%d.%d" % sys.version_info[:2])'
        $probeArgs = @(Rest-Args $Command) + @('-c', $probe)
        $out = & $Command[0] @probeArgs 2>$null
        if ($LASTEXITCODE -ne 0 -or -not $out) { return $null }
        $v = [version]($out | Select-Object -Last 1)
        if ($v -ge [version]'3.12' -and $v -lt [version]'3.15') { return $v }
    } catch { }
    return $null
}

foreach ($f in @($Spec, $Reqs, (Join-Path $WinDir 'gui.pyw'))) {
    if (-not (Test-Path -LiteralPath $f)) { Fail "missing $f -- run this from a full repository checkout" }
}

# ---- find a Python to build with ----
$candidates = @()
if ($Python) { $candidates += , @($Python) }
$candidates += , @('python')
$candidates += , @('python3')
$candidates += , @('py', '-3')
$basePy = $null; $baseVer = $null
foreach ($c in $candidates) {
    if ($c[0] -ne $Python -and -not (Get-Command $c[0] -ErrorAction SilentlyContinue)) { continue }
    $v = Test-Python $c
    if ($v) { $basePy = $c; $baseVer = $v; break }
    Write-Host "    $($c -join ' '): not a usable Python 3.12-3.14 with tkinter, skipping"
}
if (-not $basePy) {
    Fail 'no Python 3.12-3.14 with tkinter found. Install Python from python.org (tick "Add python.exe to PATH"; the Microsoft Store build may lack tkinter), or pass -Python <path to python.exe>.'
}
Write-Host "==> Building with $($basePy -join ' ') (Python $baseVer), repository at $RepoDir"

if ($Clean) {
    foreach ($d in @($AppDir, $WorkDir, $VenvDir)) {
        if (Test-Path -LiteralPath $d) { Write-Host "==> Clean: removing $d"; Remove-Item -LiteralPath $d -Recurse -Force }
    }
}

# ---- venv + pinned dependencies ----
if (-not (Test-Path -LiteralPath $VenvPy)) {
    Invoke-Checked "Creating build venv at $VenvDir" $basePy[0] @(@(Rest-Args $basePy) + @('-m', 'venv', $VenvDir))
    if (-not (Test-Path -LiteralPath $VenvPy)) { Fail "venv creation produced no $VenvPy" }
}
Invoke-Checked 'Installing pinned dependencies (win\requirements-build.txt)' $VenvPy @(
    '-m', 'pip', 'install', '--disable-pip-version-check', '--no-input', '-r', $Reqs)

# One line, no here-string: Windows PowerShell 5.1 mangles multiline native arguments
$importCheck = "import sys, importlib, PyInstaller, capstone, lz4.block, fontTools, PIL, unicorn, zbic; " +
               "assert capstone.cs_version()[0] == 5, 'capstone must be 5.x'; " +
               "importlib.import_module('backports.zstd') if sys.version_info < (3, 14) else None; " +
               "print('imports ok: PyInstaller', PyInstaller.__version__, '| capstone', capstone.__version__)"
Invoke-Checked 'Import-checking the pinned dependencies' $VenvPy @('-c', $importCheck)

# ---- PyInstaller (onedir; see the spec for why not onefile/UPX) ----
$pyiArgs = @('-m', 'PyInstaller', '--noconfirm', '--distpath', $DistDir, '--workpath', $WorkDir)
if ($Clean) { $pyiArgs += '--clean' }
$pyiArgs += $Spec
Invoke-Checked 'Running PyInstaller (win\nxnative-builder.spec)' $VenvPy $pyiArgs

if (-not (Test-Path -LiteralPath $Exe)) { Fail "PyInstaller finished but $Exe does not exist" }
if (-not (Test-Path -LiteralPath (Join-Path $AppDir '_internal'))) { Fail "$AppDir\_internal is missing: this is not the onedir layout the spec asks for" }

# ---- smoke check: --version/--help must exit 0 without opening a window ----
foreach ($arg in @('--version', '--help')) {
    Write-Host "==> Smoke check: nxnative-builder.exe $arg"
    $p = Start-Process -FilePath $Exe -ArgumentList $arg -Wait -PassThru -WindowStyle Hidden
    if ($p.ExitCode -ne 0) { Fail "smoke check failed: nxnative-builder.exe $arg exited $($p.ExitCode)" }
}

$sizeMb = [math]::Round((Get-ChildItem -LiteralPath $AppDir -Recurse -File | Measure-Object Length -Sum).Sum / 1MB, 1)
Write-Host ''
Write-Host "Built $Exe ($sizeMb MB with _internal\)"
Write-Host 'Keep the whole nxnative-builder folder together. It works as built (win\dist\nxnative-builder,'
Write-Host 'the repository is found three folders up), copied into the repository root, or anywhere with'
Write-Host 'NXW_REPO set to the repository folder. The PC still needs Python 3.12+ for the pipeline itself.'
