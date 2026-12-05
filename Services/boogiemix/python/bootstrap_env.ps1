<#
.SYNOPSIS
Defines BoogieMix Python deep-analysis setup or worker behavior.
#>

param(
  [string]$PythonExe = "python",
  [string[]]$PythonExeArgs = @(),
  [string]$VenvPath = ".venv",
  # Model cache the server's worker uses (TORCH_HOME); defaults to the bundled model-cache\torch.
  [string]$TorchHome = "",
  # In-app setup only: where to copy a base Python that lives in a user profile, so the venv works for the
  # service account too (it can't read another user's profile). Empty = build the venv on the base as-is.
  [string]$BasePythonDir = "",
  [switch]$Auto,
  [switch]$Cuda,
  [switch]$CpuOnly,
  [switch]$PrimeDemucsModel,
  [switch]$Force,
  # Deep Analysis 2.0 sound model folder; defaults to <TorchHome>\panns.
  [string]$SoundModelDir = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
# The server's in-app setup passes an absolute path (ProgramData); Join-Path would mangle it.
$venvFull = if ([System.IO.Path]::IsPathRooted($VenvPath)) { $VenvPath } else { Join-Path $root $VenvPath }
# In-app setup: pip gets its own cache beside the venv. The server's account can be denied files in a
# user's %LOCALAPPDATA%\pip\cache written by another account or an elevated run (Errno 13). Kept on
# failure so a retry doesn't re-download PyTorch; deleted once setup succeeds.
$pipCacheDir = $null
if ($BasePythonDir) {
  $pipCacheDir = Join-Path (Split-Path -Parent $venvFull) "pip-cache"
  $env:PIP_CACHE_DIR = $pipCacheDir
}

# Progress markers parsed by the server's in-app setup (boogiemix_setup.rs); the keys are stable, the
# client owns the wording. Keep the total in step with SETUP_TOTAL_STEPS.
$bbStepTotal = 9
function Write-BBStep {
  param([int]$Index, [string]$Key)
  Write-Host "##BB-STEP $Index/$bbStepTotal $Key"
}

# Runs a native command with all output discarded and returns its exit code (1 if it can't start).
# Windows PowerShell 5.1 turns redirected native stderr (e.g. py.exe's "No installed Python found!", pip
# warnings) into a terminating NativeCommandError under $ErrorActionPreference = "Stop".
function Invoke-NativeQuiet {
  param(
    [Parameter(Mandatory = $true)]
    [string]$Command,
    [string[]]$Arguments = @()
  )

  $previousEap = $ErrorActionPreference
  $ErrorActionPreference = "Continue"
  try {
    & $Command @Arguments *> $null
    return $LASTEXITCODE
  } catch {
    return 1
  } finally {
    $ErrorActionPreference = $previousEap
  }
}

# Runs a native command and passes each output line on as it comes (progress lines must not wait for the end).
# Returns the exit code, 1 if the command can't start.
function Invoke-NativeStreamed {
  param(
    [Parameter(Mandatory = $true)]
    [string]$Command,
    [string[]]$Arguments = @()
  )

  $previousEap = $ErrorActionPreference
  $ErrorActionPreference = "Continue"
  try {
    & $Command @Arguments 2>&1 | ForEach-Object { Write-Host $_.ToString() }
    return $LASTEXITCODE
  } catch {
    Write-Host $_.Exception.Message
    return 1
  } finally {
    $ErrorActionPreference = $previousEap
  }
}

# Deep Analysis 2.0: the PANNs sound model (327 MB, CC BY 4.0) from Zenodo, resumable and checksum-verified.
# A failure is only a warning: deep analysis works without it, and Settings can download it later.
function Install-SoundModel {
  param([string]$Python, [string]$Dest)
  Write-Host "Downloading the sound model (327 MB) to $Dest..."
  $code = Invoke-NativeStreamed $Python @("-u", (Join-Path $root "sound_model.py"), "--dest", $Dest)
  if ($code -ne 0) {
    Write-Warning "The sound model could not be downloaded (exit $code). Download it later from Settings."
  }
  return $code
}

$soundModelTorchHome = if ($TorchHome) { $TorchHome } else { Join-Path $root "model-cache\torch" }
$soundModelFull = if ($SoundModelDir) { $SoundModelDir } else { Join-Path $soundModelTorchHome "panns" }

Write-BBStep 1 "python"

# If no explicit -PythonExe was given, resolve Python from known locations before
# falling back to PATH. Exit code 9009 means "not found" on Windows.
if ($PythonExe -eq "python") {
  $pyLauncher = Get-Command "py"     -ErrorAction SilentlyContinue
  $pythonCmd  = Get-Command "python" -ErrorAction SilentlyContinue
  $resolvedExe = $null
  $resolvedArgs = @()

  # Determine which Python version(s) the *bundled* madmom wheel(s) actually
  # target (parsed from the wheel filename's cpXY ABI tag). A build machine
  # only produces a wheel for whatever Python version(s) it happens to have
  # installed (e.g. only 3.11), so this is NOT just a preference — a target
  # machine that ends up with a *different*, merely "generally compatible"
  # version (e.g. 3.12, because that's what happens to already be installed)
  # still gets an ABI mismatch: pip silently skips the incompatible wheel and
  # falls back to a PyPI source build that needs MSVC Build Tools — not
  # present on a typical end-user machine — so madmom silently fails to
  # install. Verified on two real clean-machine installs: the first attempt
  # only *reordered* preference and still settled for an already-installed
  # but mismatched 3.12 when 3.11 wasn't present at all. When a wheel is
  # bundled, only that exact version is acceptable — if it isn't already
  # installed, download and install it (side by side with whatever else is
  # already there) rather than settling for a mismatched "compatible" one.
  $wheelVersions = @()
  $wheelsDir = Join-Path $root "wheels"
  if (Test-Path $wheelsDir) {
    Get-ChildItem -Path $wheelsDir -Filter "madmom-*.whl" -ErrorAction SilentlyContinue | ForEach-Object {
      if ($_.Name -match 'cp(\d)(\d+)-') {
        $wheelVersions += "$($Matches[1]).$($Matches[2])"
      }
    }
  }
  # @(...) forces array semantics even when exactly one wheel matches —
  # otherwise PowerShell unwraps a single-item pipeline result to a bare
  # string, and $wheelVersions[0] would then index a *character* of that
  # string ("3.10"[0] -> "3") instead of the version itself, silently
  # breaking the download-fallback's version lookup below.
  # Newest first, so a stray older wheel never wins the probe/download order.
  $wheelVersions = @($wheelVersions | Select-Object -Unique | Sort-Object { [version]$_ } -Descending)
  $requireExactMatch = $wheelVersions.Count -gt 0
  # Versions this run will accept: only the wheel's own version(s) if a wheel
  # is bundled (no substitutes), otherwise the general compatible range.
  $probeVersions = if ($requireExactMatch) { $wheelVersions } else { @("3.12", "3.11", "3.10") }

  # In-app setup: a shared Python from an earlier run (copied or downloaded) comes first.
  $basePythonExe = if ($BasePythonDir) { Join-Path $BasePythonDir "python.exe" } else { "" }
  if ($basePythonExe -and (Test-Path $basePythonExe)) {
    $wanted = ($probeVersions | ForEach-Object { "'$_'" }) -join ","
    $check = "import sys; raise SystemExit(0 if '%d.%d' % sys.version_info[:2] in ($wanted,) else 1)"
    if ((Invoke-NativeQuiet $basePythonExe @("-c", $check)) -eq 0) {
      $resolvedExe = $basePythonExe
    }
  }

  if ($pyLauncher -and -not $resolvedExe) {
    foreach ($v in $probeVersions) {
      if ((Invoke-NativeQuiet $pyLauncher.Source @("-$v", "--version")) -eq 0) {
        $resolvedExe = $pyLauncher.Source
        $resolvedArgs = @("-$v")
        break
      }
    }
  }

  if (-not $resolvedExe) {
    $candidateList = [System.Collections.Generic.List[string]]::new()
    foreach ($v in $probeVersions) {
      $candidateList.Add("$env:LOCALAPPDATA\Programs\Python\Python$($v.Replace('.',''))\python.exe")
      $candidateList.Add("${env:ProgramFiles}\Python$($v.Replace('.',''))\python.exe")
    }
    if (-not $requireExactMatch) {
      foreach ($p in @(
        "$env:USERPROFILE\miniconda3\python.exe",
        "$env:USERPROFILE\miniforge3\python.exe",
        "$env:USERPROFILE\anaconda3\python.exe"
      )) { $candidateList.Add($p) }
    }
    $resolvedExe = $candidateList | Where-Object {
      $_ -and ($_ -notlike "*\WindowsApps\*") -and (Test-Path $_)
    } | Select-Object -First 1
  }

  # Last resort: whatever py/python resolves to by default. Only acceptable
  # when no specific wheel version is required — a bare `py`/`python` command
  # can resolve to whatever is registered as the system default (possibly an
  # incompatible interpreter like 3.13+, or a compatible-but-mismatched one),
  # which is exactly what this fix avoids when a wheel is bundled.
  if ((-not $resolvedExe) -and (-not $requireExactMatch)) {
    $fallbackList = [System.Collections.Generic.List[string]]::new()
    if ($pyLauncher) { $fallbackList.Add($pyLauncher.Source) }
    if ($pythonCmd)  { $fallbackList.Add($pythonCmd.Source) }
    $resolvedExe = $fallbackList | Where-Object {
      $_ -and ($_ -notlike "*\WindowsApps\*") -and (Test-Path $_)
    } | Select-Object -First 1
    if ($resolvedExe -like "*\py.exe") {
      $resolvedArgs = @("-3")
    }
  }

  if (-not $resolvedExe) {
    # Download whichever version the bundled wheel targets (falls back to
    # 3.12 if no wheel is bundled) — installing a mismatched version here
    # would silently reproduce the exact ABI mismatch this script exists to
    # avoid, just via the "nothing found" path instead of the probing path.
    $downloadMinor = if ($wheelVersions.Count -gt 0) { $wheelVersions[0] } else { "3.12" }
    $patchVersions = @{ "3.12" = "3.12.10"; "3.11" = "3.11.9"; "3.10" = "3.10.11" }
    $pyVersion = $patchVersions[$downloadMinor]
    if (-not $pyVersion) { $pyVersion = "3.12.10"; $downloadMinor = "3.12" }
    Write-Host "No matching Python found - downloading and installing Python $pyVersion..."
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
  }

  if ((-not $resolvedExe) -and $BasePythonDir) {
    # In-app setup runs inside the server (often a service account): the python.org installer is
    # refused there (exit 1625, "forbidden by system policy"). python.org's NuGet package is the same
    # full Python (venv, ensurepip) as a plain zip, so unpack it straight into the shared folder.
    $pkgUrl  = "https://api.nuget.org/v3-flatcontainer/python/$pyVersion/python.$pyVersion.nupkg"
    $staging = "$($BasePythonDir.TrimEnd('\')).download"
    if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
    New-Item -ItemType Directory -Path $staging | Out-Null
    # Expand-Archive in Windows PowerShell 5.1 only accepts a .zip extension.
    $pkgZip = Join-Path $staging "python.zip"
    Write-Host "  Downloading $pkgUrl ..."
    Invoke-WebRequest -Uri $pkgUrl -OutFile $pkgZip -UseBasicParsing
    Write-Host "  Unpacking Python $pyVersion to $BasePythonDir ..."
    Expand-Archive -Path $pkgZip -DestinationPath $staging -Force
    if (Test-Path $BasePythonDir) { Remove-Item -Recurse -Force $BasePythonDir }
    Move-Item -Path (Join-Path $staging "tools") -Destination $BasePythonDir
    Remove-Item -Recurse -Force $staging
    if ((Invoke-NativeQuiet $basePythonExe @("-c", "import ensurepip, venv")) -ne 0) {
      throw "The downloaded Python in $BasePythonDir does not start."
    }
    $resolvedExe = $basePythonExe
  }

  if (-not $resolvedExe) {
    $pyInstaller = Join-Path $env:TEMP "python-$pyVersion-amd64.exe"
    $pyUrl       = "https://www.python.org/ftp/python/$pyVersion/python-$pyVersion-amd64.exe"
    Write-Host "  Downloading $pyUrl ..."
    Invoke-WebRequest -Uri $pyUrl -OutFile $pyInstaller -UseBasicParsing
    Write-Host "  Installing Python $pyVersion (user install, no elevation required)..."
    $installArgs = @("/quiet", "InstallAllUsers=0", "PrependPath=1", "Include_launcher=1")
    $proc = Start-Process -FilePath $pyInstaller -ArgumentList $installArgs -Wait -PassThru
    Remove-Item $pyInstaller -ErrorAction SilentlyContinue
    if ($proc.ExitCode -ne 0) {
      throw "Python installer failed with exit code $($proc.ExitCode)."
    }
    # Reload PATH so the new install is visible in this session
    $userPath    = [System.Environment]::GetEnvironmentVariable("PATH", "User")
    $machinePath = [System.Environment]::GetEnvironmentVariable("PATH", "Machine")
    $env:PATH    = $userPath + ";" + $machinePath
    $pyCmd2     = Get-Command "py"     -ErrorAction SilentlyContinue
    $pythonCmd2 = Get-Command "python" -ErrorAction SilentlyContinue
    if ($pyCmd2) {
      if ((Invoke-NativeQuiet $pyCmd2.Source @("-$downloadMinor", "--version")) -eq 0) {
        $resolvedExe = $pyCmd2.Source
        $resolvedArgs = @("-$downloadMinor")
      }
    }
    if (-not $resolvedExe) {
      $cl2 = [System.Collections.Generic.List[string]]::new()
      $cl2.Add("$env:LOCALAPPDATA\Programs\Python\Python$($downloadMinor.Replace('.',''))\python.exe")
      if ((-not $requireExactMatch) -and $pythonCmd2) { $cl2.Add($pythonCmd2.Source) }
      $resolvedExe = $cl2 | Where-Object {
        $_ -and ($_ -notlike "*\WindowsApps\*") -and (Test-Path $_)
      } | Select-Object -First 1
    }
    if (-not $resolvedExe) {
      throw "Python was installed but still cannot be found. Please restart the terminal and re-run this script."
    }
  }

  $PythonExe = $resolvedExe
  $PythonExeArgs = $resolvedArgs + $PythonExeArgs
  Write-Host "Using Python: $PythonExe $($resolvedArgs -join ' ')"
}

$bundledTorchHome = Join-Path $root "model-cache\torch"
$torchHome       = if ($TorchHome) { $TorchHome } else { $bundledTorchHome }
$constraintsPath = Join-Path $root "constraints.txt"
$cudaIndexUrl    = "https://download.pytorch.org/whl/cu128"
$cpuIndexUrl     = "https://download.pytorch.org/whl/cpu"
# Both GPU-tier models the 3-tier selector can actually choose at runtime
# (server-rs deep_analysis.rs: MODEL_LIGHT="htdemucs", MODEL_HEAVY="mdx_extra_q",
# the default heavy tier when GPU is available). The third tier, "hpss", needs
# no downloaded weights (pure numpy/librosa/scipy heuristics), so it's not
# primed here. Priming both up front means the app never has to opportunistically
# download+cache a model mid-analysis on first use of a given tier.
$demucsModelsToPrime = @("htdemucs", "mdx_extra_q")

if ($CpuOnly -and $Cuda) {
  throw "Use only one of -CpuOnly or -Cuda."
}

if (-not $CpuOnly -and -not $Cuda -and -not $Auto) {
  $Auto = $true
}

function Invoke-NativeChecked {
  param(
    [Parameter(Mandatory = $true)]
    [string]$Command,
    [string[]]$Arguments = @()
  )

  $previousEap = $ErrorActionPreference
  $ErrorActionPreference = "Continue"
  try {
    $output = & $Command @Arguments 2>&1 | ForEach-Object { $_.ToString() }
  } finally {
    $ErrorActionPreference = $previousEap
  }
  if ($output) { $output | Write-Host }
  if ($LASTEXITCODE -ne 0) {
    $detail = ($output -join "`n").Trim()
    if ($detail) {
      throw "$Command failed with exit code $LASTEXITCODE`n$detail"
    }
    throw "$Command failed with exit code $LASTEXITCODE"
  }
}

Write-BBStep 2 "venv"
if ((Test-Path $venvFull) -and $Force) {
  Remove-Item -Recurse -Force $venvFull
}

if ($BasePythonDir -and -not (Test-Path $venvFull)) {
  $basePrefix = (& $PythonExe @PythonExeArgs -c "import sys; print(sys.base_prefix)" | Select-Object -Last 1).Trim()
  if ($LASTEXITCODE -ne 0 -or -not $basePrefix) {
    throw "Could not read the Python install folder from $PythonExe."
  }
  $profilesRoot = (Split-Path -Parent $env:PUBLIC).TrimEnd('\') + '\'
  if ([string]::Equals($basePrefix.TrimEnd('\'), $BasePythonDir.TrimEnd('\'), [System.StringComparison]::OrdinalIgnoreCase)) {
    # Already the shared copy (an earlier run's, or just downloaded): keep it.
  } elseif ($basePrefix.StartsWith($profilesRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
    Write-Host "Copying Python from $basePrefix to $BasePythonDir (shared, so the BoogieBox service can use it too)..."
    if (Test-Path $BasePythonDir) { Remove-Item -Recurse -Force $BasePythonDir }
    $excluded = @("Lib\site-packages", "Lib\test", "Doc", "Scripts") | ForEach-Object { Join-Path $basePrefix $_ }
    & "$env:SystemRoot\System32\robocopy.exe" $basePrefix $BasePythonDir /E /XD @excluded /NFL /NDL /NJH /NJS /NP | Out-Null
    # robocopy: 0-7 = success, 8+ = failure.
    if ($LASTEXITCODE -ge 8) { throw "Copying Python to $BasePythonDir failed (robocopy exit $LASTEXITCODE)." }
    $PythonExe = Join-Path $BasePythonDir "python.exe"
    $PythonExeArgs = @()
    Invoke-NativeChecked $PythonExe @("-c", "import ensurepip, venv")
  } elseif (Test-Path $BasePythonDir) {
    Remove-Item -Recurse -Force $BasePythonDir
  }
}

if (-not (Test-Path $venvFull)) {
  Invoke-NativeChecked $PythonExe ($PythonExeArgs + @("-m", "venv", $venvFull))
}

$py  = Join-Path $venvFull "Scripts\python.exe"
$pip = Join-Path $venvFull "Scripts\pip.exe"

Write-BBStep 3 "tools"
# torch 2.11.0 itself declares `setuptools<82`, so the torch/torchaudio install
# below re-downgrades this on its own (re-asserted again afterward - see the
# setuptools floor comment near the PyTorch install branch for the CVE detail).
Invoke-NativeChecked $py @("-m", "pip", "install", "--upgrade", "pip", "setuptools>=78.1.1,<82", "wheel")
Invoke-NativeChecked $pip @("install", "--upgrade", "-c", $constraintsPath, "Cython>=3,<4", "numpy>=1.26.4,<3")

New-Item -ItemType Directory -Force -Path $torchHome | Out-Null
$env:TORCH_HOME = $torchHome
# A release built with the model cache ships the Demucs weights; copy them to the worker's cache so the
# first analysis (and the priming below) doesn't download them again.
if (($torchHome -ne $bundledTorchHome) -and (Test-Path (Join-Path $bundledTorchHome "hub"))) {
  try {
    Copy-Item -Path (Join-Path $bundledTorchHome "*") -Destination $torchHome -Recurse -Force
    Write-Host "Copied bundled Demucs models to $torchHome"
  } catch {
    Write-Warning "Could not copy the bundled Demucs models (they will be downloaded instead): $($_.Exception.Message)"
  }
}

function Test-NvidiaGpu {
  return (Invoke-NativeQuiet "nvidia-smi") -eq 0
}

function Test-TorchCuda {
  & $py -c "import torch; raise SystemExit(0 if torch.cuda.is_available() else 1)"
  return $LASTEXITCODE -eq 0
}

function Reset-TorchPackages {
  # pip uninstall warns (to stderr) when packages aren't installed yet; that's fine - suppress.
  # torchvision is not a dependency of demucs/openunmix/dora-search - it's uninstalled here
  # in case a prior venv still has it, so its Pillow dependency doesn't linger unpatched.
  $null = Invoke-NativeQuiet $pip @("uninstall", "-y", "torch", "torchvision", "torchaudio")
}

function Install-TorchCpu {
  Write-Host "Installing CPU PyTorch..."
  Reset-TorchPackages
  # Deliberately NOT passing -c constraintsPath here: pip's resolver has previously
  # picked a torch/torchaudio version *mismatch* (e.g. torch 2.10.0 + torchaudio
  # 2.11.0 - never released as a pair) when a constraints file gave it a reason to
  # explore alternate torch versions during this --force-reinstall. Let torch and
  # torchaudio resolve to their natural matched-latest pair; the setuptools floor
  # is re-asserted afterward without touching torch/torchaudio (see below).
  Invoke-NativeChecked $pip @("install", "--upgrade", "--force-reinstall", "torch", "torchaudio", "--index-url", $cpuIndexUrl)
}

function Install-TorchCuda {
  Write-Host "Installing CUDA PyTorch from $cudaIndexUrl..."
  Reset-TorchPackages
  Invoke-NativeChecked $pip @("install", "--upgrade", "--force-reinstall", "torch", "torchaudio", "--index-url", $cudaIndexUrl)
  if (-not (Test-TorchCuda)) {
    throw "CUDA PyTorch installed, but torch.cuda.is_available() is false."
  }
}

Write-BBStep 4 "torch"
$torchMode = $null
if ($CpuOnly) {
  Install-TorchCpu
  $torchMode = "cpu"
} elseif ($Cuda) {
  Install-TorchCuda
  $torchMode = "cuda"
} elseif ($Auto -and (Test-NvidiaGpu)) {
  try {
    Install-TorchCuda
    $torchMode = "cuda"
  } catch {
    Write-Warning "CUDA PyTorch setup failed: $($_.Exception.Message)"
    Write-Warning "Falling back to CPU PyTorch."
    Install-TorchCpu
    $torchMode = "cpu"
  }
} else {
  Install-TorchCpu
  $torchMode = "cpu"
}

# torch's --force-reinstall re-resolves its own `setuptools<82` requirement from
# scratch and lands on whatever pip finds first (observed: 78.1.0, one patch below
# the GHSA-5rjg-fvgr-3xxf fix). Re-assert the floor now, naming only setuptools so
# pip has no reason to touch the already-installed, already-matched torch/torchaudio.
Invoke-NativeChecked $py @("-m", "pip", "install", "--upgrade", "setuptools>=78.1.1,<82")

Write-BBStep 5 "packages"
Invoke-NativeChecked $pip @("install", "--no-build-isolation", "-c", $constraintsPath, "-r", (Join-Path $root "requirements.txt"))

Write-BBStep 6 "extras"
# madmom: try pre-built bundled wheel first, then fall back to PyPI source build (requires MSVC).
Write-Host "Installing madmom (neural beat tracking)..."
$wheelsDir = Join-Path $root "wheels"
$madmomOk  = $false

if (Test-Path $wheelsDir) {
  Write-Host "  Trying bundled wheel from $wheelsDir..."
  if ((Invoke-NativeQuiet $pip @("install", "--find-links", $wheelsDir, "madmom>=0.16.1")) -eq 0) {
    $madmomOk = $true
    Write-Host "  madmom installed from bundled wheel."
  } else {
    Write-Warning "  No compatible bundled wheel found - trying PyPI source build..."
  }
}

if (-not $madmomOk) {
  if ((Invoke-NativeQuiet $pip @("install", "madmom>=0.16.1")) -eq 0) {
    $madmomOk = $true
    Write-Host "  madmom installed from source."
  } else {
    Write-Warning "madmom install failed - neural beat tracking will be unavailable."
    Write-Warning "To fix: run Services\boogiemix\python\build-wheels.bat on the build machine (requires MSVC Build Tools), then rebuild and redeploy."
  }
}

# diffq: required by mdx_extra_q Demucs model. Has a C extension - try bundled wheel first.
Write-Host "Installing diffq (required by mdx_extra_q Demucs model)..."
$diffqOk = $false

if (Test-Path $wheelsDir) {
  if ((Invoke-NativeQuiet $pip @("install", "--find-links", $wheelsDir, "diffq>=0.2.4")) -eq 0) {
    $diffqOk = $true
    Write-Host "  diffq installed from bundled wheel."
  } else {
    Write-Warning "  No compatible bundled diffq wheel found - trying PyPI source build..."
  }
}

if (-not $diffqOk) {
  if ((Invoke-NativeQuiet $pip @("install", "diffq>=0.2.4")) -eq 0) {
    Write-Host "  diffq installed from source."
  } else {
    Write-Warning "diffq install failed - mdx_extra_q Demucs model will not work."
    Write-Warning "To fix: run Services\boogiemix\python\build-wheels.bat on the build machine (requires MSVC Build Tools), then rebuild and redeploy."
  }
}

Write-BBStep 7 "models"
if ($PrimeDemucsModel) {
  foreach ($model in $demucsModelsToPrime) {
    Write-Host "Priming Demucs model cache for $model..."
    try {
      Invoke-NativeChecked $py @("-c", "from demucs.pretrained import get_model; get_model('$model'); print('Demucs model ready: $model')")
    } catch {
      Write-Warning "Model priming failed for $model (will be downloaded on first analysis run instead): $($_.Exception.Message)"
    }
  }
}

Write-BBStep 8 "sound_model"
$null = Install-SoundModel $py $soundModelFull

Write-BBStep 9 "check"
Invoke-NativeChecked $py @("-c", "import torch, demucs")
if ($pipCacheDir -and (Test-Path $pipCacheDir)) {
  Remove-Item -Recurse -Force $pipCacheDir -ErrorAction SilentlyContinue
}

Write-Host "BoogieMix deep-analysis worker environment ready: $venvFull"
Write-Host "PyTorch mode: $torchMode"
Write-Host "Torch model cache: $torchHome"
Write-Host "Sound model folder: $soundModelFull"
exit 0
