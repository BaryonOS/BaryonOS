param(
    [Parameter(Mandatory = $true)]
    [string]$QemuPath
)

$ErrorActionPreference = "Stop"
$root = Join-Path ([System.IO.Path]::GetTempPath()) ("Baryon OS launcher test " + [guid]::NewGuid())
$codecNotice = "licenses/image-codec-NOTICE.md"
$notoNotices = @(
    "licenses/NotoSansMono-NOTICE.md", "licenses/NotoSansMono-OFL.txt",
    "licenses/noto-sans-mono-bitmap-MIT.txt"
)
$files = @(
    "Start-BaryonOS.ps1", "Acceleration.ps1", "VarStore.ps1", "README.md",
    "OVMF_CODE.fd", "OVMF_VARS.template.fd",
    "licenses/OVMF-COPYRIGHT", "licenses/OVMF-edk2-License.txt", "licenses/OVMF-OpenSSL-LICENSE.txt",
    "licenses/THIRD-PARTY-CRATES.txt", "licenses/THIRD-PARTY-NOTICES.txt", "licenses/OFL-Inter.txt",
    "licenses/CLDR-Unicode-3.0.txt", "licenses/xkeyboard-config.txt",
    "licenses/OpenSans-NOTICE.md", "licenses/OpenSans-Apache-2.0.txt",
    "licenses/Native-graphics-README.md", "licenses/OpenSans-font-provenance.json",
    "volume.empty.img", "boot.img", "esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI"
) + $notoNotices + $codecNotice
$passed = 0
try {
    New-Item -ItemType Directory -Path $root | Out-Null
    foreach ($relative in $files) {
        $path = Join-Path $root $relative
        New-Item -ItemType Directory -Path (Split-Path $path) -Force | Out-Null
        if ($relative -in @("Start-BaryonOS.ps1", "Acceleration.ps1", "VarStore.ps1")) {
            Copy-Item -LiteralPath (Join-Path $PSScriptRoot $relative) -Destination $path
        } else {
            [System.IO.File]::WriteAllText($path, "Synthetic launcher test: $relative")
        }
    }
    $records = @{}
    foreach ($relative in $files) {
        $path = Join-Path $root $relative
        $records[$relative] = @{
            sha256 = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
            size_bytes = (Get-Item -LiteralPath $path).Length
        }
    }
    $manifest = @{
        schema_version = 1
        kernel_feature = "native-system-materiaal"
        files = $records
    }
    $manifestPath = Join-Path $root "manifest.json"
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
    $launcher = Join-Path $root "Start-BaryonOS.ps1"

    & $launcher -QemuPath $QemuPath -CheckOnly
    if (Test-Path -LiteralPath (Join-Path $root "state")) {
        throw "CheckOnly created mutable VM state."
    }
    $passed++
    & $launcher -CheckOnly
    $passed++

    $helper = Join-Path $root "Acceleration.ps1"
    $helperOriginal = [System.IO.File]::ReadAllBytes($helper)
    $helperChanged = $helperOriginal.Clone()
    $helperChanged[0] = $helperChanged[0] -bxor 1
    [System.IO.File]::WriteAllBytes($helper, $helperChanged)
    $rejected = $false
    try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
        if ($_.Exception.Message -ne "Bundle file hash differs: Acceleration.ps1") { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw "Tampered acceleration code was accepted." }
    $passed++
    [System.IO.File]::WriteAllBytes($helper, $helperOriginal)

    foreach ($relative in @("boot.img", "esp/kernel.elf")) {
        $target = Join-Path $root $relative
        $original = [System.IO.File]::ReadAllBytes($target)
        $changed = $original.Clone()
        $changed[0] = $changed[0] -bxor 1
        [System.IO.File]::WriteAllBytes($target, $changed)
        $rejected = $false
        try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
            if ($_.Exception.Message -ne "Bundle file hash differs: $relative") { throw }
            $rejected = $true
        }
        if (-not $rejected) { throw "Tampered same-size file was accepted: $relative" }
        $passed++
        [System.IO.File]::WriteAllBytes($target, $original)
    }

    $kernel = Join-Path $root "esp/kernel.elf"
    Remove-Item -LiteralPath $kernel
    $rejected = $false
    try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
        if ($_.Exception.Message -ne "Bundle file does not exist: esp/kernel.elf") { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw "Missing kernel was accepted." }
    $passed++
    [System.IO.File]::WriteAllBytes($kernel, $original)

    $manifest.kernel_feature = "native-system-materiaal-probe"
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
    $rejected = $false
    try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
        if ($_.Exception.Message -notlike "*Not a supported*") { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw "Automated probe was accepted as an interactive bundle." }
    $passed++
    $manifest.kernel_feature = "native-window-session"
    $manifest.loader_feature = "desktop-mode"
    $manifest.session = @{
        classification = "public-workspace-research"
        authentication_integrated = $false
        initial_processes = 8
        width = 1280
        height = 720
    }
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
    & $launcher -QemuPath $QemuPath -CheckOnly
    if (Test-Path -LiteralPath (Join-Path $root "state")) {
        throw "Window CheckOnly created mutable VM state."
    }
    $passed++
    $manifest.session.authentication_integrated = $true
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
    $rejected = $false
    try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
        if ($_.Exception.Message -notlike "*authentication is not integrated*") { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw "False authentication claim was accepted." }
    $passed++
    $manifest.session.authentication_integrated = $false
    $manifest.kernel_feature = "native-window-session-net"
    $manifest.loader_feature = "desktop-product"
    $manifest.session.initial_processes = 12
    $manifest.session.app_count = 5
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
    & $launcher -QemuPath $QemuPath -CheckOnly
    $passed++
    foreach ($invalid in @(@{initial_processes=9}, @{app_count=2}, @{app_count="5"}, @{app_count=3}, @{initial_processes=10})) {
        $key = @($invalid.Keys)[0]
        $original = $manifest.session[$key]
        $manifest.session[$key] = $invalid[$key]
        $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
        $rejected = $false
        try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
            if ($_.Exception.Message -notlike "*fixed-process*") { throw }
            $rejected = $true
        }
        if (-not $rejected) { throw "Invalid Photos session was accepted." }
        $manifest.session[$key] = $original
        $passed++
    }
    $manifest.session.initial_processes = 8
    $manifest.session.app_count = 2
    foreach ($profile in @("native-window-session-probe", "native-window-session-hidpi")) {
        $manifest.kernel_feature = $profile
        $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
        $rejected = $false
        try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
            if ($_.Exception.Message -notlike "*Not a supported*") { throw }
            $rejected = $true
        }
        if (-not $rejected) { throw "Unsupported window profile was accepted." }
        $passed++
    }
    foreach ($profile in @("native-system-materiaal", "native-window-session", "native-window-session-net")) {
        $manifest.kernel_feature = $profile
        $manifest.loader_feature = if ($profile -eq "native-window-session-net") { "desktop-product" } else { "desktop-mode" }
        $notices = $notoNotices
        if ($profile -eq "native-window-session-net") {
            $manifest.session.initial_processes = 12
            $manifest.session.app_count = 5
            $notices += $codecNotice
        }
        $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
        foreach ($relative in $notices) {
            $notice = Join-Path $root $relative
            $noticeOriginal = [System.IO.File]::ReadAllBytes($notice)
            Remove-Item -LiteralPath $notice
            $rejected = $false
            try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
                if ($_.Exception.Message -ne "Bundle file does not exist: $relative") { throw }
                $rejected = $true
            }
            if (-not $rejected) { throw "$profile accepted missing notice: $relative" }
            $passed++
            [System.IO.File]::WriteAllBytes($notice, $noticeOriginal)

            $noticeChanged = $noticeOriginal.Clone()
            $noticeChanged[0] = $noticeChanged[0] -bxor 1
            [System.IO.File]::WriteAllBytes($notice, $noticeChanged)
            $rejected = $false
            try { & $launcher -QemuPath $QemuPath -CheckOnly } catch {
                if ($_.Exception.Message -ne "Bundle file hash differs: $relative") { throw }
                $rejected = $true
            }
            if (-not $rejected) { throw "$profile accepted changed notice: $relative" }
            $passed++
            [System.IO.File]::WriteAllBytes($notice, $noticeOriginal)
        }
    }
    if (Test-Path -LiteralPath (Join-Path $root "state")) {
        throw "Notice integrity checks created mutable VM state."
    }
    Write-Output "PASS: $passed Windows launcher tests; synthetic files only; no VM started."
} finally {
    foreach ($relative in $files) {
        $path = Join-Path $root $relative
        if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path }
    }
    if (Test-Path -LiteralPath (Join-Path $root "manifest.json")) {
        Remove-Item -LiteralPath (Join-Path $root "manifest.json")
    }
    foreach ($relative in @("esp/EFI/BOOT", "esp/EFI", "esp", "licenses", "")) {
        $path = if ($relative) { Join-Path $root $relative } else { $root }
        if (Test-Path -LiteralPath $path -PathType Container) { Remove-Item -LiteralPath $path }
    }
}
