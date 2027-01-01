// Statements outside a method that ask for an access that is refused. Each is left out as a
// whole, and what follows it in the table still counts.
DefinitionBlock ("", "DSDT", 2, "BARYON", "REFUSED", 1)
{
    OperationRegion (PRTS, SystemIO, 0x60, 4)
    Field (PRTS, ByteAcc, NoLock, Preserve) { PRTA, 8 }
    OperationRegion (CODE, SystemIO, 0x80, 4)
    Field (CODE, DWordAcc, NoLock, Preserve) { PRTX, 32 }
    Method (DEEP) { If (PRTA) { Return (1) } Return (2) }
    Method (TEXT)
    {
        Local0 = "abc"
        CreateByteField (Local0, 0, CHR0)
        CHR0 = 0xFF
        Return (Local0)
    }
    Scope (\_SB)
    {
        If (PRTA) { Name (NOT1, 1) } Else { Name (NOT2, 1) }
        If (DEEP () == 1) { Name (NOT3, 1) }
        If (1)
        {
            If (PRTA) { Name (NOT4, 1) }
            Name (YES1, 1)
        }
        Else { Name (NOT5, 1) }
        OperationRegion (LOST, SystemMemory, DEEP (), 4)
        Field (LOST, ByteAcc, NoLock, Preserve) { NOT6, 8 }
        // Nothing below a device that is not there counts.
        Device (GONE)
        {
            Name (_ADR, 0) Name (_STA, 0)
            Device (LID1) { Name (_HID, EisaId ("PNP0C0D")) Name (_LID, 0) }
        }
        Device (LID0)
        {
            Name (_HID, EisaId ("PNP0C0D"))
            Method (_LID)
            {
                PRTX = 0x42
                If (CondRefOf (NOT1) || CondRefOf (NOT2) || CondRefOf (NOT3)) { Return (0) }
                If (CondRefOf (NOT4) || CondRefOf (NOT5) || CondRefOf (NOT6)) { Return (0) }
                Return (YES1)
            }
        }
        // A register of a device in memory: writing its number to a private copy selects nothing.
        OperationRegion (REGS, SystemMemory, 0x7F0000F0, 2)
        Field (REGS, ByteAcc, NoLock, Preserve) { INDX, 8, DATX, 8 }
        IndexField (INDX, DATX, ByteAcc, NoLock, Preserve) { , 8, ONLI, 8 }
        Device (AC)
        {
            Name (_HID, "ACPI0003")
            Method (_PSR) { Return (ONLI) }
        }
        // Three batteries: one below a start method that fails, one that fails itself, one that is
        // not there at the start.
        Device (BAY0)
        {
            Name (_ADR, 1)
            Method (_INI) { PRTA = 1 }
            Device (BAT0)
            {
                Name (_HID, EisaId ("PNP0C0A"))
                Name (_BIF, Package (13) { 1, 5000, 4000, 1, 12000, 0, 0, 1, 1, "", "", "", "" })
                Name (_BST, Package (4) { 1, 100, 2000, 12000 })
            }
        }
        Device (WHAT) { Method (_HID) { Return (PRTA) } }
        Device (BAT1)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Method (_BIF, 0, Serialized)
            {
                Name (TMP0, 1)
                TMP0 = PRTA
                Return (Package (13) { 1, PRTA, 1, 1, 1, 0, 0, 1, 1, "", "", "", "" })
            }
            Name (_BST, Package (4) { 1, 100, 2000, 12000 })
        }
        // The same, without a start method that it could miss.
        Device (BAT3)
        {
            // The maker's own number, and the known one behind a name.
            Name (_HID, "BARY0001")
            Name (CID0, EisaId ("PNP0C0A"))
            Name (_CID, Package (1) { CID0 })
            Method (_STA) { Return (BAY2) }
            Name (_BIF, Package (13) { 1, 5000, 4000, 1, 12000, 0, 0, 1, 1, "", "", "", "" })
            Name (_BST, Package (4) { 2, 100, 3000, 12000 })
        }
        OperationRegion (BAYS, SystemMemory, 0x7F000080, 1)
        Field (BAYS, ByteAcc, NoLock, Preserve) { BAY2, 8 }
        Device (BAT2)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Method (_STA) { Return (BAY2) }
            Method (_INI) { }
            Name (_BIF, Package (13) { 1, 5000, 4000, 1, 12000, 0, 0, 1, 1, "", "", "", "" })
            Name (_BST, Package (4) { 2, 100, 3000, 12000 })
        }
    }
}
