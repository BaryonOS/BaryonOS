# Persistent OVMF variable store housekeeping for the test-version launcher (#1072).
#
# OVMF re-adds and then deletes the same console paths on every boot, so the
# store gains about 3.5 KiB of deleted records per start. When it is full, the
# firmware reclaims it during one boot (28 s under KVM, 11 s under TCG on the
# C4 host). This resets the store to its template before that happens, but only
# when every live variable is one OVMF recreates by itself. Any other variable,
# such as the loader's NieuwOsMinVersion rollback floor or Secure Boot keys,
# keeps the store: a reset must never lower a floor or drop enrolled keys.

# Vendor GUID -> case-sensitive names OVMF owns and recreates on the next boot.
$BaryonOSFirmwareOwned = @{
    "8be4df61-93ca-11d2-aa0d-00e098032b8c" = "^(Boot[0-9A-F]{4}|BootOrder|ConIn|ConOut|ErrOut|Key[0-9A-F]{4}|Lang|PlatformLang|Timeout)$"
    "eb704011-1402-11d3-8e77-00a0c969723b" = "^MTC$"
    "4c19049f-4137-4dd3-9c10-8b97a83ffdfa" = "^MemoryTypeInformation$"
    "04b37fe8-f6ae-480b-bdd5-37d98c5e89aa" = "^VarErrorFlag$"
}

function Update-BaryonOSVarStore {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Template,
        [double]$Threshold = 0.5
    )
    $keep = "The OVMF variable store was not reset"
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    # Only the authenticated store layout of the bundled OVMF is understood; anything else is kept.
    if ($bytes.Length -lt 0x80 -or [BitConverter]::ToUInt32($bytes, 0x28) -ne 0x4856465F) {
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: it is not a firmware volume." }
    }
    $start = [BitConverter]::ToUInt16($bytes, 0x30)
    if ($start + 28 -gt $bytes.Length -or
        ([guid]::new([byte[]]$bytes[$start..($start + 15)])).ToString() -ne "aaf32c78-947b-439a-a180-2e144ec37792" -or
        $bytes[$start + 20] -ne 0x5A -or $bytes[$start + 21] -ne 0xFE) {
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: its header is not a healthy authenticated store." }
    }
    $end = $start + [BitConverter]::ToUInt32($bytes, $start + 16)
    if ($end -gt $bytes.Length) {
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: its size field exceeds the file." }
    }
    $first = $start + 28
    $offset = $first
    $foreign = $null
    while ($offset + 60 -le $end -and [BitConverter]::ToUInt16($bytes, $offset) -eq 0x55AA) {
        $state = $bytes[$offset + 2]
        $nameSize = [BitConverter]::ToUInt32($bytes, $offset + 36)
        $next = $offset + 60 + $nameSize + [BitConverter]::ToUInt32($bytes, $offset + 40)
        if ($nameSize -lt 4 -or $nameSize % 2 -or $next -gt $end -or $state -notin @(0x3F, 0x3E, 0x3D, 0x3C, 0x7F)) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: a variable record is unreadable." }
        }
        # 0x3F added and 0x3E in deleted transition are live; 0x3D/0x3C deleted, 0x7F incomplete.
        if ($state -eq 0x3F -or $state -eq 0x3E) {
            $guid = ([guid]::new([byte[]]$bytes[($offset + 44)..($offset + 59)])).ToString()
            $name = [System.Text.Encoding]::Unicode.GetString($bytes, $offset + 60, $nameSize - 2)
            $owned = $BaryonOSFirmwareOwned[$guid]
            if (-not $foreign -and (-not $owned -or $name -cnotmatch $owned)) { $foreign = $name }
        }
        $offset = ($next + 3) -band -bnot 3
    }
    if (($offset - $first) / ($end - $first) -lt $Threshold) {
        return [pscustomobject]@{ Reset = $false; Message = $null }
    }
    if ($foreign) {
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: it holds '$foreign', which the firmware does not recreate by itself. One start may take longer while the firmware tidies the store." }
    }
    for ($i = $offset; $i -lt $end; $i++) {
        if ($bytes[$i] -ne 0xFF) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: data follows the last readable variable." }
        }
    }
    Copy-Item -LiteralPath $Template -Destination $Path -Force
    return [pscustomobject]@{ Reset = $true; Message = "The OVMF variable store held only firmware console data and was reset to its template, so this start does not wait for a firmware clean-up." }
}
