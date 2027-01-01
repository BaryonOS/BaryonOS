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

    Name (FLAG, 0)
    Name (ABUF, Buffer (2) { 3, 4 })
    Name (APKG, Package (2) { 3, 4 })
    Name (ASTR, "orig")
    Method (ASGN, 1) { Store (One, Arg0); Return (Arg0) }
    Method (SCAL) { FLAG = 0; Return (ASGN (FLAG)) }
    Method (AREF) { FLAG = 0; ASGN (RefOf (FLAG)); Return (FLAG) }
    Method (LOCL) { Local0 = 0; ASGN (Local0); Return (Local0) }
    Method (LREF) { Local0 = 0; ASGN (RefOf (Local0)); Return (Local0) }
    Method (REBF, 1) { Store (Buffer (2) { 7, 8 }, Arg0) }
    Method (REBP, 1) { Store (Package (2) { 7, 8 }, Arg0) }
    Method (IDXW, 1) { Store (9, Index (Arg0, 0)) }
    Method (IBUF) { REBF (ABUF); Return (ABUF) }
    Method (IPKG) { REBP (APKG); Return (APKG) }
    Method (IMUT) { IDXW (APKG); IDXW (ABUF) }
    Method (IREF) { Return (ASGN (Index (APKG, 1))) }
    Method (ISST) { Return (ASGN (ASTR)) }

    Name (RATE, 999)
    Method (RETP) {
        Name (RATE, 100)
        Alias (RATE, RAAL)
        Return (Package (5) { 2, RATE, 50, 11000, Package (1) { RAAL } })
    }
    External (LATR, IntObj)
    Method (FRET) { Return (Package (1) { LATR }) }
    Name (FWD0, Package (1) { FVAL })
    Name (FVAL, 55)
    OperationRegion (PORT, SystemIO, 0x70, 1)
    Field (PORT, ByteAcc, NoLock, Preserve) { REG0, 8 }
    Name (FLDP, Package (1) { REG0 })

    Scope (\_SB) {
        Device (BATL) {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_STA, 0x1F)
            Name (_BIF, Package (13) { 0, 1000, 900, 1, 11000, 50, 20, 1, 1, "", "", "", "" })
            Method (_BST) { Name (RATE, 100); Return (Package (4) { 2, RATE, 50, 11000 }) }
        }
        Device (PCX0) {
            Name (_ADR, 0)
            Device (BAT0) {
                Name (_ADR, 0)
                Device (SUB0) { Name (_ADR, 0) }
            }
            Device (DEV0) {
                Name (_ADR, 1)
                Scope (BAT0) { Name (VAL0, 7) }
                Scope (^BAT0) { Name (VAL2, 9) }
            }
        }
    }
    Scope (\_SB.PCX0.BAT0) { Name (VAL1, 8) }
    Scope (\) { Name (ROOT, 9) }

    Name (CNTI, "old")
    Name (CNBF, 0)
    Name (CNST, 0)
    Name (CNDC, 0)
    Name (CNHX, 0)
    Name (CNRF, "old")
    Name (CNIB, Buffer (3) { 0x11, 0x22, 0x33 })
    Name (CNPK, Package (1) { 0 })
    Name (CNER, 11)
    Name (IHXS, "old")
    Name (BCDS, "old")
    Alias (CNTI, CNAL)
    Method (XINT) { Return (ToInteger ("0x2A", CNTI)) }
    Method (XBUF) { Return (ToBuffer (0x0102, CNBF)) }
    Method (XSTR) { Return (ToString (Buffer (3) { 0x6F, 0x6B, 0 }, 2, CNST)) }
    Method (XDEC) { Return (ToDecimalString (42, CNDC)) }
    Method (XHEX) { Return (ToHexString (42, CNHX)) }
    Method (XALS) { Return (ToInteger ("0x2A", CNAL)) }
    Method (ERFX, 1) { Return (ToInteger ("0x2A", Arg0)) }
    Method (XREF) { Return (ERFX (RefOf (CNRF))) }
    Method (XIND) { ToInteger ("0x2A", Index (CNIB, 1)); Return (CNIB) }
    Method (XIPK) { ToString (Buffer (3) { 0x6F, 0x6B, 0 }, 2, Index (CNPK, 0)); Return (CNPK) }
    Method (XFLD) { Return (ToInteger ("0x2A", REG0)) }
    Method (XNUL) { Return (ToInteger ("0x2A")) }
    Method (XDBG) { Return (ToInteger ("0x2A", Debug)) }
    Method (XERR) { ToString (Buffer (1) { 0xFF }, 1, CNER) }
    Method (IHEX, 1) { Store (Arg0, IHXS); Return (IHXS) }
    Method (XBCD) { FromBCD (0x42, BCDS); Return (BCDS) }
    Method (XTBC) { ToBCD (42, BCDS); Return (BCDS) }

    Method (NOSI) { Return (_OSI ("Windows 2015") >> 32) }
    Name (PKGN, Package (1) { NUM0 })
    Name (NB00, Buffer (2) { 1, 2 })
    Name (NP00, Package (2) { 1, Package (1) { 2 } })
    Name (ISOP, Package (3) { NUM0, NB00, NP00 })
    Name (CP00, Package (1) { 0 })
    Name (REFV, 5)
    Method (PISO) { Store (9, Index (PKGN, 0)); Return (NUM0) }
    Method (PCPY) {
        CopyObject (ISOP, CP00)
        CP00 [0] = 9
        DerefOf (CP00 [1]) [0] = 9
        DerefOf (DerefOf (CP00 [2]) [1]) [0] = 9
        Return (CP00)
    }
    Method (PREF) {
        Local0 = Package (1) { 0 }
        Local0 [0] = RefOf (REFV)
        CopyObject (Local0, Local1)
        Local1 [0] = 9
        Return (REFV)
    }

    Event (EVNT)
    Method (WSIN) { Signal (EVNT) }
    Method (WSIG, 1) { Signal (EVNT); Local0 = Arg0; Return (Wait (EVNT, Local0)) }
    Method (WWAI, 1) { Return (Wait (EVNT, Arg0)) }
    Method (WLOC, 1) { Local0 = Arg0; Return (Wait (EVNT, Local0)) }
    Method (WINV, 1) { Local0 = 0; Return (Wait (Local0, Arg0)) }
    Name (BHEX, "old")
    Method (B2ST, 1) { Store (Arg0, BHEX); Return (BHEX) }
    Method (TBUF, 1) { Return (ToBuffer (Arg0, CNBF)) }
    Method (DSTR, 1) { Return (ToDecimalString (Arg0, CNDC)) }
    Method (HSTR, 1) { Return (ToHexString (Arg0, CNHX)) }

    Method (AMIX, 2) { Return (Add (Arg0, Arg1)) }
    Method (ADIV, 2) { Divide (Arg0, Arg1, , Local0); Return (Local0) }
    Method (ANOT, 1) { Return (Not (Arg0)) }
    Method (LGAN, 2) { Return (LAnd (Arg0, Arg1)) }
    Method (LGOR, 2) { Return (LOr (Arg0, Arg1)) }
    Method (LGNT, 1) { Return (LNot (Arg0)) }
    Method (MCAT, 2) { Return (Concatenate (Arg0, Arg1)) }
    Method (MBIN, 1) { Return (ToBCD (Arg0)) }
    Method (XNUM, 1) { Return (ToInteger (Arg0)) }
    Name (INCX, "10")
    Method (AINC) { Return (Increment (INCX)) }
    Method (ADEC) { Return (Decrement (INCX)) }
    Name (RCAT, Buffer (0) {})
    Method (RARG, 2) { Return (ConcatenateResTemplate (Arg0, Arg1, RCAT)) }
    Method (RLOC) {
        Local0 = Buffer (5) { 0x22, 0x20, 0, 0x79, 0 }
        Local1 = Buffer (5) { 0x22, 0x40, 0, 0x79, 0 }
        Return (ConcatenateResTemplate (Local0, Local1))
    }
    Method (GCMP, 2) { Return (LGreater (Arg0, Arg1)) }
    Method (LCMP, 2) { Return (LLess (Arg0, Arg1)) }
    Method (ECMP, 2) { Return (LEqual (Arg0, Arg1)) }

    Method (RSUM, 1) { Return (Add (Arg0, One)) }
    Method (RVAL, 1) { Return (Arg0) }
    Method (RDRA, 1) { Return (DerefOf (Arg0)) }
    Method (RSC0) { FLAG = 5; Return (RSUM (RefOf (FLAG))) }
    Method (RIND, 1) { Return (DerefOf (Index (Arg0, 0))) }
    Method (RBC0) { Return (RIND (RefOf (ABUF))) }
    Method (RPC0) { Return (RIND (RefOf (APKG))) }
    Method (RMUT, 1) { Store (9, Index (Arg0, 1)); Return (DerefOf (Index (Arg0, 1))) }
    Method (RFWD, 1) { Return (ASGN (Arg0)) }
    Method (RSTO, 1) { Store (7, Arg0); Return (Arg0) }
    Method (RCOP, 1) { CopyObject (8, Arg0); Return (Arg0) }
    Method (RCPY, 1) { CopyObject (Arg0, Local0); Local0 = 99; Return (Arg0) }
    Method (RSLO, 1) { Local0 = RefOf (Arg0); Store (7, Arg0); CopyObject (8, Arg0); Return (DerefOf (Local0)) }
    Method (RARS, 1) { Return (RefOf (Arg0)) }
    Method (LVRF) { Local0 = RefOf (FLAG); Return (Add (Local0, One)) }
    Name (NRFF, 0)
    Method (NVRF) { CopyObject (RefOf (FLAG), NRFF); Return (Add (NRFF, One)) }
    Method (RONC) { Local0 = RefOf (FLAG); Return (RVAL (RefOf (Local0))) }
    Method (RDON) { Local0 = RefOf (FLAG); Return (RDRA (RefOf (Local0))) }
    Method (ROER) { Local0 = RefOf (FLAG); Return (RSUM (RefOf (Local0))) }

    Name (CTGT, "safe")
    Name (CBTG, Buffer (0) {})
    Name (LTGT, "safe")
    Method (CMST, 2) { Return (Concatenate (Arg0, Arg1, CTGT)) }
    Method (CMBF, 2) { Return (Concatenate (Arg0, Arg1, CBTG)) }
    OperationRegion (BNRG, SystemIO, 0x70, 2)
    Field (BNRG, ByteAcc, NoLock, WriteAsZeros) { BSEL, 8 }
    Method (BLCL, 1) {
        Local0 = Arg0
        BankField (BNRG, BSEL, Local0, ByteAcc, NoLock, Preserve) { BVLL, 8 }
        Return (RefOf (BVLL))
    }
    Method (BARG, 1) {
        BankField (BNRG, BSEL, Arg0, ByteAcc, NoLock, Preserve) { BVAL, 8 }
        Return (RefOf (BVAL))
    }
    Method (BRED, 1) {
        Local0 = Arg0
        BankField (BNRG, BSEL, Local0, ByteAcc, NoLock, Preserve) { BVRD, 8 }
        Return (BVRD)
    }

    OperationRegion (IXRG, SystemMemory, 0x1000, 0x10)
    Field (IXRG, QWordAcc, NoLock, WriteAsZeros) { IXSL, 64, IXDT, 64 }
    IndexField (IXSL, IXDT, ByteAcc, NoLock, Preserve) { Offset (1), IFB0, 8 }
    Method (IRB0) { Return (IFB0) }
    Method (IWB0, 1) { Store (Arg0, IFB0); Return (One) }
    IndexField (IXSL, IXDT, ByteAcc, NoLock, Preserve) { Offset (1), IFB1, 16 }
    Method (IRB1) { Return (IFB1) }
    Method (IWB1, 1) { Store (Arg0, IFB1); Return (One) }
    IndexField (IXSL, IXDT, WordAcc, NoLock, Preserve) { Offset (1), IFW0, 8 }
    Method (IRW0) { Return (IFW0) }
    Method (IWW0, 1) { Store (Arg0, IFW0); Return (One) }
    IndexField (IXSL, IXDT, WordAcc, NoLock, Preserve) { Offset (1), IFW1, 16 }
    Method (IRW1) { Return (IFW1) }
    Method (IWW1, 1) { Store (Arg0, IFW1); Return (One) }
    IndexField (IXSL, IXDT, DWordAcc, NoLock, Preserve) { Offset (3), IFD0, 8 }
    Method (IRD0) { Return (IFD0) }
    Method (IWD0, 1) { Store (Arg0, IFD0); Return (One) }
    IndexField (IXSL, IXDT, DWordAcc, NoLock, Preserve) { Offset (3), IFD1, 16 }
    Method (IRD1) { Return (IFD1) }
    Method (IWD1, 1) { Store (Arg0, IFD1); Return (One) }
    IndexField (IXSL, IXDT, QWordAcc, NoLock, Preserve) { Offset (7), IFQ0, 8 }
    Method (IRQ0) { Return (IFQ0) }
    Method (IWQ0, 1) { Store (Arg0, IFQ0); Return (One) }
    IndexField (IXSL, IXDT, QWordAcc, NoLock, Preserve) { Offset (7), IFQ1, 16 }
    Method (IRQ1) { Return (IFQ1) }
    Method (IWQ1, 1) { Store (Arg0, IFQ1); Return (One) }
    IndexField (IXSL, IXDT, WordAcc, NoLock, Preserve) { Offset (40), IFOR, 8 }
    Method (IROR) { Return (IFOR) }
    Method (IWOR, 1) { Store (Arg0, IFOR); Return (One) }

    Field (IXRG, ByteAcc, Lock, Preserve) { Offset (8), SF08, 8 }
    Field (IXRG, WordAcc, Lock, Preserve) { Offset (8), SF16, 16 }
    Field (IXRG, ByteAcc, Lock, Preserve) { Offset (8), SF03, 3 }
    Method (SS08, 1) { Store (Arg0, SF08); Return (One) }
    Method (SS16, 1) { Store (Arg0, SF16); Return (One) }
    Method (SS03, 1) { Store (Arg0, SF03); Return (One) }
    Method (SC08, 1) { CopyObject (Arg0, SF08); Return (One) }
    OperationRegion (SPR0, SystemIO, 0x1000, 0x10)
    Field (SPR0, ByteAcc, Lock, Preserve) { Offset (8), SP08, 8 }
    Method (SSIO, 1) { Store (Arg0, SP08); Return (One) }

    Name (CBDT, Buffer (2) { 0xAA, 0xBB })
    CreateWordField (CBDT, Zero, CBDF)
    Method (CBF0, 1) { CopyObject (Arg0, CBDF); Return (CBDT) }
    Method (SBF0, 1) { Store (Arg0, CBDF); Return (CBDT) }
}
