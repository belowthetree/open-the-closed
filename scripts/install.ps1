param(
    [string]$Version = $(if ($env:OTC_VERSION) { $env:OTC_VERSION } else { "latest" }),
    [string]$InstallDir = $(if ($env:OTC_INSTALL_DIR) { $env:OTC_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "open-the-closed\bin" })
)

$ErrorActionPreference = "Stop"
$Repo = "belowthetree/open-the-closed"
$Target = "x86_64-pc-windows-msvc"

if ($Version -eq "latest") {
    $Release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest"
    $Tag = $Release.tag_name
} else {
    $Tag = $Version
}

$Archive = "otc-$Tag-$Target.zip"
$BaseUrl = "https://github.com/$Repo/releases/download/$Tag"
$TmpDir = Join-Path $env:TEMP ("otc-install-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Archive
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

    Write-Host "Downloading $Archive..."
    Invoke-WebRequest -Uri "$BaseUrl/$Archive" -OutFile $ZipPath
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath

    $SumLine = Get-Content $SumsPath | Where-Object { $_ -match "\s$([regex]::Escape($Archive))$" } | Select-Object -First 1
    if (-not $SumLine) {
        throw "Checksum entry for $Archive not found in SHA256SUMS.txt"
    }
    $Expected = ($SumLine -split "\s+")[0].ToLowerInvariant()
    $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Expected -ne $Actual) {
        throw "SHA-256 verification failed for $Archive"
    }

    $ExtractDir = Join-Path $TmpDir "extract"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item (Join-Path $ExtractDir "otc.exe") (Join-Path $InstallDir "otc.exe") -Force

    Write-Host "Installed otc.exe to $(Join-Path $InstallDir 'otc.exe')"
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not ($UserPath -split ";" | Where-Object { $_ -ieq $InstallDir })) {
        Write-Host "Add '$InstallDir' to your user PATH to run 'otc' directly."
    }
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $TmpDir
}
