// Statements outside a method that ask for an access that is refused. Each is left out as a
// whole, and what follows it in the table still counts.
DefinitionBlock ("", "DSDT", 2, "BARYON", "REFUSED", 1)
{
    OperationRegion (PRTS, SystemIO, 0x60, 4)
    Field (PRTS, ByteAcc, NoLock, Preserve) { PRTA, 8 }
    Method (DEEP) { If (PRTA) { Return (1) } Return (2) }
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
                If (CondRefOf (NOT1) || CondRefOf (NOT2) || CondRefOf (NOT3)) { Return (0) }
                If (CondRefOf (NOT4) || CondRefOf (NOT5) || CondRefOf (NOT6)) { Return (0) }
                Return (YES1)
            }
        }
    }
}
