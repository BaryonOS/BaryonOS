// Batteries whose programs misbehave. Each device is one case; the test asks them by number.
DefinitionBlock ("", "DSDT", 2, "BARYON", "HOSTILE", 1)
{
    OperationRegion (SMIP, SystemIO, 0xB2, 2)
    Field (SMIP, ByteAcc, NoLock, Preserve) { SMIC, 8 }
    OperationRegion (RAM, SystemMemory, 0x1000, 0x100)
    Field (RAM, ByteAcc, NoLock, Preserve) { RAMB, 8 }
    OperationRegion (PCIC, PCI_Config, 0, 0x100)
    Field (PCIC, ByteAcc, NoLock, Preserve) { PCIB, 8 }
    // A name, so that the compiler does not see that FAR lies behind the region.
    Name (SIZE, 0x10)
    OperationRegion (NVS, SystemMemory, 0x7F000000, SIZE)
    Field (NVS, ByteAcc, NoLock, Preserve) { Offset (0x20), FAR, 8 }
    OperationRegion (TOP, SystemMemory, 0xFFFFFFFFFFFFFFFF, 0x10)
    Field (TOP, ByteAcc, NoLock, Preserve) { Offset (1), EDG0, 8 }

    Method (LOOP) { While (1) { } }
    Method (DEEP) { Return (DEEP ()) }
    Method (NAPS) { Sleep (60000) }
    Method (GROW) { Local0 = "0123456789ABCDEF"; While (1) { Local0 = Concatenate (Local0, Local0) } }
    Method (HUGE) { Local0 = 0x7FFFFFFF; Return (Buffer (Local0) {}) }
    Method (RING) { Local0 = RefOf (Local1); Local1 = RefOf (Local0); Return (DerefOf (Local0)) }
    Method (PORT) { SMIC = 0xA0 }
    Method (RAMR) { Return (RAMB) }
    Method (PCIR) { Return (PCIB) }
    Method (PAST) { Return (FAR) }
    Method (OVER) { Return (EDG0) }
    Method (DIVZ) { Local0 = 0; Return (1 / Local0) }
    Method (HELD) { Acquire (\_GL, 0xFFFF); Local0 = 0; Return (1 % Local0) }
    Method (EDGB) { Local0 = Buffer (2) {}; CreateDWordField (Local0, 1, FLD); FLD = 1; Return (FLD) }
    Method (TEXT) { Return ("no package") }

    Scope (\_SB)
    {
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            OperationRegion (CHSE, EmbeddedControl, 0, 1)
            Field (CHSE, ByteAcc, NoLock, Preserve) { WHAT, 8 }
            Method (_BIF) { Return (Package (13) { 0, 1, 1, 1, 1, 0, 0, 1, 1, "", "", "", "" }) }
            Method (_BST)
            {
                Switch (ToInteger (WHAT))
                {
                    Case (0) { LOOP () }
                    Case (1) { Return (DEEP ()) }
                    Case (2) { NAPS () }
                    Case (3) { GROW () }
                    Case (4) { Return (HUGE ()) }
                    Case (5) { Return (RING ()) }
                    Case (6) { PORT () }
                    Case (7) { Return (RAMR ()) }
                    Case (8) { Return (PCIR ()) }
                    Case (9) { Return (PAST ()) }
                    Case (10) { Return (OVER ()) }
                    Case (11) { Return (DIVZ ()) }
                    Case (12) { Return (HELD ()) }
                    Case (13) { Return (EDGB ()) }
                    Case (14) { Return (TEXT ()) }
                }
                Return (Package (4) { 1, 1, 1, 1 })
            }
        }
    }
}
