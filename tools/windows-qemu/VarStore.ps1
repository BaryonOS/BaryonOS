# Persistent OVMF variable store housekeeping for the test-version launcher (#1072).
#
# OVMF re-adds and then deletes the same console paths on every boot, so the
# store gains about 3.5 KiB of deleted records per start. When it is full, the
# firmware reclaims it during one boot (28 s under KVM, 11 s under TCG on the
# C4 host). This resets the store to its template before that happens, but only
# when every record, live or deleted, is one OVMF writes by itself (B's
# conditions, #1072). Any other record, such as the loader's BaryonOsMinVersion
# rollback floor or Secure Boot keys, or any doubt about the format keeps the
# store: a reset must never lower a floor or drop enrolled keys. A live boot
# entry counts only when the firmware made it, and a boot order only when it
# lists nothing else, so a boot entry a user added also keeps the store (a new
# order of the firmware's own entries alone does not).

# Vendor GUID -> case-sensitive names OVMF writes itself (template plus observed churn).
$BaryonOSFirmwareOwned = @{
    "8be4df61-93ca-11d2-aa0d-00e098032b8c" = "^(Boot[0-9A-F]{4}|BootOrder|ConIn|ConOut|ErrOut|Key[0-9A-F]{4}|Lang|PlatformLang|Timeout)\z"
    "eb704011-1402-11d3-8e77-00a0c969723b" = "^MTC\z"
    "4c19049f-4137-4dd3-9c10-8b97a83ffdfa" = "^MemoryTypeInformation\z"
    "04b37fe8-f6ae-480b-bdd5-37d98c5e89aa" = "^VarErrorFlag\z"
}

# Exact load options the bundled OVMF registers for its own applications: attributes, description and
# Fv(FvMain)/FvFile(app) path, no optional data (EDK2 UefiBootManagerLib BmBoot.c, OvmfPkg BdsPlatform.c).
$BaryonOSFirmwareApps = foreach ($app in @(
        @(0x109, "BootManagerMenuApp", "eec25bdc-67f2-4d95-b1d5-f81b2039d11d"),
        @(0x101, "EFI Firmware Setup", "462caa21-7614-4503-836e-8ab6f4662331"),
        @(0x101, "EFI Internal Shell", "7c04a583-9e3e-4f1c-ad65-e05268d0b4d1"))) {
    $filePath = [byte[]](@(4, 7, 20, 0) + ([guid]"7cb8bdc9-f8eb-4f34-aaea-3ee4af6516a1").ToByteArray() +
        @(4, 6, 20, 0) + ([guid]$app[2]).ToByteArray() + @(0x7F, 0xFF, 4, 0))
    [BitConverter]::ToString([byte[]]([BitConverter]::GetBytes([uint32]$app[0]) +
        [BitConverter]::GetBytes([uint16]$filePath.Length) +
        [System.Text.Encoding]::Unicode.GetBytes($app[1] + [char]0) + $filePath))
}
# C4 used PCI slot 5. The three-app bundle exposes slots 2 and 5, in
# that order. Match every byte, including the path and the optional data.
$BaryonOSFirmwareBoot = @{
    Boot0000 = @($BaryonOSFirmwareApps[0])
    Boot0001 = @($BaryonOSFirmwareApps[1])
    Boot0004 = @($BaryonOSFirmwareApps[2])
}
foreach ($device in @(
        @("Boot0002", "UEFI Misc Device", 5),
        @("Boot0002", "UEFI Misc Device", 2),
        @("Boot0003", "UEFI Misc Device 2", 5))) {
    $devicePath = [byte[]]@(2, 1, 12, 0, 0xD0, 0x41, 3, 10, 0, 0, 0, 0, 1, 1, 6, 0, 0, $device[2], 127, 255, 4, 0)
    $option = [byte[]](@(1, 0, 0, 0, 22, 0) +
        [System.Text.Encoding]::Unicode.GetBytes($device[1] + [char]0) + $devicePath +
        ([guid]"8108ac4e-9f11-4d59-850e-e21a522c59b2").ToByteArray())
    $BaryonOSFirmwareBoot[$device[0]] = @($BaryonOSFirmwareBoot[$device[0]]) + [BitConverter]::ToString($option)
}

# Defaults observed with the bundled OVMF under both TCG and KVM.
# The console device paths share the COM1 instance. Preserve any other device or ordering.
$serialPath = "02-01-0C-00-D0-41-03-0A-00-00-00-00-01-01-06-00-00-1F-02-01-0C-00-D0-41-01-05-00-00-00-00-" +
    "03-0E-13-00-00-00-00-00-00-C2-01-00-00-00-00-00-08-01-01-03-0A-14-00-D6-A0-15-AD-EC-8B-CF-4A-A0-73-D0-1D-E7-7E-2D-88"
$BaryonOSFirmwareDefaults = @{
    ConIn = "02-01-0C-00-D0-41-03-0A-00-00-00-00-01-01-06-00-00-1F-02-01-0C-00-D0-41-03-03-00-00-00-00-7F-01-04-00-" +
        "$serialPath-7F-01-04-00-03-0F-0B-00-FF-FF-FF-FF-03-01-01-7F-FF-04-00"
    ConOut = "02-01-0C-00-D0-41-03-0A-00-00-00-00-01-01-06-00-00-01-02-03-08-00-00-01-01-80-7F-01-04-00-$serialPath-7F-FF-04-00"
    ErrOut = "$serialPath-7F-FF-04-00"
    Timeout = "00-00"
    PlatformLang = "65-6E-00"
    Lang = "65-6E-67-00"
    Key0000 = "00-00-00-40-8C-2D-B6-6B-00-00-0C-00-00-00"
    Key0001 = "00-00-00-40-8C-2D-B6-6B-00-00-17-00-00-00"
}

function Update-BaryonOSVarStore {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Template,
        [double]$Threshold = 0.5
    )
    # Fail closed: without Stop and the catch below, PowerShell skips only a failing statement and goes on.
    $ErrorActionPreference = "Stop"
    $keep = "The firmware settings store was not reset"
    $slow = "The next start may be slower once while the firmware tidies the store."
    $efi = "8be4df61-93ca-11d2-aa0d-00e098032b8c"
    try {
        $bytes = [System.IO.File]::ReadAllBytes($Path)
        # Only the authenticated store layout of the bundled OVMF is understood; anything else is kept.
        if ($bytes.Length -lt 0x80 -or [BitConverter]::ToUInt32($bytes, 0x28) -ne 0x4856465F) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: it is not a firmware volume. $slow" }
        }
        $start = [BitConverter]::ToUInt16($bytes, 0x30)
        if ($start + 28 -gt $bytes.Length -or
            ([guid]::new([byte[]]$bytes[$start..($start + 15)])).ToString() -ne "aaf32c78-947b-439a-a180-2e144ec37792" -or
            $bytes[$start + 20] -ne 0x5A -or $bytes[$start + 21] -ne 0xFE) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: its header is not a healthy authenticated store. $slow" }
        }
        $end = $start + [BitConverter]::ToUInt32($bytes, $start + 16)
        if ($end -gt $bytes.Length) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: the file is shorter than the store it describes. $slow" }
        }
        $first = $start + 28
        if ($end -le $first) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: its header describes no room for variables. $slow" }
        }
        # A writable size field must never hide a later floor or key record.
        # The FV can include additional regions beyond the variable store.
        $reference = [System.IO.File]::ReadAllBytes($Template)
        if ($bytes.Length -ne $reference.Length -or
            [BitConverter]::ToString($bytes, 0, $first) -cne [BitConverter]::ToString($reference, 0, $first) -or
            ($end -lt $bytes.Length -and [BitConverter]::ToString($bytes, $end) -cne [BitConverter]::ToString($reference, $end))) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: its layout or surrounding data differs from the template. $slow" }
        }
        $offset = $first
        $foreign = $null
        $firmwareBoot = @{}
        $orders = @()
        while ($offset + 60 -le $end -and [BitConverter]::ToUInt16($bytes, $offset) -eq 0x55AA) {
            $nameSize = [BitConverter]::ToUInt32($bytes, $offset + 36)
            $size = [BitConverter]::ToUInt32($bytes, $offset + 40)
            $next = $offset + 60 + $nameSize + $size
            # 0x3F added, 0x3E in deleted transition, 0x3D/0x3C deleted, 0x7F header only.
            if ($nameSize -lt 4 -or $nameSize % 2 -or $next -gt $end -or
                $bytes[$offset + 2] -notin @(0x3F, 0x3E, 0x3D, 0x3C, 0x7F) -or
                [BitConverter]::ToUInt16($bytes, $offset + 58 + $nameSize) -ne 0) {
                return [pscustomobject]@{ Reset = $false; Message = "${keep}: a variable record is unreadable. $slow" }
            }
            # Every record counts, whatever its state: a deleted floor variable also blocks the reset.
            $guid = ([guid]::new([byte[]]$bytes[($offset + 44)..($offset + 59)])).ToString()
            $name = [System.Text.Encoding]::Unicode.GetString($bytes, $offset + 60, $nameSize - 2)
            $owned = $BaryonOSFirmwareOwned[$guid]
            if (-not $foreign -and (-not $owned -or $name -cnotmatch $owned)) { $foreign = $name }
            # A record in deleted transition can still be the valid copy, so its content is checked as well.
            if ($bytes[$offset + 2] -in @(0x3F, 0x3E) -and $guid -eq $efi) {
                $value = if ($size) { [byte[]]$bytes[($next - $size)..($next - 1)] } else { [byte[]]@() }
                if ($name -cmatch "^Boot[0-9A-F]{4}\z") {
                    if ($size -ge 8 -and [BitConverter]::ToString($value) -cin $BaryonOSFirmwareBoot[$name]) { $firmwareBoot[$name] = $true }
                    elseif (-not $foreign) { $foreign = $name }
                } elseif ($name -cmatch "^(Key[0-9A-F]{4}|Timeout|Lang|PlatformLang|ConIn|ConOut|ErrOut)\z") {
                    if (-not $foreign -and (-not $size -or [BitConverter]::ToString($value) -cne $BaryonOSFirmwareDefaults[$name])) {
                        $foreign = $name
                    }
                } elseif ($name -ceq "BootOrder") {
                    $orders += , $value
                }
            }
            $offset = ($next + 3) -band -bnot 3
        }
        # The template holds no boot order, so a boot order counts only when it lists firmware entries alone.
        foreach ($order in $orders) {
            $listed = for ($i = 0; $i + 1 -lt $order.Length; $i += 2) { "Boot{0:X4}" -f [BitConverter]::ToUInt16($order, $i) }
            if (-not $foreign -and ($order.Length % 2 -or @($listed | Where-Object { -not $firmwareBoot[$_] }).Count)) { $foreign = "BootOrder" }
        }
        if (($offset - $first) / ($end - $first) -lt $Threshold) {
            return [pscustomobject]@{ Reset = $false; Message = $null }
        }
        if ($foreign) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: it holds a '$foreign' entry that the firmware did not write by itself. $slow" }
        }
        for ($i = $offset; $i -lt $end; $i++) {
            if ($bytes[$i] -ne 0xFF) {
                return [pscustomobject]@{ Reset = $false; Message = "${keep}: data follows the last readable variable. $slow" }
            }
        }
    } catch {
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: it could not be checked ($($_.Exception.Message)). $slow" }
    }
    # Copy the integrity-checked template beside the store, then rename it over the store in one step.
    $temporary = Join-Path (Split-Path -Parent $Path) ("OVMF_VARS." + [guid]::NewGuid().ToString("N") + ".tmp")
    try {
        Copy-Item -LiteralPath $Template -Destination $temporary
        [System.IO.File]::Replace($temporary, $Path, [NullString]::Value)
    } catch {
        Remove-Item -LiteralPath $temporary -Force -ErrorAction SilentlyContinue
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: it could not be replaced ($($_.Exception.Message)). $slow" }
    }
    return [pscustomobject]@{ Reset = $true; Message = "The firmware settings store held only firmware console data and was reset to its template, so this start does not wait for a firmware clean-up." }
}

# One launcher per folder: held from the store check until QEMU exits, so two VMs never share the store or
# volume.img. The system releases it when the process ends, also after a crash, so no stale lock remains.
function Lock-BaryonOSState {
    param([Parameter(Mandatory = $true)][string]$Path)
    try {
        return [System.IO.File]::Open((Join-Path $Path "launcher.lock"), "OpenOrCreate", "ReadWrite", "None")
    } catch [System.IO.IOException] {
        throw "Baryon OS is already running from this folder. Close its QEMU window, then start again."
    }
}
