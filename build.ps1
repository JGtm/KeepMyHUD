param(
    [string]$MinHookSource = (Join-Path $PSScriptRoot '_build\minhook-src'),
    [string]$CMake = 'cmake'
)
$ErrorActionPreference = 'Stop'
function Invoke-Checked {
    param([string]$Exe, [string[]]$Arguments)
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed ($LASTEXITCODE)" }
}
$root = $PSScriptRoot
$project = $PSScriptRoot
$source = (Resolve-Path -LiteralPath $MinHookSource).Path
$commit = (& git -C $source rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $commit -ne '9fbd087432700d73fc571118d6a9697a36443d88') {
    throw 'Expected existing MinHook v1.3.3 checkout at revision 9fbd087432700d73fc571118d6a9697a36443d88.'
}
$changes = & git -C $source status --porcelain --untracked-files=no
if ($LASTEXITCODE -ne 0 -or $changes) { throw 'MinHook source contains changes; refusing build.' }
if (!(Get-Command $CMake -ErrorAction SilentlyContinue)) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $vs = & $vswhere -latest -products '*' -property installationPath
    $CMake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
}
$work = Join-Path $root '_build\release-minhook'
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Path $work, $dist -Force | Out-Null
Push-Location $root
try {
    Invoke-Checked $CMake @('-S', "$root\tools\minhook", '-B', $work,
        '-G', 'Visual Studio 17 2022', '-A', 'x64', "-DMINHOOK_SOURCE=$($source.Replace('\','/'))")
    Invoke-Checked $CMake @('--build', $work, '--config', 'Release')
    $oldFlags = $env:RUSTFLAGS
    try {
        $env:RUSTFLAGS = "-C target-feature=+crt-static -C link-arg=/Brepro --remap-path-prefix=$root=KeepMyHUD"
        Invoke-Checked cargo @('rustc', '--manifest-path', "$project\Cargo.toml", '--offline', '--locked', '--release', '--target',
            'x86_64-pc-windows-msvc', '--', '-L', "native=$work\Release")
    }
    finally { $env:RUSTFLAGS = $oldFlags }
    Copy-Item -LiteralPath "$project\target\x86_64-pc-windows-msvc\release\keep_my_hud.dll" `
        -Destination "$dist\KeepMyHUD.dll" -Force
    Copy-Item -LiteralPath "$root\LICENSE" -Destination $dist -Force
    Copy-Item -LiteralPath "$root\licenses\MinHook-LICENSE.txt" -Destination $dist -Force
    Copy-Item -LiteralPath "$root\licenses\ViceHook-LICENSE" -Destination $dist -Force
    Copy-Item -LiteralPath "$root\THIRD-PARTY-NOTICES.md" -Destination $dist -Force
    Copy-Item -LiteralPath "$root\README.md" -Destination $dist -Force
    Copy-Item -LiteralPath "$root\CHANGELOG.md" -Destination $dist -Force
    if (!(Test-Path -LiteralPath "$dist\KeepMyHUD.ini")) { Copy-Item -LiteralPath "$root\KeepMyHUD.ini" -Destination $dist }
    Get-FileHash -LiteralPath "$dist\KeepMyHUD.dll"
}
finally { Pop-Location }

