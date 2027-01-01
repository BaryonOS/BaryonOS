// The language itself. Every check that fails adds its number to the answer, so the right answer
// is an empty list. The same file gives an empty list in `acpiexec` of ACPICA.
DefinitionBlock ("", "DSDT", 2, "BARYON", "LANGUAGE", 1)
{
    Name (BAD, Package (64) {})
    Name (NBAD, 0)
    Name (WORD, 0)
    Name (STR0, "abc")
    Method (CHK, 3) { If (Arg1 != Arg2) { BAD [NBAD] = Arg0; NBAD++; } }
    Method (FACT, 1, Serialized) { If (Arg0 <= 1) { Return (1) } Return (Arg0 * FACT (Arg0 - 1)) }
    Method (SETR, 1) { Arg0 = 7 }
    Method (LOCN, 1) { Name (TMP0, 0); TMP0 = Arg0; Return (TMP0 + 1) }

    Method (TEST)
    {
        NBAD = 0;
        Local7 = 0x0F;
        CHK (1, ~Local7, 0xFFFFFFFFFFFFFFF0);
        Local7 = 0x50;
        CHK (2, FindSetLeftBit (Local7), 7);
        CHK (3, FindSetRightBit (Local7), 5);
        Local7 = 0x1234;
        CHK (4, FromBCD (Local7), 1234);
        CHK (5, ToBCD (1234 + NBAD), 0x1234);
        Local7 = 1;
        CHK (6, Local7 << 64, 0);
        CHK (7, (Local7 << 63) >> 63, 1);
        CHK (8, FACT (10), 3628800);
        Local0 = 0; Local1 = 0;
        While (1) { Local0++; If (Local0 == 3) { Continue } If (Local0 > 5) { Break } Local1 += Local0; }
        CHK (9, Local1, 12);
        Local2 = Package (3) { 10, "x", 30 };
        Local2 [1] = 20;
        CHK (10, DerefOf (Local2 [1]), 20);
        CHK (11, SizeOf (Local2), 3);
        Local3 = Buffer (8) { 1, 2, 3, 4, 5, 6, 7, 8 };
        CreateWordField (Local3, 2, WRD0);
        CHK (12, WRD0, 0x0403);
        WRD0 = 0xBEEF;
        CHK (13, DerefOf (Local3 [2]), 0xEF);
        CHK (14, DerefOf (Local3 [3]), 0xBE);
        CreateField (Local3, 4, 8, NIB0);
        CHK (15, ToInteger (NIB0), 0x20);
        SETR (RefOf (WORD));
        CHK (16, WORD, 7);
        CHK (17, LOCN (4), 5);
        CHK (18, LOCN (5), 6);
        WORD = 0xFFFFFFFFFFFFFFFF;
        WORD++;
        CHK (19, WORD, 0);
        WORD--;
        CHK (20, WORD, 0xFFFFFFFFFFFFFFFF);
        Divide (17, 5, Local4, Local5);
        CHK (21, Local4, 2);
        CHK (22, Local5, 3);
        Local0 = Concatenate (STR0, "def");
        CHK (23, SizeOf (Local0), 6);
        CHK (24, ToInteger ("0x1F"), 0x1F);
        CHK (25, (Concatenate (STR0, "d") == "abcd"), Ones);
        CHK (26, CondRefOf (\NONE), 0);
        CHK (27, CondRefOf (\WORD), Ones);
        CHK (28, Match (Package (4) { 5, 6, 7, 8 }, MGT, 6, MTR, 0, 0), 2);
        Local0 = Mid (Buffer (4) { 1, 2, 3, 4 }, 1, 9);
        CHK (29, SizeOf (Local0), 3);
        CHK (30, 0x0F ^ 0xFF, 0xF0);
        CHK (31, 17 % 5, 2);
        CHK (32, ObjectType (STR0), 2);
        CHK (33, ObjectType (Local3), 3);
        CHK (34, Acquire (MTX0, 0), 0);
        Release (MTX0);
        Local6 = Buffer (4) {};
        Local6 [0] = 0x12;
        CHK (35, DerefOf (Local6 [0]), 0x12);
        CHK (36, (!Local1), 0);
        // A copy of a package shares nothing with it; an argument is the package itself.
        PKGA [0] = 1;
        CopyObject (PKGA, PKGB);
        PKGB [0] = 9;
        DerefOf (PKGB [1]) [0] = 99;
        CHK (37, DerefOf (PKGA [0]), 1);
        CHK (38, DerefOf (DerefOf (PKGA [1]) [0]), 5);
        Local0 = PKGA;
        Local0 [0] = 7;
        CHK (39, DerefOf (PKGA [0]), 1);
        PKGC = PKGA;
        PKGA [0] = 2;
        CHK (40, DerefOf (PKGC [0]), 1);
        SET0 (PKGA);
        CHK (41, DerefOf (PKGA [0]), 33);
        // What is stored is also the value of the statement.
        CHK (42, Add (Store (5, Local0), 1), 6);
        CHK (43, STOR (), 1);
        CHK (44, Add (CopyObject (6, Local0), 1), 7);
        Return (NBAD)
    }
    Name (PKGA, Package (2) { 1, Package (1) { 5 } })
    Name (PKGB, 0)
    Name (PKGC, Package (1) { 0 })
    Method (SET0, 1) { Arg0 [0] = 33 }
    Method (STOR) { Return (Store (One, Local0)) }
    Mutex (MTX0, 0)
}
