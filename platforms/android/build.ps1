param(
    [Parameter(Mandatory)] [string] $WorkDirectory,
    [Parameter(Mandatory)] [string] $OutputApk,
    [Parameter(Mandatory)] [string] $KeyStore,
    [string] $Gradle = 'gradle',
    [switch] $PackageOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Invoke-NativeCommand([string] $Command, [string[]] $Arguments) {
    & $Command @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Command failed with exit code $LASTEXITCODE"
    }
}

if (!$env:ANDROID_HOME -or !$env:JAVA_HOME) {
    throw 'Set ANDROID_HOME and JAVA_HOME before building.'
}
if (!$env:JIMAO_APK_KEY_PASSWORD) {
    throw 'Set JIMAO_APK_KEY_PASSWORD with the signing keystore password.'
}

$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$work = [IO.Path]::GetFullPath($WorkDirectory)
$native = Join-Path $work 'jniLibs'
$gradleBuild = Join-Path $work 'gradle-output'
$packages = Join-Path $work 'packages'
$buildTools = Join-Path $env:ANDROID_HOME 'build-tools/35.0.1'
$abis = @('arm64-v8a', 'x86_64')
New-Item -ItemType Directory -Path $native,$packages -Force | Out-Null

Push-Location -LiteralPath $repo
try {
    if (!$PackageOnly) {
        $env:CARGO_TARGET_DIR = Join-Path $work 'cargo-target'
        Invoke-NativeCommand 'cargo' @(
            'ndk', '-t', $abis[0], '-t', $abis[1], '--platform', '28', '-o', $native,
            'rustc', '--locked', '--profile', 'fast', '--lib', '--crate-type', 'cdylib', '--no-default-features'
        )
    }
    foreach ($abi in $abis) {
        if (!(Test-Path -LiteralPath (Join-Path $native "$abi/libjimao.so") -PathType Leaf)) {
            throw "The JIMAO native library for $abi is missing."
        }
    }

    Invoke-NativeCommand $Gradle @(
        '--no-daemon', '--console=plain', '-p', $PSScriptRoot,
        "-PjimaoNativeDir=$native", "-PjimaoBuildDir=$gradleBuild", 'assembleRelease'
    )
    $unsigned = @(Get-ChildItem -LiteralPath (Join-Path $gradleBuild 'outputs/apk/release') -File -Filter '*-unsigned.apk')
    if ($unsigned.Count -ne 1) {
        throw 'Expected exactly one unsigned release APK.'
    }
    $aligned = Join-Path $packages 'jimao-aligned.apk'
    $signed = Join-Path $packages 'jimao-signed.apk'
    $zipalign = Join-Path $buildTools 'zipalign.exe'
    $signer = Join-Path $buildTools 'apksigner.bat'
    Invoke-NativeCommand $zipalign @('-P', '16', '-f', '4', $unsigned[0].FullName, $aligned)
    Invoke-NativeCommand $signer @(
        'sign', '--ks', $KeyStore, '--ks-key-alias', 'jimao',
        '--ks-pass', 'env:JIMAO_APK_KEY_PASSWORD', '--out', $signed, $aligned
    )
    Invoke-NativeCommand $zipalign @('-c', '-P', '16', '4', $signed)
    Invoke-NativeCommand $signer @('verify', '--verbose', '--print-certs', $signed)
    Copy-Item -LiteralPath $signed -Destination $OutputApk -Force
    Get-FileHash -LiteralPath $OutputApk -Algorithm SHA256
} finally {
    Pop-Location
}
