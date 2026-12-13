$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

# 从 Directory.Build.props 读取版本号
[xml]$props = Get-Content (Join-Path $root 'Directory.Build.props') -Raw
$version = $props.Project.PropertyGroup.Version.Trim()
Write-Host "=== Building HaloLite v$version (Rust Host + WinUI 3 + Mica Installer) ===" -ForegroundColor Cyan

# 1. 编译 Rust 轻量后台（嵌入最新图标与版本信息）
Write-Host "=== 1. Compiling Rust Background Host ===" -ForegroundColor Cyan
Push-Location (Join-Path $root 'src\HaloLite.Host.Rust')
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "Rust host build failed." }
} finally {
    Pop-Location
}

$hostExe = Join-Path $root 'src\HaloLite.Host.Rust\target\release\halolite-host.exe'
if (!(Test-Path $hostExe)) { throw "Missing Rust host binary: $hostExe" }

# 2. 发布 WinUI 3 前端（Native AOT + WinAppSDK 自包含）
Write-Host "=== 2. Publishing WinUI 3 Frontend ===" -ForegroundColor Cyan
$stageDir = Join-Path $root 'installer\setup\stage'
if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
dotnet publish (Join-Path $root 'src\HaloLite\HaloLite.csproj') -c Release -r win-x64 -p:Platform=x64 -o $stageDir --nologo
if ($LASTEXITCODE -ne 0) { throw "WinUI 3 publish failed." }

# 移除符号文件以减小安装包体积
Get-ChildItem $stageDir -Filter '*.pdb' -File -Recurse -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue

# 合并 Rust 后台可执行文件
Copy-Item $hostExe (Join-Path $stageDir 'HaloLite.Host.exe') -Force
$hostMB = [math]::Round((Get-Item (Join-Path $stageDir 'HaloLite.Host.exe')).Length / 1MB, 2)
Write-Host "Bundled HaloLite.Host.exe: $hostMB MB" -ForegroundColor Green

# 3. 打包 payload.zip 并生成 SHA256
$setupTauri = Join-Path $root 'installer\setup\src-tauri'
$payloadZip = Join-Path $setupTauri 'payload.zip'
$payloadShaPath = Join-Path $setupTauri 'payload.sha256'
if (Test-Path $payloadZip) { Remove-Item $payloadZip -Force }

Write-Host "=== 3. Creating compressed payload.zip ===" -ForegroundColor Cyan
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    $stageDir,
    $payloadZip,
    [System.IO.Compression.CompressionLevel]::Optimal,
    $false
)
$zipMB = [math]::Round((Get-Item $payloadZip).Length / 1MB, 2)
$payloadHash = (Get-FileHash -Path $payloadZip -Algorithm SHA256).Hash.ToLower()
[System.IO.File]::WriteAllText($payloadShaPath, $payloadHash, (New-Object System.Text.UTF8Encoding($false)))
Write-Host "payload.zip: $zipMB MB (SHA256: $payloadHash)" -ForegroundColor Green

# 4. 编译 Tauri WinUI 3 Mica 单文件安装器
Write-Host "=== 4. Compiling WinUI 3 Mica Single-File Installer ===" -ForegroundColor Cyan
Push-Location $setupTauri
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "Mica installer build failed." }
} finally {
    Pop-Location
}

$outDir = Join-Path $root 'dist-release'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$finalName = "HaloLite-Setup-$version-x64.exe"
$finalExe = Join-Path $outDir $finalName
Copy-Item (Join-Path $setupTauri 'target\release\halolite-setup.exe') $finalExe -Force

# 5. 清理临时产物
Write-Host "=== 5. Cleaning temporary build artifacts ===" -ForegroundColor Cyan
Remove-Item $stageDir -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item $payloadZip -Force -ErrorAction SilentlyContinue
Remove-Item $payloadShaPath -Force -ErrorAction SilentlyContinue
Remove-Item (Join-Path $setupTauri 'target\release\incremental') -Recurse -Force -ErrorAction SilentlyContinue
Get-ChildItem (Join-Path $setupTauri 'target\release') -Filter '*.pdb' -File -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue

$finalMB = [math]::Round((Get-Item $finalExe).Length / 1MB, 2)
$finalHash = (Get-FileHash -Path $finalExe -Algorithm SHA256).Hash.ToLower()
$shaFile = "$finalExe.sha256"
[System.IO.File]::WriteAllText($shaFile, "$finalHash  $finalName`n", (New-Object System.Text.UTF8Encoding($false)))

Write-Host "=== Done! Installer ready: $finalExe ($finalMB MB) ===" -ForegroundColor Green
Write-Host "SHA256: $finalHash" -ForegroundColor Cyan
