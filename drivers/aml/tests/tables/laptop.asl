// A made-up laptop: two batteries, charger, lid and an embedded controller. Ours, from no computer.
DefinitionBlock ("", "DSDT", 2, "BARYON", "LAPTOP", 1)
{
    Name (OSYS, 0)
    OperationRegion (NVS, SystemMemory, 0x7F000000, 0x100)
    Field (NVS, DWordAcc, NoLock, Preserve) { MODE, 32, FLAG, 8, , 24, SEEN, 32 }
    Mutex (BATM, 0)

    Scope (\_SB)
    {
        Method (_INI)
        {
            // Only when the controller is connected, which therefore comes first.
            If (_OSI ("Windows 2015") && ^PCI0.LPCB.EC0.OKEC) { OSYS = 2015 }
            MODE = OSYS
        }
        Device (PCI0)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Device (LPCB)
            {
                Name (_ADR, 0x001F0000)
                Device (EC0)
                {
                    Name (_HID, EisaId ("PNP0C09"))
                    Name (_GPE, 0x17)
                    Name (OKEC, 0)
                    OperationRegion (ERAM, EmbeddedControl, 0, 0x100)
                    Field (ERAM, ByteAcc, Lock, Preserve)
                    {
                        Offset (0x10), ACIN, 1, LIDS, 1, BIN0, 1, BIN1, 1,
                        Offset (0x20), STA0, 8, RAT0, 16, CAP0, 16, VOL0, 16, FUL0, 16, DES0, 16,
                        Offset (0x40), NAM0, 64
                    }
                    Method (_REG, 2) { If (Arg0 == 3) { OKEC = Arg1 } }
                }
            }
        }
        Device (AC)
        {
            Name (_HID, "ACPI0003")
            Method (_PSR) { Return (^^PCI0.LPCB.EC0.ACIN) }
        }
        Device (LID0)
        {
            Name (_HID, EisaId ("PNP0C0D"))
            Method (_LID) { Return (\_SB.PCI0.LPCB.EC0.LIDS) }
        }
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_UID, 1)
            Name (INFO, Package (13) { 0, Ones, Ones, 1, 12000, 0, 0, 1, 1, "", "", "LION", "" })
            Name (STAT, Package (4) { 0, Ones, Ones, Ones })
            Method (_STA)
            {
                If (\_SB.PCI0.LPCB.EC0.OKEC && \_SB.PCI0.LPCB.EC0.BIN0) { Return (0x1F) }
                Return (0x0F)
            }
            Method (_BIF)
            {
                Acquire (BATM, 0xFFFF)
                INFO [1] = \_SB.PCI0.LPCB.EC0.DES0 * 10
                INFO [2] = \_SB.PCI0.LPCB.EC0.FUL0 * 10
                INFO [9] = ToString (\_SB.PCI0.LPCB.EC0.NAM0)
                Release (BATM)
                Return (INFO)
            }
            Method (_BST)
            {
                // Only right when _INI ran, and when its write to firmware memory can be read back.
                If (MODE != 2015) { Return (Package (4) { 0, 0, 50, 0 }) }
                Local0 = \_SB.PCI0.LPCB.EC0.RAT0
                If (Local0 & 0x8000) { Local0 = (~Local0 + 1) & 0xFFFF }
                STAT [0] = \_SB.PCI0.LPCB.EC0.STA0
                STAT [1] = Local0 * 10
                STAT [2] = \_SB.PCI0.LPCB.EC0.CAP0 * 10
                STAT [3] = \_SB.PCI0.LPCB.EC0.VOL0
                Return (STAT)
            }
        }
        Device (BAT1)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_UID, 2)
            Method (_STA) { If (\_SB.PCI0.LPCB.EC0.BIN1) { Return (0x1F) } Return (0x0F) }
            Method (_BIX)
            {
                Return (Package (20) { 0, 1, 5000, 4000, 1, 11400, 0, 0, 90, 90000, 0xFFFFFFFF,
                    0xFFFFFFFF, 0, 0, 1, 1, "", "", "", "" })
            }
            Method (_BST) { Return (Package (4) { 2, 1000, 0xFFFFFFFF, 11000 }) }
        }
    }
}
