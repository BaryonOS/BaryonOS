# Persistent OVMF variable store housekeeping for the test-version launcher (#1072).
#
# OVMF re-adds and then deletes the same console paths on every boot, so the
# store gains about 3.5 KiB of deleted records per start. When it is full, the
# firmware reclaims it during one boot (28 s under KVM, 11 s under TCG on the
# C4 host). This resets the store to its template before that happens, but only
# when every record, live or deleted, is one OVMF writes by itself (B's
# conditions, #1072). Any other record, such as the loader's NieuwOsMinVersion
# rollback floor or Secure Boot keys, or any doubt about the format keeps the
# store: a reset must never lower a floor or drop enrolled keys.

# Vendor GUID -> case-sensitive names OVMF writes itself (template plus observed churn).
$BaryonOSFirmwareOwned = @{
    "8be4df61-93ca-11d2-aa0d-00e098032b8c" = "^(Boot[0-9A-F]{4}|BootOrder|ConIn|ConOut|ErrOut|Key[0-9A-F]{4}|Lang|PlatformLang|Timeout)\z"
    "eb704011-1402-11d3-8e77-00a0c969723b" = "^MTC\z"
    "4c19049f-4137-4dd3-9c10-8b97a83ffdfa" = "^MemoryTypeInformation\z"
    "04b37fe8-f6ae-480b-bdd5-37d98c5e89aa" = "^VarErrorFlag\z"
}

function Update-BaryonOSVarStore {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Template,
        [double]$Threshold = 0.5
    )
    $keep = "The firmware settings store was not reset"
    $slow = "The next start may be slower once while the firmware tidies the store."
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
    # A store without room for one record would divide by zero below; PowerShell skips only that statement.
    if ($end -le $first) {
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: its header describes no room for variables. $slow" }
    }
    $offset = $first
    $foreign = $null
    while ($offset + 60 -le $end -and [BitConverter]::ToUInt16($bytes, $offset) -eq 0x55AA) {
        $nameSize = [BitConverter]::ToUInt32($bytes, $offset + 36)
        $next = $offset + 60 + $nameSize + [BitConverter]::ToUInt32($bytes, $offset + 40)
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
        $offset = ($next + 3) -band -bnot 3
    }
    if (($offset - $first) / ($end - $first) -lt $Threshold) {
        return [pscustomobject]@{ Reset = $false; Message = $null }
    }
    if ($foreign) {
        return [pscustomobject]@{ Reset = $false; Message = "${keep}: it holds '$foreign', which the firmware does not write by itself. $slow" }
    }
    for ($i = $offset; $i -lt $end; $i++) {
        if ($bytes[$i] -ne 0xFF) {
            return [pscustomobject]@{ Reset = $false; Message = "${keep}: data follows the last readable variable. $slow" }
        }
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
