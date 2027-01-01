// Synthetic regressions for method aliases, temporary names, Match, and integer width.
DefinitionBlock ("", "DSDT", 2, "BARYON", "REV2572", 1)
{
    Name (NUM0, 7)
    Name (KEEP, 9)
    Name (WORD, Zero)
    External (MISS, IntObj)
    Method (MTCH) { Return (Match (Package () { NUM0, MISS }, MEQ, 7, MTR, 0, 0)) }
    Method (MERR) { Return (Match (Package () { MISS }, MEQ, 7, MTR, 0, 0)) }
    Method (UPPR) { Return (NUM0) }
    Method (BUFR, 1) { Return (Buffer (Arg0) { 0x11, 0x22, 0x33, 0x44 }) }
    Scope (\_SB) {
        Device (LIDA) {
            Name (_HID, EisaId ("PNP0C0D"))
            Name (NUM0, 99)
            Alias (UPPR, _LID)
        }
        Device (DEV0) {
            Name (_ADR, 0)
            Name (VAL0, 7)
            Method (ORIG) { Return (VAL0) }
        }
        Device (DEV1) {
            Name (_ADR, 1)
            Name (VAL0, 99)
            Alias (\_SB.DEV0.ORIG, ALIS)
            Alias (ALIS, ALI2)
            Method (CALL) { Return (ALI2 ()) }
        }
    }
    Method (TEMP) {
        If (CondRefOf (\TMP0)) { Return (99) }
        Name (\TMP0, 1)
        Name (^TMP1, 2)
        Return (\TMP0 + ^TMP1)
    }
    Method (EOF0) { Name (\TMP2, 3) }
    Method (NEST) { Name (\TMP3, 4); Return (FAIL ()) }
    Method (FAIL) { Name (^TMP4, 5); Return (One / Zero) }
    Method (PRES) { Store (8, KEEP); Return (KEEP) }
    Method (SSTR, 1) { Store (Arg0, WORD); Return (WORD) }
    Method (ISTR, 1) { Store (Arg0, WORD); Return (WORD) }
    Method (WIDT) { Store (Buffer (8) { 0, 0, 0, 0, 1, 0, 0, 0 }, WORD); Return (WORD) }
}
