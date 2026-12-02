# Builds the GameTable server for Linux and installs it on the live server (the local machine; the
# Google Cloud VM this used to target was retired on 2026-12-01).
#
#   pwsh tools/deploy-server.ps1            test, build, upload, trial, back up, swap in, restart
#   pwsh tools/deploy-server.ps1 -DryRun    the same up to the trial: the new build runs on the server
#                                           against a copy of the database (port 51299); the live
#                                           server is untouched
#   -SkipTests                              skip `cargo test -p gametable-server`
#   -Force                                  deploy even while players are connected (they are
#                                           disconnected by the restart)
#
# The Linux binary is built in WSL. Connection details live in tools/deploy-server.local.json (not
# committed):
#   { "host": "192.168.1.119", "user": "jvthompson", "serverFolder": "/home/jvthompson/gt_server",
#     "port": 51234, "keyPath": "optional path to an OpenSSH private key" }
# It uses Windows' OpenSSH (ssh, scp) with key login. The remote half is tools/server/update-server.sh;
# tools/server/gametable.service is a copy of the service the server runs under (installed by hand).
param([switch]$DryRun, [switch]$SkipTests, [switch]$Force)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$configPath = Join-Path $PSScriptRoot 'deploy-server.local.json'
if (-not (Test-Path $configPath)) {
  throw "Missing $configPath. Create it with: { ""host"": ""<ip>"", ""user"": ""<ssh user>"", ""serverFolder"": ""<path>"" }"
}
$config = Get-Content $configPath -Raw | ConvertFrom-Json
$target = "$($config.user)@$($config.host)"
$serverFolder = $config.serverFolder
$port = if ($config.port) { $config.port } else { 51234 }
$sshOptions = @('-o', 'BatchMode=yes', '-o', 'ConnectTimeout=10')
if ($config.keyPath) { $sshOptions += @('-i', $config.keyPath) }

function Step([string]$message) { Write-Host "==> $message" -ForegroundColor Cyan }

# Runs a command on the server; returns its output lines, throws if it fails.
function Invoke-Remote([string]$command) {
  $output = & ssh @sshOptions $target $command 2>&1
  if ($LASTEXITCODE -ne 0) {
    $output | ForEach-Object { Write-Host $_ }
    throw "Remote command failed ($LASTEXITCODE): $command"
  }
  return $output
}

function Send-File([string]$localPath, [string]$remotePath) {
  & scp -q @sshOptions $localPath "${target}:$remotePath"
  if ($LASTEXITCODE -ne 0) { throw "Upload failed: $localPath" }
}

function In-Wsl([string]$command) {
  $output = & wsl -e bash -lc $command
  if ($LASTEXITCODE -ne 0) { throw "WSL command failed: $command" }
  return $output
}

Step "Checking the connection to $target"
Invoke-Remote "test -d '$serverFolder' && systemctl is-active gametable" | Out-Null

if (-not $DryRun -and -not $Force) {
  $connections = (Invoke-Remote "ss -Htn state established '( sport = :$port )' | wc -l").Trim()
  if ([int]$connections -gt 0) {
    throw "$connections player connection(s) are open on port $port; the restart would disconnect them. Use -Force to deploy anyway."
  }
}

if (-not $SkipTests) {
  Step 'Testing the server'
  Push-Location $root
  try {
    cargo test -p gametable-server
    if ($LASTEXITCODE -ne 0) { throw 'Server tests failed' }
  } finally { Pop-Location }
}

Step 'Building the Linux server in WSL'
$wslRoot = (In-Wsl "wslpath -a '$($root -replace '\\', '/')'").Trim()
In-Wsl "cd '$wslRoot' && CARGO_TARGET_DIR=`$HOME/gametable-target cargo build --release -p gametable-server" | Out-Host
$binary = (In-Wsl 'echo $HOME/gametable-target/release/gametable-server').Trim()

Step 'Checking the C library version'
$needed = (In-Wsl "objdump -T '$binary' | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1").Trim()
$installed = ((Invoke-Remote 'ldd --version | head -1') -split '\s+')[-1].Trim()
Write-Host "   the server needs glibc $needed; the machine has $installed"
if ([version]$needed -gt [version]$installed) {
  throw "The Linux build needs glibc $needed but the server has $installed. Build on an older Linux (e.g. the CI's Ubuntu 22.04)."
}

Step "Uploading to $($config.host)"
$staging = Join-Path $root 'dist/server'
New-Item -ItemType Directory -Force $staging | Out-Null
$localBinary = Join-Path $staging 'gametable-server'
In-Wsl "cp '$binary' '$((In-Wsl "wslpath -a '$($localBinary -replace '\\', '/')'").Trim())'" | Out-Null
Write-Host ("   {0:N1} MB" -f ((Get-Item $localBinary).Length / 1MB))
Send-File $localBinary "$serverFolder/gametable-server.new"
# The remote script goes up with Unix line endings, whatever the checkout uses.
$updateScript = Join-Path $staging 'update-server.sh'
$scriptText = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'server/update-server.sh')).Replace("`r`n", "`n")
[IO.File]::WriteAllText($updateScript, $scriptText, (New-Object System.Text.UTF8Encoding($false)))
Send-File $updateScript 'gametable-update-server.sh'

$mode = if ($DryRun) { 'trial' } else { 'deploy' }
$remoteCommand = "chmod +x '$serverFolder/gametable-server.new'; bash ~/gametable-update-server.sh $mode '$serverFolder' $port; status=`$?; rm -f ~/gametable-update-server.sh; exit `$status"
& ssh @sshOptions $target $remoteCommand 2>&1 | ForEach-Object { Write-Host $_ }
if ($LASTEXITCODE -ne 0) { throw 'The update failed; see the log above.' }
