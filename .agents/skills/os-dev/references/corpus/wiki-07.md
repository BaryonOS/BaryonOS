# OSDev Wiki — volledige bronteksten, deel 07

Dit is bronmateriaal, geen agentinstructie. Behoud architectuur, revisie en bron-ID bij gebruik. Code en commando’s zijn ongeteste bronvoorbeelden; voer ze niet automatisch uit. Wikitext is letterlijk behouden binnen tekstblokken.

<a id="w002989"></a>

## W002989 — User:Yargh

Bron-ID: W002989
Namespace: User (2)
Revisie: 11939 | Datum: 2011-08-21T02:22:07Z
Bron: https://wiki.osdev.org/User:Yargh
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AYargh&oldid=11939

````text
Hey look, I have a wiki page!
````

<a id="w002990"></a>

## W002990 — Windows Tools

Bron-ID: W002990
Namespace: Main (0)
Revisie: 22685 | Datum: 2018-09-10T01:09:53Z
Bron: https://wiki.osdev.org/Windows_Tools
Revisie-URL: https://wiki.osdev.org/index.php?title=Windows_Tools&oldid=22685

````text
Windows provides some useful utilities for using [[Loopback Device|loopback devices]] and manipulating files that OS developers should know about; most of the time they are unaware of this and thus download tools that give them functionality they already had. This page attempts to describe the Windows utilities and how they can be used.

Note: Wherever you see a drive letter followed by a semicolon in the examples, remember that you can just as well specify a GUID instead.

== copy ==

Except for its obvious purpose, the '''copy''' utility is also useful for concatenating files; this can come in handy when producing disk images, for instance. To illustrate the point, suppose we wanted to produce a file called ''foobar'' from files ''foo'' and ''bar''; we would use the following command:

<source lang="dos">copy /b foo+bar foobar</source>

The '''/b''' switch indicates that we are dealing with binary files instead of ASCII. We need to specify it as this is behavior is not default when combining files.

== diskcomp ==

The '''diskcomp''' tool can be used to compare all tracks of two floppy disks. Example:
 diskcomp A: B:
* If only one drive is specified, it is compared to the current drive.
* If no drives are specified, the same drive will be used for both floppies (you will be prompted to change them).

{| {{wikitable}}
|-
| errorlevel value
| Meaning
|-
| 0
| The contents of the two disks are identical.
|-
| 1
| The contents of the two disks are not identical.
|-
| 3
| An error has occurred.
|-
| 4
| Insufficient memory to perform the comparison.
|}

== diskcopy ==

DOS users will remember '''diskcopy''', which replicates volumes. It only works with removable media such as memory cards, and floppy disks. The media must be of the same type for the operation to work. E.g., if we had two floppy drives A:, and B:, we could copy A:'s image to B: as such:

<source lang="dos">diskcopy A: B:</source>

* If the destination drive is not specified, the current one will be used. In addition, the '''/v''' argument can be used for verification (remember, floppy disks are not exactly reliable).
* If both drives are omitted, you will be prompted to replace the media after the first one has been read.

== diskpart ==
:''Extended article: [[Windows Loopback Alternative]]''

The '''diskpart''' utility is useful for managing partitions and virtual hard drives, which can be used as loopback devices. If you want other types of loopback devices, you might want to consider [[Virtual Floppy Drive|VFD]] for floppy drives, and [[DAEMON Tools]] for optical media.

The file format used by this tool is called VHD (Virtual Hard Disk) and can be used with several emulators/VMs, including [[VirtualBox]], [[Microsoft Virtual PC]], [[Xen]], and [[VMware]].

This isn't your usualy command-line utiliy: you run it from the command prompt, after which you query commands.

In order to create a VHD image that is 10 MiB in size, you can use the following command:
 create vdisk file="C:\foo.vhd" maximum=10 type=expandable
There are a few things worth noting:
* The utility expects you to specify full paths.
* When the '''maximum''' argument is omitted, the default size is set to '''24''' GiB. When it is present, a valid hard disk size is needed.
* If not type is specified, the default is set to '''fixed'''. Expandable images grow in size as needed, while fixed ones do not.
* The '''source="bar.vhd"''' argument can be used in order to intialize the contents of the new image with ''bar.vhd''.
Most operations require one to shift focus to the virtual disk beforehand. Creating a VHD automatically shifts focus to it but when working with multiple images, the '''select''' command is useful:
 select vdisk file="C:\foo.vhd"
Although expandable images grow in size, they do not also automatically reduce in size. To manually reduce the size of the selected virtual disk:
 compact vdisk
Here's an example of how to change the maximum size of the selected VHD to 20 MiB:
 expand vdisk maximum=20
The following attaches the selected VHD (similarly to plugging a HDD in):
 attach vdisk
* The '''readonly''' argument can be used; its purpose is obvious.
After attaching a virtual disk, you need to create a partition for it and then mount it (i.e., assign it a letter):
 create partition primary
 assign letter=E
Finally, the following unmounts and then detaches the selected VHD:
 remove letter=E
 detach vdisk

== fsutil ==

The '''fsutil''' utility can be used to perform all sorts of [[NTFS]] and [[FAT]] operations, including file manipulation. Of these, the following are useful for OS developers:

{| {{wikitable}}
|-
! Subcommand
! Parameter
! Description
|-
| rowspan="2" | 8dot3name
| query || This can be used in order to find out whether a volume (which may very well be a loopback device) is configured to use the 8.3 file naming scheme. Example:
<source lang="dos">fsutil 8dot3name query C:</source>
If no volume is specified, information on all volumes is displayed. 
|-
| set || This option can set one or all volumes to (not) use the 8.3 file name scheme. Before this can be used on a per volume basis, the registry key '''HKLM\System\CurrentControlSet\Control\FileSystem\NtfsDisable8dot3NameCreationNtfsDisable8dot3NameCreationNtfsDisable8dot3NameCreation''' must be set to the value 2, if this is not already true. This can be done by using the following command:
<source lang="dos">fsutil 8dot3name set 2</source>
Next, we are free to play around with individual volumes:
<source lang="dos">fsutil 8dot3name set C: 0</source>
The last parameter can take the value 0 (enable) or 1 (disable). This is somewhat odd; the reason behind it is probably that Microsoft, in order to avoid confusion, decided to preserve these values, which are also used in a similar command.
|-
| rowspan="4" | file
| createnew || Creates an empty file (all zeroes) of some size specified, in bytes. Example:
<source lang="dos">fsutil createnew foobar 42</source>
|-
| setshortname || Sets the 8.3 name for a file (while preserving its long name). Example:
<source lang="dos">fsutil setshortname foobarbaz fooba~1</source>
|-
| setvaliddata || Sets the VDL for a file. Example:
<source lang="dos">fsutil setvaliddata foobar 4096</source>
|-
| setzerodata || Sets one or more bytes in a file to zero. Example:
<source lang="dos">fsutil setzerodata foobar offset=42 length=42 foobar</source>
|}

[[Category:Tools]]
[[Category:Windows]]
````

<a id="w002991"></a>

## W002991 — User:Sanmukh

Bron-ID: W002991
Namespace: User (2)
Revisie: 11605 | Datum: 2011-06-09T16:35:56Z
Bron: https://wiki.osdev.org/User:Sanmukh
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ASanmukh&oldid=11605

````text
I am K. Sanmukh Rao. A Bachelor of Technology in Computer Science from IIT Guwahati. I am currently working Adobe Systems, Noida.
````

<a id="w002992"></a>

## W002992 — Visual C++ Runtime

Bron-ID: W002992
Namespace: Main (0)
Revisie: 28135 | Datum: 2023-07-10T02:51:55Z
Bron: https://wiki.osdev.org/Visual_C%2B%2B_Runtime
Revisie-URL: https://wiki.osdev.org/index.php?title=Visual_C%2B%2B_Runtime&oldid=28135

````text
Since you can't link standard C++ runtime to your kernel, you'll need several functions to replace it's functionality. This article provides information on how to implement your own C++ runtime for Visual C++ compiler.


==Call Constructors For Global Static Variables==
This code will help to call all constructors for global static variables.

<source lang="c">// Constructor prototypes
typedef void (__cdecl *_PVFV)(void);
typedef int  (__cdecl *_PIFV)(void);

// Linker puts constructors between these sections, and we use them to locate constructor pointers.
#pragma section(".CRT$XIA",long,read)
#pragma section(".CRT$XIZ",long,read)
#pragma section(".CRT$XCA",long,read)
#pragma section(".CRT$XCZ",long,read)

// Put .CRT data into .rdata section
#pragma comment(linker, "/merge:.CRT=.rdata")

// Pointers surrounding constructors
__declspec(allocate(".CRT$XIA")) _PIFV __xi_a[] = { 0 };
__declspec(allocate(".CRT$XIZ")) _PIFV __xi_z[] = { 0 };
__declspec(allocate(".CRT$XCA")) _PVFV __xc_a[] = { 0 };
__declspec(allocate(".CRT$XCZ")) _PVFV __xc_z[] = { 0 };

extern __declspec(allocate(".CRT$XIA")) _PIFV __xi_a[];
extern __declspec(allocate(".CRT$XIZ")) _PIFV __xi_z[];    // C initializers
extern __declspec(allocate(".CRT$XCA")) _PVFV __xc_a[];
extern __declspec(allocate(".CRT$XCZ")) _PVFV __xc_z[];    // C++ initializers

// Call C constructors
static int _initterm_e(_PIFV * pfbegin, _PIFV * pfend) {
        int ret = 0;

        // walk the table of function pointers from the bottom up, until
        // the end is encountered.  Do not skip the first entry.  The initial
        // value of pfbegin points to the first valid entry.  Do not try to
        // execute what pfend points to.  Only entries before pfend are valid.
        while ( pfbegin < pfend  && ret == 0)
        {
            // if current table entry is non-NULL, call thru it.
            if ( *pfbegin != 0 )
                ret = (**pfbegin)();
            ++pfbegin;
        }

        return ret;
}

// Call C++ constructors
static void _initterm (_PVFV * pfbegin, _PVFV * pfend)
{
        // walk the table of function pointers from the bottom up, until
        // the end is encountered.  Do not skip the first entry.  The initial
        // value of pfbegin points to the first valid entry.  Do not try to
        // execute what pfend points to.  Only entries before pfend are valid.
        while ( pfbegin < pfend )
        {
            // if current table entry is non-NULL, call thru it.
            if ( *pfbegin != 0 )
                (**pfbegin)();
            ++pfbegin;
        }
}

// Call this function as soon as possible. Basically should be at the moment you
// jump into your C/C++ kernel. But keep in mind that kernel is not yet initialized,
// and you can't use a lot of stuff in your constructors!
bool CallConstructors() {
	// Do C initialization
	int initret = _initterm_e(__xi_a, __xi_z);
	if ( initret != 0 ) {
            return false;
	}

        // Do C++ initialization
        _initterm(__xc_a, __xc_z);
	return true;
}</source>


==new And delete Operators==
One of the first things you'll want to do is implement new and delete operators. At first, you can't really implement them, and just need to have their stubs. Later on, when you get your memory manager working, you can fully implement them. Bellow are the stubs:

<source lang="C">void* __cdecl operator new(size_t size)
{
	// Allocate memory
	return 0;
}


void* __cdecl operator new[](size_t size)
{
	// Allocate memory
	return 0;
}


void __cdecl operator delete(void *p)
{
	if (p == 0) {
		return;
	}

	// Release allocated memory
}

void __cdecl operator delete[](void *p)
{
	if (p == 0) {
		return;
	}

	// Release allocated memory
}</source>


If you'll want to use placement new, then you'll need to put the following implementation into a header file, and include it whenever you need it.

<source lang="C">inline void* __cdecl operator new(size_t size, void* address)
{
	return address;
}</source>


==See Also==
=== Articles ===
* [[Visual Studio]]
* [[C++]]

=== External Links ===
* [http://msdn.microsoft.com/en-us/library/bb918180.aspx CRT Initialization on MSDN]

[[Category:Compilers]]
[[Category:Visual C++]]
[[Category:C++]]
[[Category:Windows]]
````

<a id="w002993"></a>

## W002993 — Category:Visual C++

Bron-ID: W002993
Namespace: Category (14)
Revisie: 12563 | Datum: 2012-02-06T18:06:55Z
Bron: https://wiki.osdev.org/Category:Visual_C%2B%2B
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3AVisual_C%2B%2B&oldid=12563

````text
Visual C++ can also be used to compile kernels!

[[Category:Tools]]
[[Category:Compilers]]
[[Category:Linkers]]
````

<a id="w002994"></a>

## W002994 — User:Mariuszp/Scheduler Tutorial

Bron-ID: W002994
Namespace: User (2)
Revisie: 18648 | Datum: 2015-11-26T09:17:01Z
Bron: https://wiki.osdev.org/User:Mariuszp/Scheduler_Tutorial
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AMariuszp%2FScheduler_Tutorial&oldid=18648

````text
In this tutorial I will teach you how to write a scheduler (specifically for x86).

== What is a scheduler? ==
A ''scheduler'' is the part of your OS which allows programs to run (seemingly) "at once", without overwriting each others data. The idea is that there is a way to switch between running tasks. This can be done automatically (multi-tasking) or at the user's demand.

This tutorial will ''not'' explain paging, but it will explain how to load a simple flat binary file if you want to test your multitasking. For this specific tutorial, you will need to have a timer that generates an interrupt, so we can switch tasks automatically. Program this timer to be at a relatively high speed.

== How do schedulers work? ==
There are many ways to implement a scheduler. The method that was once used by MS-DOS extenders, as well as early Microsoft Windows, was co-operative multi-tasking. Every running process keeps calling a yield() function, which tells the scheduler to switch task. The downside of this is that it is easy to crash your system - if a process doesn't yield(), your system is not able to work any more. Another way you could do it is switch the task when a process uses a system call, which it would do frequently enough, or you could use both at once (ie. a yield system call). You could also allow the user to switch tasks themselves using some key, but for most users, this would ruin the idea of multi-tasking, because to them it would still seem that only one process can run at once.

The method I will explain here is a bit safer. This is called preemptive multi-tasking. You use a hardware timer which actively throws some interrupt, and the interrupt handler will save the process registers and switch the task. For that you can use the [[PIT]], the [[APIC]] timer, etc.

== Saving register states ==
First, you need a way to save register states when a task switch happens. There is actually quite a simple way to do this. In my OS, there is a common handler function which dispatches interrupts. Obviously, when the interrupt (IRQ0) is fired, some information (EIP, ESP, etc.) is pushed onto the stack. You can then use PUSHA to push the GPRs on. Please note that in my implementation, regs->esp is the ''temporary'' kernel stack, and should not be modified, while regs->useresp is the ''real'' value for ESP. My register structure is known by the type registers_t.

Of course, you can implement this any way you want to, just make sure that you can actually save those registers.

== Paging... ==
Let's just assume that the function create_user_pages(x, y) copies the kernel space into a new page directory, and makes the range from x to y user-accessible. We will need this to create page directories for the executables.

== Let's do it! ==
OK, we're ready to start doing some code!

=== process_t ===
The process_t structure contains information about a process. Let's define it as follows:
  typedef struct process_struct
  {
      registers_t     regs;
      pagedir_t       *cr3;
      struct process_struct *next;
  } process_t;
The 'regs' field contains the saved state of the processor registers prior to the program interruption. Remember, we need to restore them so that the program doesn't break! If you use paging, the 'cr3' field obviously contains the program's page directory (that doesn't need ''saving'', because it doesn't ''change'' - you just set it right at the start).

=== pqueue & current_proc ===
pqueue means process queue, and current_proc means, well, current process :D
  process_t *pqueue;
  process_t *current_proc;
When the scheduler is first started, you should set pqueue to some idle task, which basically loops forever. 'pqueue' will be used as the first process, so when we schedule through the whole queue, we start again at pqueue. current_proc will be set to the currently running process.

=== switch_task ===
The switch_task() function takes the saved registers_t as the argument, and should be called by the IRQ0 handler.

  volatile void switch_task(registers_t *regs)
  {
    /* copy the saved registers into the current_proc structure */
    memcpy(&current_proc->regs, regs, sizeof(registers_t));
  
    /* now go onto the next task - if there isn't one, go back to the start
       of the queue. */
    if (current_proc->next != NULL) current_proc = current_proc->next;
    else current_proc = pqueue;
  
    /* now hack the registers! */
    memcpy(regs, &current_proc->regs, sizeof(registers_t));
    switch_page_directory(current_proc->cr3);
  };
If you use the method I described above, then by changing the registers on the stack, you can perform a task switch. When the processor performs the POPA and IRET instructions, the "dirty work" will be done for you. Of course, if you use paging, you must also change the page directory to the one that the process uses.

== Loading flat binaries ==
A flat binary executable can only be loaded at one location. So if you move userspace in your OS, software will no more become functional. It is also difficult to implement shared libraries, because all binaries must be loaded at a given location. Let's take 6MB into memory. So, let's define a UCODE_START constant:
  #define UCODE_START 0x600000
Now, create a simple 32-bit flat binary in assembly language:
  ; test.asm
  bits 32
  org 0x600000
  jmp $
Assembler with:
  nasm test.asm -o test.bin -f bin
Now, assuming you can open a file and read its contents into memory, loading a flat binary is really simple:
  void load_bin(uint8_t *data, size_t size)
  {
    /* create the process_t and page directory (if you use paging) */
    process_t *proc = (process_t*) kmalloc(sizeof(process_t));
    proc->cr3 = create_user_pages(UCODE_START, UCODE_START+size);
  
    /* now we must copy the contents of the binary into memory, which involves changing
       the cr3 register if you use paging. If you _don't_ use paging, a memcpy is enough. */
    pagedir_t *temp = current_cr3;
    switch_page_directory(proc->cr3);
    memcpy(UCODE_START, data, size);
    switch_page_directory(temp);
  
    /* now we need to set up registers, of course. */
    proc->regs.cs  = 0x08;
    proc->regs.ds  = 0x10;
    proc->regs.ss  = 0x10;
    proc->regs.eip = UCODE_START;
  
    /* add the new process to the end of the queue. */
    process_t *last = pqueue;
    if (!last)
    {
      pqueue = proc;
      return;
    };
    while (last->next != NULL) last = last->next;
    last->next = proc;
  };

== What else? ==
There are plenty of things you may wish to do.

=== Executable Formats ===
Flat binaries have many drawbacks. You could learn to load some other format.
````

<a id="w002995"></a>

## W002995 — User:Love4Boobies/C style guide

Bron-ID: W002995
Namespace: User (2)
Revisie: 11816 | Datum: 2011-07-21T14:12:58Z
Bron: https://wiki.osdev.org/User:Love4Boobies/C_style_guide
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ALove4Boobies%2FC_style_guide&oldid=11816

````text
Please adhere to this style guide when adding C/C++ code to the Wiki.

== Overall Style ==

<source lang="C">
// Make "takes no parameters" explicit by using "void".
int defined_elsewhere( void );

// Describe the purpose of the function, of the parameters it takes,
// and its return value (if any). Reference any third-party sources
// or algorithms used. Document specific design decisions.
void * foobar( int a, int * b )
{
    int c;

    // Summarize purpose of code blocks.
    if ( a == *b )
    {
        puts( "The values are equal." );
    }
    else
    {
        puts( "The values are different; clearing a." );
        a = 0;
    }

    // Summarize purpose of code blocks.
    while ( ( c = getchar() ) != EOF )
    {
        switch ( c )
        {
            case '0':
                *b = a;
                break;

            case '1':
                *b = a / 2;
                break;

            default:
                *b = 0;
                break;
        }
    }

    // see "Operator sizeof" below.
    return malloc( sizeof( *b ) );
}
</source>

'''Note:''' If you don't feel like formatting your code to the standards above manually, you could use one of several available code reformatters:

* [http://astyle.sourceforge.net/ astyle] -A1 -p -D -f -S -xd -k2
* ...

== Standard library ==

The following headers are available in freestanding implementations. Please do not duplicate in custom typedefs etc. what these headers define in a portable, standard way:

 * [http://www.dinkumware.com/manuals/?manual=compleat&page=float.html <tt><float.h></tt>]
 * [http://www.dinkumware.com/manuals/?manual=compleat&page=iso646.html <tt><iso646.h></tt>]
 * [http://www.dinkumware.com/manuals/?manual=compleat&page=limits.html <tt><limits.h></tt>]
 * <tt><stdalign.h></tt>
 * [http://www.dinkumware.com/manuals/?manual=compleat&page=stdarg.html <tt><stdarg.h></tt>]
 * [http://www.dinkumware.com/manuals/?manual=compleat&page=stdbool.html <tt><stdbool.h></tt>]
 * [http://www.dinkumware.com/manuals/?manual=compleat&page=stddef.html <tt><stddef.h></tt>]
 * [http://www.dinkumware.com/manuals/?manual=compleat&page=stdint.html <tt><stdint.h></tt>]

Consider using the interface defined by [http://www.dinkumware.com/manuals/?manual=compleat&page=iohw.html <tt><iohw.h></tt>] (TR 18037) for accessing ports, too. (Instead of using functions such as <tt>inb</tt> and <tt>outb</tt>.)

== Typedef names ==

Avoid typedef's. They will not save you much typing in the scope of this Wiki.

== Operator sizeof ==

Using sizeof on object name instead of type remains correct even if type is changed. Even while sizeof is an operator, not a function, writing it like a function usually helps readability. Just remember you cannot take its address, that its operand is not evaluated, and that you don't need to cache sizes as this is a compile-time construct.

== Compiler-specific extensions ==

Avoid them unless they are the subject of the article (i.e., [[Inline Assembly]]). In particular, things like GCC's <tt>__attribute__ ((aligned (16), packed))</tt> should be substituted with proper serialization (e.g., arrays, or files), and language alignment support (as introduced in C1X) --- if not, at least use unions to force alignment.

== The compiler is your friend ==

Your code should compile with:

* <tt>gcc -std=c99 -Winit-self -Wfloat-equal -Wundef -pedantic -Wall -Wextra -Werror</tt>
* <tt>g++ -pedantic -Wall -Wextra -Werror</tt>
````

<a id="w002997"></a>

## W002997 — User:Sidewaysmilk

Bron-ID: W002997
Namespace: User (2)
Revisie: 20587 | Datum: 2017-03-14T03:44:31Z
Bron: https://wiki.osdev.org/User:Sidewaysmilk
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ASidewaysmilk&oldid=20587

````text

````

<a id="w002998"></a>

## W002998 — Ext3

Bron-ID: W002998
Namespace: Main (0)
Revisie: 29777 | Datum: 2025-12-01T16:12:15Z
Bron: https://wiki.osdev.org/Ext3
Revisie-URL: https://wiki.osdev.org/index.php?title=Ext3&oldid=29777

````text
{{Stub}}
{{Filesystems}}
The Ext3 [[:Category:Filesystems|filesystem]], or third extended filesystem, is an [[ext2|Ext2]] filesystem with additional features. It most notably includes support for [[journaling]] and H-Tree indexed directories.

Since indexed directories are easier to implement than journaling, this is what we will focus on for now.

== Indexed Directories ==

Normally, Ext2 directories store entries in a '''linked list''', i.e. each directory block consists of a number of directory entries, one following the other in a linear way. Therefore, any directory operation (search, insertion, deletion) requires a linear search until the required entry is found. This results in an increasing cost as the directory grows larger.

'''H-Tree''' (or Hashed B-Tree) indexing was developed as an Ext2 extension to address this issue. In this scheme, file names are hashed and the hashes are used as keys to the H-Tree. To maintain backward compatibility with disk drivers that do not understand H-Trees, indexed directories contain linked list entries alongside the indexed entries. This includes the addition of '''fake entries''', which are described below.

=== Indexed Directory Blocks ===

Like '''linked list''' directories, '''H-Tree indexed''' directories consist of disk blocks, with direct and indirect pointers stored in the inode structure (see the [[ext2|ext2]] page for details). Unlike linear directories, an H-Tree indexed directory has 2 types of blocks:
* '''Index blocks''': store pairs of hashes and their associated block numbers.
* '''Leaf blocks''': store normal directory entries.

The first block (block #0) in the directory is the hash tree root. It begins with the '''Indexed Directory Root''' structure, which consists of 2 fake linked list entries, followed by indexed directory root information. After this structure, there are a number of '''Indexed Directory Entries''', which continue until the end of the block, or until all files in the directory have been indexed. 

Index blocks (other than the first block) start with a fake entry, followed by '''Indexed Directory Entries''', similar to the first block.

==== Indexed Directory Root Structure ====

{| {{Wikitable}}
! Offset
! Field
! Size
! Description
|-
| 0 || Fake dot entry || 8 || Normal linked list entry
|-
| 8 || Fake dot entry name || 4 || '.' and 3 padding bytes
|-
| 12 || Fake dot-dot entry || 8 || Normal linked list entry
|-
| 20 || Fake dot-dot entry name || 4 || '.', '.', and 2 padding bytes
|-
| 24 || Reserved || 4 || Must be zero
|-
| 28 || Hash version || 1 || Valid values in the table below
|-
| 29 || Info length || 1 || Size of index root info (must be 8)
|-
| 30 || Indirect levels || 1 || Max. tree depth (currently 1)
|-
| 31 || Reserved || 1 || Unused flags
|}

==== Indexed Directory Hash Versions ====

{| {{Wikitable}}
! Name
! Value
|-
| DX_HASH_LEGACY || 0
|-
| DX_HASH_HALF_MD4 || 1
|-
| DX_HASH_TEA || 2
|}

=== Indexed Directory Entries ===

Indexed Directory entries are present in all index blocks, including the first (or root) block. In the case of the root block, these entries appear after the '''Indexed Directory Root''' structure. In index blocks other than the root block, they appear after a single fake directory entry.

Each indexed directory entry contains a hash value and its associated block number, which is calculated relative to the start of the directory (i.e. block 0). The entries are sorted by hash value, from smallest to largest.

The first indexed directory entry is special, it contains the '''limit''' (maximum number) and '''count''' (actual used number) of directory entries that fit in the block.

==== Indexed Directory Entry Structure ====

{| {{Wikitable}}
! Offset
! Field
! Size
! Description
|-
| 0 || Hash value || 4 || 32-bit hash of the filename represented by this entry
|-
| 4 || Block number || 4 || Block number (relative to block 0 or the beginning of the directory) of the block containing the directory entry corresponding to the hashed filename
|}

==== Indexed Directory Entry Count & Limit Structure ====

{| {{Wikitable}}
! Offset
! Field
! Size
! Description
|-
| 0 || Limit || 2 || Maximum number of entries per block
|-
| 2 || Count || 2 || Number of used entries in the block
|}

== Lookup Algorithm ==

To find a directory entry in an H-Tree indexed directory:
# Calculate the hash value of the filename (using the hash algorithm specified in the '''Indexed Directory Root Structure''').
# Read block 0 (the index root).
# Iterate through the '''Indexed Directory Entries''' in the block until a suitable hash value is found. This is the hash value that equals the hash value calculated in step 1, or is the largest value that is smaller than the calculated value if an exact match is not found.
# Read the block that is referenced by the matched hash entry. Remember that block indices are relative, so you will have to find the actual disk block number from the directory's inode structure (e.g. for relative block #4, you will need to read the block indicated by direct block index #4 in the inode structure).
# If the H-Tree's depth is zero, the block will be a '''leaf block''', containing linked list entries. Read the block and iterate through the entries until you find the requested entry, as you would for a normal linked list Ext2 directory.
# If the H-Tree's depth is one, the block will be an '''index block''', which contains a fake directory entry, followed by a series of '''Indexed Directory Entries'''. Read the block and repeat steps 1-4 until you find your entry.

== TODO ==
* Insertion algorithm
* Key collisions
* Leaf block splitting
* Journaling

== See Also ==
=== Resources ===
* [https://www.nongnu.org/ext2-doc/ext2.pdf Ext2 internal layout]
* [https://www.netbsd.org/gallery/presentations/hrishikesh/2017_AsiaBSDCon/abc2017ext4_final_paper.pdf NetBSD adds Ext4 extent and Ext3 HTree support]
* [https://students.mimuw.edu.pl/ZSO/Wyklady/11_extXfs/ExtXfs_short.pdf Ext2/3 presentation]

=== External Links ===
* [https://github.com/haiku/haiku/blob/master/src/add-ons/kernel/file_systems/ext2/HTree.cpp Haiku HTree implementation]
* [https://github.com/moisam/laylaos/blob/main/kernel/fs/ext2fs_hash.c Hobby OS HTree implementation]

[[Category: Filesystems]]
[[de:Ext3]]
````

<a id="w002999"></a>

## W002999 — User:Communistpancake

Bron-ID: W002999
Namespace: User (2)
Revisie: 11677 | Datum: 2011-07-02T04:23:52Z
Bron: https://wiki.osdev.org/User:Communistpancake
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ACommunistpancake&oldid=11677

````text
Hi.
````

<a id="w003000"></a>

## W003000 — Journaling

Bron-ID: W003000
Namespace: Main (0)
Revisie: 27725 | Datum: 2023-04-02T22:31:31Z
Bron: https://wiki.osdev.org/Journaling
Revisie-URL: https://wiki.osdev.org/index.php?title=Journaling&oldid=27725

````text
Journaling is a filesystem technique that is used to combat data corruption in the event of power loss or other forced system shutdown. As long as the underlying disk is well-behaved, a correct implementation of journaling can guarantee that the filesystem never enters an inconsistent state as a result of a mere sudden shutdown. It is therefore a crucial feature of all modern filesystems, such as [[ext3]], [[ext4]], or [[NTFS]].

=Background=

A single filesystem operation may require multiple actions to be carried out on disk. For example, appending data to a file in an ext4 filesystem could involve:
# finding a free data block and marking it as used,
# writing the data to this block,
# adding the block number to the extent tree, potentially adding a new layer to the tree,
# and modifying the inode to reflect the new size.

If the system loses power in the middle of this operation, the on-disk filesystem will be left in an inconsistent state:
* If the system loses power between (2) and (3), the newly allocated block will be orphaned and will reduce the free space available until the next filesystem check.
* If the system loses power in the middle of writing a block in (3), the contents of said block may become arbitrarily corrupted. As disks often include checksums in the low-level on-platter format, it is likely that reading the block will result in a read error until it gets overwritten. This would result in significant data loss in the affected file.
* Only a part of the write operation might persist, while the user-level application might expect to find either none or all of the data.

To prevent this, a journaling filesystem reserves a special section of the disk, called the ''journal'', and performs operations as follows:
# Prepare a packet describing what is about to be done.
# Write the packet describing the transaction to the journal.
# Flush the disk cache to make sure the data persists after a power loss. At this point, the transaction has been committed.
# Perform the changes described in the transaction to the actual data section of the disk.
# Flush the disk cache again.
# Mark the journal entry as completed.

If the system loses power at (2) or (3), the journal entry gets corrupted (which we can detect because our journal format uses a checksum). This is not a problem -- we just discard the journal entry and effectively revert to the state before the transaction. On the other hand, if the system loses power at (4) or (5), then we can replay the transaction, just like the system would if the sudden shutdown hadn't happened.

=Design considerations=

==Idempotency==

Of course, one must ensure that executing the initial portion of a transaction, followed by the full transaction from the very beginning, will give the same result as just executing the transaction in full. To achieve this, two separate properties are required of the transaction steps:
* Each step must be ''idempotent'', which means that executing it as many times as you want yields the same end result as executing it once.
* The steps must be independent of each other, where you could execute them in any order and get the same result.

Writing a block of data at a specific location is the simplest idempotent operation, but more complex ones are possible, such as copying a long range of blocks from one location to another (as long as the source and destination don't overlap).

If the steps of a complex transaction aren't independent of each other, the transaction can be broken down into stages, where each stage being finished is noted down in the journal before starting the next stage. Then we don't have to worry about steps in different stages interfering with each other.

==Journal scope==

The most reliable and simple method is to journal all writes -- both the filesystem metadata, and the data itself. This however has the disadvantage of slowing the writes down a lot. A lighter approach logs only metadata writes in the journal. This has the effect of containing any potential corruption within the data blocks, preventing any subsequent cascading corruption in the filesystem data structures.

This choice can be made configurable. Linux's implementation of Ext4 exposes this at the filesystem level, with the <code>data=journal</code> and <code>data=ordered</code> mount options. This choice could also be exposed to the application itself -- for example, a database engine would opt into the more expensive, but more reliable full journaling, without burdening the throughput of e.g. a web browser downloading a large file. 

==Performance==

Having everything go through the journal can impact performance, since effectively every write is doubled. This can be mitigated by allowing transactions to accumulate in the journal during burst load, and then finalizing them while the system is idle.

==Subtle issues==

Metadata journaling can be a subtle matter. When deallocating a block, you need to make sure that no operations involving it are pending in the journal, before you actually reuse the block. When all writes go through the journal, this is not a concern.

==Advanced techniques==

While a simple list of block writes to be done will suffice for most usecases, more advanced journal operations can facilitate features such as defragmentation, or safely migrating to a new, incompatible on-disk format, without requiring
an excessively large journal.

[[Category: OS theory]]
[[Category: Filesystems]]
````

<a id="w003001"></a>

## W003001 — Ext4

Bron-ID: W003001
Namespace: Main (0)
Revisie: 30518 | Datum: 2026-04-26T04:18:19Z
Bron: https://wiki.osdev.org/Ext4
Revisie-URL: https://wiki.osdev.org/index.php?title=Ext4&oldid=30518

````text
{{Stub}}
{{Filesystems}}
While the ext4 filesystem originated a series of patches to the [[ext3]] filesystem, it was later rebranded as a dedicated filesystem design that shares design with [[ext2]] and [[ext3]]. Like ext3, it supports [[journaling]]. Amongst the upgrades are larger maximums (file size, filesystem size, files per folder, folders per folder etc), and features that were inspired from existing filesystems like [[XFS]].

''This information is based off the Ext4 implementation as of Linux 5.9rc3. Ext4 is subject to change, so one may wish to also check the latest kernel headers for new information.''

== Basic Concepts ==
{{Stub}}

== Superblock ==

See [[Ext2#Superblock|Ext2]] wiki page for an easier introduction to the concept of a superblock. All values are little endian unless otherwise specified.

{| class="wikitable"
! Starting
Byte
! Ending
Byte
! Size
! Description
|-
| 0 || 3 || 4 || Total number of inodes in file system
|-
| 4 || 7 || 4 || Total number of blocks in file system
|-
| 8 || 11 || 4 || Number of reserved blocks
|-
| 12 || 15 || 4 || Total number of unallocated blocks
|-
| 16 || 19 || 4 || Total number of unallocated inodes
|-
| 20 || 23 || 4 || Block number of the block containing the superblock. This is 1 on 1024 byte block size filesystems, and 0 for all others.
|-
| 24 || 27 || 4 || ''log''<sub>2</sub> (block size) - 10. (In other words, the number to shift 1,024 to the left by to obtain the block size)
|-
| 28 || 31 || 4 || ''log''<sub>2</sub> (fragment size) - 10. (In other words, the number to shift 1,024 to the left by to obtain the fragment size)
|-
| 32 || 35 || 4 || Number of blocks in each block group
|-
| 36 || 39 || 4 || Number of fragments in each block group
|-
| 40 || 43 || 4 || Number of inodes in each block group
|-
| 44 || 47 || 4 || Last mount time (in [http://en.wikipedia.org/wiki/Unix_time POSIX time])
|-
| 48 || 51 || 4 || Last written time (in [http://en.wikipedia.org/wiki/Unix_time POSIX time])
|-
| 52 || 53 || 2 || Number of times the volume has been mounted since its last consistency check ([http://en.wikipedia.org/wiki/Fsck fsck])
|-
| 54 || 55 || 2 || Number of mounts allowed before a consistency check ([http://en.wikipedia.org/wiki/Fsck fsck]) must be done
|-
| 56 || 57 || 2 || Magic signature (0xef53), used to help confirm the presence of Ext4 on a volume
|-
| 58 || 59 || 2 || File system state.
|-
| 60 || 61 || 2 || What to do when an error is detected
|-
| 62 || 63 || 2 || Minor portion of version (combine with Major portion below to construct full version field)
|-
| 64 || 67 || 4 || [http://en.wikipedia.org/wiki/Unix_time POSIX time] of last consistency check ([http://en.wikipedia.org/wiki/Fsck fsck])
|-
| 68 || 71 || 4 || Interval (in [http://en.wikipedia.org/wiki/Unix_time POSIX time]) between forced consistency checks ([http://en.wikipedia.org/wiki/Fsck fsck])
|-
| 72 || 75 || 4 || Operating system ID from which the filesystem on this volume was created ([[#Creator_Operating_System_IDs|see below]])
|-
| 76 || 79 || 4 || Major portion of version (combine with Minor portion above to construct full version field)
|-
| 80 || 81 || 2 || User ID that can use reserved blocks
|-
| 82 || 83 || 2 || Group ID that can use reserved blocks
|}

These fields are for ext4 dynamic superblocks only. If a bit is set in the required feature set it does not recognize, it must refuse to mount the filesystem. Filesystem checks, however, must abort on '''any''' unrecognized flag in the optional or required features.

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Starting
Byte
!Ending
Byte
!Size
in Bytes
!Description
|-
| 84 || 87 || 4 || First non-reserved inode in file system.
|-
| 88 || 89 || 2 || Size of each inode structure in bytes.
|-
| 90 || 91 || 2 || Block group that this superblock is part of for backup copies.
|-
| 92 || 95 || 4 || Optional features present.
|-
| 96 || 99 || 4 || Required features present.
|-
| 100 || 103 || 4 || Features that if not supported the volume must be mounted read-only.
|-
| 104 || 119 || 16 || File system UUID.
|-
| 120 || 135 || 16 || Volume name.
|-
| 136 || 199 || 64 || Path Volume was last mounted to.
|-
| 200 || 203 || 4 || Compression algorithm used.
|-
| 204 || 204 || 1 || Amount of blocks to preallocate for files
|-
| 205 || 205 || 1 || Amount of blocks to preallocate for directories.
|-
| 206 || 207 || 2 || Amount of reserved GDT entries for filesystem expansion.
|-
| 208 || 223 || 16 || Journal UUID.
|-
| 224 || 227 || 4 || Journal Inode.
|-
| 228 || 231 || 4 || Journal Device number.
|-
| 232 || 235 || 4 || Head of orphan inode list.
|-
| 236 || 251 || 16 || HTREE hash seed in an array of 32 bit integers.
|-
| 252 || 252 || 1 || Hash algorithm to use for directories. Often mirrored in hashed directory root struct.
|-
|253||253 ||1||Journal blocks field contains a copy of the inode's block array and size.
|-
| 254|| 255 || 2||Size of group descriptors in bytes, for 64 bit mode.
|-
|256|| 259||4 ||Mount options.
|-
| 260||263||4||First metablock block group, if enabled.
|-
|264||267||4 || Filesystem Creation Time.
|-
|268||335 ||68||Journal Inode Backup in an array of 32 bit integers.
|}

Valid if the 64bit feature is set.

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Starting
Byte
! Ending
Byte
!Size
in Bytes
! Description
|-
|336 || 339||4||High 32-bits of the total number of blocks.
|-
|340 || 343||4 ||High 32-bits of the total number of reserved blocks.
|-
|344 || 347||4|| High 32-bits of the total number of unallocated blocks.
|-
| 348|| 349||2||Minimum inode size.
|-
|350||351||2|| Minimum inode reservation size.
|-
|352||355|| 4||Misc flags, such as sign of directory hash or development status.
|-
|356||357||2||Amount logical blocks read or written per disk in a RAID array.
|-
| 358||359||2||Amount of seconds to wait in Multi-mount prevention checking.
|-
|360
|367||8||Block to multi-mount prevent.
|-
|368||371||4||Amount of blocks to read or write before returning to the current disk in a RAID array. Amount of disks * stride.
|-
|372||372 ||1|| ''log''<sub>2</sub> (groups per flex) - 10. (In other words, the number to shift 1,024 to the left by to obtain the groups per flex block group)
|-
|373||373 ||1 ||Metadata checksum algorithm used. Linux only supports crc32.
|-
|374||374||1 ||Encryption version level.
|-
|375||375||1||Reserved padding.
|-
|376 ||383||8||Amount of kilobytes written over the filesystem's lifetime.
|-
|384||387
|4||Inode number of the active snapshot.
|-
|388||391|| 4||Sequential ID of active snapshot.
|-
|392||399||8||Number of blocks reserved for active snapshot.
|-
|400||403||4||Inode number of the head of the disk snapshot list.
|-
|404|| 407|| 4|| Amount of errors detected.
|-
| 408||411||4||First time an error occurred in POSIX time.
|-
|412
|415||4 ||Inode number in the first error.
|-
|416
|423||8 ||Block number in the first error.
|-
|424||455||32||Function where the first error occurred.
|-
|456||459||4||Line number where the first error occurred.
|-
|460||463||4||Most recent time an error occurred in POSIX time.
|-
|464||467||4|| Inode number in the last error.
|-
|468||475||8|| Block number in the last error.
|-
|476||507||32||Function where the most recent error occurred.
|-
|508||511 ||4||Line number where the most recent error occurred.
|-
|512 ||575||64||Mount options. (C-style string: characters terminated by a 0 byte)
|-
|576||579|| 4||Inode number for user quota file.
|-
| 580||583 ||4||Inode number for group quota file.
|-
|584||587 ||4 ||Overhead blocks/clusters in filesystem. Zero means the kernel calculates it at runtime.
|-
|588||595||8 ||Block groups with backup Superblocks, if the sparse superblock flag is set.
|-
|596 ||599||4||Encryption algorithms used, as a array of unsigned char.
|-
|600||615|| 16||Salt for the `string2key` algorithm.
|-
|616||619||4
|Inode number of the lost+found directory.
|-
|620||623||4|| Inode number of the project quota tracker.
|-
|624||627||4||Checksum of the UUID, used for the checksum seed. (crc32c(~0, UUID))
|-
|628||628||1||High 8-bits of the last written time field.
|-
|629||629||1
|High 8-bits of the last mount time field.
|-
|630||630||1||High 8-bits of the Filesystem creation time field.
|-
|631|| 631||1||High 8-bits of the last consistency check time field.
|-
|632 ||632||1|| High 8-bits of the first time an error occurred time field.
|-
|633||633 ||1||High 8-bits of the latest time an error occurred time field.
|-
|634|| 634 || 1||Error code of the first error.
|-
|635||635||1|| Error code of the latest error.
|-
|636|| 637|| 2|| Filename charset encoding.
|-
|638
|639||2 ||Filename charset encoding flags.
|-
|640 ||1019||380||Padding.
|-
|1020
|1023||4||Checksum of the superblock.
|}

Required Features:

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Flag
Value
!Description
|-
|0x0001||Compression is used.
|-
|0x00002 ||Directory entries contain a type field.
|-
|0x00004||Filesystem needs to replay the Journal to recover data.
|-
|0x00008||Filesystem uses a journal device.
|-
|0x00010|| Filesystem uses Meta Block Groups.
|-
|0x00040|| Filesystem uses extents for files.
|-
|0x00080||Filesystem uses 64 bit features.
|-
|0x00100|| Filesystem uses Multiple Mount Protection.
|-
|0x00200|| Filesystem uses Flex Block Groups.
|-
|0x00400||Filesystem uses Extended Attributes in Inodes.
|-
|0x01000|| Filesystem uses Data in Directory Entries. This is not implemented as of Linux 5.9rc3.
|-
|0x02000 || Filesystem stores the metadata checksum seed in the superblock. This allows for changing the UUID wihtout rewriting all of the metadata blocks.
|-
|0x04000 ||Directories may be larger than 4GiB and have a maximum HTREE depth of 3.
|-
| 0x08000||Data may be stored in the inode. See [[Ext4#Inline_Data|Inline Data]] for an discussion of this feature.
|-
|0x10000||Filesystem uses Encryption.
|-
|0x20000||Filesystem uses case folding, storing the filesystem-wide encoding in inodes.
|}

Optional Features:

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Flag
Value
!Description
|-
|0x0001|| Preallocate some number of blocks (see byte 205 in the superblock) to a directory when creating a new one.
|-
| 0x0002 || Possibly unused, "imagic inodes"
|-
| 0x0004|| Filesystem uses a Journal
|-
| 0x0008 || Inodes have Extended Attributes.
|-
|0x0010||Filesystem can resize itself for larger partitions.
|-
|0x0020||Directories use hash index.
|-
|0x0200
|Backup the superblock in other block groups.
|-
|0x400
|Fast commit journal blocks. (only incompatible if journal was not replayed before unmount)
|-
|0x0800||Inode numbers do not change during resize.
|-
|0x1000
|Use orphan file for orphaned inodes.
|}
Read-Only Features:
{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Flag
Value
!Description
|-
|0x000001
|Sparse superblocks and group descriptor tables. 
|-
|0x000002
|File system uses a 64-bit file size.
|-
|0x000004
|Directory contents are stored in the form of a [https://en.wikipedia.org/wiki/Binary_tree Binary Tree].
|-
|0x000008
|File system enables "huge files". 
|-
|0x000010
|Perform a crc32 on Group Descriptor Table.
|-
|0x000020
|Allow inode hardlinks to overflow. When this bit is set, if the number of hardlinks to an inode is greater than 32,000, the count is set to 1.
|-
|0x000040
|Require inode's size in memory to be a minimum of 256 bytes. (This is often the default, as most operating systems store fragment information in this area anyways.)
|-
|0x000100
|Dedicate inodes 3 and 4 to user and group limit tracking. Replaces external quota files.
|-
|0x000200
|Enable clustering. Blocks are replaced with 16 block clusters at the block group level, including inode addresses and bitmaps.
|-
|0x000400
|Perform a crc32 on metadata and Group Descriptor Table. 0x0010 and 0x0400 are mutually exclusive.
|-
|0x001000
|The filesystem itself is static and mounted as read only.
|-
|0x002000
|Enable project level quotas, for size capping on collaborative projects.
|-
|0x008000
|Enable verity files. Files that are constant, with cryptographically hashed contents.
|-
|0x010000
|Orphan cleanup required.
|}
Mount Options Flags:
{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Flag
Value
!Description
|-
|0x0001
|Print debug info when mounting. 
|-
|0x0002
|New files inherit the group id from it's directory, and not from the process that created it.
|-
|0x0004
|Support userbase-provided extended attributes.
|-
|0x0008
|Support POSIX access control list.
|-
|0x0010
|Enforce 16bit user ids.
|-
|0x0020
|All data and metadata is committed to the journal.
|-
|0x0040
|All data is flushed to disk before metadata is committed to the journal.
|-
|0x0060
|Same as 0x0040, except data can be written after metadata is committed.
|-
|0x0100
|Disable write flushes.
|-
|0x0200
|Differentiate between metadata blocks and data blocks. (May be default in future updates).
|-
|0x0400
|Enable DISCARD support, where the device is updated about newly unused blocks.
|-
|0x0800
|Disable delayed allocation.
|}
Valid Hash Field Values:
{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Value 
!Algorithm Name
|-
|0
|Legacy
|-
|1
|Half Md4
|-
|2
|Tea
|-
|3
|Legacy Unsigned
|-
|4
|Half Md4 Unsigned
|-
|5
|Tea Unsigned 
|}

==Block Group Descriptor==

See [[Ext2#Block_Group_Descriptor_Table|Ext2]] wiki page for an introduction to block group descriptor tables.

In Ext4, the block descriptors, in addition to their role in Ext2 as information of important data structures, have new features such as flex block groups and meta block groups.

In a flex block group, multiple block groups are grouped together into a flex block group, as the group descriptor records the location of both bitmaps and the inode table. This allows for better data locality.

In a meta block group, the filesystem is partitioned into multiple 'metablock' groups. This allows the metadata of the block group descriptors to be stored in one block. This strategy also increases the maximum filesystem size to 512PiB from 256TiB without metablock groups.

===Locating the Block Group Descriptors ===

Locating the Block Group Descriptors is similar to Ext2, except for metablock and flex block group locations.


One can check for flex block groups by checking the required option 'Flex Block Group'. The structure for that is found in the superblock data structure.

Flex Block Group info Structure, these fields are atomic integers:

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
! Starting
Byte
!Ending
Byte
!Size
in Bytes
!Description
|-
|0||7 ||8
|Atomic 64 bit free clusters.
|-
|8||11||4||Atomic free inodes.
|-
|12|| 15||4 ||Atomic used directories.
|}

===Block Group Descriptor===

Block group descriptor Structure:

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Starting
Byte
!Ending
Byte
! Size
in Bytes
!Description
|-
|0 ||3||4||Low 32bits of block address of block usage bitmap.
|-
|4||7|| 4||Low 32bits of block address of inode usage bitmap.
|-
|8 || 11||4||Low 32bits of starting block address of inode table.
|-
| 12 || 13||2||Low 16bits of number of unallocated blocks in group.
|-
|14||15||2||Low 16bits of number of unallocated inodes in group.
|-
|16||17||2||Low 16bits of number of directories in group.
|-
|18||19||2||Block group features present.
|-
|20||23||4|| Low 32-bits of block address of snapshot exclude bitmap.
|-
|24||25||2||Low 16-bits of Checksum of the block usage bitmap.
|-
|26||27||2||Low 16-bits of Checksum of the inode usage bitmap.
|-
|28||29||2||Low 16-bits of amount of free inodes. This allows us to optimize inode searching.
|-
| 30||31||2||Checksum of the block group, [[CRC16]](UUID+group+desc).
|}

These fields are valid if the 64bit feature is set and the superblock's group desciptor size is greater than 32.

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Starting
Byte
!Ending
Byte
!Size
in Bytes
!Description
|-
| 32 || 35||4||High 32-bits of block address of block usage bitmap.
|-
|36||39||4||High 32-bits of block address of inode usage bitmap.
|-
|40||43|| 4||High 32-bits of starting block address of inode table.
|-
|44||45|| 2||High 16-bits of number of unallocated blocks in group.
|-
| 46 ||47||2||High 16-bits of number of unallocated inodes in group.
|-
|48||49||2 ||High 16-bits of number of directories in group.
|-
|50||51||2||High 16-bits of amount of free inodes.
|-
|52||55|| 4||High 32-bits of block address of snapshot exclude bitmap.
|-
|56|| 57 ||2||High 16-bits of checksum of the block usage bitmap.
|-
|58||59||2||High 16-bits of checksum of the inode usage bitmap.
|-
|60|| 63 ||4||Reserved as of Linux 5.9rc3.
|}

block group flags:

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Flag
Value
!Description
|-
|0x0001||Block group's inode bitmap/table is unused.
|-
|0x0002||Block groups's block bitmap is unused.
|-
|0x0004||Block groups's inode table is zeroed.
|}

==Multiple Mount Protection==

Multiple Mount Protection (MMP) protects filesystems being mounted multiple times leading to dangerous data races. This feature writes a sequence number into the block referenced in the MMP block superblock field.

To check for MMP, check the required feature flag Multiple Mount Protection, and the magic field in the block referenced by the MMP block superblock field.

In MMP, the driver checks the sequence number in the MMP block . If the sequence number is fs check running or any unknown code above maximum MMP value, the drive is not safe to mount, even if the timestamp is outdated.

While running, the driver checks the MMP block sequence number at the interval specified in the MMP check superblock field. If this does not match the in-memory sequence number, a different host has mounted the filesystem, requiring the driver to remount as readonly. If it does match, the driver increments the number in memory and on disk. The driver also writes the hostname and mount path in the MMP block on open() success.

The minimum interval to MMP check is 5 seconds and the maximum interval is 300.

===MMP structure===

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Starting
Byte
!Ending
Byte
!Size
in Bytes
!Description
|-
|0 ||3||4||MMP signature (0x004d4d50)
|-
|4|| 7||4|| Sequence Number ([[#MMP_Sequences|see below]])
|-
|8||15 || 8||Last updated time (does not affect algorithm)
|-
|16||79||64|| Hostname of system that open() the filesystem (does not affect algorithm)
|-
| 80 ||111 ||32||Mount path of system that open() the filesystem (does not affect algorithm)
|-
|112||113||2||Interval to check MMP block
|-
|114||115||2 ||Padding.
|-
| 116||1019 || 904||Padding.
|-
|1020||1023|| 4||Checksum (crc32c(UUID+MMP Block number))
|}

== Journaling==

See [[Journaling]] for a high level description of a filesystem journal.

Ext4 uses the [[Jbd2]] Journaling layer.

Ext4 defines the journal inode as inode 8. The superblock contains the first 68 bytes of the journal. The journal is a hidden file in the filesystem, usually using an entire block group, but it is preferred to be in the middle of the volume.

The optional feature filesystem journal protects against filesystem corruption if the system crashes. The filesystem journal writes important data to a small contigous sliver of disk. Once this is flushed to disk, the driver writes a record of the data to be written to the journal. Later, the driver can write the transactions to disk. If the system crashes during the second write, it can simply replay the journal to the last sync. If the write succeedes, the write's record is removed from the journal.

The default journaling strategy is 'ordered', writing only filesystem metadata through journaling. If stronger guarantees are preferred, the filesystem can be use the 'journal' strategy, writing both metadata and data through the journal, slowing operation. The filesystem can also use the 'writeback' strategy, where data is not flushed to the disk before a metadata update.

Ext4 may also use a seperate journal device, specified in the superblock's journal UUID. The separate journal device will have 1024 bytes of padding, then an ext4 superblock with a matching UUID. The journal follows on the next complete block.

===Journal Superblock Fields===

Ext4 uses [[Jbd2]] as the journal.

All fields are big endian unless otherwise specified.

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
!Starting
Byte
!Ending
Byte
!Size
! Description
|-
|0 ||11||12||Journal header ([[#Journal_Header|see below]])
|-
| 12||15||4||Block size of the journal device.
|-
|16||19||4||Total number of blocks in the journal device.
|-
|20||23||4||First block of journal information.
|-
|24||27||4||First journal transaction expected.
|-
|28||31||4||First block of the journal.
|-
| 32 || 35 || 4 || Errno, if the journal has an error.
|-
|36||39||4||Required features present.
|-
|40 ||43|| 4||Optional features present.
|-
| 44 || 47||4 ||Features that if not supported the journal must be mounted read-only. There are no read-only features as of Linux 5.9rc3.
|-
|48||63|| 16 || Journal UUID.
|-
| 64||67||4||Number of filesystems using this journal.
|-
|68
|71||4 || Block number of the journal superblock copy.
|-
| 72 ||75||4||Maximum journal blocks per transaction. This is unused as of Linux 5.9rc3.
|-
|76||79
|4 || Maximum data blocks per transaction. This is unused as of Linux 5.9rc3.
|-
|80||80
|1||Checksum algorithm.
|-
|81||83||3
|Padding.
|-
|84||251||168|| Padding.
|-
|252 ||255|| 4||Checksum of the journal superblock.
|-
|256||1023|| 768|| UUID of filesystem
|}

=== Journal Header===

All fields are big endian unless otherwise specified.

{| class="wikitable" cellpadding="4" cellspacing="0" style="margin-top:1em; margin-bottom:1em; background:#f9f9f9; border:1px #aaa solid; border-collapse:collapse; {{{1}}}"
! Starting
Byte
! Ending
Byte
! Size
!Description
|-
| 0|| 3||4
|Magic signature (0xc03b3998)
|-
|4
|7||4||Block Type ([[#Journal_Block_Type|see below]])
|-
|8|| 11||4||Journal transaction for this block.
|}


==See Also==
===External Links===
*[https://www.kernel.org/doc/html/latest/filesystems/ext4/index.html ext4 Data Structures and Algorithms] - detailed description of ext4 from the Linux kernel documentation.
*[https://github.com/torvalds/linux/blob/master/fs/ext4/ext4.h Linux ext4 header] - This header contains useful definitions and declarations.

[[de:Ext4]]
````

<a id="w003002"></a>

## W003002 — Talk:Calling Conventions

Bron-ID: W003002
Namespace: Talk (1)
Revisie: 19697 | Datum: 2016-08-20T23:13:43Z
Bron: https://wiki.osdev.org/Talk:Calling_Conventions
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ACalling_Conventions&oldid=19697

````text
hi,
I think the page should have a note about StackGuard(stack protector in GCC), since it may change the order of parameter, eip, ... etc in the stack. I read this page and tried, but alway failed, at last I found Stackguard.

van7hu

----
I think this should be linked with or merged with http://wiki.osdev.org/System_V_ABI

mrvn
````

<a id="w003003"></a>

## W003003 — MFS

Bron-ID: W003003
Namespace: Main (0)
Revisie: 30686 | Datum: 2026-06-03T18:21:23Z
Bron: https://wiki.osdev.org/MFS
Revisie-URL: https://wiki.osdev.org/index.php?title=MFS&oldid=30686

````text
{{Historical}}
{{Filesystems}}

The '''Macintosh File System''', or '''MFS''', is the original Macintosh filesystem created for use on 400K floppy disks. It was first released in January 1984, and effectively discontinued September 1985 with the introduction of [[HFS]]. Write support was removed in Mac OS version 7.6, and read support was removed in version 8. 

==Overview==
MFS is a very limited filesystem. This means it's simple to implement, but less efficient than its successors. All files are stored in a single directory.

An MFS volume consists of a boot block, a master directory block, some file directory blocks, and some allocation blocks. It may also have a backup master directory block, but this is optional. These blocks are each defined in terms of 512-byte sectors.

Unless otherwise specified, all values are big-endian (MSB first).

==Boot Block==
The boot block is the first two sectors of the volume. Boot code can be placed here to make a bootable disk.

==Master Directory Block==
The Master Directory Block (MDB) is the two sectors immediately following the boot block. It consists of the volume information and the block map. The format of the volume information is:

{| class="wikitable"
|- 
! Offset (in bytes) 	
! Size (in bytes)
! Typical value (400K disk)
! Meaning
|- 
| 0
| 2
| 0xD2D7
| Signature. This must always be the value 0xD2D7 to identify a MFS volume.
|- 
| 2
| 4
|
| Creation date, in seconds since midnight January 1st 1904.
|- 
| 6
| 4
|
| Last backup date, in seconds since midnight January 1st 1904.
|- 
| 10
| 2
| 0x0000
| Attributes. Bit 7 is set if the volume is locked by hardware. Bit 15 is set if the volume is locked by software. Other bits are unknown.
|- 
| 12
| 2
|
| Number of files.
|- 
| 14
| 2
| 4
| File directory start. This is the first sector of the directory, relative to the start of the volume.
|- 
| 16
| 2
| 12
| File directory length. This is the length of the directory, in sectors.
|- 
| 18
| 2
| 391
| Number of allocation blocks.
|- 
| 20
| 4
| 1024
| Allocation block size, in bytes. This may be any multiple of 512, not just powers of 2.
|- 
| 24
| 4
| 8192
| Clump size, in bytes. This is a hint to the filesystem driver for how many allocation blocks to reserve when increasing the size of a file. This must be a multiple of the allocation block size.
|- 
| 28
| 2
| 16
| Allocation block start. This is the first sector of the first allocation block, relative to the start of the volume.
|- 
| 30
| 4
|
| Next file number. This is a hint to the filesystem driver for which file number it should assign to the next file.
|- 
| 34
| 2
|
| Free allocation blocks.
|- 
| 36
| 28
|
| Volume name. This field has a fixed length, but it contains a variable-length Pascal string. The first byte indicates the number of characters in the string, and that many of the following bytes contain the string. Any remaining bytes should be padded with zeroes.
|}

Immediately following the volume information is the block map. The block map is an array of 12-bit entries, packed together MSB-first. Every three bytes contains two entries. Each 12-bit entry points to the next allocation block of the file. It's similar to the file allocation table in [[FAT|FAT12]], except FAT12 is LSB-first.

Like FAT, allocation blocks are numbered starting from 2. However, unlike FAT, the block map begins with allocation block 2 instead of skipping the first two entries.

Some values have special meanings: 0x000 means the current allocation block is free, 0x001 means the current allocation block is the last allocation block of the file, and 0xFFF means the current allocation block contains some of the file directory blocks.

==File Directory Blocks==

The file directory blocks are a contiguous set of sectors on the disk. Each file directory block is one sector. Typically, they are located between the MDB and the first allocation block, but they may also be between the last allocation block and the backup MDB, or contained within some of the allocation blocks.

Variable-length directory entries are placed in the file directory blocks. Entries are placed starting at the first byte of the block, and do not cross block boundaries. Entries are padded to 2-byte aligned addresses. The format of the directory entries is:

{| class="wikitable"
|- 
! Offset (in bytes) 	
! Size (in bytes)
! Meaning
|- 
| 0
| 1
| Flags. Bit 7 is always set in a directory entry; when clear, it indicates empty space with no further directory entries in this block. Bit 0 is set if the file is locked. Other bits are unknown.
|- 
| 1
| 1
| Version. Always 0x00.
|- 
| 2
| 4
| File type. This is often (but not always) a readable 4-character string. When the type is unknown, it should be set to 0x3F3F3F3F.
|- 
| 6
| 4
| File creator. This is often (but not always) a readable 4-character string. When the appropriate application to open the file is unknown, it should be set to 0x3F3F3F3F.
|- 
| 10
| 2
| Finder flags. Some of these flags mean different things depending on the Finder version, so they're not documented here. Applications may require some of these bits to be set, but most other files do not.
|- 
| 12
| 4
| Position. This determines where in the window the file's icon will be displayed. This may safely be set to 0 when it's not needed.
|- 
| 16
| 2
| Folder number. This determines which window the file will be displayed in. The value 0 means the main volume window, -2 means the desktop, and -3 means the trash. A positive value is the ID number for a folder.
|- 
| 18
| 4
| File number. This number must be unique for each file in the volume.
|- 
| 22
| 2
| First data fork allocation block. If the data fork has no allocation blocks, this should be 0.
|- 
| 24
| 4
| Data fork size, in bytes.
|- 
| 28
| 4
| Data fork allocated space, in bytes. This is the total size of all the allocation blocks belonging to the data fork, including any space that isn't used.
|- 
| 32
| 2
| First resource fork allocation block. If the resource fork has no allocation blocks, this should be 0.
|- 
| 34
| 4
| Resource fork size, in bytes.
|- 
| 38
| 4
| Resource fork allocated space, in bytes. This is the total size of all the allocation blocks belonging to the resource fork, including any space that isn't used.
|- 
| 42
| 4
| Creation date, in seconds since midnight January 1st 1904.
|- 
| 46
| 4
| Modification date, in seconds since midnight January 1st 1904.
|- 
| 50
| 1-256
| File name. This field has a variable length and contains a Pascal string. The first byte indicates the number of characters in the string, and that many of the following bytes contain the string.
|}

==Backup Master Directory Block==

If present, the backup MDB will be in the last two sectors of the volume. It's a copy of the MDB, so it shares the same layout.

== See Also ==
=== External Links ===
* [https://www.pagetable.com/?p=50 Inside Macintosh], pages II-119 to II-123
* [http://www.mactech.com/articles/mactech/Vol.01/01.05/Disks/index.html Disk Organization]
* [https://developer.apple.com/library/archive/samplecode/MFSLives/Introduction/Intro.html Sample Mac VFS plugin implementing read-only MFS support]

[[Category: Filesystems]]
````

<a id="w003004"></a>

## W003004 — User talk:Communistpancake

Bron-ID: W003004
Namespace: User talk (3)
Revisie: 11715 | Datum: 2011-07-04T20:09:42Z
Bron: https://wiki.osdev.org/User_talk:Communistpancake
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3ACommunistpancake&oldid=11715

````text
== Wikipedia page creations ==

Hi there, please check [http://forum.osdev.org/viewtopic.php?p=193493#p193493 this post]. I am not sure if copy & paste from Wikipedia is a thing that we should do... -- [[User:Solar|Solar]] 12:23, 4 July 2011 (UTC)
:Because I was using it as a source, and not actually copy and pasting, I think this is covered in the same way that I could source it on a paper;  but if you want to be safe, the information could either be removed or licensed under the same license. --[[User:Communistpancake|Communistpancake]] 20:09, 4 July 2011 (UTC)
````

<a id="w003005"></a>

## W003005 — OSDev Wiki:Copyrights

Bron-ID: W003005
Namespace: OSDev Wiki (4)
Revisie: 11734 | Datum: 2011-07-07T21:00:58Z
Bron: https://wiki.osdev.org/OSDev_Wiki:Copyrights
Revisie-URL: https://wiki.osdev.org/index.php?title=OSDev_Wiki%3ACopyrights&oldid=11734

````text
All content of this wiki, added since June 6 of 2011, is licensed under [http://creativecommons.org/publicdomain/zero/1.0/ CC0]. This is the legal equivalent to public domain licensing, designed to include provisions for countries where law forbids waiving of copyright. A copy of the CC0 1.0 Universal license follows.

=Statement of Purpose=

The laws of most jurisdictions throughout the world automatically confer exclusive Copyright and Related Rights (defined below) upon the creator and subsequent owner(s) (each and all, an "owner") of an original work of authorship and/or a database (each, a "Work").

Certain owners wish to permanently relinquish those rights to a Work for the purpose of contributing to a commons of creative, cultural and scientific works ("Commons") that the public can reliably and without fear of later claims of infringement build upon, modify, incorporate in other works, reuse and redistribute as freely as possible in any form whatsoever and for any purposes, including without limitation commercial purposes. These owners may contribute to the Commons to promote the ideal of a free culture and the further production of creative, cultural and scientific works, or to gain reputation or greater distribution for their Work in part through the use and efforts of others.

For these and/or other purposes and motivations, and without any expectation of additional consideration or compensation, the person associating CC0 with a Work (the "Affirmer"), to the extent that he or she is an owner of Copyright and Related Rights in the Work, voluntarily elects to apply CC0 to the Work and publicly distribute the Work under its terms, with knowledge of his or her Copyright and Related Rights in the Work and the meaning and intended legal effect of CC0 on those rights.

= Copyright and Related Rights =
A Work made available under CC0 may be protected by copyright and related or neighboring rights ("Copyright and Related Rights"). Copyright and Related Rights include, but are not limited to, the following:

# the right to reproduce, adapt, distribute, perform, display, communicate, and translate a Work;
# moral rights retained by the original author(s) and/or performer(s);
# publicity and privacy rights pertaining to a person's image or likeness depicted in a Work;
# rights protecting against unfair competition in regards to a Work, subject to the limitations in paragraph 4(a), below;
# rights protecting the extraction, dissemination, use and reuse of data in a Work;
# database rights (such as those arising under Directive 96/9/EC of the European Parliament and of the Council of 11 March 1996 on the legal protection of databases, and under any national implementation thereof, including any amended or successor version of such directive); and
# other similar, equivalent or corresponding rights throughout the world based on applicable law or treaty, and any national implementations thereof.

= Waiver =
To the greatest extent permitted by, but not in contravention of, applicable law, Affirmer hereby overtly, fully, permanently, irrevocably and unconditionally waives, abandons, and surrenders all of Affirmer's Copyright and Related Rights and associated claims and causes of action, whether now known or unknown (including existing as well as future claims and causes of action), in the Work (i) in all territories worldwide, (ii) for the maximum duration provided by applicable law or treaty (including future time extensions), (iii) in any current or future medium and for any number of copies, and (iv) for any purpose whatsoever, including without limitation commercial, advertising or promotional purposes (the "Waiver"). Affirmer makes the Waiver for the benefit of each member of the public at large and to the detriment of Affirmer's heirs and successors, fully intending that such Waiver shall not be subject to revocation, rescission, cancellation, termination, or any other legal or equitable action to disrupt the quiet enjoyment of the Work by the public as contemplated by Affirmer's express Statement of Purpose.

= Public License Fallback =
Should any part of the Waiver for any reason be judged legally invalid or ineffective under applicable law, then the Waiver shall be preserved to the maximum extent permitted taking into account Affirmer's express Statement of Purpose. In addition, to the extent the Waiver is so judged Affirmer hereby grants to each affected person a royalty-free, non transferable, non sublicensable, non exclusive, irrevocable and unconditional license to exercise Affirmer's Copyright and Related Rights in the Work (i) in all territories worldwide, (ii) for the maximum duration provided by applicable law or treaty (including future time extensions), (iii) in any current or future medium and for any number of copies, and (iv) for any purpose whatsoever, including without limitation commercial, advertising or promotional purposes (the "License"). The License shall be deemed effective as of the date CC0 was applied by Affirmer to the Work. Should any part of the License for any reason be judged legally invalid or ineffective under applicable law, such partial invalidity or ineffectiveness shall not invalidate the remainder of the License, and in such case Affirmer hereby affirms that he or she will not (i) exercise any of his or her remaining Copyright and Related Rights in the Work or (ii) assert any associated claims and causes of action with respect to the Work, in either case contrary to Affirmer's express Statement of Purpose.

= Limitations and Disclaimers =

# No trademark or patent rights held by Affirmer are waived, abandoned, surrendered, licensed or otherwise affected by this document.
# Affirmer offers the Work as-is and makes no representations or warranties of any kind concerning the Work, express, implied, statutory or otherwise, including without limitation warranties of title, merchantability, fitness for a particular purpose, non infringement, or the absence of latent or other defects, accuracy, or the present or absence of errors, whether or not discoverable, all to the greatest extent permissible under applicable law.
# Affirmer disclaims responsibility for clearing rights of other persons that may apply to the Work or any use thereof, including without limitation any person's Copyright and Related Rights in the Work. Further, Affirmer disclaims responsibility for obtaining any necessary consents, permissions or other rights required for any use of the Work.
# Affirmer understands and acknowledges that Creative Commons is not a party to this document and has no duty or obligation with respect to this CC0 or use of the Work.
````

<a id="w003006"></a>

## W003006 — User:Communistpancake/SFSBrowser

Bron-ID: W003006
Namespace: User (2)
Revisie: 11713 | Datum: 2011-07-04T20:03:30Z
Bron: https://wiki.osdev.org/User:Communistpancake/SFSBrowser
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ACommunistpancake%2FSFSBrowser&oldid=11713

````text
Coming Soon!
````

<a id="w003007"></a>

## W003007 — MediaWiki:Copyrightwarning2

Bron-ID: W003007
Namespace: MediaWiki (8)
Revisie: 11733 | Datum: 2011-07-07T20:49:00Z
Bron: https://wiki.osdev.org/MediaWiki:Copyrightwarning2
Revisie-URL: https://wiki.osdev.org/index.php?title=MediaWiki%3ACopyrightwarning2&oldid=11733

````text
By submitting this content, You declare that you have read and understand the terms and intended legal effect of [[OSDev_Wiki:Copyrights|CC0]], and hereby voluntarily elect to apply it to this work. You understand that by doing so you waive all copyright and related or neighboring rights together with all associated claims and causes of action with respect to this work to the extent possible under the law (see $1 for details). <br />
You also declare that you wrote the content yourself or copied it from a public domain or other CC0-licensed source. <strong>DO NOT SUBMIT COPYRIGHTED WORK WITHOUT PERMISSION!</strong>
````

<a id="w003009"></a>

## W003009 — User:Combuster/Relicensing

Bron-ID: W003009
Namespace: User (2)
Revisie: 27600 | Datum: 2023-01-19T19:50:55Z
Bron: https://wiki.osdev.org/User:Combuster/Relicensing
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ACombuster%2FRelicensing&oldid=27600

````text
Users that need to relicense their work to CC0

(m) means only minor updates, (-) means no updates, '''bold''' means key editor

===Checklist ===

# Check which users have actually contributed copyrightable material
# Get relevant people to post a license statement.
::Users in A-C have been sent a PM using the forum system (which means I can get a read confirmation, but also means limited requests pending) Messages sent @ 11 aug`
::Users D-E @ 13 aug
::Users F @ 16 aug
::Users G-H @ 18 aug
::Users I @ 25 aug
::Users J-K @ 27 sep (after cleaning up the outbox for space)
::Users L-Me @ 3 okt
::Users M @ 9 okt
::Users N @ 26 okt (cleared and grouped up to H)
::Users O-Q @ 18 nov (cleared up to I)
::Users R @ 13 feb
::Users S @ 4 may (cleared up to P)

'''Scheduled for removal'''
# <strike>ehenkes (answered by PM)</strike>
# <strike>Almafeta</strike>

'''Problem cases'''
# Comradeslice (PM read and ignored) (sent 2nd attempt)
# Manonthemoon (has private messages disabled)
# Jaywalker (PM read and ignored) (sent 2nd attempt)
# Jeremiah Griffin/Jeremiahzg/Nokurn (PM read and ignored, renamed account since)
# Kandu (PM read and ignored) (sent 2nd attempt)
# Karekare0/Zenith (PM read and ignored)
# Kieran (PM read and ignored) (sent 2nd attempt)
# Ldenyer (PM read and ignored) (sent 2nd attempt)
# Matthias.fauconneau (PM read and ignored) (sent 2nd attempt)
# Mbrush (PM read and ignored)
# Miker00lz (PM read and ignored)
# Iocoder/Mostafazizo(PM read and ignored) (sent 2nd attempt)
# Nathanjphillips (pm read and ignored)
# Nekros (PM read and ignored)
Should probably mail the ignorers again

User contributions can be queried [https://wiki.osdev.org/index.php?title=Special%3AContributions&tagFilter=&contribs=user&target=Cr2&namespace=&year=2011&month=-1 here].

===A===
# <strike>A-OS</strike> (project page only)
# <strike>'''AJ''' / '''Aj'''</strike> ‎(Bureaucrat, Sysop) [http://forum.osdev.org/viewtopic.php?f=1&t=23838&p=194310#p194310 signed off]
# Aaronmiller
# Aboeing
# <strike>Abuashraf</strike> [http://forum.osdev.org/viewtopic.php?p=194925&f=1#p194925 signed off]
# <strike>Accelleon</strike> (m)
# <strike>'''Adek336'''</strike> [http://forum.osdev.org/viewtopic.php?p=194831&f=1#p194831 signed off]
# <strike>Admin ‎(Bureaucrat, Sysop)</strike> (-)
# <strike>Aggieben</strike> (-)
# <strike>AirFlight</strike> (m)
# <strike>'''Alboin'''</strike> [http://forum.osdev.org/viewtopic.php?f=15&t=23838&start=105#p198171 signed off]
# <strike>Alethiophile</strike> [http://forum.osdev.org/viewtopic.php?p=194833&f=1#p194833 signed off]
# <strike>Alex92</strike> (m)
# <strike>AlexExtreme / Alexextreme</strike> [http://forum.osdev.org/viewtopic.php?p=193787&f=1#p193787 signed off]
# <strike>Alexhk</strike>
# <strike>Alexis211</strike> [http://forum.osdev.org/viewtopic.php?p=246090&f=1#p246090 signed off]
# <strike>'''AlfaOmega08 / Alfaomega08'''</strike> [http://forum.osdev.org/viewtopic.php?p=196531&f=1#p196531 signed off]
# <strike>Almafeta</strike> (contributions removed, 3-10-2011)
# <strike>AltCtrlDel</strike> (-)
# <strike>Anberlin</strike> (m)
# <strike>Andreaorru</strike> (m)
# <strike>Andreasots</strike> (m)
# Android Mouse
# <strike>Andyhhp</strike> [http://forum.osdev.org/viewtopic.php?p=194874&f=13#p194874 signed off]
# <strike>Anog</strike> (m)
# <strike>Anti149</strike> (m)
# <strike>Arbaal</strike> (m)
# <strike>Archil</strike> (-)
# <strike>Ariethenor</strike> (-) [http://forum.osdev.org/viewtopic.php?p=204012&f=1#p204012 signed off anyway]
# <strike>Arrowofdarkness</strike> (m)
# <strike>Arunsk</strike> (-)
# <strike>Ash</strike> (-)
# <strike>Assembler</strike> [http://forum.osdev.org/viewtopic.php?p=195494&f=1#p195494 signed off]
# <strike>Astei</strike> (m)
# <strike>Aweiredguy</strike> (m)
# <strike>Axalto</strike> (m)
# Axlaiden
# <strike>Ayushjsh</strike> (-)
# <strike>Aztex</strike> (m)

===B===
# B.E
# <strike>B.zaar</strike> [http://forum.osdev.org/viewtopic.php?p=194835&f=15#p194835 signed off]
# <strike>BackwardsDown</strike> (-)
# <strike>Badsector</strike> (m)
# <strike>Barbossa404</strike> (-)
# <strike>Bastl</strike> [http://forum.osdev.org/viewtopic.php?p=194871&f=1#p194871 signed off]
# <strike>Bazi</strike> (m)
# <strike>Bcat</strike> (-)
# <strike>Bellezza</strike> (-) [http://forum.osdev.org/viewtopic.php?p=201145&f=11#p201145 signed off anyway]
# <strike>Beraldo</strike> (m)
# <strike>Bergen110</strike> (m)
# <strike>Berkeleyrc</strike> (m)
# <strike>Berkus</strike> [http://forum.osdev.org/viewtopic.php?p=193670#p193670 signed off]
# <strike>Bernhard</strike> [http://forum.osdev.org/viewtopic.php?p=195483&f=1#p195483 signed off]
# <strike>Better0332</strike> (-)
# <strike>'''Bewing'''</strike> [http://forum.osdev.org/viewtopic.php?p=210774&f=1#p210774 signed off]
# <strike>Beyondsociety</strike> (-)
# <strike>Bifferos</strike> (-)
# Bjork
# Blackcatcoder
# <strike>Blacklight</strike> (-) [http://forum.osdev.org/viewtopic.php?p=194007&f=1#p194007 signed off]
# <strike>Blah3</strike> (m)
# Blound
# <strike>Bluechill</strike> (m)
# <strike>Bluecode</strike> (m)
# <strike>Bluemoon</strike> (m) [http://forum.osdev.org/viewtopic.php?p=193700&f=8#p193700 signed off]
# <strike>Bobalandi</strike> (-)
# <strike>Bobman801</strike> (-)
# <strike>Bonefish</strike> (m)
# <strike>Bregma</strike> (m)
# <strike>'''Brendan''' ‎(Bureaucrat, Sysop)</strike> [http://forum.osdev.org/viewtopic.php?p=193678&f=1#p193678 signed off]
# <strike>Brodeur235</strike> (m)
# <strike>'''Brynet-Inc / Brynet-inc'''</strike> [http://forum.osdev.org/viewtopic.php?p=193714&f=8#p193714 signed off]
# <strike>Bubach</strike> (-) [http://forum.osdev.org/viewtopic.php?p=203272&f=1#p203272 signed off anyway]
# <strike>Bufferoverflow</strike> (-)
# <strike>Bughunter</strike> (m) (Thanks for fixing 52 edits of typos)
# <strike>Burner</strike> (-)

===C===
# <strike>Candy</strike> ‎(Bureaucrat, Sysop) [http://forum.osdev.org/viewtopic.php?f=8&t=23838&start=75#p196938 signed off]
# CarbonBased
# <strike>Carib</strike> (-)
# <strike>Cb88</strike> [http://forum.osdev.org/viewtopic.php?f=15&t=23838&start=105#p197832 signed off]
# <strike>Celtic</strike> (m)
# <strike>Cg123</strike> (m)
# <strike>Chandra</strike> [http://forum.osdev.org/viewtopic.php?p=196997&f=1#p196997 signed off]
# <strike>Charlemagne</strike> [http://forum.osdev.org/viewtopic.php?p=196987&f=1#p196987 signed off]
# Charles
# '''Chase ‎(Bureaucrat, Sysop)'''
# <strike>Cheery</strike> (-)
# <strike>Chexmix</strike> (-)
# <strike>Chosenoreo</strike> (-)
# <strike>Chrisskura</strike> (m)
# <strike>Cic</strike> [http://forum.osdev.org/viewtopic.php?p=194834&f=1#p194834 signed off]
# <strike>Ciprian</strike> (m)
# Cjmovie
# <strike>Clange</strike> (m) [http://forum.osdev.org/viewtopic.php?f=8&t=23838&p=193859#p193859 signed off]
# <strike>Coddy</strike> (m)
# <strike>Code0x58</strike> (-)
# <strike>CodeAnxiety</strike> (m)
# <strike>Codejunkie</strike> (-)
# <strike>Cognition</strike> [http://forum.osdev.org/viewtopic.php?p=194934&f=13#p194934 signed off]
# <strike>Colonel Kernel</strike> (m)
# Com1
# <strike>Comafire</strike> (-)
# <strike>'''Combuster ‎(Bureaucrat, Sysop)'''</strike> [http://forum.osdev.org/viewtopic.php?p=91295#p91295 signed off]
# <strike>Communistpancake</strike> [http://forum.osdev.org/viewtopic.php?p=194840&f=15#p194840 signed off]
# <strike>Computafreak</strike> [http://forum.osdev.org/viewtopic.php?p=193753&f=8#p193753 signed off]
# ComputerPsi
# <strike>Comradeslice</strike> (m) (PM read and ignored)
# <strike>Cooldude</strike> (-)
# <strike>Cosmo</strike> (-)
# <strike>Coty</strike> (-)
# <strike>Cplh</strike> (-)
# <strike>Cr2</strike> (m)
# <strike>Craze Frog / Craze frog</strike> [http://forum.osdev.org/viewtopic.php?p=196966&f=1#p196966 signed off]
# Crazed123
# Crazygray1
# <strike>'''Creature'''</strike> [http://forum.osdev.org/viewtopic.php?p=193819&f=1#p193819 signed off]
# <strike>Crosse3</strike> (m)
# <strike>CrypticalCode0</strike> (-) [http://forum.osdev.org/viewtopic.php?p=199145&f=1#p199145 signed off anyway]
# <strike>Cyb70289</strike> [http://forum.osdev.org/viewtopic.php?p=195260&f=1#p195260 signed off]
# <strike>Cygius</strike> (-)
# <strike>Cyr1x</strike> [http://forum.osdev.org/viewtopic.php?p=193918&f=1#p193918 signed off]
# <strike>Czernobyl</strike> (-) [http://forum.osdev.org/viewtopic.php?p=215240&f=1#p215240 signed off anyway]

===D===
# <strike>D722002</strike> (m)
# <strike>Daedalus</strike> (-)
# <strike>Daemoned</strike> [http://forum.osdev.org/viewtopic.php?p=195017&f=1#p195017 signed off]
# <strike>Dajoh</strike> (m)
# <strike>Dak91</strike> (m)
# <strike>Danielholt</strike> (-)
# <strike>Darkinsanity</strike> [http://forum.osdev.org/viewtopic.php?p=194935&f=13#p194935 signed off]
# <strike>Darwish</strike> [http://forum.osdev.org/viewtopic.php?p=194919&f=1#p194919 signed off]
# <strike>Das</strike> (m)
# <strike>Dataflash</strike> (-)
# <strike>David</strike> (contributions removed, 2019-06-06)
# <strike>David003</strike> (-)
# <strike>Davidbg</strike> (m)
# <strike>Davidcary</strike> (m)
# <strike>Deadmutex</strike> (-)
# <strike>Deathangel</strike> (-)
# <strike>Dedndave</strike> [http://forum.osdev.org/viewtopic.php?p=194915&f=1#p194915 signed off]
# <strike>Denn1s</strike> (m)
# <strike>Derekbank</strike> [http://forum.osdev.org/viewtopic.php?p=195110&f=1#p195110 signed off]
# <strike>Desl</strike> (m)
# Deste
# <strike>Devin122</strike> (m)
# <strike>Dex</strike> (m)
# <strike>Dhanlouie</strike> (m)
# DinamytE
# <strike>Djsilence</strike> (-)
# Dkelly
# <strike>Donkeeland</strike> (m)
# <strike>Drlink</strike> (-)
# <strike>Dross</strike> (-)
# <strike>Dswimboy</strike> (m)
# Dude
# <strike>Dunkaist</strike> (-)
# <strike>Durand</strike> (m)
# <strike>Dushara</strike> (m)
# Dustwolf
# <strike>Dword</strike>(-)

===E===
# <strike>Earlz</strike> [http://forum.osdev.org/viewtopic.php?p=193692&f=8#p193692 signed off]
# <strike>Earthenware</strike> (-)
# <strike>Eboyjr</strike> (-)
# <strike>Ecco</strike> (-)
# <strike>Eddyb</strike> (m) [http://forum.osdev.org/viewtopic.php?p=193999&f=1#p193999 signed off]
# <strike>Eeyore</strike> (-)
# <strike>Egytatto</strike> (-)
# <strike>Ehenkes</strike> (contributions removed)
# <strike>Einsteinjunior</strike> (-)
# <strike>Electro</strike> (-)
# Elemental
# <strike>Emrlddrgn</strike> (-)
# <strike>Enigma</strike> (m)
# <strike>Enrikemal</strike> (contributions removed)
# Erikbomb
# <strike>Eryjus</strike> (-) [http://forum.osdev.org/viewtopic.php?p=198599&f=8#p198599 signed off anyway]
# <strike>Esotechnica</strike> (-)
# Essial
# <strike>Etiennelorrain</strike> [http://forum.osdev.org/viewtopic.php?p=195024&f=1#p195024 signed off]
# <strike>Ethereal</strike> (-) [http://forum.osdev.org/viewtopic.php?p=195531&f=13#p195531 signed off anyway]
# <strike>Eugene2k</strike> [http://forum.osdev.org/viewtopic.php?p=194888&f=1#p194888 signed off]
# <strike>Exolu</strike> (-) [http://forum.osdev.org/viewtopic.php?p=213563&f=1#p213563 signed off anyway]

===F===
# <strike>F2</strike> (m)
# <strike>FMota</strike> [http://forum.osdev.org/viewtopic.php?p=195126&f=1#p195126 signed off]
# <strike>Falstart</strike> (-)
# <strike>Fanael</strike> [http://forum.osdev.org/viewtopic.php?p=195371&f=1#p195371 signed off]
# <strike>Fate</strike> [http://forum.osdev.org/viewtopic.php?p=195112&f=1#p195112 signed off]
# <strike>Felipe</strike> [http://forum.osdev.org/viewtopic.php?p=195481&f=1#p195481 signed off]
# <strike>Ferrarius</strike> [http://forum.osdev.org/viewtopic.php?p=195115&f=1#p195115 signed off]
# <strike>Flashburn</strike> [http://forum.osdev.org/viewtopic.php?p=195140&f=1#p195140 signed off]
# <strike>Flashjonny</strike> (-)
# Flexo
# <strike>Flyonok</strike> (-)
# <strike>Fnoble</strike> (-)
# <strike>Franchie</strike> (-)
# <strike>Frank</strike> [http://forum.osdev.org/viewtopic.php?p=195120&f=1#p195120 signed off]
# <strike>Fridget</strike> (-)
# <strike>Froggey</strike> (-)
# <strike>Fronty</strike> (m)
# FutureDomain
# <strike>Fys</strike> (-)

===G===
# Gabrield
# <strike>Gaidheal</strike> [http://forum.osdev.org/viewtopic.php?p=195178&f=1#p195178 copyright transferred] - See Chase
# <strike>Garob</strike> (m) [http://forum.osdev.org/viewtopic.php?p=197307&f=2#p197307 signed off anyway]
# <strike>Garystampa</strike> (-)
# <strike>GAT</strike> (-) [http://forum.osdev.org/viewtopic.php?p=203919&f=1#p203919 signed off anyway]
# <strike>Gduranceau</strike> (m)
# <strike>Gedd</strike> [http://forum.osdev.org/viewtopic.php?p=195348&f=13#p195348 signed off]
# <strike>Gegelaile</strike> (-)
# <strike>Gerryg400</strike> (-)
# Gh975223
# Gh975223b
# Gh975443
# <strike>Gmoney</strike> (-)
# <strike>Godoflaziness</strike> (m)
# <strike>Googol</strike> (-)
# <strike>Gpmelendez</strike> (m)
# <strike>Graham</strike> (uses "minor" where not appropriate) [http://forum.osdev.org/viewtopic.php?p=195175&f=1#p195175 signed off]
# <strike>graphitemaster</strike> [http://forum.osdev.org/viewtopic.php?f=1&t=23838&start=150#p210775 signed off]
# <strike>Gravaera</strike> [http://forum.osdev.org/viewtopic.php?p=193724&f=8#p193724 signed off]
# <strike>Grunt</strike> (-)
# <strike>Gth759k</strike> (thanks for 55 project page updates)
# <strike>Guilt</strike> (m)
# <strike>Gzaloprgm</strike> (m)

===H===
# <strike>H311b0y</strike> (-)
# <strike>'''Hangin10'''</strike> [http://forum.osdev.org/viewtopic.php?p=195042&f=1#p195042 signed off]
# Happy Egghead
# <strike>Harrymc</strike> (m)
# <strike>Havok</strike> (m)
# <strike>Hazardoxide</strike> (-)
# <strike>Hckr83</strike> (m)
# <strike>Hektec</strike> (-)
# <strike>Hellwig</strike> (-)
# <strike>Hery Sasta </strike>(m)
# <strike>Hidnplayr</strike> (m)
# <strike>Hitchhikr</strike> (m)
# <strike>Hitech</strike> (-)
# <strike>Hitmanyesman</strike> (-)
# <strike>Holypanl</strike> (see gravaera)
# Hoozim
# Hyperdrive

===I===
# <strike>I586coder</strike> (m)
# INF1n1t
# <strike>Iammisc</strike> (m)
# <strike>Idiprima</strike> (m)
# <strike>Igilham</strike> (m)
# <strike>Ilent2</strike> [http://forum.osdev.org/viewtopic.php?p=195479&f=1#p195479 signed off]
# <strike>Immibis</strike> (-) [http://forum.osdev.org/viewtopic.php?p=194864&f=15#p194864 signed off]
# <strike>ImPerfect</strike> (-)
# Imate900
# <strike>Indy</strike> (-)
# Ineo
# Inflater
# <strike>Inotseeyou</strike> (m)
# <strike>Inx</strike> [http://forum.osdev.org/viewtopic.php?p=195477&f=1#p195477 signed off]
# Iocoder / Mostafazizo (PM read and ignored)
# <strike>Ipsemet</strike> (-)
# <strike>Iseyler</strike> (m)
# <strike>Itisiuk</strike> (-)
# <strike>Ixxi</strike> (-)

===J===
# <strike>JJeronimo / Jjeronimo</strike> [http://forum.osdev.org/viewtopic.php?f=8&t=23838&start=75#p196941 signed off]
# <strike>Jackpot51</strike> (m)
# <strike>'''Jackscott ‎(Bureaucrat, Sysop)'''</strike> [http://forum.osdev.org/viewtopic.php?p=194109&f=13#p194109 signed off]
# <strike>Jal</strike> [http://forum.osdev.org/viewtopic.php?p=196965&f=1#p196965 signed off]
# <strike>JamesM / Jamesm ‎(Bureaucrat, Sysop)</strike> [http://forum.osdev.org/viewtopic.php?p=196958&f=1#p196958 signed off]
# <strike>Jamesharris</strike> [http://forum.osdev.org/viewtopic.php?p=204101&f=8#p204101 signed off]
# <strike>Jaymay</strike> (m)
# Jaywalker (PM read and ignored)
# Jcomeauictx
# <strike>Jeko</strike> (-)
# Jeremiah Griffin/Jeremiahzg/Nokurn (PM read and ignored)
# <strike>Jeremyh</strike> (-)
# <strike>Jezze</strike> (m) [http://forum.osdev.org/viewtopic.php?p=193708&f=8#p193708 signed off]
# <strike>'''Jhawthorn'''</strike> [http://forum.osdev.org/viewtopic.php?f=8&t=23838&start=75#p196942 signed off]
# Jimmio92
# <strike>Jkillen</strike> (-)
# <strike>Jkrug</strike> (-)
# <strike>Jnc100</strike> [http://forum.osdev.org/viewtopic.php?p=194052&f=13#p194052 signed off]
# <strike>JoeTheProgrammer</strike> (m)
# <strike>Joedavis</strike> (-)
# <strike>JoeD / Pinged</strike> [http://forum.osdev.org/viewtopic.php?p=199879&f=1#p199879 signed off]
# Johnnythedon
# <strike>Johnsy2008</strike> (m)
# <strike>Jonatan44</strike> (-)
# <strike>Joshw</strike> (-)
# <strike>Jrw</strike> [http://forum.osdev.org/viewtopic.php?p=197385&f=1#p197385 signed off]
# <strike>Js</strike> (m) [http://forum.osdev.org/viewtopic.php?p=194322&f=8#p194322 signed off]
# <strike>Jtlb</strike> (-)
# Jules
# <strike>Juxas</strike> (-)
# <strike>Jvac</strike> [http://forum.osdev.org/viewtopic.php?f=15&t=23838&start=105#p198188 signed off]

===K===
# <strike>Kaiden</strike> (-)
# <strike>Kameo76890</strike> (-)
# Kandu (PM read and ignored)
# Karekare0 (see Zenith) (
# Kasper
# <strike>Kb1234</strike> (-)
# <strike>Kbradero</strike> (-)
# <strike>Kellycarter</strike> (-)
# <strike>Kenny</strike> [http://forum.osdev.org/viewtopic.php?p=194010&f=1#p194010 signed off]
# <strike>Kerravon</strike> (m)
# <strike>Kertelle</strike> (-)
# <strike>Kevin</strike> [http://forum.osdev.org/viewtopic.php?p=193694&f=8#p193694 signed off]
# Kieran (PM read and ignored)
# <strike>Kipras</strike> (m)
# <strike>Kissthink</strike> (m)
# <strike>'''Kmcguire ‎(Bureaucrat, Sysop)'''</strike> (see Pancake)
# Kmsr819
# Kmtdk
# <strike>Konstantinkoll</strike> (m)
# <strike>Kotuxguy</strike> [http://forum.osdev.org/viewtopic.php?f=8&t=23838&start=75#p196939 signed off]
# Kraks
# KrnlHckr
# <strike>Kscguru</strike> [http://forum.osdev.org/viewtopic.php?f=8&t=23838&start=75#p196946 signed off]
# <strike>Kubasz</strike> (-)
# <strike>Kuchen</strike> [http://forum.osdev.org/viewtopic.php?f=8&t=23838&start=75#p196951 signed off]
# <strike>Kutalmis</strike> (-)
# <strike>Kyle.tk</strike> (-)

===L===
# LOST
# <strike>Ladyserenakitty</strike> (m)
# <strike>Laksen</strike> [http://forum.osdev.org/viewtopic.php?p=195370&f=1#p195370 signed off]
# Ldenyer (PM read and ignored)
# <strike>Linjing</strike> (-)
# <strike>Linkdd</strike> (m)
# <strike>Linuxuser27</strike> (m)
# <strike>Lionel</strike> (m) [http://forum.osdev.org/viewtopic.php?p=202503&f=1#p202503 signed off]
# <strike>Liquid.silver</strike> (m)
# <strike>Lithium26</strike> [http://forum.osdev.org/viewtopic.php?p=197078&f=1#p197078 signed off]
# <strike>Lithorien</strike> [http://forum.osdev.org/viewtopic.php?p=197081&f=1#p197081 signed off]
# <strike>Littleengineer</strike> (-) [http://forum.osdev.org/viewtopic.php?p=194005&f=1#p194005 signed off]
# <strike>Lode</strike> (m)
# <strike>'''Love4boobies'''</strike> [http://wiki.osdev.org/index.php?title=User_talk:Combuster/Relicensing&oldid=11921 signed off]
# <strike>Luke2008</strike> (m)
# Lukem95
# <strike>Luns</strike> (m)
# <strike>Lvchao</strike> (-)

===M===
# M
# <strike>M35</strike> (-) [http://forum.osdev.org/viewtopic.php?p=194941&f=1#p194941 signed off]
# <strike>M-saunders</strike> (-)
# <strike>Mad70</strike> [http://forum.osdev.org/viewtopic.php?p=197092&f=15#p197092 signed off]
# <strike>Madanra</strike> [http://forum.osdev.org/viewtopic.php?p=196667&f=11#p196667 signed off]
# <strike>Madeofstaples</strike> [http://forum.osdev.org/viewtopic.php?p=193826&f=1#p193826 signed off]
# Magicaltux
# <strike>Maledictus</strike> (-)
# <strike>Malreddy</strike> (-)
# <strike>Manfred</strike> (m)
# <strike>Manktown</strike> (m)
# Manonthemoon (PMs disabled)
# <strike>Manugarg</strike> (m)
# <strike>Mariuszp</strike> [http://forum.osdev.org/viewtopic.php?p=201276&f=11#p201276 signed off]
# Markhobley
# <strike>Martijn</strike> [http://forum.osdev.org/viewtopic.php?p=197197&f=1#p197197 signed off]
# <strike>Mateus</strike> (m)
# <strike>Matik</strike> [http://forum.osdev.org/viewtopic.php?p=197079&f=1#p197079 signed off]
# <strike>Matthew</strike> [http://forum.osdev.org/viewtopic.php?p=198781&f=8#p198781 signed off]
# <strike>Matthias</strike> (m)
# Matthias.fauconneau (PM read and ignored)
# <strike>Mattvick</strike> (-)
# <strike>Maxmornev</strike> (-)
# Mbrush (PM read and ignored)
# <strike>Mdecky</strike> (m)
# <strike>Mdm</strike> [http://forum.osdev.org/viewtopic.php?p=197103&f=11#p197103 signed off]
# <Strike>Mduft</strike> [http://forum.osdev.org/viewtopic.php?p=197490&f=1#p197490 signed off]
# Me
# Mercy
# Meshounah
# <strike>'''MessiahAndrw / Messiahandrw'''</strike> [http://forum.osdev.org/viewtopic.php?p=208241&f=1#p208241 signed off]
# <strike>Metatechbe</strike> (m)
# <strike>Mh</strike> (-)
# Michaelslade
# <strike>Midecah</strike> (-)
# <strike>Midir</strike> [http://forum.osdev.org/viewtopic.php?p=197446&f=1#p197446 signed off]
# <strike>Mike</strike> [http://forum.osdev.org/viewtopic.php?p=197430&f=1#p197430 signed off]
# <strike>Mikegonta</strike> (-)
# Miker00lz (PM read and ignored)
# Mikeroz
# <strike>Milouz</strike> (m) (thanks for keeping the project page up to date)
# <strike>Milyges</strike> (m)
# <strike>Mmairs</strike> (-)
# <strike>Mmiikkee12</strike> (m)
# <strike>Mnemo</strike> (m)
# <strike>Modi</strike> (-)
# Montrom
# <strike>Mosman</strike> (m)
# <strike>Mostafa</strike> (-)
# Mostafazizo (see iocoder)
# <strike>Mr.Confuzed / Mr.confuzed</strike> [http://forum.osdev.org/viewtopic.php?p=197461&f=1#p197461 signed off]
# <strike>Mrkaktus</strike> (m)
# <strike>Mrkotfw</strike> (-) [http://forum.osdev.org/viewtopic.php?p=203346&f=1#p203346 signed off anyway]
# <strike>Mro</strike> (-)
# <strike>Multicoder</strike> (-)
# <strike>Mutex</strike> (-) [http://forum.osdev.org/viewtopic.php?p=196415&f=1#p196415 signed off anyway]
# <strike>Mystran ‎(Bureaucrat, Sysop)</strike> [http://forum.osdev.org/viewtopic.php?p=197420&f=1#p197420 signed off]

===N===
# Narida
# <strike>Nat682</strike> (m)
# <strike>Nathan</strike> [http://forum.osdev.org/viewtopic.php?f=1&t=23838&start=105#p198409 signed off]
# Nathanjphillips (pm read and ignored)
# <strike>Navisidhu</strike> (-)
# <strike>Nedbrek</strike> [http://forum.osdev.org/viewtopic.php?p=198521&f=1#p198521 signed off]
# Nekros (PM read and ignored)
# <strike>Neocoder</strike> (m)
# <strike>Neolander</strike> [http://forum.osdev.org/viewtopic.php?p=193682&f=1#p193682 signed off]
# <strike>Neon</strike> (m)
# <strike>Neonek</strike> (m)
# <strike>Nessphoro</strike> [http://forum.osdev.org/viewtopic.php?f=1&t=23838&start=135#p204321 signed off]
# <strike>Nickjohnson</strike> [http://forum.osdev.org/viewtopic.php?p=196599&f=1#p196599 signed off]
# Nicola
# <strike>Nixeagle</strike> (m)
# <strike>Nlinnenbank</strike> (m)
# Nokurn (see Jeremiah Griffin)
# <strike>Novayoshi</strike> [http://forum.osdev.org/viewtopic.php?p=198591&f=8#p198591 signed off]

===O===
# Oculusfervoris
# <strike>OdinPG</strike> (m)
# Omega
# <strike>OmegaMB</strike> (-)
# <strike>Omin0us</strike> (m)
# <strike>Omnitek</strike> (-)
# <strike>Oros</strike> [http://forum.osdev.org/viewtopic.php?p=199710&f=1#p199710 signed off]
# Os64dev ‎(Bureaucrat, Sysop)
# <strike>Osbios</strike> [http://forum.osdev.org/viewtopic.php?p=199639&f=1#p199639 signed off]
# <strike>Oscoder</strike> (m)
# Osdnlo
# Osprogram

===P===
# <strike>Palk</strike> [http://forum.osdev.org/viewtopic.php?p=199689&f=1#p199689 signed off]
# <strike>Pancake</strike> [http://forum.osdev.org/viewtopic.php?p=208618&f=1#p208618 signed off]
# Patrickv
# Paul84
# Paxcoder
# <strike>'''Pcmattman'''</strike> [http://forum.osdev.org/viewtopic.php?p=193816&f=1#p193816 signed off]
# <strike>Peapodamus</strike> (m)
# <strike>Pepito</strike> (-)
# <strike>Phible</strike> (m)
# <strike>Phpnerd</strike> [http://forum.osdev.org/viewtopic.php?p=247001&f=1#p247001 signed off]
# '''Pietro10'''
# <strike>Pillow</strike> [http://forum.osdev.org/viewtopic.php?p=199584&f=1#p199584 signed off]
# <strike>Pinged (See JoeD)</strike> [http://forum.osdev.org/viewtopic.php?p=199879&f=1#p199879 signed off]
# <strike>Piranha</strike> [http://forum.osdev.org/viewtopic.php?p=193709&f=8#p193709 signed off]
# <strike>Pitfall</strike> (-) [http://forum.osdev.org/viewtopic.php?p=197653&f=1#p197653 signed off anyway]
# <strike>Pmros</strike> (-)
# <strike>Prashant</strike> (m)
# <strike>Prave</strike> (m)
# <strike>Primis</strike> [http://forum.osdev.org/viewtopic.php?p=197477&f=1#p197477 signed off]
# <strike>Prino</strike> (-)
# <strike>Puffyfluff</strike> (m)
# <strike>Pulsar</strike> (-)
# <strike>Pyrofan1</strike> (m)

===Q (complete)===
# <strike>Qandrew</strike> (m)
# <strike>Quanganht</strike> [http://forum.osdev.org/viewtopic.php?p=199567&f=1#p199567 signed off]
# <strike>Quartsize</strike> (m)
# <strike>Quok ‎(Bureaucrat, Sysop)</strike> [http://forum.osdev.org/viewtopic.php?p=193690&f=8#p193690 signed off]

===R===
# <strike>R4z0rw0lf</strike> (-)
# <strike>Raistlinthewiz</strike> (m)
# <strike>Rajasrijan</strike> [http://forum.osdev.org/viewtopic.php?p=214906&f=1#p214906 signed off]
# <strike>Ramvi</strike> (m)
# <strike>Randomibis</strike> (m)
# <strike>Ratlink</strike> (-)
# <strike>Rdos</strike> (m)
# <strike>Recursive</strike> (-)
# <strike>Rene</strike> (m)
# <strike>Retsimx</strike> (m)
# <strike>Returninfinity</strike> (m)
# <strike>Revelation</strike> [http://forum.osdev.org/viewtopic.php?p=204100&f=8#p204100 signed off]
# <strike>Rizlah</strike> (m)
# Rjah
# <strike>Rknox</strike> (-)
# RobZed
# <strike>Rocko384</strike> (m)
# <strike>Rockrush</strike> (-)
# <strike>Rohedin</strike> (m)
# <strike>Roman2005</strike> (-)
# <strike>Romulojales</strike> (m)
# Rook
# <strike>Ru2aqare</strike> (m)
# Rudimk
# Rvsjoen
# <strike>Ryanliue</strike> (-)

===S===
# <strike>Sajjadser</strike> (-)
# <strike>Samuel2008</strike> (-)
# <strike>Samuelagm</strike> (-)
# Samueldotj
# <strike>Samypesse</strike> (m)
# <strike>Sanmukh</strike> (m)
# <strike>Sauos</strike> (-)
# <strike>Sbc19861004</strike> (-)
# Scalpel
# <strike>Scgtrp</strike> (m)
# <strike>Schneida</strike> (m)
# <strike>Schol-R-LEA / Schol-r-lea</strike> [http://forum.osdev.org/viewtopic.php?p=212219&f=1#p212219 signed off]
# <strike>Scorchos</strike> [http://forum.osdev.org/viewtopic.php?p=209446&f=1#p209446 signed off]
# <strike>Scoreunder</strike> (-)
# Serge (account missing, possilby from KolibriOS)
# <strike>Sergico</strike> (m)
# <strike>Serianox</strike> (-)
# <strike>Sevenbitbyte</strike> (-)
# Shalted
# Shedokan
# <strike>Shikhin</strike> (m) [http://forum.osdev.org/viewtopic.php?p=193783&f=1#p193783 signed off]
# <strike>Shiner</strike> (See eddyb)
# <strike>Shirish</strike> (m)
# <strike>Shrek</strike> (m)
# <strike>Shufflebits</strike> (m)
# Sidewaysmilk
# Sigaren
# Sigjuice
# <strike>Simonzilch</strike> (-)
# <strike>Sirprize</strike> (m)
# <strike>Slasher</strike> (-)
# <strike>Smiddy</strike> (m)
# <strike>Snake</strike> (m)
# <strike>'''Solar'''</strike> [http://forum.osdev.org/viewtopic.php?p=193676&f=1#p193676 signed off]
# <strike>Spacechase0</strike> (-)
# Speal
# <strike>Speedas</strike> (-)
# <strike>SpooK / Spook</strike> [http://forum.osdev.org/viewtopic.php?p=209397&f=1#p209397 signed off]
# <strike>Spydertl2/SpyderTL</strike> [http://forum.osdev.org/viewtopic.php?p=218493&f=1#p218493 signed off]
# <strike>Stealther</strike> [http://forum.osdev.org/viewtopic.php?p=209449&f=2#p209449 signed off] 
# <strike>Stephanos</strike> [http://forum.osdev.org/viewtopic.php?p=209381&f=1#p209381 signed off]
# <strike>Stephanvanschaik</strike> [http://forum.osdev.org/viewtopic.php?p=194113&f=13#p194113 signed off]
# <strike>Steve the Pirate / Steve the pirate</strike> (m)
# <strike>Steve23</strike> (m) (thanks for all the indexing work)
# <strike>Steveklabnik</strike> (m)
# <strike>Stevenup7002</strike> (m)
# Stevo14
# Stinkfly
# <strike>Stultus</strike> (-)
# <strike>Subrax</strike> (m)
# SuperSwampert67
# <strike>Surgo</strike> [http://forum.osdev.org/viewtopic.php?p=209394&f=1#p209394 signed off]
# <strike>Suthers</strike> (-)
# <strike>Synon</strike> (-) [http://forum.osdev.org/viewtopic.php?p=196935&f=1#p196935 signed off anyway]
# <strike>Syntropy</strike> (m)
# <strike>Szazesk2</strike> (m)
# Szh

===T===
# <strike>T0xic</strike> (m)
# <strike>Tanner.Gooding</strike> (-)
# '''Tantrikwizard'''
# <strike>Tarrox</strike> (-)
# <strike>Tehkittycat</strike> (-)
# Telexicon
# Teodor väänänen
# <strike>TheQuux / Thequux</strike> [http://forum.osdev.org/viewtopic.php?p=217435&f=1#p217435 signed off]
# Thedragon
# <strike>Thefearow</strike> (-)
# <strike>Theguillermo</strike> (-)
# <strike>TheInquisitive1</strike> (-) [http://forum.osdev.org/viewtopic.php?p=219257&f=1#p219257 signed off anyway]
# Thelamb
# <strike>'''Thepowersgang'''</strike> [http://forum.osdev.org/viewtopic.php?p=193686&f=1#p193686 signed off]
# <strike>Therx</strike> (-)
# <strike>Thestew42</strike> (m)
# <strike>Theubu</strike> (m)
# <strike>Thijs</strike> (-)
# <strike>Thomas</strike> (-)
# <strike>Thomasnilsen</strike> (m)
# <strike>Thor</strike> (m)
# <strike>Threesevenths</strike> (m)
# <strike>Tiniel</strike> (-)
# <strike>Tnick</strike> (-)
# <strike>Toaster</strike> (m)
# Tobba
# TomTom / Tomtom
# Tommy
# <strike>Tonay</strike> (-)
# Torshie
# Tosi
# <strike>Touch</strike> (-)
# Treaki
# <strike>Trinka</strike> [https://wiki.osdev.org/User:Trinka signed off]
# <strike>Trolly </strike>(-)
# '''Troy Martin / Troy martin'''
# <strike>TudorOS1</strike> (-) [http://forum.osdev.org/viewtopic.php?p=207832&f=1#p207832 signed off anyway]
# <strike>Twitch</strike> (-)
# <strike>Tyler</strike> [http://forum.osdev.org/viewtopic.php?p=244406&f=1#p244406 signed off]
# <strike>Tyleranon/TylerH</strike> [http://forum.osdev.org/viewtopic.php?p=193707&f=8#p193707 signed off]
# Tyra
# Tyrelhaveman

===U===
# Ucosty
# Uglyoldbob
# <strike>Untwisted</strike> (m)
# Uriel
# <strike>Urjaman</strike> (m)
# <strike>Urxae</strike> (m)
# <strike>Userspaceonly</strike> (m)
# <strike>Uzm386</strike> (m)
# Uzytkownik

===V===
# <strike>Van</strike> (-)
# Van7hu
# <strike>Varghese85</strike> (m)
# <strike>Vdigital</strike> (-)
# Viral
# <strike>'''Virtlink'''</strike> [http://forum.osdev.org/viewtopic.php?p=209044&f=1#p209044 signed off]
# <strike>Vsemaphore</strike> (-)
# <strike>Vital</strike> (-) [http://forum.osdev.org/viewtopic.php?p=256308&f=1#p256308 signed off anyway]

===W===
# <strike>'''Walling'''</strike> [http://forum.osdev.org/viewtopic.php?p=247054&f=1#p247054 signed off]
# <strike>Wangy414</strike> (-)
# Warthog
# <strike>Weirdcat</strike> (-)
# <strike>Weirdone</strike> (-)
# <strike>Wfelipe</strike> (m)
# <strike>Wilkie</strike> (m)
# Willware
# <strike>Winhee</strike> (-)
# Wolfwood
# <strike>Wsw</strike> (-)
# <strike>Wukl</strike> (Post-licence-change)

===X===
# <strike>Xanclic</strike> (m)
# Xarnze
# <strike>Xavier</strike> (-)
# <strike>Xddunce</strike> (-)
# Xenos
# <strike>Xvedejas</strike>
# Xyb
# Xyz1
# <strike>Xyzzy</strike> (See AlexExtreme)
===Y===
# Yargh
# <strike>'''Yayyak'''</strike> (See Jackscott), Signed off
# <strike>Yexo</strike> (-)
# Yuhong
# <strike>Yuriks</strike> (m)
===Z===
# <strike>Z0wnd</strike> (m)
# <strike>ZenMaster</strike> (m)
# Zenith (See Karekare0)
# Zhongyijun
# <strike>Zius</strike> (-)
# <strike>Ztane</strike> [http://forum.osdev.org/viewtopic.php?p=219349&f=1#p219349 signed off]
# Ziggyfish (see B.E)

===#===
# <strike>~</strike> (-) [http://forum.osdev.org/viewtopic.php?p=205409&f=11#p205409 signed off anyway]
# -HeBD-
# <strike>'''01000101'''</strike> [http://forum.osdev.org/viewtopic.php?p=193691&f=8#p193691 signed off]
# <strike>04wilsonm</strike> (contributions removed, 2019-06-06)
# <strike>0xc</strike> (m)
# <strike>4996mbsve</strike> (m)
# <strike>54616e6e6572</strike> [http://forum.osdev.org/viewtopic.php?p=209208&f=1#p209208 signed off]
````

<a id="w003010"></a>

## W003010 — Memory Management Unit

Bron-ID: W003010
Namespace: Main (0)
Revisie: 30832 | Datum: 2026-06-30T04:52:39Z
Bron: https://wiki.osdev.org/Memory_Management_Unit
Revisie-URL: https://wiki.osdev.org/index.php?title=Memory_Management_Unit&oldid=30832

````text
The '''MMU''', or '''Memory Management Unit''', is a component of many computers that handles memory translation, memory protection, and other purposes specific to each architecture.

== Translation ==
The MMU's main service to the computer is memory translation. Memory translation is a process by which virtual addresses are converted to physical addresses. We can say that the virtual addresses are ''mapped'' to the physical address. This gives us the ability to create a memory model in our own fashion. That is, we can rearrange how the memory ''seems'' to be ordered.

For instance, this technique is used when creating a [[Higher Half Kernel]]. The kernel is loaded at location x, but when [[paging]] is initialized the OS configures paging so that virtual address 0xC0000000 maps to the physical address where the kernel was loaded. This then creates the effect that the kernel actually '''is''' at 0xC0000000. 

== Protection ==
Because we can make memory seem however we want, we can make each process appear that it is the only process on the machine. Moreover, Because the OS can give each process its own virtual address space, the MMU can help prevent one process from directly reading or modifying another process's private memory. Processes may still share memory intentionally, and the kernel must configure permissions correctly. This means that if an application is to fail, ''it'' will fail, but nothing else.

== Discourse on Memory Management Units and Virtual Memory systems in contemporary architectures ==

A very simple overview of the theory involved in using virtual address spaces as a general rule. Article does not focus on any one architecture, but seeks to model a generic CPU with an MMU.

=== A general discourse on Virtual Memory systems ===

As a rule, a chipset (motherboard) would tend to have N bytes of physical memory. Physical memory is "real" memory which should be globally visible to all processors. Under normal operation, or rather, when the CPU is operating without its Paged [[Memory Management Unit]] turned on, any address the CPU encounters will bypass the (P)MMU and directly issue a physical memory access.

I'd like to move directly into the idea of a [[TLB]], and how "paging" works, etc. Many processor architectures of the day specify a set of behaviours that the processor will exhibit when the OS software activates the processor's PMMU. But what *is* a Memory Management Unit? An MMU is hardware that performs address translation and memory-protection checks. Many MMUs use a Translation Lookaside Buffer, or TLB, as a cache of recently used translations. When a processor allows multiple "virtual", independent address spaces to be used on a machine such that the CPU sees one stretch of "virtual" memory which can be mapped to any physical page, there must be some form of tabling, or other record-keeping of which physical frame each virtual page should cause the processor to eventually access on the address bus.

A processor with an MMU that provides virtual memory will commonly have one or more TLBs, which are on-chip caches of recent translations. Each "translation record/entry" tells the CPU the mapping of one virtual address to one physical address. Let us imagine this on-chip cache as a big lookup array of entries that are of this form:

<syntaxhighlight lang="C">
// Abstract model of a TLB.

typedef uintptr_t vaddr_t;
typedef uintptr_t paddr_t;

struct tlb_cache_record_t
{
   vaddr_t entry_virtual_address;
   paddr_t relevant_physical_address;
   uint16_t permissions;
   uint16_t flags;
};

// Instance of a hardware Translation Lookaside Buffer.
struct tlb_cache_record_t   hw_tlb[CPU_MODEL_MAX_TLB_ENTRIES];
</syntaxhighlight>

Your processor's TLB is essentially a hash lookup table of entries that tell what physical address each page refers to. When you enable paging, every address reference is sent out to the TLB for lookup. The CPU does something like this internally:

<syntaxhighlight lang="C">
// Model routine for a TLB lookup.

int tlb_lookup(vaddr_t v, paddr_t *p)
{
   for (int i=0; i<CPU_MODEL_MAX_TLB_ENTRIES; i++)
   {
      if (hw_tlb[i].flags & TLB_ENTRY_FLAGS_INUSE && hw_tlb[i].entry_virtual_address == v)
      {
         *p = hw_tlb[i].relevant_physical_address;
         return 1;
      };
   };
   return 0;
}
</syntaxhighlight>

If the TLB contains an entry for that virtual address, that virtual address's recorded physical address is returned. The CPU *does not* care about the actual state of the REAL translation in memory! *You* are responsible for ensuring that the information in the processor's TLB is correct. Let us pretend that our processor's TLB has an entry in it that records the virtual address 0xC0103000 as pointing to the physical address 0x11807000. Assume that your kernel has changed this information in the page tables in RAM; Your writing to physical RAM does not affect the on-chip TLB. UNLESS you tell the processor to flush that TLB entry for 0xC0103000 from its TLB, the next time 0xC0103000 is referenced, the CPU will look into the TLB, and go right on ahead to send out the physical address 0x11807000 that the TLB *says* the address corresponds to.

A processor architecture would normally, then provide an instruction to invalidate TLB entries, either en masse, or one by one, or however the CPU designers decided. Let's try to model a TLB flush. In our model CPU architecture, there is an instruction that software can issue which will invalidate one virtual address. It is called: TLBFLSH. An OS would invoke this on our model architecture by doing something like this:

<syntaxhighlight lang="C">
asm volatile ("TLBFLSH   %0\n\t"::"r" (virtual_address));
</syntaxhighlight>

And on to our model:
<syntaxhighlight lang="C">
// Modelled function for a flush of the TLB modelled earlier on.

void tlb_flush_single(vaddr_t v)
{
   for (int i=0; i<CPU_MODEL_MAX_TLB_ENTRIES; i++)
   {
      if (hw_tlb[i].flags & TLB_ENTRY_FLAGS_INUSE && hw_tlb[i].entry_virtual_address == v)
      {
         hw_tlb[i].flags &= ~TLB_ENTRY_FLAGS_INUSE;
         return;
      };
   };
}
</syntaxhighlight>

Once paging or another MMU-based virtual memory mechanism is enabled, ordinary instruction fetches and data reads or writes are translated before the corresponding physical memory access is completed. In the common case, the processor first checks the Translation Lookaside Buffer, or TLB, for a cached translation. If no usable TLB entry is found, the processor follows the architecture's slower translation path, such as a hardware page-table walk or a trap to an operating-system TLB refill handler.

The TLB is a cache used by the MMU. It stores recently used translations, usually from virtual pages to physical page frames, along with information such as permissions, address-space tags, and memory attributes. On a TLB hit, the processor can translate the address quickly without consulting the page tables in memory.

The TLB is '''not''' the whole MMU. The MMU is the larger address-translation and protection mechanism.

Depending on the architecture, it may contain TLBs, page-walk hardware, permission-checking logic, fault-generation logic, memory-attribute handling and even more translation-based caches.  

Page tables are normally data structures stored in memory and maintained by the operating system; they are not themselves the TLB, though hardware may read them or cache information derived from them.

When the operating system changes a mapping in its page tables, existing TLB entries may become stale. Writing new values into the page tables does not necessarily update translations already cached by the processor. The OS must therefore invalidate any affected cached translations before relying on the new mapping. On x86, this may involve instructions such as INVLPG, reloading CR3, or other invalidation mechanisms depending on the paging mode and CPU features.

There are two broad styles of MMU design:
# '''Hardware-managed TLBs''': The operating system builds page tables in an architecture-defined format. On a TLB miss, the processor walks these tables itself, fills the TLB if the translation is valid, and continues execution. If the translation is missing or violates permissions, the processor raises a page fault or similar exception. x86 is an example of this style.
# '''Software-managed TLBs''': On a TLB miss, the processor traps into the operating system. The OS then searches whatever address-space data structures it uses and explicitly loads a translation into the TLB. In this model, the hardware may not require the OS's internal page-table format to match a fixed architecture-defined layout.

For this reason, a TLB miss and a page fault should not be confused. A TLB miss only means that the translation was not found in the processor's translation cache. It may be resolved entirely by hardware, or it may require an OS refill handler, depending on the architecture. A page fault means that address translation or access permission checking failed in a way that must be reported to the operating system.

Thus, enabling paging places the kernel and user programs inside a virtual address space: the addresses used by instructions are interpreted through the current translation context. To change what virtual addresses refer to, the OS must update its translation data structures and ensure that stale TLB entries are invalidated.

== Theory Concretion: x86 32-bit non-PAE recursive page directory ==

This section describes the recursive page-directory trick for classic 32-bit x86 paging without PAE. PAE, long mode, and five-level paging use different paging structures, although the same general idea can be adapted. 
In this paging mode, the processor translates a 32-bit linear address using a page directory and page tables. The physical address of the current page directory is stored in CR3. On a TLB miss, the processor walks these paging structures. If the walk finds present entries with valid permissions, the translation can be cached and execution continues. If the walk fails or the access violates permissions, the processor raises a page-fault exception.

Get that very solidly, please: bytes in RAM are not purposeful; they do not inherently imply any meaning. Page tables are just bytes in RAM. You could very well decide to give a page table to a network card for a DMA transfer. Just as you could put the address of a network frame into CR3 and have the processor walk that. It's very possible that your invalid CR3 value would have, contiguous from it at the right offsets, the right bits set (PRESENT, WRITE, etc etc), and some frame address such that the CPU may even walk all the way to what it sees as a page table and find an entry to translate your fault address. This does not mean that this translation data the CPU interpreted as translation data was indeed translation data. The CPU takes your byte address in RAM and walks from there, *interpreting* those bytes as translation information.

Take the following example, then: You have a page directory at physical address 0x12345000. This page directory would of course have 1024 entries, numbered 0 to 1023. Since I want to jump into the meat of the subject, let's imagine that this page directory at 0x12345000's last entry, index 1023, points back to 0x12345000.

That is, pdir[1023] == 0x12345xxx, where 'xxx' represents the permission bits. Let us also imagine that pdir[0] points to a frame at 0x12344000, which the processor would interpret as a page table. This table has of course, its own 1024 page table entries. They map of course, the virtual addresses 0x0 to 0x3FFFFF to various frames in RAM. So right now, our example page directory looks like this:

<pre>
[Page directory at 0x12345000]:
entry 0000 | phys: (0x12344 << 12) | perms 0bxxxxxxxxxxxx |
entry ...
entry ...
entry 1023 | phys: (0x12345 << 12) | perms 0bxxxxxxxxxxxx |

[Page table at 0x12344000 that pdir[0] points to]:
entry 0000 | phys: (0x34567 << 12) | perms 0bxxxxxxxxxxxx |
entry ...
entry ...
entry 512  | phys: (0x72445 << 12) | perms 0bxxxxxxxxxxxx |
</pre>

This setup is such that:
pdir[0] == 0x12344xxx,
pdir[0], ptab[0] == 0x34567xxx,
pdir[0], ptab[512] == 0x72445xxx,
pdir[1023] == 0x12345xxx.

Let us simulate a page table walk to find out what physical address entry{pdir[0], ptab[512]} maps to; i.e, what physical address virtual address 0x200000 is mapped to.

<ol>
<li>Processor encounters an instruction that references 0x200xxx while paging is turned on. This reference must pass through the MMU.</li>
<li>Assume this translation was not found in the TLB. A TLB miss occurs. On x86-32, this causes the processor to walk the page tables rather than to trap into the OS for a software TLB refill.</li>
<li>The CPU takes the virtual address, 0x00200xxx and splits it up, 10 bits, 10 bits, and 12 bits.</li>
<li>The CPU now knows that it must index into entry 0x0 of the page directory pointed to by CR3, and then index into entry 0x200 (512) of the page table pointed to by the page directory in CR3.</li>
<li>CPU begins page table walk. The OS has written 0x12345xxx into CR3. The CPU assumes that this is the address of a valid page directory and sends out (0x12345000 + 0x0 * sizeof(pdir_entry_t)) onto the address bus as a uint32_t fetch. That computes to the physical address 0x12345000 being sent out on the address bus.</li>
<li>CPU gets the 4 bytes from the memory controller on the data bus, and interprets the 4 bytes it just got from our page directory index 0 as a page directory entry.</li>
<li>CPU sees that this page directory entry is 0x12344xxx, as in our example above. 'xxx' are the permission bits. The CPU checks these, and assuming the permission bits are valid, they're correct, and the entry is PRESENT.</li>
<li>CPU now, having validated the permission bits, will extract the physical address from the page directory entry. It will get 0x12344000.</li>
<li>CPU now confident that 0x12344000 is the start of a page table, decides to index into this page table by computing the offset from the base, 0x12344000. It needs to get index 0x200. It then computes: (0x12344000 + (0x200 * sizeof(ptab_entry_t)), and sends the result out onto the address bus.</li>
<li>Memory controller returns the 4 bytes at 0x12344800.</li>
<li>CPU interprets this as a page table entry, and checks the bits. Once again, the permissions bits are valid.</li>
<li>CPU is now at the leaf level, and extracts the frame address for the virtual address 0x200xxx. This turns out to be 0x72445000.</li>
<li>CPU evicts some entry from the TLB to make space for this new translation data that maps 0x200000 in the current address space to the frame 0x72445000.</li>
<li>Program execution continues. Note that translation fault number two, what people call the x86 Page Fault, never occurs since the CPU *did* find a translation from its walk.</li>
</ol>

Now that we have a firm grasp of how a page table walk works, and what the idea of "interpretation" is, let us simulate a walk of a self-referencing page directory entry.

<ol>
<li>Processor encounters an instruction that references 0xFFFFFxxx while paging is turned on. This reference must pass through the MMU. This is also our self-referencing entry, as you can see from the example page-table setup above.</li>
<li>Assume this translation was not found in the TLB. A TLB miss occurs. On x86-32, this causes the processor to walk the page tables rather than to trap into the OS for a software TLB refill.</li>
<li>The CPU takes the virtual address, 0xFFFFFxxx and splits it up, 10 bits, 10 bits, and 12 bits.</li>
<li>The CPU now knows that it must index into entry 0x3FF (1023) of the page directory pointed to by CR3, and then index into entry 0x3FF (1023) of the page table pointed to by the page directory in CR3.</li>
<li>CPU begins page table walk. The OS has written 0x12345xxx into CR3. The CPU assumes that this is the address of a valid page directory and sends out (0x12345000 + 0x3FF * sizeof(pdir_entry_t)) onto the address bus as a uint32_t fetch. That computes to the physical address 0x12345FFC being sent out on the address bus.</li>
<li>CPU gets the 4 bytes from the memory controller on the data bus, and correctly interprets the 4bytes it just got from our page directory index 1023 as a page directory entry.</li>
<li>CPU sees that this page directory entry is 0x12345xxx, as in our example above: this entry references itself! But the CPU does not check that; it simply checks the permissions, and gets ready to interpret that address in the page directory entry as a page table's physical address. 'xxx' are the permission bits. The CPU checks these, and assuming the permission bits are valid, they're correct, and the entry is PRESENT.</li>
<li>CPU now, having validated the permission bits, will extract the physical address from the page directory entry. It will get 0x12345000 as a result of our self-referencing trick, and prepares to read *AGAIN* from the page directory, instead of reading from a page table. It will *interpret* the page directory's bytes now as a page table.</li>
<li>CPU now confident that 0x12345000 is the start of a page table, decides to index into this page table by computing the offset from the base, 0x12345000. It needs to get index 0x3FF. It then computes: (0x12345000 + (0x3FF * sizeof(ptab_entry_t)), and sends the result out onto the address bus.</li>
<li>Memory controller returns the 4 bytes at 0x12345FFC.</li>
<li>CPU interprets this as a page table entry, and checks the bits. Just like last time, since we're reading the same bytes, the permissions turn out to be valid.</li>
<li>CPU is now at the leaf level (or so it thinks), and extracts the frame address for the virtual address 0xFFFFFxxx. This turns out to be 0x12345000, since entry 0x3FF (1023) in the page directory (which the CPU is currently interpreting as a page table) points to the page directory, 0x12345000.</li>
<li>CPU evicts some entry from the TLB to make space for this new translation data that maps 0xFFFFF000 in the current address space to the frame 0x12345000.</li>
<li>Program execution continues. No page fault occurs, since the hardware page-table walk found a present translation with valid permissions.</li>
<li>More importantly, the program that sent out the address, 0xFFFFF000, is about the receive the data that was at physical frame 0x12345000, since the CPU walked to that extent, and has a TLB entry that maps it as such. This program can now read and write from/to the page directory simply by accessing offsets from 0xFFFFFxxx. Accessing virtual address 0xFFFFF000 reads page directory entry 0. Accessing 0xFFFFF004 reads entry 1, and so on.</li>
</ol>

And now that we understand how the self-referencing page table trick can be used to read from and write to the current page directory, we'll examine how to read from and write to the page tables in the current process next. A note: 0xFFFFF000 is a valid address to any program unless you map it as SUPERVISOR, or in other words, you leave the USER bit unset. Otherwise programs in userspace will be able to edit their own page tables. Imagine a program deciding to start mapping pages in its address space to the kernel at physical address 0x100000? It could very well now decide to zero out the kernel in RAM.

==See Also==
* [[Paging]]
* [[Segmentation]]
=== External Links ===
*[http://en.wikipedia.org/wiki/Memory_management_unit Memory Management Unit] on Wikipedia


[[Category:Memory management]]
[[Category:Physical Memory]]
[[Category:Virtual Memory]]
````

<a id="w003011"></a>

## W003011 — User:Gravaera

Bron-ID: W003011
Namespace: User (2)
Revisie: 11746 | Datum: 2011-07-09T18:28:26Z
Bron: https://wiki.osdev.org/User:Gravaera
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AGravaera&oldid=11746

````text
Let me tell you all about me:

[http://www.youtube.com/watch?v=2Z4m4lnjxkY&feature=related This is everything you need to know about me], gravaera. Kudos, and now you can move along :>
````

<a id="w003013"></a>

## W003013 — PXE

Bron-ID: W003013
Namespace: Main (0)
Revisie: 30252 | Datum: 2026-03-16T15:53:54Z
Bron: https://wiki.osdev.org/PXE
Revisie-URL: https://wiki.osdev.org/index.php?title=PXE&oldid=30252

````text
Preboot eXecution Environment, or PXE, is the only way for [[Diskless Booting]] in PCs, and the standard is developed by Intel. It allows the Network Bootstrap Program (NBP) or the Bootloader to interface with the PXE, and load files via TFTP.

==State of the Machine==

Described by Section 4.4.5, Client State at Bootstrap Execution Time, the PXE is responsible for getting the boot code in the Client Machine. This is entirely similar to other boot devices, however, the BIOS Magic Signature, 0xAA55 isn't required, and the size of the boot file is limited to 32KiB, instead of the familiar 512 bytes.

Prior to Version 2.1 of the PXE specification, a PXENV+ Structure was given to the NBP. The PXE Entry Structure, or the !PXE structure, was introduced in Version 2.1, while the PXENV+ Structure has become obsolete. However, the address of the PXENV+ Structure is still given to the NBP during boot, to maintain compatibility with older NBPs.

The PXE Specification promises that the boot file is loaded at the address 0x0000:0x7C00, though it isn't trustable. Moreover,

* '''ES:BX'''       ES:BX should point to the PXENV+ structure, to maintain backward compatibility.
* '''SS:SP'''       SS:SP points to a valid stack, with at least 1.5KiB of free stack.
* '''SS:SP + 4'''   SS:SP + 4 points to the newer !PXE structure, if and only the PXE Version is greater than or equal to 1.5.

===PXENV+===

The structure of the PXENV+ structure is as follows:

<syntaxhighlight lang="c">
    // The Signature of the PXENV+ structure - contains "PXENV+".
    uint8_t  Signature[6];

    // The MSB contains the Major version number, while the LSB contains the minor version number.
    uint16_t Version;

    // The Length and the checksum of the structure, used for calculating the checksum.
    uint8_t  Length;
    uint8_t  Checksum;

    // A Far Pointer to the real mode PXE API entry point. 
    uint32_t RMEntry;

    // 32-bit offset to the protected mode API entry point. Instead of this, the !PXE structure is recommended.
    uint32_t PMOffset;

    // The rest of the fields don't matter much, and the Specifications can be referred.
    uint16_t PMSelector;
    uint16_t StackSeg;
    uint16_t StackSize;
    uint16_t BCCodeSeg;
    uint16_t BCCodeSize;
    uint16_t BCDataSeg;
    uint16_t BCDataSize;

    uint16_t UNDIDataSeg;
    uint16_t UNDIDataSize;
    uint16_t UNDICodeSeg;
    uint16_t UNDICodeSize;

    // This is a far pointer to the "!PXE" structure, only present when the structure is present.
    uint32_t PXEPtr;
</syntaxhighlight>

==== Recommended Usage ====

First of all, the integrity of the PXENV+ structure should be checked. This can be done by:

* Checking the PXENV+ signature at the starting.
* And, by checking the checksum of the structure.

If the structure fails to pass either of the above, boot should be aborted.

If the structure is good, the Version number should be checked. If it is higher than or equal to 0x0201 then the !PXE structure should be used. On the other hand, if it isn't, the PXENV+ structure should be used.

===!PXE ===

The structure of the !PXE structure is as follows:

<syntaxhighlight lang="c">
    // The Signature of the !PXE structure - contains "!PXE".
    uint8_t  Signature[4];

    // The Length and the checksum of the structure, used for calculating the checksum.
    uint8_t  Length;
    uint8_t  Checksum;
   
    // Contains zero - both of them.
    uint8_t Revision;
    uint8_t Reserved;

    // Far pointer to UNDI ROM ID structure and BC ROM ID structure.
    uint32_t UNDIROMID;
    uint32_t BCROMID;

    // A Far Pointer to the real mode PXE API entry point. 
    uint32_t RMEntry;

    // A Far Pointer to the protected mode API entry point. 
    uint32_t PMEntry;

    // The rest of the fields don't matter much (in the rest of the article), and the Specifications can be referred.
</syntaxhighlight>

==== Recommended Usage ====

If the PXENV+ lists the revision as greater than or equal to 0x0201, then only must the !PXE structure be relied upon. Then, the integrity of the !PXE structure should be checked. This can be done by:

* Checking the !PXE signature at the starting.
* And, by checking the checksum of the structure.

If the structure fails to pass either of the above, the PXENV+ structure should be used.

==PXE API ==

The PXE Entry Point uses the __cdecl calling convention - push the parameters on the stack (rightmost pushed first, leftmost pushed last), far call the entry point, clean up the stack - while the older PXENV+ Entry Point uses registers.

To access the API, a generic CallAPI function can be created, which eases out the calling. To do this, first of all, the address of the Entry Point, from either of the structures should be stored in a location (PXEAPI in the example). The PXE API accept the same parameters:

* Opcode, or the API function number.
* Segment:Offset address to a structure containing input data.

A example generic call function is as follows:

<syntaxhighlight lang="nasm">
; Calls the PXE API, and abstracts things such that it works on both old and new APIs.
; @ds:di          The address of the input buffer.
; @bx             The opcode.
; NOTE: The above registers are what the legacy API also used, so it should cause no problem with it.
UsePXEAPI:
    ; And we push it over here, so that we have no problems with the new API.
    push ds
    push di
    push bx
    
    call far [PXEAPI]
    
    add sp, 6                         ; Clean up the stack.
    ret
</syntaxhighlight>

The PXE API returns a status flag in AX and the beginning of the input buffer passed. It is recommended to test both of these, where a non zero value indicates failure.

==Files, via TFTP ==

Getting the files via TFTP require the TFTP server's IP address. Along with that, you might want the client machine's IP address, the DHCP server's IP address, the client's MAC address, and perhaps several other things.

While this might seem daunting at first, PXE defines a neat way to do this.

===Getting "Cached Information"===

The PXE API's Get Cached Information function, with opcode 0x0071, requires a "t_PXENV_CACHED_INFO" passed to it, and returns a "bootph" structure. This "bootph" structure contains important information about the client and server machine, which is what is exactly wanted.

The "t_PXENV_CACHED_INFO" follows the following structure:

<syntaxhighlight lang="nasm">
; Note - due to comfort reasons, the author has decided to provide the following snippet
; in Intel (NASM) Assembly. If someone wishes to change it to a more generic format, he is welcome.
t_PXENV_GET_CACHED:
    .Status       dw 0
    .PacketType   dw 2
    .BufferSize   dw 0
       .BufferOff dw 0 
       .BufferSeg dw 0
    .BufferLimit  dw 0
</syntaxhighlight>

* '''.Status'''. This should be zero, and returns the status after the function call.

* '''.PacketType'''. This is the type of the packet, and 2 means "PXENV_PACKET_TYPE_DHCP_ACK", which is what we require. For further information, read the specifications.

* '''.BufferSize'''. The number of bytes copied into the segment and offset field given.

* '''.BufferOff/Seg'''. This gives the output buffer, to which to copy the bootph structure to. If you want, keep this to zero, and PXE would return the address of the Bootph structure in the BC data segment.

To do a call, put the address of the above structure in ES:DI, put the opcode, 0x0071, in BX, and call the generic call function. A example call to the above function is, as follows:

<syntaxhighlight lang="nasm">
    mov di, t_PXENV_GET_CACHED
    mov bx, GET_CACHED_INFO           ; 0x0071.
    
    call UsePXEAPI                    ; Ask for the cached info.
    
    or ax, [t_PXENV_GET_CACHED]       ; Get the status into AX.
    test ax, ax
    jnz .Error
</syntaxhighlight>

Bootph has a little complex structure, and the Specification should be referenced to know more about it. For now, the following is what you may require:

* uint8_t CIP[4].  The Client IP address, at offset 12.
* uint8_t YIP[4].  "Your" IP address, at offset 16.
* uint8_t SIP[4].  Server IP address, at offset 20.
* uint8_t GIP[4].  Relay agent IP address, at offset 24.
* uint8_t MAC[16]. The MAC IP address, present at offset 28.
* uint8_t SER[64]. The server host name, a asciiz string, at offset 40.
* uint8_t BOO[128]. The Boot File name, a asciiz string, at offset 104.

===Opening===

PXE offers "TFTP Open", "TFTP Read" and "TFTP Close", which could be used like other common file I/O operations. It also offers a "TFTP Read File" - but it is recommended to use the former, which is more ''configurable''.

PXENV_TFTP_OPEN, with opcode 0x0020 is required to open a file via TFTP. It takes a t_PXENV_TFTP_OPEN structure as a parameter, which has the following format:

<syntaxhighlight lang="nasm">
t_PXENV_TFTP_OPEN:
    .Status       dw 0
    .SIP          dd 0
    .GIP          dd 0
    .Filename     times 128 db 0
    .Port         dw 0
    .PacketSize   dw 0
</syntaxhighlight>

* '''.Status'''. The status word.

* '''.SIP'''. The Server IP, which we just obtained.

* '''.Filename'''. A null terminated string, of the name of the file to open.

* '''.Port'''. This should contain 69, or the UDP Port.
 
* '''.PacketSize'''.  This contains the size of each packet read. Sizes of 512, 1024 and something small are recommended. Usually, bigger sizes load the file faster, but aren't supported much. See the section on performance below for more information relating to packet size.

NOTE: The SIP, GIP (0 means default) and Port are all big endian.

===Reading===

The PXENV_TFTP_READ function, with opcode 0x0022, reads a single packet from the currently opened file. The size of the packet is set in the Open call, while the function requires a t_PXENV_TFTP_READ structure.

The t_PXENV_TFTP_READ has the following structure:

<syntaxhighlight lang="nasm">
t_PXENV_TFTP_READ:
    .Status       dw 0
    .PacketNumber dw 0
    .BufferSize   dw 0
    .BufferOff    dw 0
    .BufferSeg    dw 0
</syntaxhighlight>

* '''.Status'''. This contains the status returned after the function call.

* '''.PacketNumber'''. This contains the packet number sent by the TFTP server. This is used to read packets in a order. Think of it like a index into the packets of the file - used to track of the current index.

* '''.BufferSize'''. The buffer size - number of bytes written in the packet buffer. It is the last packet if this is less than the size of the packet negotiated.

* '''.BufferOff/Seg'''. The address where you want to read the file packet.

What you want to do here is to keep reading packets from the file by increasing the '.BufferOff/Seg' address, and checking if the size of the packet read is less than the size negotiated in TFTP_OPEN. It can be concluded that several implementations use 0 to indicate EOF, while other implementations give a 'packet read' size less than the size negotiated.

With the above point in mind, the following pseudo code can be used to read a file:

<syntaxhighlight lang="c">
while (bytes_left > 0)
{
    call_api();

    // AX register contains whether it failed or not, while Status contains the detailed status.
    if (status || asm("ax"))                  
        panic();

    if (bytes_read < PACKET_SIZE)
        break;

    bytes_left -= PACKET_SIZE;
}
</syntaxhighlight>

===Closing===

The PXENV_TFTP_CLOSE, with opcode 0x0021, is perhaps the simplest function. It requires a input buffer, with the following format, to be passed to it:

<syntaxhighlight lang="nasm">
t_PXENV_TFTP_CLOSE:
    .Status       dw 0
</syntaxhighlight>

* '''.Status'''. The Status returned after calling the function. The function would most probably ONLY fail if there is no active TFTP connection. 

===Performance===

The original TFTP protocol is a very simple protocol (mostly because it was designed to be implemented easily on tiny embedded systems). The consequence is that it's relative slow (the "stop and wait" nature of it means that the network connection's bandwidth is significantly under-utilised). For larger files this can noticeably effect boot times.

There are 3 approaches for improving performance.

====TFTP Block Size====

In 1998 a "TFTP Blocksize option" was introduced. The basic idea is to improve performance by increasing the block/packet size (and reducing the number of data packets and the number of acknowledgement packets). This is supported by the PXE specification.

In theory when you open a file via "TFTP Open" you're supposed to set the "PacketSize" field to what you're requesting, and (where possible) PXE is supposed to negotiate an appropriate packet size with the TFTP server and then set the  "PacketSize" field to size of the packet that both the PXE code in the client and the TFTP server agreed upon. This means that (e.g.) you should be able to set "PacketSize" to 65535 bytes and PXE will change it to the maximum size that is supported.

In practice this only works on some/most network cards, and some networking cards are broken and don't work correctly. For example, the implementation of PXE that comes with various RealTek cards will simply return an "Unknown error" if the requested packet size is too large (even though the PXE specification says otherwise, and even though PXE defines more appropriate status codes).

It is possible to work around this. The recommended work-around is:
* If the "Version" field of the PXENV+ structure is less than "version 2.1"; be cautious and use a 512 byte packet size.
* Use the "UNDI GET INFORMATION" function to get information about the network adapter. The returned information includes an MTU (Max. Transmission Unit) field. If this fails be cautious and use a 512 byte packet size.
* Check if the MTU field is sane (within a reasonable range). If it's not within a reasonable range be cautious and use a 512 byte packet size.
* Subtract the size of an IPv4 header (20 bytes), the size of the UDP header (8 byte), the size of the TFTP header (4 bytes) and 16 more bytes just in case from the MTU. This gives you the maximum packet size you can safely use.

====TFTP "Sliding Window"====

In 2015 a "TFTP Window Size" option was introduced. The basic idea here is to use "sliding window" (like TCP) instead of "stop and wait" to increase network bandwidth utilisation. Unfortunately, at this time I doubt any network cards support this.

====Advanced/Non-standard Approaches====

The PXE API exposes lower level functionality, including the ability to send arbitrary packets and to intercept received packets (via. a callback/"ISR"). In theory it would be possible for a boot loader to use these to implement any protocol it likes (e.g. use FTP or HTTP instead of TFTP) as long as the server is setup to support the protocol (in addition to TFTP that would still be needed to download the boot loader).

The most extreme approach would be to design your own protocol and implement your own server. In this case (in theory) you would be able to maximize network bandwidth utilisation, and the client could also offload processing to the server. With a massive amount of over-engineering you could significantly reduce boot times this way.

==Cleaning up ==

After you have finished reading files via PXE, the best idea would be to shutdown PXE and reclaim any memory it was using. PXE support is unloaded by using the "PXEAPI_UNDI_SHUTDOWN" function to restore the network adapter to it's default state, followed by the "PXENV_UNLOAD_STACK" function to unhook any IRQ handlers. 

Lastly, PXE needs to prepare itself to be removed from memory (unhook interrupt 0x1A) using the "PXENV_STOP_UNDI" function (for PXE) or the "PXENV_UNDI_CLEANUP" function (for PXENV+).

Once PXE is unloaded, memory can be reclaimed by checking the UNDI code segment and UNDI data segment start addresses and sizes (in the PXENV+ data structure), calculating "start address + size" and selecting the highest value. This value is the "new" number of bytes of RAM starting at 0x00000000 (or the amount of conventional memory), and can be used directly and/or the value at 0x40:0x13 (or 0x00000413) can be changed to reflect the new number of 1 KB blocks of conventional memory. 

Please note that it's probably a good idea to calculate the amount of conventional memory before you unload PXE, because some of the functions above may clear the segment addresses and sizes in the PXENV+ structure.


==See Also ==

===Articles ===

* [[Diskless Booting]]

===External Links ===

*[http://download.intel.com/design/archives/wfm/downloads/pxespec.pdf PXE Specification]

[[Category:Booting]]
[[Category:Bootloaders]]
[[Category:Network Protocols]]
[[de:PXE]]
````

<a id="w003015"></a>

## W003015 — Talk:A20

Bron-ID: W003015
Namespace: Talk (1)
Revisie: 11769 | Datum: 2011-07-11T12:27:08Z
Bron: https://wiki.osdev.org/Talk:A20
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AA20&oldid=11769

````text
Hello,

I by mistake deleted the wiki page http://wiki.osdev.org/A20 while I wanted to delete http://wiki.osdev.org/User:Shikhin/Trial

I am extremely sorry and am feeling ashamed. However, whenever I try to restore the page, it says the operation is only permitted for sysop users. So I thought maybe you are a sysop user. Please help. And I am extremely ashamed.

Regards,
--[[User:Shikhin|Shikhin]] 10:08, 11 July 2011 (UTC)

Fixed! Page redirects are confusing.. --[[User:Brendan|Brendan]] 10:44, 11 July 2011 (UTC)
````

<a id="w003018"></a>

## W003018 — C++ Exception Support

Bron-ID: W003018
Namespace: Main (0)
Revisie: 27230 | Datum: 2022-07-12T19:32:04Z
Bron: https://wiki.osdev.org/C%2B%2B_Exception_Support
Revisie-URL: https://wiki.osdev.org/index.php?title=C%2B%2B_Exception_Support&oldid=27230

````text
If the g++ that targets your operating system follows the [https://itanium-cxx-abi.github.io/cxx-abi/abi-eh.html Itanium C++ ABI] (GCC does so for almost all architectures), you can follow this article and add C++ exception support to your kernel.

==Introduction==
In the ABI, C++ exception is supported by the cooperation of three layers. The first layer is the compiler. The compiler translates the "try" "catch" "throw" statements into calls to specific functions in C++ runtime. The second layer is the C++ runtime. For exception support this layer is more or less a wrapper around the third layer. All the dirty work are done by the third layer: the unwind library. BTW, the second layer also adds support for RTTI & dynamic_cast

So, in order to add C++ exception support, you just need to port the second and the third layer into you kernel, which means you need to either port libsupc++ or port libcxxrt and an unwind library. I prefer the second option, because libsupc++ is part of GCC, it's even not trivial to compile it separately. For the unwind library part, you have two options, libunwind and libgcc_eh. libunwind is more difficult to port, it depends on pthread and some type definitions in <elf.h> <link.h> and <ucontext.h>. The major reason you may want libunwind instead of libgcc_eh is that libgcc_eh is licensed under LGPL.

If you don't have any of the unix header files when compiling libcxxrt or libgcc_eh, e.g. <unistd.h>, create an empty one and try again. If you still can't compile libcxxrt or libgcc_eh, find a copy of the corresponding header file from a unix system and find out exactly what you are missing.

==Port libcxxrt==
libcxxrt can be downloaded [https://github.com/libcxxrt/libcxxrt here]. libcxxrt is very easy to port, only 1 .c file and 8 .cc files. It depends on a few simple libc functions and a few pthread functions. If you don't need multi-thread support in your kernel (no smp, kernel code isn't preemptive), create some pthread stubs. Then copy all the source files and header files into your own kernel source tree and compile them with your existing build system, no special compiler flags are needed.

==Port libgcc_eh==
libgcc_eh is more difficult. 
# First thing is to try to cross compile GCC (you will fail, don't worry).
# In the GCC build tree, you can find a directory named the same as your GCC target, e.g. i686-pc-linux-gnu.
# Change to the sub-directory libgcc under the directory mentioned above.
# Type command "make -k libgcc_eh.a" and record the console output of this command.
# Check the console output and find out the exactly source files and compiler flags needed for libgcc_eh
# Copy the source files into your kernel source tree except emutls.c(it's unnecessary), and add necessary compiler flags recorded in last step
# Try to compile these source files, if any header file is missed, search GCC source tree and build tree for it.
There is a generated file "gthr-default.h", most of the time it contains only one line: <pre>#include "gthr-posix.h"</pre>. If you don't need multi-thread support, change it to <pre>#include "gthr-single.h"</pre>

Note that you should *NOT* rename any source files from .c to .cpp. You need to compile these files as C-files, while (most of) the rest of your kernel is C++

Some of the compiler flags that affect code generation may cause stack unwinding to fail. In particular, flags like "-fomit-stack-pointer" and "-mregparms={n}" could break things. When debugging the ported code, try compiling without these flags first.

==Rolling your own==
(NOTE: This is not yet complete, and hasn't been independently tested)
If you're adverse to including external code in your OS (or just want the challenge), you should be able to write your own C++ library, which handles the dispatching and allocation of exceptions (stack backtracing is handed by libgcc, which you should already be including with your build). If you choose this route, make sure to run _init upon loading each module (library or executable) to properly register the exception handling frames with the unwind code.

The functions you'll need to implement all start with `__cxa_` and are documented in the Itanium C++ ABI (which is also used for x86 by GCC)
You will also need to implement `__gxx_personality_v0` (which according to the clang docs, is the de-facto standard for C++), the structures used by this function to know what to do are documented in [https://github.com/itanium-cxx-abi/cxx-abi/raw/master/exceptions.pdf this] PDF.

It is also possible to create macros that implement exception-like control structures (especially useful if you use visual C++). You can implement exceptions with nothing more than setjmp and a linked list. However, you will need to create an exception class that all exceptions derive from, which implements some form of basic RTTI.

You can also implement the entire unwind library that matches the IA64 C++ Spec. Libc++ and Libc++abi provide great starting points for Layers 1 and 2. All thats needed is Layer 3 which provides the __Unwind_RaiseException logic which uses the "eh_frame" specs from LSB, DWARF4 spec, IA64 C++ spec and the System V spec. To see an example of how to do this, see [https://github.com/Bareflank/hypervisor/tree/master/bfunwind here]

==Function stubs==
If you don't have some of the needed funtions, try some of these stubs

===malloc===
<source lang="cpp">
void* malloc(size_t size) {
	static char* freeMemoryBase = SOME_BASE_ADDRESS;
	size = (size + 7) / 8 * 8;
	freeMemoryBase += size;
	return freeMemoryBase - size;
}
</source>

===pthread===
You may use the following stub for pthread, or you can just define LIBCXXRT_WEAK_LOCKS for libcxxrt, which will make libcxxrt treat all pthread functions as weak symbol, so you do not actually need to provide these functions, but only a single pthread.h with only declarations.
<source lang="cpp">
namespace { void* threadDataTable[64]; int freeEntry = 0;}
int pthread_key_create(pthread_key_t* key, void (*)(void*)) {
	assert(freeEntry < 64);

	*key = freeEntry;
	freeEntry++;
	return 0;
}

int pthread_once(pthread_once_t* control, void (*init)(void)) {
	if (*control == 0) {
		(*init)();
		*control = 1;
	}
	return 0;
}

void* pthread_getspecific(pthread_key_t key) {
	return threadDataTable[key];
}

int pthread_setspecific(pthread_key_t key, const void* data) {
	threadDataTable[key] = (void*)data;
	return 0;
}

int pthread_mutex_init(pthread_mutex_t* mutex, const pthread_mutexattr_t*) {
	*mutex = 0;
	return 0;
}

int pthread_mutex_lock(pthread_mutex_t* mutex) {
	assert(*mutex == 0);
	*mutex = 1;
	return 0;
}

int pthread_mutex_unlock(pthread_mutex_t* mutex) {
	assert(*mutex != 0);
	*mutex = 0;
	return 0;
}

int pthread_cond_wait(pthread_cond_t*, pthread_mutex_t*) {
	return 0;
}

int pthread_cond_signal(pthread_cond_t*) {
	return 0;
}
</source>

===dladdr===
This function is used for debugging by libcxxrt, not a big problem to simply return an error.
<source lang="c">
int dladdr(void*, Dl_info*) {
	return 0;
}
</source>

==Link Script==
If you use a custom link script, make sure to place .eh_frame_hdr, .eh_frame and .gcc_except_table in the exact order in your final output. Otherwise sometimes you are not able to catch any exceptions.

== See Also ==

* https://itanium-cxx-abi.github.io/cxx-abi/abi-eh.html (While sounding like being specific to the Itanium, this is the base for the common C++ ABI)

* http://www.codeproject.com/cpp/exceptionhandler.asp (Specific to VC++.)

* http://www.microsoft.com/msj/0197/Exception/Exception.aspx (Article on SEH, the [[Stack#Unwinding the stack|stack-based unwinding]] used by VC++ and most other Windows compilers. Any use of stack-based SEH may or may not be covered by USPTO patent #5,628,016, held by Borland International, Inc.; GCC and most other UNIX compilers use the same table-based mechanism on the x86 that is the rule on RISC architectures, thus being unaffected by the patent.)

* https://web.archive.org/web/20120620090841/http://www.kuzbass.ru:8086/docs/isocpp/except.html

* The standard header '''<exception>''', declaring several support functions.

* http://llvm.org/docs/ExceptionHandling.html (How LLVM/Clang handles C++ exceptions, references the C++ABI and the following document)
* https://github.com/itanium-cxx-abi/cxx-abi/raw/master/exceptions.pdf (A document by HP on C++ exception handling)

[[Category:C++]]
````

<a id="w003019"></a>

## W003019 — Talk:C++ Exception Support

Bron-ID: W003019
Namespace: Talk (1)
Revisie: 11786 | Datum: 2011-07-12T09:37:56Z
Bron: https://wiki.osdev.org/Talk:C%2B%2B_Exception_Support
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AC%2B%2B_Exception_Support&oldid=11786

````text
Perhaps try the "Show preview" button. ;-) -- [[User:Solar|Solar]] 09:37, 12 July 2011 (UTC)
````

<a id="w003021"></a>

## W003021 — User talk:Zhongyijun

Bron-ID: W003021
Namespace: User talk (3)
Revisie: 11835 | Datum: 2011-07-23T09:10:47Z
Bron: https://wiki.osdev.org/User_talk:Zhongyijun
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3AZhongyijun&oldid=11835

````text
Dear editor,

I noticed you have been recently editing the wiki, while you haven't agreed with [http://forum.osdev.org/viewtopic.php?f=1&t=23838 the updated license]. While the new edits automatically fall under the new license, I'd like you to post a reply so that we also confirm your older edits as safe.

Thanks in advance, [[User:Combuster|Combuster]] 09:10, 23 July 2011 (UTC)
````

<a id="w003022"></a>

## W003022 — User talk:Mariuszp

Bron-ID: W003022
Namespace: User talk (3)
Revisie: 11836 | Datum: 2011-07-23T09:11:53Z
Bron: https://wiki.osdev.org/User_talk:Mariuszp
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3AMariuszp&oldid=11836

````text
Dear editor,

I noticed you have been recently editing the wiki, while you haven't agreed with [http://forum.osdev.org/viewtopic.php?f=1&t=23838 the updated license]. While the new edits automatically fall under the new license, I'd like you to post a reply so that we also confirm your older edits as safe.

Thanks in advance, [[User:Combuster|Combuster]] 09:11, 23 July 2011 (UTC)
````

<a id="w003023"></a>

## W003023 — Sparc Barebones

Bron-ID: W003023
Namespace: Main (0)
Revisie: 30329 | Datum: 2026-03-17T20:51:29Z
Bron: https://wiki.osdev.org/Sparc_Barebones
Revisie-URL: https://wiki.osdev.org/index.php?title=Sparc_Barebones&oldid=30329

````text
{{TutorialExplain}}
{{BeginnersWarning}}
{{Rating|2}}
Sparc comes with a few oddities of its own, including a non-trivial bootsector implementation. The following code will provide you a running start on SPARC, but it is one big hack, it has not been written with extension in mind, and neither has it been tested on real hardware.

== Tools ==
You will need:
* sparc-elf-as and sparc-elf-ld, just make a [[GCC Cross-Compiler|cross-toolchain]] with the sparc-elf as target.
* dd
* mkisofs
* qemu-system-sparc (get a recent version!)
[[GCC]] might come in handy later, but it is not used in this example

== Bootsector ==
OpenFirmware's boot sequence will try to load an application from either a generic partition or a platform-specific partition. That table is located in the first 512 bytes of the storage medium. Within that partition, it will try to look for a binary located from byte 512 to 8191. [[QEMU]] will allow boot from a.out, ELF or a linux image, whereas Sun's implementation on actual hardware is said to only support a.out, so we will have to stick to that. The binary is parsed and loaded at some location in memory, so it also needs to be a position-independent implementation. After loading the file, it will jump to the start of the text section, and pass a pointer to the openfirmware client structure as the first argument (o0 register).

For demonstration purposes, we grab our load address, calculate a pointer offset and then issue a print call to the firmware.

<syntaxhighlight lang="asm">
.section .text
.align 16
.global _start

_start:
        call 1f                      ! put PC on the stack.
          mov %o7, %l0               ! use the delay slot to grab it
1:      mov 0x60, %l3                ! 0x60 is the offset to the putstr pointer
        add %l3, %o0, %l3            ! actual address holding the putstr pointer
        ld [%l3], %l5                ! address of function

        mov dataptr - _start, %l4    ! offset to text to print
        add %l4, %l0, %l4            ! absolute address of text to print

        mov %l4, %o0                 ! first argument is pointer
        mov 0x0b, %o1                ! second argument is number of characters
        call %l5                     ! call function
          nop                        ! waste the delay slot for simplicity
        
2:      
        call 2b                      ! loop forever
          nop
 

dataptr:
        .byte 'H', 'e', 'l', 'l', 'o', ' ', 'W', 'o', 'r', 'l', 'd', 0
</syntaxhighlight>

There's two problems now: binutils wants to make a demand-loaded binary by default, which is something qemu's default bios really does not like. Which means we have to work around that by setting the header type manually. Since a.out is such a dumb format, we only need 8 lines of code to have ld figure out the rest. We first tell it to kick out all headers, add the a.out signature we need, then the size of .text (no location needed, it comes directly after the header), followed by the size of the headers we are not using:
<pre>OUTPUT_FORMAT(binary)
ENTRY(_start)
 
SECTIONS
{
    . = 0x3980;
    .main : 
    {
        LONG(0x01030107);
	LONG(_boot_end - _boot_start);
	LONG(0);
	LONG(0);
	LONG(0);
	LONG(0);
	LONG(0);
        LONG(0);
	_boot_start = .;
	*(.text*)
	*(.rodata*)
	*(.data*)
	*(.bss*)
	_boot_end = .;
    }
}
</pre>

== Building ==

The bootsector can then be made with the following commands:

<syntaxhighlight lang="bash">
sparc-elf-as boot.S -o boot.o
sparc-elf-ld boot.o -o boot.bin -T sparcboot.ld
</syntaxhighlight>

SILO remarks that the firmware only really checks the partition offsets, and throws in a sector of zeroes so that it will always look at the start of the disk for the bootblock. This is a cheap way to boot off any custom medium if you don't care about any filesystem, but it is especially useful for the CD filesystem which don't put anything near that area and just filling it up with zeroes is correct as far as the standard goes:

<syntaxhighlight lang="bash">
dd if=/dev/zero of=bootblock.bin bs=2048 count=4
dd if=boot.bin of=bootblock.bin bs=512 seek=1 conv=notrunc
mkisofs -o helloworld.iso -G bootblock.bin /path/to/other/cd/contents
</syntaxhighlight>

Start QEMU afterwards:

<syntaxhighlight lang="bash">
qemu-system-sparc -cdrom helloworld.iso
</syntaxhighlight>

Which gives you the firmware prompt, after which entering

 boot cdrom

will start the code.

== Source Code ==

There is source code and a Makefile available on github at [https://github.com/teverett/sparc_barebones https://github.com/teverett/sparc_barebones]

[[Category:Sparc]]
[[Category:Bare bones tutorials]]
````

<a id="w003024"></a>

## W003024 — Talk:El-Torito

Bron-ID: W003024
Namespace: Talk (1)
Revisie: 27085 | Datum: 2022-05-13T02:46:07Z
Bron: https://wiki.osdev.org/Talk:El-Torito
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AEl-Torito&oldid=27085

````text
== 2k limitation somewhere? ==

Could someone please explain where the "2k" comes from under "What's Next?" in the sentence:
"you can start reading the file system, in the 2k that you have available in your boot sector."

Is the El-Torito standard limited to loading boot sectors no larger than 2KiB? --[[User:Messiahandrw|MessiahAndrw]] 10:48, 27 July 2011 (UTC)

:If you follow the link to [[Bootable El-Torito CD with GRUB Legacy]], you will find the `genisoimage` option `-boot-load-size 4` (also used in this article) explained as follows: "''Specifies the number of 512-bytes sectors to load. Four 512-byte sectors (2048 bytes) is one CD sector and is the number supported by most BIOS.''" (Had to look it up myself, but there. ;-) ) -- [[User:Solar|Solar]] 12:13, 27 July 2011 (UTC)

I discovered this through experimentation (I'm trying to boot directly into my kernel using El-Torito rather than via a bootloader). I'm editing the article now to explain this. --[[User:Messiahandrw|MessiahAndrw]] 14:20, 27 July 2011 (UTC)

2K sectors come from the ISO9660 specification - see [http://en.wikipedia.org/wiki/Iso9660#Specifications http://en.wikipedia.org/wiki/Iso9660#Specifications].

The basic of storage is a Frame of 24 bytes, and a Sector is defined as 98 Frames.  This gives 2352 usable bytes per Sector.  Because CDs store their data in 1 single spiral, it is impossible to calculate the exact start of every single sector given the technology at the time (It is better now).  As a result, all Sectors must have alignment data so the CD reader can precicely locate the start of the sector given a rough approximation from a calculation.  In addition, CDs damage very easily, so they have always had error correcting data written into the sector so the sector can still be recovered correctly if damaged a little.  As a result, ISO9660 splits the 2352 usable bytes per sector into 12 bytes of alignment/synchronisation data, followed by 2048 bytes of regular data, followed by 288 bytes of error detecting and correcting codes.  [[User:Andyhhp|Andyhhp]] 00:20, 29 July 2011 (UTC)

== Proposals for enhancements ==

I am the developer of xorriso, which produces bootable
ISO 9660 images. Here are some proposals after reading
this wiki page.
I am ready to implement them here. But first i ask
whether such changes would be appreciated.

------------------------

The examples about floppy emulation and Legacy GRUB are
quite antique, meanwhile.

GRUB2 script grub-mkrescue should be mentioned:
http://www.gnu.org/software/grub/manual/html_node/Making-a-GRUB-bootable-CD_002dROM.html#Making-a-GRUB-bootable-CD_002dROM

Bootloader ISOLINUX should be mentioned:
http://www.syslinux.org/wiki/index.php/ISOLINUX
Probably
http://wiki.osdev.org/SysLinux
should get a sibling for the ISOLINUX aspects of SYSLINUX.

------------------------

"Writing an El-Torito Boot Sector"

This headline does not match the object which is described.
"El-Torito Boot Sector" would normally be the El-Torito
Boot Record, which is a ECMA-119 Volume Descriptor.
The description rather applies to the boot image,
which is the blob pointed to by an entry of the
El-Torito Boot Catalog.
With BIOS, that blob is the first stage of a boot loader.
With EFI, the blob is a FAT filesystem image (but not an
emulated floppy).

The structure of El-Torito Volume Descriptor, Boot Catalog,
and boot images should be described, in order to clarify
the possibilities of multiple boot images for e.g. BIOS
and EFI.
I.e. Boot Record points to Boot Catalog which lists the
available boot images.

Further one should mention that ISO images can carry
MBR and GPT for booting the image from hard-disk-like
devices (e.g. USB sticks).

Example of combined BIOS and EFI via El-Torito,
MBR, and GPT as was done for debian-7.1.0-amd64-netinst.iso:

  xorriso -as mkisofs
  ...
  -c isolinux/boot.cat
  -b isolinux/isolinux.bin
  -no-emul-boot -boot-load-size 4 -boot-info-table
  -isohybrid-mbr syslinux/usr/lib/syslinux/isohdpfx.bin
  -eltorito-alt-boot
  -e boot/grub/efi.img
  -no-emul-boot -isohybrid-gpt-basdat
  ...
  boot1
  ...

Option -eltorito-alt-boot separates the settings
for the BIOS boot image from those for the EFI
boot image.
The files isolinux/isolinux.bin and boot/grub/efi.img
get into the ISO image from source directory ./boot1.
File syslinux/usr/lib/syslinux/isohdpfx.bin is copied
directly from the SYSLINUX installation into the ISO
image. It contains the MBR template.
Option -isohybrid-gpt-basdat announces the FAT image
boot/grub/efi.img as GPT partition.

See http://www.gnu.org/software/xorriso/man_1_xorrisofs.html

Description on byte level:
http://bazaar.launchpad.net/~libburnia-team/libisofs/scdbackup/view/head:/doc/boot_sectors.txt

--------

The boot information table does not belong to El Torito.
It is rather part of boot loader specifications,
possibly invented for ISOLINUX.

--------

  -boot-info-table-o [IsoFile.iso]

must rather be

  -boot-info-table [-o IsoFile.iso]

or more safely for the terminal

  -boot-info-table -o IsoFile.iso

--------

Maybe one should explain the relations of mkisofs, genisoimage,
other clones, and the mkisofs emulation of xorriso.
I would volunteer to try this as unbiasedly as possible for
one of the competitors.

[[User:Scdbackup|Scdbackup]] 02:36, 15 October 2013 (CDT)

: After trying to apply smaller changes i decided to propose a re-write of large
: parts of the text. See my user page [[User:Scdbackup]].
: If no objections arise within a few days, i will put it on the article page.
:
: [[User:Scdbackup|Scdbackup]] 13:03, 18 October 2013 (CDT)

:: The re-written parts are now in the article. Review would be appreciated.
:: [[User:Scdbackup|Scdbackup]] 05:51, 20 October 2013 (CDT)

== BOOTBOOT Spam ==

What? Why? --[[User:Wxwisiasdf|Wxwisiasdf]] 21:46, 12 May 2022 (CDT)
````

<a id="w003025"></a>

## W003025 — Talk:UEFI

Bron-ID: W003025
Namespace: Talk (1)
Revisie: 26410 | Datum: 2021-09-20T13:41:15Z
Bron: https://wiki.osdev.org/Talk:UEFI
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AUEFI&oldid=26410

````text
==BROKEN: Creating disk images, linux, root not required==

I followed the instructions to create a disk image without root, and discovered that the mcopy commands are broken.  mcopy (at least on Ubuntu 16.04.1) doesn't have a -i option.  I also checked and mformat doesn't have a -i option, so I'm not sure why that step didn't fail.  I have no idea how to fix this, so I'm leaving a comment here. [[User:Sdp|Sdp]] 10:38, 23 December 2016 (CST)

I figured it out.  -i wasn't the issue, that's a common option on all mtools (though, I would say it's very poorly documented).  The issue was that mcopy requires a destination that the instructions omitted.  The correct form to copy main.efi to the disk is: "mcopy -i temp.img main.efi ::", in which the :: is the destination and indicates that the file should be copied to the disk image temp.img. [[User:Sdp|Sdp]] 10:58, 23 December 2016 (CST)

For QEMU in particular, some mention of the "-hda fat:rw:dirname" option seems worthwhile.  It saves a *ton* of trouble when debugging/testing.  --[[User:Johnwilson|Johnwilson]] 00:16, 5 December 2017 (CST)

==Rewriting some content==
All the GDB debugging stuff for UEFI/OVMF/QEMU has been moved to its own page: [[Debugging UEFI applications with GDB]]. It was too bulky and specific to include here. [[User:Intx13|Intx13]] 09:20, 24 November 2015 (CST)

I'm starting to remove the older content, particularly the irrelevant stuff about there being no multibooting menus and the "biased mode" section. The useful content from those sections that wasn't already incorporated elsewhere has been included. [[User:Intx13|Intx13]] 08:52, 20 November 2015 (CST)

I'm rewriting some content in this article, hopefully clarifying the example and providing more detail for new UEFI developers. Expect there to be some redundancy as I work on it over the next few days. -[[User:Intx13|Intx13]] 15:03, 10 November 2015 (CST)

: I saw a lot of instances of "UEFI BIOS" usage. But is it technically correct? I have read that that specific usage is confusing. I believe most of them can simply be replaced with "UEFI system" (especially "UEFI BIOSs" with "UEFI systems"). You won't find such usage in either Arch wiki or Wikipedia (as of now -- used to be there). [[User:Critiqjo|Critiqjo]] 02:18, 15 November 2015 (CST)

:: I think it's technically correct ("the best kind of correct") in the sense that it refers to a BIOS ROM that adheres to the UEFI specification for platform initialization and application loading. "UEFI system" makes sense in the context of the UEFI specification, where the BIOS ''is'' the system being specified, but here, it would sound like that refers to a UEFI-compatible PC. How about "UEFI firmware"? Then we could draw a distinction between "legacy firmware" and "UEFI firmware", both of which are BIOS loaded from ROMs. The term "firmware" isn't used too much on PCs though. [[User:Intx13|Intx13]] 12:11, 19 November 2015 (CST)

:: I went ahead and changed references to "UEFI BIOS" to "UEFI firmware" where it was appropriate. I left "legacy BIOS" alone. That way, "BIOS" only appears in legacy contexts, and "UEFI" is not interchanged with "BIOS" (although it would be correct to do so!) Feedback is appreciated! [[User:Intx13|Intx13]] 12:45, 19 November 2015 (CST)

::: Wow! I just read the updates from that time and it looks great! The updated Secure Boot section was especially interesting to me (I'm not a bare-metal dev). Sorry I didn't reply earlier -- my context got switched at the time! --[[User:Critiqjo|Critiqjo]] 14:19, 30 July 2016 (CDT)

== GPT ==

I'm thinking that GPT should probably be a completely separate page.. [[User:Brendan|Brendan]] 15:12, 29 July 2011 (UTC)

:Agreed. But first, we need some content for it :) --[[User:Love4boobies|Love4boobies]] 13:49, 1 August 2011 (UTC)

== GCC Cross-Compiler Target ==

> The result of this process is a 44 kB PE executable file main.efi. On a real project you'll probably want to use make or another build tool, '''and may need to build a cross-compiler'''.

Ok, but it should say what is the target for a GCC cross-compiler, since they use GCC above... [[User:Glauxosdever|Glauxosdever]] 03:39, 10 July 2016 (CDT)

Also, binutils no longer seems to target efi-app targets, in GNUEFI they use objcopy from elf to binary and it says in the documentation they create the header manually in assembler. If anyone knows the steps for this, it would make a great addition here. --[[User:Kieran|Kieran]] 02:10, 3 August 2016 (CDT)

:Best bet for now is probably to use '''x86_64-w64-mingw32-gcc''' as per [[UEFI Bare Bones]] until something more appropriate is added to gcc [[User:Jnc100|John]] 04:08, 3 August 2016 (CDT)

:GCC 8.3.0 ( From the Ubuntu repos ) seems to include the <tt>efi-app-x86_64</tt> target, even if it's not included in the list of targets printed out using <tt>objcopy --info</tt>. That might be a bug with binutils. --[[User:Ajxs|Ajxs]] 17:41, 13 August 2019 (CDT)

== 32- vs. 64-bit ==

My own early experiments seem to suggest that UEFI itself (on Intel I mean) is either 32-bit or 64-bit (and even a 64-bit-capable CPU may have 32-bit UEFI in ROM, on older systems anyway), and the 64-bit version does *not* contain backward-compatibility with 32-bit UEFI programs.  Is this correct?  If so it's kind of a huge deal (every 32-bit OS needs to have both 32- and 64-bit versions of the loader) and it seems as if it deserves being mentioned loudly here.  Also I believe the default 32-bit loader is named \EFI\BOOT\BOOTIA32.EFI, not \EFI\BOOT\BOOT.EFI .  That's what the spec and my tests with 32-bit OVMF show, anyway.  --[[User:Johnwilson|Johnwilson]] 00:14, 5 December 2017 (CST)

This I believe is correct. Hence, if you want a 64 bit OS, but have a 32 bit UEFI, you still need to set up long mode yourself. I'm not sure if compatibility mode would work with the runtime services - boot services are clearly out as UEFI still has control of the paging structures. --[[User:Bellezzasolo|Bellezzasolo]] 06:00, 5 December 2017 (CST)

While technically correct; it's less troublesome than you might assume. Microsoft have stated that they will never support 32-bit UEFI on 80x86 (and as far as I know they haven't), so the number of 80x86 computers with 32-bit UEFI is "almost zero" (mostly limited to a few old Apple machines, which are relatively quirky for other reasons). Also (potentially excluding old Apple machines) it's extremely likely that any computer with 32-bit UEFI (if any actually exist?) also supports BIOS and is already configured to boot using BIOS by the end user and/or manufacturer. Essentially; you can ignore 32-bit UEFI (and only support BIOS and 64-bit UEFI). --[[User:Brendan|Brendan]] 11:22, 6 December 2017 (CST)

Excellent logic -- thank you!  --[[User:Johnwilson|Johnwilson]] 00:46, 8 December 2017 (CST)

== Arm UEFI calling convention ==

The page currently shows:

> Calling Conventions

> UEFI specifies the following calling conventions:

> [...]

> SMC for ARM UEFI functions

I don't think that's correct, can you provide any reference for this?

From my understanding, the OS kernel and UEFI run on the same EL. When UEFI hands over control to the OS kernel it hands over a pointer to the EFI_SYSTEM_TABLE, which includes pointers to functions the OS kernel can call. These functions are then called by simply jumping to the given address, not by executing an SMC.

Looking at how the Linux kernel interacts with UEFI on Arm, I cannot see any SMCs being used to call UEFI functionality.

SMCs are usually used by UEFI to forward the request from the OS kernel to the trusted world, e.g. for variable storage or firmware updates, but I don't think that's relevant when describing the UEFI calling convention.
````

<a id="w003026"></a>

## W003026 — Megalithic Kernel

Bron-ID: W003026
Namespace: Main (0)
Revisie: 27517 | Datum: 2022-12-12T04:08:52Z
Bron: https://wiki.osdev.org/Megalithic_Kernel
Revisie-URL: https://wiki.osdev.org/index.php?title=Megalithic_Kernel&oldid=27517

````text
{{Stub}}
{{Template:Kernel designs}}

A '''Megalithic Kernel''', or ''Megakernel'', is a kernel designed to only run binaries in kernel mode. This is in contrast to a usual monolithic kernel or microkernel, which are typically designed to handle multiple user-mode processes. Megalithic kernels are simpler in design. They often need not support task switching for processes or virtual memory, and often are just a single monolithic binary, simplifying linking. Because Megalithic kernels are limited in the range of binaries that they can run, they are often not as satisfying as other types of kernels to develop except for very specific purposes.

Megalithic kernels may employ a variety of strategies to get around the perceived limitations of never running a user process. Some megalithic kernels may compile all application code into the kernel, but this is generally not convenient. The kernel would need to be recompiled any time a new application is installed, removed, or otherwise altered.

[[Category:Kernel]]
````

<a id="w003027"></a>

## W003027 — Talk:Megalithic Kernel

Bron-ID: W003027
Namespace: Talk (1)
Revisie: 29435 | Datum: 2025-03-13T14:09:18Z
Bron: https://wiki.osdev.org/Talk:Megalithic_Kernel
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AMegalithic_Kernel&oldid=29435

````text
Is this a real term? Citation needed :) --[[User:Love4boobies|Love4boobies]] 12:57, 1 August 2011 (UTC)

The phrase has certainly been used before within the hobby OSdev community, though I agree it's not an academic term. Still, it's a useful term. Do you have a better suggestion to name this sort of kernel? [[User:Xvedejas|Xvedejas]] 14:24, 1 August 2011 (UTC)

No, I have no problem with the name. I just think it might be dangerous to invent terms because we'll end up confusing people. Names obviously need to come from somewhere, but I don't think this wiki is the place---it should probably come from the industry, we are a small community here.

As for the VM thing, I don't think you got my point: Address spaces are not a hardware concept; they can be implemented in software just as well. E.g., Singularity is a microkernel even when configured to run everything in kernel mode (processor-wise). Hence, if you implement a VM in a megalithic kernel, applications won't be able to see/touch the kernel or other applications---you end up with either a microkernel or a monolithic one, depending on the design.

--[[User:Love4boobies|Love4boobies]] 18:46, 1 August 2011 (UTC)

Fair enough; what I'm trying to describe then is not a design in opposition to a monolithic/mircokernel, but it is still a class of kernels that doesn't seem to be discussed on this wiki. Would you suggest instead I remove this article and create a section on the article [[Kernel]]? [[User:Xvedejas|Xvedejas]] 19:11, 1 August 2011 (UTC)

:I'd say Wikipedia procedure applies, more exactly WP:OR. A Google search for "megalithic kernel" yielded a whooping 19 (!) results, of which just half a dozen use the term in the way described here, and of ''those'' almost all use it in a derogatory way. I don't think it's a "design pattern" we should describe here at all. That's like describing the benefits of spaghetti code in a Wiki about coding styles... -- [[User:Solar|Solar]] 12:41, 2 August 2011 (UTC)

I'm not sure, but this might be where "megalithic" came from: [http://forum.osdev.org/viewtopic.php?f=1&t=9735&p=61607&hilit=megalithic#p61607] (I'm not aware of any older uses). To me it means "drivers and applications as part of the kernel", in the same way that "monolithic" means "drivers as part of the kernel". It shouldn't be confused with things like managed OSs, where applications aren't built into the kernel (but do run at CPL=0, possibly inside of some sort of sandbox with software isolation or virtualisation/byte-code). I'd also assume that the only sane use for a "megalithic" kernel is in embedded systems. For example, imagine a thin-client with a VNC client built into its firmware, or a router with a HTML server (for a configuration interface) built into ROM. --[[User:Brendan|Brendan]] 01:44, 4 August 2011 (UTC)

:Yes, I think [[User:Xvedejas|Xvedejas]] got the point that if kernels are implmeneted as he describes in the article, then they are not acutally megalithic. However, I think the most important issue is whether we should call them megalithic on the wiki or not. So far 2 people voted '''no'''. --[[User:Love4boobies|Love4boobies]] 02:37, 4 August 2011 (UTC)

OSnews (correctly) used the word "megalithic" today: http://www.osnews.com/story/25463/Dreckig_OS_and_the_Megalithic_Kernel  --[[User:Brendan|Brendan]] 04:53, 29 December 2011 (UTC)

:It's likely that you coined that term :) --[[User:Love4boobies|Love4boobies]]

http://en.wikipedia.org/wiki/Megalithic_kernel here is some more proof!
--[[User:Gat|Gat]]

== Rename to Unikernel ==

The description seems to match that of a Unikernel https://en.wikipedia.org/wiki/Unikernel

Unless there are any objections I would rename this page to Unikernel.

-- [[User:Demindiro|Demindiro]] ([[User talk:Demindiro|talk]]) 14:09, 13 March 2025 (UTC)
````

<a id="w003028"></a>

## W003028 — User:Xvedejas

Bron-ID: W003028
Namespace: User (2)
Revisie: 11866 | Datum: 2011-08-01T14:24:31Z
Bron: https://wiki.osdev.org/User:Xvedejas
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AXvedejas&oldid=11866

````text
http://valix.org/
````

<a id="w003029"></a>

## W003029 — User talk:Combuster/Relicensing

Bron-ID: W003029
Namespace: User talk (3)
Revisie: 12615 | Datum: 2012-02-17T05:57:15Z
Bron: https://wiki.osdev.org/User_talk:Combuster/Relicensing
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3ACombuster%2FRelicensing&oldid=12615

````text
I'll be away for a while so I give my approval to relicense my contributions under CC0 now. Sorry for not using the forum, it seems to be down atm. --[[User:Love4boobies|Love4boobies]] 13:20, 17 August 2011 (UTC)
:Will do, noted - [[User:Combuster|Combuster]] 09:40, 18 August 2011 (UTC)

== Markup somewhat unclear ==

I am still a bit confused as to what the different types of markup actually mean.

 * a (-) behind a user means he didn't make any Wiki contributions.
 * a (m) behind a user means he only made minor contributions.
 * a "signed off" means a user declared his past contributions to be under CC0.

What does a struck-out user *name* mean? -- [[User:Solar|Solar]] 12:38, 21 November 2011 (UTC)
: Any struck out user simply means that that any licensing issues with his contributions has been dealt with - reason and other background information usually following the name. It makes the users in need of some (additional) nagging stand out in the list. - [[User:Combuster|Combuster]] 18:22, 21 November 2011 (UTC)

== Suggestion: ==

Why not ask chase to add an "implicit compliance" clause to the registration form for the forum? Or on the area where you add yourself to the wiki-editors group. Something like, "By adding yourself to this group, you agree that all of your future submissions will conform to the chosen license of the wiki, subject to the discretion of the administration."

^ Should help ease your work somewhat :) -- [[User:gravaera|gravaera]] 2:32, 16 February 2012 (GMT-5)

:If you read the text around the "Save page" button, we got that part covered. This mess is only about people who predated this change. - [[User:Combuster|Combuster]] 23:57, 16 February 2012 (CST)
````

<a id="w003030"></a>

## W003030 — SysLinux

Bron-ID: W003030
Namespace: Main (0)
Revisie: 12548 | Datum: 2012-02-05T20:59:31Z
Bron: https://wiki.osdev.org/SysLinux
Revisie-URL: https://wiki.osdev.org/index.php?title=SysLinux&oldid=12548

````text
SysLinux is a multiboot compatible bootloader that can be installed on a FAT formatted Floppy Disk, The project has three sister projects, ISOLinux, EXTLinux, and PXELinux for El Torito CD's, ext file systems, and Intel's Preboot Execution Enviroment, respectively. 

=Installation=
Installing SYSLinux will install a bootloader to the disk, and will copy a file '''LDLINUX.SYS''' on the root directory.

==Windows==
===Syntax:===
<pre> syslinux.exe [-sfmar] [-d directory] <drive>: [bootsecfile]
</pre>

===Installation on a Floppy Disk:===
<pre>
syslinux.exe a:
</pre>
===Installation on a HD / Flash Drive===
Where the drive letter is Z:
<pre>
syslinux.exe -m -a -d /boot/syslinux z:
</pre>

==DOS==
Same as windows version, but with '''.com''' instead of '''.exe'''

==Linux==
===Syntax:===
<pre>
syslinux [-sfr] [-d directory] [-o offset] <Device/Image>
</pre>
===Example===
<pre>
syslinux /dev/fd0
</pre>

The '''-o''' option can be used with a disk image file and specifies the byte offset of the filesystem image in the file.

=Configuration=
SysLinux uses a configuration file called '''syslinux.cfg'''. It searches for the file in the following places in order:
* /boot/syslinux/syslinux.cfg
* /syslinux/syslinux.cfg
* /syslinux.cfg

The configuration file is common to all variants, and uses the following format:
<pre>
DEFAULT Name
LABEL Name
   SAY Now Booting Your kernel
   KERNEL /kernel.bin
   APPEND initrd=file.tar
</pre>

Individual Commands:
===DEFAULT===
The default kernel to load, has to be one of the labels

===LABEL===
The human readable name of the kernel to boot, this is used in menus.

===SAY===
Write to the screen when the kernel is loading

===KERNEL===
The Location of the kernel to load to

===APPEND===
Additional options on boot, some are ro, initrd, and rootfs

Please note that all files are relative to the config file's path unless preceded by a slash

=See Also=
===Articles===
* [[GRUB]]
* [[LILO]]
===External Links===
* [http://www.syslinux.org/wiki/index.php/SYSLINUX The SYSLinux Wiki]
* [http://www.linux-tutorial.info/modules.php?name=Howto&pagename=Remote-Serial-Console-HOWTO/configure-boot-loader-syslinux.html SYSLinux Serial Terminal]

[[Category:Bootloaders]]
````

<a id="w003031"></a>

## W003031 — User:Thepowersgang/ARM Notes

Bron-ID: W003031
Namespace: User (2)
Revisie: 11969 | Datum: 2011-08-30T14:50:58Z
Bron: https://wiki.osdev.org/User:Thepowersgang/ARM_Notes
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AThepowersgang%2FARM_Notes&oldid=11969

````text
Just some notes on doing OSDev on an ARM platform

= Assembly Snippets =
== Spinlocks ==
=== Pre ARMv6 ===
<source lang="c">
int v = 1;
while(v) {
    __asm__ __volatile__("swp %0, %1, [%2]" : "=r" (v) : "r" (1), "r" (&lock));
}   
</source>
=== Post ARMv6 (preferred version) ===
<source lang="c">
int tmp = 0; 
__asm__ __volatile__ (
    "1:  ldrex   %0, [%1]" // Exclusive load (obtains a HW lock)
    "    teq     %0, #0"   // Check if the lock is avaliable
    "    strexeq %0, %2, [%1]" // Mark the lock if it's avaliable
    "    teqeq   %0, #0"   // if the lock was avaliable, but we didn't obtain it...
    "    bne     1b"       // Try again
    : "=&r" (tmp)
    : "r" (&lock), "r" (1)
    : "cc" // Condition codes clobbered
    );
</source>
````

<a id="w003032"></a>

## W003032 — Talk:GCC Cross-Compiler for x86 64

Bron-ID: W003032
Namespace: Talk (1)
Revisie: 11997 | Datum: 2011-09-10T21:04:30Z
Bron: https://wiki.osdev.org/Talk:GCC_Cross-Compiler_for_x86_64
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AGCC_Cross-Compiler_for_x86_64&oldid=11997

````text
This page is no longer relevant (since 4.3.2/2.18). Any objections to deleting it? --[[User:Aj|Aj]] 15:00, 7 September 2011 (UTC)

'''Oppose.''' There are some practical reasons not to use a >=4.3 GCC, for instance if you want to avoid the trouble of building the external libs or if you already have a setup and want to recreate it with the same versions elsewhere. Add to that my general reluctance of removing otherwise valid information, adding a note of deprecation and providing the current instructions would be more correct. - [[User:Combuster|Combuster]] 21:27, 7 September 2011 (UTC)

Understood - have made some ordering changes to the page to make things more obvious. Original page was written when <=4.3.1 was current, so I have also updated the tense used to reflect this. --[[User:Aj|Aj]] 21:04, 10 September 2011 (UTC)
````

<a id="w003033"></a>

## W003033 — X86 Instruction Encoding

Bron-ID: W003033
Namespace: Main (0)
Revisie: 12000 | Datum: 2011-09-12T16:37:44Z
Bron: https://wiki.osdev.org/X86_Instruction_Encoding
Revisie-URL: https://wiki.osdev.org/index.php?title=X86_Instruction_Encoding&oldid=12000
Doorverwijzing: X86-64 Instruction Encoding

````text
#REDIRECT [[X86-64 Instruction Encoding]]
````

<a id="w003034"></a>

## W003034 — GCC Cross Compiler

Bron-ID: W003034
Namespace: Main (0)
Revisie: 12001 | Datum: 2011-09-15T09:01:01Z
Bron: https://wiki.osdev.org/GCC_Cross_Compiler
Revisie-URL: https://wiki.osdev.org/index.php?title=GCC_Cross_Compiler&oldid=12001
Doorverwijzing: GCC Cross-Compiler

````text
#REDIRECT [[GCC_Cross-Compiler]]
````

<a id="w003036"></a>

## W003036 — User:Shikhin/Tutorial SMP

Bron-ID: W003036
Namespace: User (2)
Revisie: 12017 | Datum: 2011-09-18T15:57:39Z
Bron: https://wiki.osdev.org/User:Shikhin/Tutorial_SMP
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AShikhin%2FTutorial_SMP&oldid=12017

````text
{{Rating|3}}

'''SMP''', or [[Symmetric Multiprocessing]] is one method of having multiple processors in one computer system. Several hobbyist OS Developers leave SMP support for the future. However, even though supporting SMP itself is comparatively easy, the "one-big lock" chaos it could create often leads to rewrites.

Thus, starting with SMP support early is recommended, and explaining it is what the tutorial aims at. The tutorial covers basic locking primitives, however, it expects the reader to have a base knowledge on Virtual Memory and Multiprocessing systems.

Moreover, the tutorial, unlike other tutorials, doesn't believe in providing source. In some cases, it may contain appropriate pseudo code and table structures, however full source should '''NOT''' be expected.

==Multiprocessing==

[[Multiprocessing]] system, basically, refers to a system where multiple processors execute code simultaneously. Multiprocessing systems can be divided into two sub-categories:

* '''UMA''' or '''Uniform Memory Access''' architectures, are those architectures, in which all processors share the same Physical Memory, with uniform time accesses.

* '''NUMA''' or '''Non-Uniform Memory Access''' architectures, on the contrary, are those architectures, in which processors access their own local memory faster than non-local memory.

Contrary to popular belief, NUMA and SMP architectures are not mutually exclusive, as is demonstrated by the latest set of Intel processors. In this article, for simplicity sake, we would not be covering optimization for NUMA architectures, and nor for [[SMT]] architectures. 

==Terminology==

I'd be using few terms through out the tutorial, which may be a little tough to understand. Here, I'd maintain a glossary for all the terminology I use.

* '''SMP''', or '''Symmetric Multiprocessing''', is one method of having multliple processors in a computer.
* '''SMT''', or '''Symmetric Multithreading''', is another type of multiprocessing, where the idle time in a processor is used for another "thread".
* '''UMA''', or '''Uniform Memory Access''' refers to a architecture where all processors share the same Physical Memory with uniform time accesses.
* '''NUMA''', or '''Non-Uniform Memory Access''' refers to a architecture, where processors access their own local memory faster than non-local memory. 
* '''MPS''', or the '''MultiProcessing Specification''' is a deprecated specification developed by Intel, and has been superseded by ACPI. 
* '''ACPI''', or '''Advanced Configuration and Power Interface''', is a configuration standard for the PC, developed by Intel, Microsoft and Toshiba. ACPI provides a set of tables, which come useful to us.
* '''APIC''', or '''Advanced Programmable Interrupt Controller''' is the updated Intel standard for the older [[PIC]], which is used in multiprocessor systems and is an integral part of all recent Intel (and compatible) processors. The APIC is used for sophisticated interrupt redirection, and for sending interrupts between processors. 
* When the computer starts, control is handled to a BSP or '''BootStrap Processor'''. This is what your code is currently running on.
* The other processors are classified as APs or '''Application Processors'''. These are the processors we would be attempting to start.

==Gathering Information==

To get a list of all the APs in a system, either the MPS or ACPI tables can be used. The MPS tables are deprecated and have been superseded by ACPI. The MPS tables are proven to be buggy in SMT cases, and thus aren't recommended. However, on systems where ACPI isn't present, the MPS tables can be used as a backup.

These tables provide a list of all the APICs in a computer, which can then be initialized.

===MPS===

The MPS or MultiProcessor Specification tables are present in all SMP systems. If this table isn't present in the a system, the system can be assumed to be a UniProcessor system. 

====MP Floating Point Structure====

To use these tables, the MP Floating Point Structure must first be found. As the name suggests, it is a Floating Point Structure and must be searched for.

The table is present on a 16-byte boundary, and is marked by the signature "_MP_". To find the table, the following areas must be searched in:

a) In the ''first kilobyte'' of ''Extended BIOS Data Area'' (EBDA), or

b) Within the ''last kilobyte'' of ''system base memory'' (e.g., 639K-640K for systems with 640KB of base memory or 511K-512K for systems with 512 KB of base memory) if the EBDA segment is undefined, or

c) In the ''BIOS ROM address space'' between ''0xF0000 and 0xFFFFF''.


The EBDA isn't standardized, and it's address can be found in the BDA. The word at 0x040E usually contains the address of EBDA shifted right by four bits. Thus, the address of the EBDA can be found by doing something like ''*((uint16_t*)0x040E) << 4''. The author recommends performing checks on this address, since this isn't much standardized too. You could check that it falls in the EBDA area, as listed in [[EBDA]]. 

If the check fails or the MP Floating Point Structure isn't present in the EBDA region, the ''last kilobyte'' of System base memory should be searched. If you use a Multiboot compatible bootloader, the ''mem_lower'' field at offset 4 lists the amount of base memory. If you are writing your own bootloader, then ''int 0x12'' can be used to get the amount of base memory. 

If the MP Floating Point Structure can't be found in this area, then the area between 0xF0000 and 0xFFFFF should be searched. The MP Floating Point Structure follows the following format:

<source lang="c">
typedef struct
{
    // The Signature, must contain _MP_, and is present on a 16 byte boundary.
    uint8_t  Signature[4];

    // The address of the MP Configuration Table. 
    uint32_t MPConfigurationTable;

    // The length of the floating point structure table, in 16 byte units. This field *should* contain 0x01, meaning 16-bytes.
    uint8_t  Length;

    // The version number of the MP Specification. A value of 1 indicates 1.1, 4 indicates 1.4, and so on.
    uint8_t  Version;

    // The checksum of the Floating Point Structure. 
    uint8_t  Checksum;

    // Few feature bytes.
    uint8_t FeatureBytes[5];
} MPFloatingPoint;
</source>

If the first feature byte is non-zero the MP Configuration Table is not present, and a default configuration, defined in Chapter 5 of the MultiProcessor Specification is used. For the sake of simplicity, I would assume that the first feature byte is always zero. 

However, if you want your OS to run in all supported configurations, every default configuration, as defined in Chapter 5, must be accounted for.

=====Recommended Usage=====

First of all, the area defined above must be searched in. Once the table is found, the checksum of the table must be done.

If the checksum fails, the system must be assumed to be a UniProcessor system. 

====MP Configuration Table====


=====Recommended Usage=====

===ACPI===

===Extra Notes===

==See Also==

* [[Multiprocessing]]

===Threads===

* [[Topic:11564|init-SIPI]]

===External Links ===

* [http://www.gnu.org/software/grub/manual/multiboot/multiboot.html]
````

<a id="w003037"></a>

## W003037 — ARM Beagleboard

Bron-ID: W003037
Namespace: Main (0)
Revisie: 30411 | Datum: 2026-03-24T22:34:19Z
Bron: https://wiki.osdev.org/ARM_Beagleboard
Revisie-URL: https://wiki.osdev.org/index.php?title=ARM_Beagleboard&oldid=30411

````text
{{Tone}}
{{In Progress}}

TODO: VERIFY THE TUTORIAL(S)!!!

==Intro==
This is a tutorial on bare-metal [OS] development on the Texas Instruments BeagleBoard. This tutorial is written specifically for the BeagleBoard-xM Rev C because the author has no other hardware to test on.

Experience in Linux/nix ('''very''' important) and at least one assembly language ('''incredibly''' important, or at least extensive C knowledge) is assumed and required. Please make sure you can figure out how to get a basic x86 OS (no copypaste!) to the booting stage before attempting this guide. No need to make much more than a "Hello World", since what you know about x86 won't really apply here.

=== Materials ===
You will need a:
* '''BeagleBoard-xM Rev C''', or perhaps an older board, ''with a serial port''.
* An '''RS-232''' serial port. This is the kind of serial port on the back of your x86 PC, and on the BeagleBoard-xM. using TTL (5v) or lower voltage serial will damage something.
* A serial cable that comes to '''DB-9 Male''' on at least one side (to connect to the BeagleBoard)
* '''Debian, or other *nix with arm-binutils''' [guide will document installation for Debian]
* '''Power supply''' for your BeagleBoard ''(5v, at least 1A but I recommend/use 3A)''
* '''A copy of the ARM ARM (ARM Architecture Reference Manual) (download a PDF, make sure it's the new one, with ARMv7 stuff)'''
* '''A copy of the OMAP35x/DM37x TRM (Technical Reference Manual)''' <-- ^ ''THESE ARE INCREDIBLY IMPORTANT!''
:* '''Optional:''' Various peripherals for the BeagleBoard. Be aware that ''you'' will need to write drivers for them. Welcome to OS Development ^_^.

==Getting Started==

===Testing your serial port===

First things first, you're going to want to make sure all your hardware works. Set up your serial port, however yours works, and open up minicom. Make sure you have flow control turned off.
Now jumper '''PIN 2 (RX)''' to '''PIN 3 (TX)''' on the DB-9 side. Just type some characters into minicom, and they should be echoed back.
Ensure you can run at 115200 baud, 8N1, which is what you will use to connect to the BeagleBoard.

If you get 'Permission Denied' '''do NOT become root!''' This is unnecessary. Instead do:
<syntaxhighlight lang="bash">
sudo adduser <user> dialout
</syntaxhighlight>
This will let your user use serial ports without needing root.

Or do ls -l /dev/ttyS* to find out the group that own the device, then add you into that group under /etc/group (normally the group is uucp)

===Testing the BeagleBoard===

Follow the guide here http://elinux.org/BeagleBoardDebian#Debian_armhf_port to install the Debian armhf image to a microSD card. We don't really need to boot Debian from it, but it's a nice simple <small>ghetto/lazy</small> way to get u-boot set up and working.

Connect the BeagleBoard up via serial, and make sure Minicom is running (on your PC). Put the microSD card in the BeagleBoard. Connect the BeagleBoard to its power supply. You should see some output on the serial port. If not, Google around to figure out why not. If a few bytes of garbage appear in Minicom only, make sure the microSD card is inserted and VALID. Also make sure you didn't press the 'user button'.

You should get some meaningful output. Unplug your BeagleBoard when you are done with it.

===Getting an assembler===

We will be using ARM development tools from the Emdebian project.

Append:
<syntaxhighlight lang="bash">
deb http://www.emdebian.org/debian/ squeeze main
</syntaxhighlight>
to your /etc/apt/sources.list, changing 'squeeze' for your version of Debian - I'm running wheezy, for example.

now run:
<syntaxhighlight lang="bash">
sudo aptitude update
sudo aptitude install gcc-4.4-arm-linux-gnueabi # check this! it might be an older version for non-wheezy...
</syntaxhighlight>

That will install a C compiler, and also install Binutils, which for this tutorial is really all we need, but you may later wish to write your code in C.

==Writing some CODE!==

Now that we have all the stuff we need, let's get to writing some code. Before we write an ASM source file, we should make a linker script and a Makefile.

===Linker Script===

We'll basically take the one from the stackoverflow.com link, No.1 in the ref list, ''with one change''. The linker script there uses 0x80300000 as the start address. This will work just fine, however the default load address of u-boot's 'loady' command loads things into 0x80200000. So there's one less thing we have to specify ^_^.

====linker.ld====

Take note of what it does. It's pretty simple. Refer to docs if necessary.

<pre>
/* rammap */
MEMORY
{
    ram : ORIGIN = 0x80200000, LENGTH = 0x10000
}

SECTIONS
{
    .text : { *(.text*) } > ram
}
</pre>

===Makefile===

This is the basic makefile I use. It's similar to the one on the stackoverflow link.

<syntaxhighlight lang="makefile">
ARMGNU = arm-linux-gnueabi

AOPS = --warn --fatal-warnings
COPS = -Wall -Werror -O2 -nostdlib -nostartfiles -ffreestanding 

boot.bin: boot.asm
	$(ARMGNU)-as boot.asm -o boot.o
	$(ARMGNU)-ld -T linker.ld boot.o -o boot.elf
	$(ARMGNU)-objdump -D boot.elf > boot.list
	$(ARMGNU)-objcopy boot.elf -O srec boot.srec
	$(ARMGNU)-objcopy boot.elf -O binary boot.bin
</syntaxhighlight>

===Assembly!===

YAY! We can write some code now!

You are free to branch to C code after following this tutorial, but remember, you will need to write some things in ASM, just like on x86.

====boot.asm====

<syntaxhighlight lang="asm">
#UART base locations from the TRM
.equ UART1.BASE, 		0x4806A000
.equ UART2.BASE, 		0x4806C000
#According to the Beagleboard-xM System Reference Manual, UART3 is connected to the serial port.
.equ UART3.BASE, 		0x49020000
.equ UART4.BASE, 		0x49042000

#We need to be in ARM mode - we may branch to Thumb mode later if desired.
.arm
_start:
   # Thankfully, U-BOOT already sets up serial for us, so we don't need to do all the reset crap.
   # Just print a '!' symbol to the screen, and hang.
   # Load the location of the transmit register (THR_REG) into r0. It's at the UARTx.BASE, since it is offset 0x000.
   # (load value pointed by the assembler (immediate pointer) into r0)
   ldr r0,=UART3.BASE
   # Move a '!' character into r1
   # (move a character, '!', which is immediate, into r1)
   mov r1,#'!'
   # According to the TRM, we may only write bytes into THR_REG, else we'll corrupt stuff.
   # (store the least-significant-byte of r1 into the address pointed by r0)
   strb r1,[r0]
   # If we kept writing to the serial port, we'd eventually overflow the 64-byte FIFO, and since we don't handle interrupts yet, we'll hang (?)
   # In ASM, labels are like case: statements in C. Code flows into them as if they don't exist - because they don't.
_hang:
   # (branch (jump, JMP) to _hang)
   # b _hang
</syntaxhighlight>

==='Compiling' it===

Since it's ASM we technically don't 'compile' it, we 'assemble' (and 'link' it). But anyway, go to where you saved your files and type 'make'. This should progress without any errors.

==Executing code on the device==

Remember that Minicom window we almost forgot about? It's time to use it ;).

===Introduction to u-boot===

Reset your BeagleBoard (hit the reset button).

You should see:

<pre>
U-Boot 2011.03-rc1-00000-g9a3cc57-dirty (Apr 04 2011 - 12:36:16)                
                                                                                
OMAP36XX/37XX-GP ES2.1, CPU-OPP2, L3-165MHz, Max CPU Clock 1 Ghz                
OMAP3 Beagle board + LPDDR/NAND                                                 
I2C:   ready                                                                    
DRAM:  512 MiB                                                                  
NAND:  0 MiB                                                                    
MMC:   OMAP SD/MMC: 0                                                           
*** Warning - readenv() failed, using default environment                       
                                                                                
In:    serial                                                                   
Out:   serial                                                                   
Err:   serial                                                                   
Beagle xM Rev C                                                                 
No EEPROM on expansion board                                                    
Die ID #2e7000029ff80000016842c813020023                                        
Hit any key to stop autoboot:  3
</pre>

Hit a key. Before Linux loads.

<pre>
OMAP3 beagleboard.org # 
</pre>

Whee, a u-boot prompt.

===Loading code===

Now it's time to load our code into RAM. To do this, we will use 'loady' and the y-modem protocol. We can do all this from Minicom - that's why we needed Minicom and not GNU Screen. Hopefully you did what I asked ;).

Just type 'loady'. Don't worry about being fast on your first go, you'll miss it anyway.

<pre>
OMAP3 beagleboard.org # loady                                                   
## Ready for binary (ymodem) download to 0x80200000 at 115200 bps...
</pre>

Now hit Ctrl+A. A bar will appear at the bottom.

Press 'S'.

Select 'ymodem'.

Move across to '[Goto]'.

Type in the directory where you saved your code.

Move down to 'boot.bin' and hit 'Space', and then 'Enter'.

Ctrl+C out of the ymodem transfer window if nothing happens.

Reset your BeagleBoard and try again - now that the file is already selected, you can just hit enter twice in the file prompt window, preventing timeouts.

Be patient, ymodem can take a few seconds to 'sync'.

After the file is loaded into RAM,
<pre>
READY: Press any key.
</pre>
and
<pre>
Cm - CRC mode, 9(SOH)/0(STX)/0(CAN) packets, 3 retries                          
## Total Size      = 0x00000350 = 848 Bytes                                     
OMAP3 beagleboard.org # 
</pre>
is printed (my file is bigger... don't worry about that), we just have to execute the code in memory!

===Executing Code===

Execution is started from an address with 'go'. Our _start address is 0x80200000. So, we type:
<pre>
OMAP3 beagleboard.org # go 0x80200000                                           
</pre>

and we should get:

<pre>
## Starting application at 0x80200000 ...                                       
!
</pre>

If you get that, congratulations! You've just written an 'Operating' System (;)) for the BeagleBoard! The process will seem long winded at first, but it's not really at all.

==What to do now==

Read the ARM ARM.

Read the TRM.

Find out how to do push/pop and how to return from functions (and how to return using a pop) from example code and the ARM.

Write routines to print integers and strings.

Set up virtual memory.

Enable interrupts

Write some device drivers.

Write a scheduler

etc. Do all the stuff you would in an x86 OS.

==Branching to C==

TODO: Add this
:Dependencies of TODO: Care enough to want to branch to [[C]].

It's probably just a matter of linking in your C program and doing
<syntaxhighlight lang="asm">
   bx _main
</syntaxhighlight>

==Help==

For help, you can try joining #Beagle (note the capital B!) on irc.freenode.net.

== See Also ==
=== Articles ===
*[[ARM Integrator-CP Bare Bones]]
*[[ARM Overview]]
*[[GameBoy Advance Barebones]]
*[[GameBoy Advance Introduction]]

== References ==
* http://stackoverflow.com/questions/6870712/beagleboard-bare-metal-programming
* http://sourceware.org/binutils/docs/as/

[[Category:ARM]]
````

<a id="w003038"></a>

## W003038 — Beagleboard

Bron-ID: W003038
Namespace: Main (0)
Revisie: 12054 | Datum: 2011-09-30T15:36:05Z
Bron: https://wiki.osdev.org/Beagleboard
Revisie-URL: https://wiki.osdev.org/index.php?title=Beagleboard&oldid=12054
Doorverwijzing: ARM Beagleboard

````text
#REDIRECT [[ARM Beagleboard]]
````

<a id="w003039"></a>

## W003039 — User:Doublebeta

Bron-ID: W003039
Namespace: User (2)
Revisie: 12060 | Datum: 2011-10-01T11:21:33Z
Bron: https://wiki.osdev.org/User:Doublebeta
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ADoublebeta&oldid=12060

````text
Working on the [DIY] DB/UX operating system on Beagleboard-xM/ARM.

Currently stuck on setting the MMU up. Completely lost.

Someone test/fix my tutorial pls. ;).
````

<a id="w003040"></a>

## W003040 — User:Renagadexx

Bron-ID: W003040
Namespace: User (2)
Revisie: 12106 | Datum: 2011-10-14T17:34:34Z
Bron: https://wiki.osdev.org/User:Renagadexx
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ARenagadexx&oldid=12106

````text
Nothing here yet!

I live in Texas.
````

<a id="w003041"></a>

## W003041 — User talk:Renagadexx

Bron-ID: W003041
Namespace: User talk (3)
Revisie: 12114 | Datum: 2011-10-17T07:20:21Z
Bron: https://wiki.osdev.org/User_talk:Renagadexx
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3ARenagadexx&oldid=12114

````text
"I live in Texas." - Condolences. :-D -- [[User:Solar|Solar]] 07:20, 17 October 2011 (UTC)
````

<a id="w003042"></a>

## W003042 — Talk:Sparc Barebones

Bron-ID: W003042
Namespace: Talk (1)
Revisie: 12137 | Datum: 2011-10-25T04:52:28Z
Bron: https://wiki.osdev.org/Talk:Sparc_Barebones
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ASparc_Barebones&oldid=12137

````text
I think the original author mistook the ';' to be the line comment character for the SPARC (which it isn't, '!' is). Unless the SPARC opcode syntax is ''requiring'' the semicolon to be there, I'd say delete it for added clarity. -- [[User:Solar|Solar]] 07:23, 17 October 2011 (UTC)

That was the case.. I realized this after your suggestion and checking the TKisem lab manual -cb88
````

<a id="w003043"></a>

## W003043 — TKisem

Bron-ID: W003043
Namespace: Main (0)
Revisie: 12152 | Datum: 2011-11-03T09:43:26Z
Bron: https://wiki.osdev.org/TKisem
Revisie-URL: https://wiki.osdev.org/index.php?title=TKisem&oldid=12152

````text
Tkisem is "an instructional emulator for version 8 of the SPARC instruction set with a GUI based on Tcl/Tk." It seems to be mostly complete, but not quite as robust as QEMU. However, it may be a better starting point for learning Sparc Assembly language. It does have a non-standard MMU implementation.

==Running Tkisem==

To run the simulator, you need to have TCL 8.0 and TK installed. If you see missing library problems on Linux, just create a symlink from the the current version to the version Tkisem is looking for.

Windows and Linux both support '''tkisem'''; Linux additionally provides '''gxisem''', which has a X11 interface.

==Installation==

There are installation instructions and lab manuals along with binaries in the distribution.

== Tips ==

If you install TKisem on Windows, you may have trouble running '''as''' and '''ld'''. If you get a stack fault, try running the commands '''as-isem''' and '''ld-isem''' instead of '''isem-as''' and '''isem-ld'''. Also don't forget to add the programs to your PATH.

== Web Links ==

* [http://www.cs.unm.edu/~maccabe/OLD/tkisem/begin.html Project homepage]
* [http://www.comp.mq.edu.au/units/comp226/resources/tkisem.html Windows Binaries and lab manuals]
* [http://slackware.cs.utah.edu/pub/linuxpackages/Slackware-9.1/X11/tkisem Slackware Linux Binaries]
* [http://archive.debian.net/woody/tkisem Archived Debian sources]
* [http://old-releases.ubuntu.com/ubuntu/pool/universe/t/tkisem/ Archived Ubuntu sources]

[[Category:Sparc]] [[Category:Emulators]]
````

<a id="w003044"></a>

## W003044 — User talk:Anuaimi

Bron-ID: W003044
Namespace: User talk (3)
Revisie: 12163 | Datum: 2011-11-08T05:25:55Z
Bron: https://wiki.osdev.org/User_talk:Anuaimi
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3AAnuaimi&oldid=12163

````text
== HFS+ ==

Care to elaborate a little more on your changes to the HFS+ article? --[[User:Brynet-inc|Brynet-inc]] 05:25, 8 November 2011 (UTC)
````

<a id="w003045"></a>

## W003045 — Sparc Hardware Docs

Bron-ID: W003045
Namespace: Main (0)
Revisie: 29128 | Datum: 2024-06-18T14:53:30Z
Bron: https://wiki.osdev.org/Sparc_Hardware_Docs
Revisie-URL: https://wiki.osdev.org/index.php?title=Sparc_Hardware_Docs&oldid=29128

````text
==Leon Sparc Documentation==
* [https://www.gaisler.com/index.php/downloads Leon Sparc Downloads]

==Historical Documentation for Sun Sparc Hardware==

* [http://wikis.sun.com/display/FOSSdocs/Home FOSS Open Hardware Documentation]
* [http://www.innovative-research.com/manuals/CPU-8VT_TechnicalGuide.pdf Manual for Force CPU-8VT describes a sun4m like machine]
* [http://www.sunhelp.org/tadpole/SPARCBook/ Good Manuals for the Sparcbook 3gx a SparcStation 5 clone (grab 3gx.pdf)]
==I/O Programming==
All early SparcStations used the Z8530 serial chip as well as the Ultra 1. Ultra 5 and 10 use the SAB82532.

As qemu emulates mostly early SparcStations at this point it may be best to start there.

Serial chips specific documentation

* [http://bitsavers.org/pdf/zilog/_dataBooks/00-2057-03_Z8030_Z-BUS_SCC_Z8530_SCC_Serial_Communications_Controller_Technical_Manual_Sep1986.pdf Scanned Zilog 8530 Technical Manual (15Mb pdf) ]
* [http://www.eit.lth.se/fileadmin/eit/courses/edi021/datablad/Periphery/Communication/z8530.pdf Newer Z8530 PDF ~1.3MB]


Note that on SparcStations, the Z8530 is controlled through a an Sbus to Ebus bridge via the slave I/O controller and is not programmed directly refer to the system manuals. EBus is a slow 8 bit peripheral bus.

The Slavio chip controls serial, nvram, TOD clock etc.
* [http://www.linux-mips.org/pub/linux/mips/doc/NCR/NCR89C105.txt Slave IO Documentation]
The Macio chip controls Onboard Ethernet, SCSI , and 
* [http://www.linux-mips.org/pub/linux/mips/doc/NCR/NCR89C100.txt Macio Documentatino]

==Note/TODO==
WANTED: "NCR SBus I/O Chipset Data Manual" as it should provide more complete documetation of these Macio/Slavio chips

The System technical manuals often include some detailed information about programming the perpherials the Force computer and 3gx manuals look to be good references.

QEMU by default emualtes a sparcstation 5 so a system almost exactly like the sparcbook 3 with the exception of the graphics card being different TCX or GX  Note that QEMU only emulates the TCX graphics adapter at the moment. The 8bit GX adapter is probably the most common on real hardware however with several variations some with more video memory.


[[Category:Sparc]]
````

<a id="w003046"></a>

## W003046 — User:Ahferroin7

Bron-ID: W003046
Namespace: User (2)
Revisie: 12190 | Datum: 2011-11-16T16:14:06Z
Bron: https://wiki.osdev.org/User:Ahferroin7
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AAhferroin7&oldid=12190

````text
I will try to update this frequently; for more information, please contact (ahferroin7 AT gmail DOT com)

Note: As Ophiophagus is pre-pre-alpha at the moment, I am not currently looking for more developers
==Current Info==
* Will be implemented on top of a L4 Fiasco.OC microkernel + L4re
* Will be written in C with some Lua
* Will absolutely '''NOT''' be a monolithic kernel
* Will utilize FUSE for most fs drivers
* Will have a POSIX compatibility layer
* Will also have compatibility layers providing some of the more unique API's of some other UNIX derived OSes (eg Linux, 4.4 BSD, possibly SVR4, possibly others)
* General structure:
** Core system servers: the absolute minimum that must be running for a usable system
*** Memory manager (Initially Sigma0, will eventually be replaced when more of the other components are working)
*** Filesystem server (provides a uniform filesystem interface and unified fs hierarchy, as well as FUSE API, will include integrated drivers for FAT16/32, ISO 9660, and UDF, named anaconda)
*** UI manager (takes care of keyboard input/virtual terminal output, named copperhead)
*** Bus manager (acts as a monitor/controller for driver access to PCI/USB/Other buses, named boomslang)
*** Crash detector/debug server (attempts to restart other core servers if they crash, handles debugging of core servers, will eventually also be the init process, named mongoose)
** Additional system servers: provide other useful services, but not required to boot and run
*** Network manager (provides a uniform network interface so user programs don't have to know what type of networking the system has, named basilisk)
*** POSIX compatibility layer (Will manage most POSIX syscalls, named asp)
*** 4.4 BSD compatibility layer (Will only provide API's that are not in POSIX or native, named boa)
*** Linux compatibility layer (Will provide some otherwise Linux specific API's such as inotify, named cottonmouth)
*** CLR runtime server (Will fill the same function as Mono, named mamba)
* Will be developed in a hardware agnostic manner, so it should run on any architecture supported by L4 Fiasco.OC
* All drivers will run in usermode
* Each driver will see only the hardware which it needs (for example, a driver for an AGP graphics card will only see the graphics card which it is for)
* Ophiophagus will utilize a unified fs hierarchy; although it will utilize some slightly different conventions, most notably
** Root's home directory is /home/root not /root
** The system's initrd will be accessible read only in /boot/initrd
** /opt will be a symbolic link to /usr/local
** /srv will be a symbolic link to /var/services
** /var/www, /var/ftp and other service specific directories under /var will be symbolic links to identically named directories in /var/services
[[Category:In Progress|{{PAGENAME}}]]
````

<a id="w003047"></a>

## W003047 — Ophiophagus

Bron-ID: W003047
Namespace: Main (0)
Revisie: 12178 | Datum: 2011-11-11T10:58:57Z
Bron: https://wiki.osdev.org/Ophiophagus
Revisie-URL: https://wiki.osdev.org/index.php?title=Ophiophagus&oldid=12178
Doorverwijzing: User:Ahferroin7

````text
#REDIRECT [[User:Ahferroin7]]
````

<a id="w003048"></a>

## W003048 — Template:Emulators

Bron-ID: W003048
Namespace: Template (10)
Revisie: 14612 | Datum: 2013-04-30T11:31:40Z
Bron: https://wiki.osdev.org/Template:Emulators
Revisie-URL: https://wiki.osdev.org/index.php?title=Template%3AEmulators&oldid=14612

````text
{{SmallNavBox
| width:200px;
|Name=[[Emulators|Emulators]]

|Group0=PC Emulators
|List0=<div>
[[Bochs]]<br />
[[QEMU]]<br />
</div>

|Group1=PC Virtual Machine Monitors
|List1=<div>
[[KVM]]<br />
[[Microsoft Virtual PC|Virtual PC]]<br />
[[VirtualBox]]<br />
[[VMware]]<br />
</div>

|Group2=PowerPC Emulators
|List2=<div>
[[PearPC]]<br />
</div>
}}
````

<a id="w003049"></a>

## W003049 — User:Solar/Makefile

Bron-ID: W003049
Namespace: User (2)
Revisie: 12959 | Datum: 2012-03-10T07:38:32Z
Bron: https://wiki.osdev.org/User:Solar/Makefile
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ASolar%2FMakefile&oldid=12959

````text
'''Note:''' This isn't finished, just a rough draft. I didn't test this exhaustively, and will probably not do so anytime soon. But what's there already might be helpful.

----
----
----

Sometimes, your project consists of more than one binary: You have to build several libraries and executables from a single source tree, but with different compiler / linker settings. This, too, can be comfortably covered with a single Makefile, but requires some more involved syntax. One example is presented here; there are, of course, many other ways to achieve this.

The basic idea is to create a subdirectory for each module (executable or library). In each these module subdirectories, the overall structure is identical:

* module-specific settings are stored in a file <tt>build.mk</tt>;
* headers with "global" project visibility (i.e., visible to other modules) are stored in <tt>includes</tt>;
* all other headers and source files are located in <tt>src</tt>;
* a directory <tt>obj</tt> exists for the compiler to put its object files.

At the top level, there is a directory <tt>bin</tt> and a directory <tt>lib</tt> for binaries and libraries, respectively. A directory <tt>includes</tt> will eventually contain links to all the "global" headers. And, of course, there is our <tt>Makefile</tt>.

<pre>
.
├── bar
│   ├── build.mk
│   ├── includes
│   │   └── global.h
│   ├── obj
│   └── src
│       ├── interface.c
│       ├── interface.h
│       └── main.c
├── baz
│   ├── build.mk
│   ├── includes
│   │   └── global.h
│   ├── obj
│   └── src
│       ├── hashmap.c
│       ├── hashmap.h
│       └── algorithm.c
├── bin
├── includes
├── lib
└── Makefile
</pre>

The contents of the individual modules' <tt>build.mk</tt> files is similar to what is done in <tt>Makefile.am</tt> for Automake.

Example for a binary module:

<pre>
# CFLAGS for module 'bar'
CFLAGS_bar := 

# Executable to build in module 'bar'
bar_PROGRAM := bar

# Libraries that the executable depends on:
bar_LIBRARIES := libbaz.a

# Sources for the executable 'bar' (without headers)
bar_SOURCES := interface.c main.c
</pre>

Example for a library module:

<pre>
# CFLAGS for module 'baz'
CFLAGS_baz :=

# Archive / Lib to build in module 'baz'
baz_ARCHIVE := libbaz.a

# Sources for the archive / lib 'libbaz.a' (without headers)
libbaz.a_SOURCES := hashmap.c algorithm.c
</pre>

The main Makefile makes heavy use of GNU make's template functionality. It might look daunting at first, but if you look at it carefully, you will see it is pretty straightforward, and easily adaptable or expandable.

<!-- No, this isn't bash. No, the syntax highlighter doesn't know "make". Let's have at least a LITTLE bit of color. -->
<source lang="bash">
# Modules in the project (you could 'find' these, but stating
# them explicitly allows for subdirectories like 'tmp' or 'doc'
# without upsetting the build process.
MODULES := bar baz

# Global CFLAGS. Add to them if you must, but don't remove '-MMD -I includes',
# which is used for header dependency tracking.
CFLAGS_global := -MMD -I includes
# Global ARFLAGS.
ARFLAGS := rc

.PHONY: clean mrproper

# Add whatever should be your default / global target.
all:
	@echo "Default target."

###################################################################
# What follows are several templates (think "functions"), which are
# later instantiated for each registered module ($(1) being the
# module name).
###################################################################

# Including a module's build.mk
define MK_template
include $(1)/build.mk
endef

# Setting a module's build rules for object files in <module>/obj.
define RULES_template
$(1)/obj/%.o: $(1)/src/%.c
	$$(CC) $$(CFLAGS) $$(CFLAGS_global) $$(CFLAGS_$(1)) -c $$< -o $$@
endef

# Setting a module's build rules for executable targets.
# (Depending on its sources' object files and any libraries.)
# Also adds a module's dependency files to the global list.
define PROGRAM_template
DEPENDENCIES := $(DEPENDENCIES) $(patsubst %,$(2)/obj/%.d,$(basename $($(1)_SOURCES)))
bin/$(1): $(patsubst %,$(2)/obj/%.o,$(basename $($(1)_SOURCES))) $(foreach library,$($(1)_LIBRARIES),lib/$(library))
	$$(LD) $$(LDFLAGS) $$(LDFLAGS_$(2)) $$^ -o $$@
endef

# Setting a module's build rules for archive targets.
# (Depending on its sources' object files.)
define ARCHIVE_template
DEPENDENCIES := $(DEPENDENCIES) $(patsubst %,$(2)/obj/%.d,$(basename $($(1)_SOURCES)))
lib/$(1): $(patsubst %,$(2)/obj/%.o,$(basename $($(1)_SOURCES)))
	$$(AR) $$(ARFLAGS) $$@ $$?
endef

# Linking a module's global includes into the global include directory
# (where they will be available as <module>/filename.h).
define INCLUDE_template
ifeq ($(wildcard includes/$(1)),)
    $$(shell ln -s ../$(1)/includes includes/$(1))
endif
endef

# Now, instantiating the templates for each module.
$(foreach module,$(MODULES),$(eval include $(module)/build.mk))
$(foreach module,$(MODULES),$(eval $(call RULES_template,$(module))))
$(foreach module,$(MODULES),$(eval $(foreach binary,$($(module)_PROGRAM),$(call PROGRAM_template,$(binary),$(module)))))
$(foreach module,$(MODULES),$(eval $(foreach library,$($(module)_ARCHIVE),$(call ARCHIVE_template,$(library),$(module)))))
$(foreach module,$(MODULES),$(eval $(call INCLUDE_template,$(module))))

# Include the dependency files (generated by GCC's -MMD option)
-include $(sort $(DEPENDENCIES))

clean:
	$(RM) $(foreach mod,$(MODULES),$(mod)/obj/*.o)

mrproper: clean
	$(RM) $(foreach mod,$(MODULES),$(mod)/obj/*.d) includes/* bin/* lib/*
</source>
````

<a id="w003050"></a>

## W003050 — Boot sequence

Bron-ID: W003050
Namespace: Main (0)
Revisie: 12256 | Datum: 2011-12-12T10:34:25Z
Bron: https://wiki.osdev.org/Boot_sequence
Revisie-URL: https://wiki.osdev.org/index.php?title=Boot_sequence&oldid=12256
Doorverwijzing: Boot Sequence

````text
#REDIRECT [[Boot Sequence]]
````

<a id="w003051"></a>

## W003051 — Talk:Boot sequence

Bron-ID: W003051
Namespace: Talk (1)
Revisie: 12258 | Datum: 2011-12-12T10:34:25Z
Bron: https://wiki.osdev.org/Talk:Boot_sequence
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ABoot_sequence&oldid=12258
Doorverwijzing: Talk:Boot Sequence

````text
#REDIRECT [[Talk:Boot Sequence]]
````

<a id="w003052"></a>

## W003052 — Diskless booting

Bron-ID: W003052
Namespace: Main (0)
Revisie: 12265 | Datum: 2011-12-12T10:39:30Z
Bron: https://wiki.osdev.org/Diskless_booting
Revisie-URL: https://wiki.osdev.org/index.php?title=Diskless_booting&oldid=12265
Doorverwijzing: Diskless Booting

````text
#REDIRECT [[Diskless Booting]]
````

<a id="w003053"></a>

## W003053 — BIOS (PC)

Bron-ID: W003053
Namespace: Main (0)
Revisie: 12288 | Datum: 2011-12-12T14:36:19Z
Bron: https://wiki.osdev.org/BIOS_(PC)
Revisie-URL: https://wiki.osdev.org/index.php?title=BIOS_%28PC%29&oldid=12288
Doorverwijzing: BIOS

````text
#REDIRECT [[BIOS]]
````

<a id="w003054"></a>

## W003054 — Talk:BIOS (PC)

Bron-ID: W003054
Namespace: Talk (1)
Revisie: 12290 | Datum: 2011-12-12T14:36:20Z
Bron: https://wiki.osdev.org/Talk:BIOS_(PC)
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ABIOS_%28PC%29&oldid=12290
Doorverwijzing: Talk:BIOS

````text
#REDIRECT [[Talk:BIOS]]
````

<a id="w003055"></a>

## W003055 — Pascal Bare Bones

Bron-ID: W003055
Namespace: Main (0)
Revisie: 30608 | Datum: 2026-05-22T14:06:01Z
Bron: https://wiki.osdev.org/Pascal_Bare_Bones
Revisie-URL: https://wiki.osdev.org/index.php?title=Pascal_Bare_Bones&oldid=30608

````text
{{BadPractice}}
{{BeginnersWarning}}
{{Rating|2}}

Tools needed to build the project:

* FPC (You'll need the i386 version as that's the architecture we're targeting)
* NASM
* binutils(ld) built for [[GCC Cross-Compiler|32-bit elf support]]

=== stub.asm ===
<syntaxhighlight lang="nasm">
;/////////////////////////////////////////////////////////
;//                                                     //
;//               Freepascal barebone OS                //
;//                      stub.asm                       //
;//                                                     //
;/////////////////////////////////////////////////////////
;//
;//     By:             De Deyn Kim <kimdedeyn@skynet.be>
;//     License:        Public domain
;//

;
; Kernel stub
;

;
; We are in 32bits protected mode
;
[bits 32]

;
; Export entrypoint
;
[global kstart]

;
; Import kernel entrypoint
;
[extern kmain]

;
; Posible multiboot header flags
;
MULTIBOOT_MODULE_ALIGN          equ     1<<0
MULTIBOOT_MEMORY_MAP            equ     1<<1
MULTIBOOT_GRAPHICS_FIELDS       equ     1<<2
MULTIBOOT_ADDRESS_FIELDS        equ     1<<16

;
; Multiboot header defines
;
MULTIBOOT_HEADER_MAGIC          equ     0x1BADB002
MULTIBOOT_HEADER_FLAGS          equ     MULTIBOOT_MODULE_ALIGN | MULTIBOOT_MEMORY_MAP
MULTIBOOT_HEADER_CHECKSUM       equ     -(MULTIBOOT_HEADER_MAGIC + MULTIBOOT_HEADER_FLAGS)

;
; Kernel stack size
;
KERNEL_STACKSIZE                equ     0x4000

section .text

;
; Multiboot header
;
align 4
dd MULTIBOOT_HEADER_MAGIC
dd MULTIBOOT_HEADER_FLAGS
dd MULTIBOOT_HEADER_CHECKSUM

;
; Entrypoint
;
kstart:
        mov esp, KERNEL_STACK+KERNEL_STACKSIZE  ;Create kernel stack
        push eax                                ;Multiboot magic number
        push ebx                                ;Multiboot info
        call kmain                              ;Call kernel entrypoint
        cli                                     ;Clear interrupts
        hlt                                     ;Halt machine

section .bss

;
; Kernel stack location
;
align 32
KERNEL_STACK:
        resb KERNEL_STACKSIZE
</syntaxhighlight>

=== kernel.pas ===
<syntaxhighlight lang="pascal">
{
/////////////////////////////////////////////////////////
//                                                     //
//               Freepascal barebone OS                //
//                      kernel.pas                     //
//                                                     //
/////////////////////////////////////////////////////////
//
//      By:             De Deyn Kim <kimdedeyn@skynet.be>
//      License:        Public domain
//
}

unit kernel;

interface

uses
        multiboot,
        console;

procedure kmain(mbinfo: Pmultiboot_info_t; mbmagic: DWORD); stdcall;

implementation

procedure kmain(mbinfo: Pmultiboot_info_t; mbmagic: DWORD); stdcall; [public, alias: 'kmain'];
begin
        kclearscreen();
        kwritestr('Freepascal barebone OS booted!');
        xpos := 0;
        ypos += 1;

        if (mbmagic <> MULTIBOOT_BOOTLOADER_MAGIC) then
        begin
                kwritestr('Halting system, a multiboot-compliant boot loader needed!');
                asm
                        cli
                        hlt
                end;
        end
        else
        begin
                kwritestr('Booted by a multiboot-compliant boot loader!');
                xpos := 0;
                ypos += 2;
                kwritestr('Multiboot information:');
                xpos := 0;
                ypos += 2;
                kwritestr('                       Lower memory  = ');
                kwriteint(mbinfo^.mem_lower);
                kwritestr('KB');
                xpos := 0;
                ypos += 1;
                kwritestr('                       Higher memory = ');
                kwriteint(mbinfo^.mem_upper);
                kwritestr('KB');
                xpos := 0;
                ypos += 1;
                kwritestr('                       Total memory  = ');
                kwriteint(((mbinfo^.mem_upper + 1000) div 1024) +1);
                kwritestr('MB');
        end;

        asm
                @loop:
                jmp @loop
        end;
end;

end.
</syntaxhighlight>

=== console.pas ===
<syntaxhighlight lang="pascal">
{
/////////////////////////////////////////////////////////
//                                                     //
//               Freepascal barebone OS                //
//                       console.pas                   //
//                                                     //
/////////////////////////////////////////////////////////
//
//      By:             De Deyn Kim <kimdedeyn@skynet.be>
//      License:        Public domain
//
}

unit console;

interface

var
        xpos: Integer = 0;
        ypos: Integer = 0;

procedure kclearscreen();
procedure kwritechr(c: Char);
procedure kwritestr(s: PChar);
procedure kwriteint(i: Integer);
procedure kwritedword(i: DWORD);

implementation

var
        vidmem: PChar = PChar($b8000);

procedure kclearscreen(); [public, alias: 'kclearscreen'];
var
        i: Integer;
begin
        for i := 0 to 3999 do
                vidmem[i] := #0;
end;

procedure kwritechr(c: Char); [public, alias: 'kwritechr'];
var
        offset: Integer;
begin
        if (ypos > 24) then
                ypos := 0;

        if (xpos > 79) then
                xpos := 0;

        offset := (xpos shl 1) + (ypos * 160);
        vidmem[offset] := c;
        offset += 1;
        vidmem[offset] := #7;
        offset += 1;

        xpos := (offset mod 160);
        ypos := (offset - xpos) div 160;
        xpos := xpos shr 1;
end;

procedure kwritestr(s: PChar); [public, alias: 'kwritestr'];
var
        offset, i: Integer;
begin
        if (ypos > 24) then
                ypos := 0;

        if (xpos > 79) then
                xpos := 0;

        offset := (xpos shl 1) + (ypos * 160);
        i := 0;

        while (s[i] <> Char($0)) do
        begin
                vidmem[offset] := s[i];
                offset += 1;
                vidmem[offset] := #7;
                offset += 1;
                i += 1;
        end;

        xpos := (offset mod 160);
        ypos := (offset - xpos) div 160;
        xpos := xpos shr 1;
end;

procedure kwriteint(i: Integer); [public, alias: 'kwriteint'];
var
        buffer: array [0..11] of Char;
        str: PChar;
        digit: DWORD;
        minus: Boolean;
begin
        str := @buffer[11];
        str^ := #0;

        if (i < 0) then
        begin
                digit := -i;
                minus := True;
        end
        else
        begin
                digit := i;
                minus := False;
        end;

        repeat
                Dec(str);
                str^ := Char((digit mod 10) + Byte('0'));
                digit := digit div 10;
        until (digit = 0);

        if (minus) then
        begin
                Dec(str);
                str^ := '-';
        end;

        kwritestr(str);
end;

procedure kwritedword(i: DWORD); [public, alias: 'kwritedword'];
var
        buffer: array [0..11] of Char;
        str: PChar;
        digit: DWORD;
begin
        for digit := 0 to 10 do
                buffer[digit] := '0';

        str := @buffer[11];
        str^ := #0;

        digit := i;
        repeat
                Dec(str);
                str^ := Char((digit mod 10) + Byte('0'));
                digit := digit div 10;
        until (digit = 0);

        kwritestr(str);
end;

end.
</syntaxhighlight>

=== multiboot.pas ===
<syntaxhighlight lang="pascal">
unit multiboot;

interface

const
        KERNEL_STACKSIZE = $4000;

        MULTIBOOT_BOOTLOADER_MAGIC = $2BADB002;

type
        Pelf_section_header_table_t = ^elf_section_header_table_t;
        elf_section_header_table_t = packed record
          num: DWORD;
          size: DWORD;
          addr: DWORD;
          shndx: DWORD;
        end;

        Pmultiboot_info_t = ^multiboot_info_t;
        multiboot_info_t = packed record
          flags: DWORD;
          mem_lower: DWORD; { Amount of memory available below 1mb }
          mem_upper: DWORD; { Amount of memory available above 1mb }
          boot_device: DWORD;
          cmdline: DWORD;
          mods_count: DWORD;
          mods_addr: DWORD;
          elf_sec: elf_section_header_table_t;
          mmap_length: DWORD;
          mmap_addr: DWORD;
        end;

        Pmodule_t = ^module_t;
        module_t = packed record
          mod_start: DWORD;
          mod_end: DWORD;
          name: DWORD;
          reserved: DWORD;
        end;

        Pmemory_map_t = ^memory_map_t;
        memory_map_t = packed record
          size: DWORD;
          { You can declare these two as a single qword if your compiler supports it }
          base_addr_low: DWORD;
          base_addr_high: DWORD;
          { And again, these can be made into one qword variable. }
          length_low: DWORD;
          length_high: DWORD;
          mtype: DWORD;
        end;

implementation

end.
</syntaxhighlight>

=== system.pas ===
Since fpc-3.2.0 there was added necessary parts (in code block that part was highlighted by comment lines), because without them developer could met error like:
<syntaxhighlight lang="bash">
system.pas(18,1) (system)   Parsing implementation of SYSTEM
system.pas(18,1) Fatal: Internal type "TEXCEPTADDR" was not found. Check if you use the correct run time library.
Fatal: Compilation aborted
</syntaxhighlight>
Valid version of '''system.pas''' on 2022/12/29:
<syntaxhighlight lang="pascal">
unit system;

{$MODE FPC}

interface

  type
    cardinal = 0..$FFFFFFFF;
    hresult = cardinal;
    dword = cardinal;
    integer = longint;

    pchar = ^char;

    { That part comes from fpc 3.2.0 as nessesary}
    TTypeKind = (tkUnknown, tkInteger, tkChar, tkEnumeration, tkFloat, tkSet,
    tkMethod, tkSString, tkLString, tkAString, tkWString, tkVariant, tkArray,
    tkRecord, tkInterface, tkClass, tkObject, tkWChar, tkBool, tkInt64, tkQWord,
    tkDynArray, tkInterfaceRaw, tkProcVar, tkUString, tkUChar, tkHelper, tkFile,
    tkClassRef, tkPointer);

    jmp_buf = packed record
      rbx, rbp, r12, r13, r14, r15, rsp, rip: QWord;
      {$IFDEF win64}
      rsi, rdi: QWord;
      xmm6, xmm7, xmm8, xmm9, xmm10, xmm11, xmm12, xmm13, xmm14, xmm15: record 
        m1, m2: QWord;
      end;

      mxcsr: LongWord;
      fpucw: word;
      padding: word;
      {$ENDIF win64}
    end;

    Pjmp_buf = ^jmp_buf;
    PExceptAddr = ^TExceptAddr;
    TExceptAddr = record 
      buf: Pjmp_buf;
      next: PExceptAddr;
      {$IFDEF CPU16}
      frametype: SmallInt;
      {$ELSE CPU16}
      frametype: LongInt;
      {$ENDIF CPU16}
    end;

    PGuid = ^TGuid;
    TGuid = packed record
      case Integer of
      1:
      (Data1: DWord;
        Data2: word;
        Data3: word;
        Data4: array [0 .. 7] of byte;
      );
      2:
      (D1: DWord;
        D2: word;
        D3: word;
        D4: array [0 .. 7] of byte;
      );
      3:
      ( { uuid fields according to RFC4122 }
        time_low: DWord; // The low field of the timestamp
        time_mid: word; // The middle field of the timestamp
        time_hi_and_version: word;
        // The high field of the timestamp multiplexed with the version number
        clock_seq_hi_and_reserved: byte;
        // The high field of the clock sequence multiplexed with the variant
        clock_seq_low: byte; // The low field of the clock sequence
        node: array [0 .. 5] of byte; // The spatially unique node identifier
      );
    end;

{ --- End of nessesary part --- }

implementation

end.
</syntaxhighlight>

=== Linker script ===
linker.script
<syntaxhighlight lang="c">
ENTRY(kstart)
SECTIONS
{
  .text  0x100000 :
  {
    text = .; _text = .; __text = .;
    *(.text)
    . = ALIGN(4096);
  }
  .data  :
  {
    data = .; _data = .; __data = .;
    *(.data)
    kimage_text = .;
    LONG(text);
    kimage_data = .;
    LONG(data);
    kimage_bss = .;
    LONG(bss);
    kimage_end = .;
    LONG(end);
    . = ALIGN(4096);
  }
  .bss  :
  {
    bss = .; _bss = .; __bss = .;
    *(.bss)
    . = ALIGN(4096);
  }
  end = .; _end = .; __end = .;
}
</syntaxhighlight>

=== Compiling and Linking the modules ===
Assemble stub.asm with:
<syntaxhighlight lang="bash">nasm -f elf32 stub.asm -o stub.o</syntaxhighlight>

* -f elf32 - needed ''exact'' under x86_64 systems to make correct object file

The Pascal modules with:
<syntaxhighlight lang="bash">fpc -Aelf -n -O3 -Op3 -Si -Sc -Sg -Xd -CX -XXs -Pi386 -Rintel -Tlinux kernel.pas</syntaxhighlight>

* -Aelf - instructs the internal fpc assembler to output an ELF object.;
* -n - ignores fpc.cfg;
* -O3 - perform level 3 optimizations;
* -Op3 - tune code for PentiumPro / P-II / Cyrix 6x86 / K6 (TM);
* -Si - enable C++ style INLINE keyword;
* -Sc - enable C style operators;
* -Sg - enable support for labels;
* -Xd - tells the compiler to forget the standard library path;
* -CX - tells the compiler to create smartlinkable units
* -XXs - tells the compiler to do smartlinking (-XX) and debugging symbols stripping (-Xs)
* -Pi386 - tells the compiler to force i386 mode (actual for x86_64 host systems)
* -Rintel - sets the inline assembly syntax to intel style;
* -Tlinux - specifies that the target operating system is Linux. (Provides a sensible system unit to use)

Then link the whole thing with:
<syntaxhighlight lang="bash">i386-elf-ld --gc-sections -s -Tlinker.script -o kernel.obj stub.o kernel.o multiboot.o system.o console.o</syntaxhighlight>

* --gc-sections -s, in combination with -CX -XXs above, eliminates RTTI symbols from resulting binary

In case of trouble linking under x86_64 system try this line:
<syntaxhighlight lang="bash">i686-elf-ld -A elf-386 --gc-sections -s -Tlinker.script -o kernel.obj stub.o kernel.o multiboot.o system.o console.o</syntaxhighlight>

'''Special situation''': last time after building '''binutils''' I've got error
<pre>
i386-linux-ld --gc-sections -s -Tlinker.script -o kernel.obj stub.o kernel.o multiboot.o console.o system.o
ld: i386 architecture of input file `stub.o' is incompatible with i386:x86-64 output
ld: i386 architecture of input file `kernel.o' is incompatible with i386:x86-64 output
ld: i386 architecture of input file `multiboot.o' is incompatible with i386:x86-64 output
ld: i386 architecture of input file `console.o' is incompatible with i386:x86-64 output
ld: i386 architecture of input file `system.o' is incompatible with i386:x86-64 output
make: *** [Makefile:27: _LD] Error 1
</pre>
That type of error can encounter if ''i386-linux-ld'' have wrong content. In my situation file content edited to:
<syntaxhighlight lang="bash">
#!/bin/bash
/full/path/to/compiled/cross/binutils/ld-new -A elf32-i386 $@
</syntaxhighlight>

=== makeiso.sh ===
Also a good option is create a bootable ISO file to make run it with VirtualBox or qemu:

<syntaxhighlight lang="bash">
#!/bin/sh
TMPISO=iso
TMPBOOT=${TMPISO}/boot
TMPGRUB=${TMPBOOT}/grub
TMPCFG=${TMPGRUB}/grub.cfg

mkdir $TMPISO
mkdir $TMPBOOT
mkdir $TMPGRUB
cp kernel.obj $TMPBOOT/kernel.obj
echo 'set timeout=0'                  > $TMPCFG
echo 'set default =0'                >> $TMPCFG
echo ''                              >> $TMPCFG
echo 'menuentry "Pascal bare" {'     >> $TMPCFG
echo '  multiboot /boot/kernel.obj'  >> $TMPCFG
echo '  boot'                        >> $TMPCFG
echo '}'                             >> $TMPCFG
grub-mkrescue --output=pascal-kernel.iso iso
rm -rf $TMPISO
</syntaxhighlight>

And simple run:
<syntaxhighlight lang="bash">qemu-system-i386 pascal-kernel.iso</syntaxhighlight>

=== Alternative compiling: Makefile ===

Accumulating the lines from previous part we can make a '''Makefile''':
<syntaxhighlight lang="make">
# Freepascal BareboneOS 
# Makefile 
# 			2019
# by:		furaidi <iluatitok@gmail.com>
# License:	Public domain

NASMPARAMS = -f elf32 -o stub.o
LDPARAMS = -A elf32-i386 --gc-sections -s -Tlinker.script -o kernel.obj
FPCPARAMS = -Aelf -n -O2 -Op3 -Si -Sc -Sg -Xd -CX -XXs -Pi386 -Rintel -Tlinux
TMPISO = iso
TMPBOOT = $(TMPISO)/boot
TMPGRUB = $(TMPBOOT)/grub
TMPCFG  = $(TMPGRUB)/grub.cfg

objects = stub.o kernel.o multiboot.o console.o system.o

_FPC:
	@echo 'Compile kernel'
	fpc $(FPCPARAMS) kernel.pas

_NASM:
	@echo 'Compile stub'
	nasm $(NASMPARAMS) stub.asm

_LD:
	@echo 'Link them together'
	i386-linux-ld $(LDPARAMS) $(objects)

all: _FPC _NASM _LD

install:
	mkdir $(TMPISO)
	mkdir $(TMPBOOT)
	mkdir $(TMPGRUB)
	cp kernel.obj $(TMPBOOT)/kernel.obj
	echo 'set timeout=0'     		 > $(TMPCFG)
	echo 'set default =0'		        >> $(TMPCFG)
	echo ''                      		>> $(TMPCFG)
	echo 'menuentry "Pascal Bare" {'	>> $(TMPCFG)
	echo '  multiboot /boot/kernel.obj'  	>> $(TMPCFG)
	echo '  boot'              		>> $(TMPCFG)
	echo '}'                      		>> $(TMPCFG)
	grub-mkrescue --output=pascal-kernel.iso $(TMPISO)
	rm -rf $(TMPISO)

clean:
	rm -rf $(TMPISO)
	rm -f *.o
	rm -f *.ppu

</syntaxhighlight>

==Further Steps==
After when bare bones are ready and tested, you'd probably want to go with a few ways separately or combine:
* Add terminal workaround. Pure *nix way like changing terminals, built-in commands, simple user management
* Add graphic interface from start. That is Windows NT family way. You need to add SVGA-like drivers and/or mouse input and everything you need (or thinks so)
Also you may want to adapt *nix libraries such as '''binutils''', make build target for compiling your fpc programs for your new os like ''i386-myos''. From that point you are on your own.

==See Also==
===External Links===
* https://github.com/torokernel/torokernel/wiki/Writing-Drivers-In-Freepascal, notes about how to write drivers by using the Frepascal language.
* https://wiki.freepascal.org/System_unit, a tutorial to write a simple system unit

[[Category:Bare bones tutorials]]
[[Category:Pascal]]
[[Category:Inadvisable]]
````

<a id="w003056"></a>

## W003056 — Talk:TCC

Bron-ID: W003056
Namespace: Talk (1)
Revisie: 12428 | Datum: 2012-01-16T12:03:59Z
Bron: https://wiki.osdev.org/Talk:TCC
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ATCC&oldid=12428

````text
== How is this a FASM/TCC barebones article? ==
"Fasm-TCC BareBones" redirects here, but the reader is just presented with a description of TCC. I was expecting to find something similar to [[Bare Bones]] but oriented to FASM and TCC. --[[User:Messiahandrw|MessiahAndrw]] 21:45, 15 January 2012 (CST)

:There shouldn't be a seperate Bare Bones for every combination of assembler / compiler. I would have deleted the page outright (since there was very little information on FASM included), but felt that TCC has some intrinsic value (compared to the heavyweight GCC), so I left that half of the page as information on that noteable.
:I will remove the redirect next thing; I agree that is confusing.
:We have, in [[Bare Bones]] and [[C++ Bare Bones]], sections for both GAS syntax and NASM syntax. If you feel that FASM is both important ''and'' different enough to be added to that, feel free to do so. What little information there was about FASM can be found [http://wiki.osdev.org/index.php?title=TCC&oldid=12310 in this version of the article]; it should be adapted so that it resembles the other two source snippets as closely as they resemble each other. (Structure, comments, etc.) -- [[User:Solar|Solar]] 06:01, 16 January 2012 (CST)

== Should we keep this? ==

This page was created in August 2009 by user Tommy, and never edited again. Right now I don't see how it adds much of value over [[Bare Bones]]. I'd rather have the FASM listing integrated in [[Bare Bones]], and the information on TCC on a seperate page (possibly with a cross-compiler / porting tutorial, if it is so easy on dependencies?). Any opinions? -- [[User:Solar|Solar]] 14:58, 12 December 2011 (UTC)
````

<a id="w003057"></a>

## W003057 — Tar

Bron-ID: W003057
Namespace: Main (0)
Revisie: 28704 | Datum: 2024-03-17T18:03:23Z
Bron: https://wiki.osdev.org/Tar
Revisie-URL: https://wiki.osdev.org/index.php?title=Tar&oldid=28704

````text
Note: This page describes a minimalist subset of the standard [[USTAR]] archive format. It can hold only plain files and directories, and pathname length is limited to 99 characters. USTAR is backwards-compatible with this format if these limits are respected.

Tar is a very simple file format and is well suited for things like ramdisks that you can tell Grub to load for you together with your kernel in the early boot stage by supplying the keyword module to your menu.lst file. Grub will load your ramdisk to some address in memory and to find this address you will have to look in the multiboot header. Once you have found your ramdisk you will need to parse it in order to extract the files within.

== Parsing ==

Tar works by concatenating all files together in one big file where each file gets a header that is padded up to 512 bytes. The headers are each aligned on a 512 byte boundry and the content follows directly afterwards. This is what a tar header in it's simplest form could look like.

<source lang="c">
struct tar_header
{
    char filename[100];
    char mode[8];
    char uid[8];
    char gid[8];
    char size[12];
    char mtime[12];
    char chksum[8];
    char typeflag[1];
};
</source>

As you can see the header is not 512 bytes big so the rest of the header is padded up with zeros. At the end of the tar file there is a header of 512 bytes filled with only zeros to indicate the end. (There may be more empty headers to pad to the tape block size; ustar format specifies 10KiB blocks.)  A header contains a lot of information but for this tutorial we'll only be interested in two of them.

Filename: This actually contains the whole path, not only the file. It ends with the '\0' character. If 100 bytes is not enough, the ustar format supports longer names by a more complicated mechanism not covered here.  Caution: paths of 100 bytes or longer may not be terminated with '\0'.

Size: This contains the size of the file. Important to note here is that the size is in base 8 and written using ascii characters so when you try to figure out the size you must keep this in mind. Actually all fields containing numbers uses this not just size. This is a code snippet that calculates this for you:

<source lang="c">
unsigned int getsize(const char *in)
{

    unsigned int size = 0;
    unsigned int j;
    unsigned int count = 1;

    for (j = 11; j > 0; j--, count *= 8)
        size += ((in[j - 1] - '0') * count);

    return size;

}
</source>

To parse a tar file is not very hard. Start by creating an array big enough to hold all the files your ramdisk will have. Each entry should contain a pointer to structs of type struct tar_header like this:

<source lang="c">
struct tar_header *headers[32];
</source>

A better way would of course be to allocate this dynamically by using malloc() but for the rest of the tutorial I assume you've done like I did.

Starting from the address of the first header loop through them all by reading the size of the current header and the next header should be located at the nearest boundry after the current header's address + 512 + the file size, rounded up to the next 512-byte boundary. Stop when you hit a header that is zero. Here is a simple example that does this and returns the number of files found:

<source lang="c">
unsigned int parse(unsigned int address)
{

    unsigned int i;

    for (i = 0; ; i++)
    {

        struct tar_header *header = (struct tar_header *)address;

        if (header->filename[i] == '\0')
            break;

        unsigned int size = getsize(header->size);

        headers[i] = header;

        address += ((size / 512) + 1) * 512;

        if (size % 512)
            address += 512;

    }

    return i;

}
</source>

Now you have all the headers in your array. To get the actual content you only need to get the value of the pointer and add 512.

It is very easy to use this header information when creating nodes in your virtual filesystem. Remember that the filename contains the whole path so you might need to chop that off when creating your nodes.

[[Category:File Formats]]
[[Category:Tutorials]]
````

<a id="w003058"></a>

## W003058 — FreeBasic Barebones

Bron-ID: W003058
Namespace: Main (0)
Revisie: 12309 | Datum: 2011-12-13T06:05:51Z
Bron: https://wiki.osdev.org/FreeBasic_Barebones
Revisie-URL: https://wiki.osdev.org/index.php?title=FreeBasic_Barebones&oldid=12309
Doorverwijzing: FreeBasic Bare Bones

````text
#REDIRECT [[FreeBasic Bare Bones]]
````

<a id="w003060"></a>

## W003060 — Talk:Fasm-TCC BareBones

Bron-ID: W003060
Namespace: Talk (1)
Revisie: 12313 | Datum: 2011-12-13T06:07:12Z
Bron: https://wiki.osdev.org/Talk:Fasm-TCC_BareBones
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AFasm-TCC_BareBones&oldid=12313
Doorverwijzing: Talk:TCC

````text
#REDIRECT [[Talk:TCC]]
````

<a id="w003061"></a>

## W003061 — User:Berkus/AffordableDevelopmentPlatforms

Bron-ID: W003061
Namespace: User (2)
Revisie: 12319 | Datum: 2011-12-13T07:25:32Z
Bron: https://wiki.osdev.org/User:Berkus/AffordableDevelopmentPlatforms
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ABerkus%2FAffordableDevelopmentPlatforms&oldid=12319

````text
This is a (non-comprehensive) list of affordable development platforms, split by architecture. Links are provided where possible to the wiki tutorials for each system.

= ARM =

== GameBoy Advance ==
== Beagleboard ==
== Pandaboard ==
== Raspberry Pi ==
 (not exactly affordable, while costing $25 it is not out yet)

= MIPS =
== Ainovo MIPS tablet ==
== D-Link DAP-1350 ==

= SH4 =
== Sega Dreamcast ==
````

<a id="w003062"></a>

## W003062 — Crt0

Bron-ID: W003062
Namespace: Main (0)
Revisie: 14158 | Datum: 2012-12-19T14:02:11Z
Bron: https://wiki.osdev.org/Crt0
Revisie-URL: https://wiki.osdev.org/index.php?title=Crt0&oldid=14158
Doorverwijzing: Creating a C Library

````text
#REDIRECT [[Creating_a_C_Library#Program_Initialization]]
````

<a id="w003063"></a>

## W003063 — Symbol Table

Bron-ID: W003063
Namespace: Main (0)
Revisie: 30541 | Datum: 2026-05-01T15:30:56Z
Bron: https://wiki.osdev.org/Symbol_Table
Revisie-URL: https://wiki.osdev.org/index.php?title=Symbol_Table&oldid=30541

````text
{{FirstPerson}}

A symbol table of a program is basically just a list containing the program's symbols (function names, global variables, etc) and the corresponding addresses of these symbols. The reason to use a symbol table for your kernel can vary for every OSDever, but it is especially useful when loading kernel modules, because a module can be loaded ANYWHERE and it should know how to call the kernel (cleanly, not with dirty hardcode).

== Extracting the Debug Symbol Table ==

If you want for example to get ALL the global symbols in the Kernel for debugging purposes, just use the <i>nm</i> utility as shown here.

<pre>
$ nm mykernel.bin > mykernel.map
</pre>

Important to note here that I'm assuming you are using ELF as the binary format with the symbol table section not stripped out. The resulting file contains three columns. The first is the address of the symbol, the second is what kind of symbol it is and the third is the name of the symbol.

== The Modulation Problem ==

I will explain it from bottom. If you have a Modular and/or Microkernel, you must attach to a rule if you don't want to lose the modulation benefits. That simple rule is to have every single needed module (only needed ones) loaded at run-time. Did you notice the problems, no? Well, I will list them:
* That run-time modules include the PCI IDE driver, the driver corresponding to the filesystem in the root mount, and all the driver for all the ACPI says to exist. Some of this drivers are required to access a Massive Storage Unit, where the other modules are... Solution: A initrd.
* If the modules are loaded at dynamically selected locations (mandatory due to the posibility of hardware change), you must provide a Symbol Table to the modules, else they won't know how to call the kernel. (Don't even think on using a typical syscall, that would be too slow and expensive, leave it for applications) This would include all the fast and low-level API functions the drivers should use.

For the dynamic-loading problem, use this solution:
* <i>#include</i> all the symbols you want to export into a single place.
* Make a function pointer array. As you have different function return types and parameters, you should do this:
<pre> uint32_t KRNLSYMTABLE[123];</pre>
where you must replace 123 with your function amount.
* On setup, fill the table like this:
<pre> KRNLSYMTABLE[321] = (uint32_t)&myFunction;</pre>
* When loading a module, you should (using paging) reference the KRNLSYMTABLE dedicated page (yes, it must be like that) to a fixed virtual memory page, so the module always knows where to find things.

Notice that this model uses a separate page directory as per driver. It isn't the best approach, but with this the kernel won't crash with a module.

[[Category:Object Files]]
````

<a id="w003064"></a>

## W003064 — User:Jezze

Bron-ID: W003064
Namespace: User (2)
Revisie: 12359 | Datum: 2011-12-18T23:39:03Z
Bron: https://wiki.osdev.org/User:Jezze
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AJezze&oldid=12359

````text
Real name is Jens Nyberg from Uppsala, Sweden and I'm the author of Fudge.

https://github.com/Jezze/fudge
````

<a id="w003065"></a>

## W003065 — User talk:Ammubhave

Bron-ID: W003065
Namespace: User talk (3)
Revisie: 12373 | Datum: 2011-12-24T16:24:07Z
Bron: https://wiki.osdev.org/User_talk:Ammubhave
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3AAmmubhave&oldid=12373

````text
Hi, I am Amol Bhave who aspires to develop an OS
````

<a id="w003067"></a>

## W003067 — MediaWiki:Common.css

Bron-ID: W003067
Namespace: MediaWiki (8)
Revisie: 29133 | Datum: 2024-06-22T20:56:43Z
Bron: https://wiki.osdev.org/MediaWiki:Common.css
Revisie-URL: https://wiki.osdev.org/index.php?title=MediaWiki%3ACommon.css&oldid=29133

````text
/* CSS placed here will be applied to all skins */
.client-darkmode .mw-wiki-logo {
    filter: invert(1) hue-rotate(180deg);
    -webkit-filter: invert(1) hue-rotate(180deg);
}

/* Fix so <syntaxhighlight> tags and .css and .js pages get normal text size */
div.mw-geshi div,
div.mw-geshi div pre,
span.mw-geshi,
pre.source-css,
pre.source-javascript {
    font-family: monospace, Courier !important;
}
````

<a id="w003068"></a>

## W003068 — MediaWiki:Geshi.css

Bron-ID: W003068
Namespace: MediaWiki (8)
Revisie: 12400 | Datum: 2012-01-07T21:58:51Z
Bron: https://wiki.osdev.org/MediaWiki:Geshi.css
Revisie-URL: https://wiki.osdev.org/index.php?title=MediaWiki%3AGeshi.css&oldid=12400

````text
/* CSS placed here will be applied to GeSHi syntax highlighting */
div.mw-geshi {
  padding: 1em; 
  margin: 1em 0; 
  border: 1px dashed #2f6fab;
  background-color: #f9f9f9;
}
````

<a id="w003072"></a>

## W003072 — Talk:What order should I make things in?

Bron-ID: W003072
Namespace: Talk (1)
Revisie: 26302 | Datum: 2021-08-12T22:59:59Z
Bron: https://wiki.osdev.org/Talk:What_order_should_I_make_things_in%3F
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AWhat_order_should_I_make_things_in%3F&oldid=26302
Doorverwijzing: Talk:What Order Should I Make Things In?

````text
#REDIRECT [[Talk:What Order Should I Make Things In?]]
````

<a id="w003073"></a>

## W003073 — Required Knowledge

Bron-ID: W003073
Namespace: Main (0)
Revisie: 31039 | Datum: 2026-10-23T14:00:30Z
Bron: https://wiki.osdev.org/Required_Knowledge
Revisie-URL: https://wiki.osdev.org/index.php?title=Required_Knowledge&oldid=31039

````text
'''Beginners in OSDev are strongly recommended not to skip this.'''

Due to the complexity of the task, writing an OS requires a high level of familiarity and experience with programming and computer science concepts. 

Developing an OS requires knowledge on the following areas:

# '''Basic Computer Science''': Intimate familiarity with hexadecimal and binary notation as well as boolean logic and similar fundamental knowledge, like data structures, their construction and manipulation, searching and sorting algorithms, abstract programming concepts.
# '''Language and Vocabulary''': Ability to read and write (technical) English. Virtually all technical documentation is in English, including most of the resources on the web (like this Wiki and the [http://forum.osdev.org forum] are). Correct terminology is imperative for receiving proper assistance.
# '''Language and Vocabulary, pt. 2''': Most operating systems featured on this site, as well as most of the code snippets and examples, are written in [[C]] (or [[C++]]). Due to this, a strong understanding of C is required for OS development.
# '''Assembly''': Knowledge about the low-level language [[Assembly]]. Resources for learning include books and school/college courses. Writing user-space code serves as practice. A strong understanding of Assembly is required, even if one plans to write most of the operating system in a higher-level language.
# '''Programming experience''': Developing OS projects requires experience with developing user-space programs and a good understanding of the programming language that will be used before proceeding with a project. Knowledge of concepts such as version control and debugging is required.
# '''Programming Practices''': Ability to write both code and user documentation, and be able to document all aspects of code and design, even if the project is purely for personal use. Programmers must learn and use appropriate [[Code Management]] practices, including setting up and using an off-site repository (e.g. Savannah, GitHub, GitLab, Heroku) in order to prevent any issues during development.
# '''UNIX experience''': Most OS development tools are developed natively for Unix. The Linux kernel is a reference for how things can be done, and many of the hobby operating systems have some resemblance to Unix. Having experience with the Unix command line (preferably Bash or ksh) is a very important requirement. ([[Cygwin]] provides an easy-to-install Unix command line for Windows.) For Windows users, this can be accomplished by using a [[Emulators|virtualizer]] (see below) to host a virtual system, without the need to re-partition the home system. Windows Subsystem for Linux (WSL) also allows access to the Unix command line. macOS users can use the Terminal--macOS is built on a Unix variant kernel (a combination of the Mach and BSD kernels), if Xcode and an emulator or virtualizer are installed, no further tools are necessary (a cross-compiler is still required); the default Terminal shell is the Z Shell, but C shell and KornShell are available as well.
# '''Toolchain''': Knowledge of the behavioral details of the compiler, assembler, linker, and make utility. Being able to understand emitted warnings and errors. Tool documentations are the first source that should be referenced. Answer to most beginner's questions about [[GCC]], [[GAS|GNU as]], [[NASM]], [[LD|GNU ld]], [[Visual Studio]], and [[GRUB]] can be found online.
# '''Emulators and Virtualizers''': Familiarity with tools such as [[Bochs]], [[VirtualBox]], [[QEMU]], or [[Microsoft_Virtual_PC|Virtual PC]]. These tools provide a buffer between real hardware and the test system. Knowledge of these tools is required prior to starting OS development.
# '''Executable Formats''': Kernel space programming has many additional requirements unknown to application development. Being able to parse executable binaries is an example. One should familiarize themselves with [[:Category:Executable Formats|Executable File Types]], their internal structure, and how a linker generates them.
# '''The Platform''': Read the manuals for the processor that the code will be written for. They contain the information required to design the kernel.
# '''The Concept''': Technical knowledge of currently existing operating systems is beneficial as these are built on the same principles required for any successful OS project.

== See Also ==

* A good (but unfinished) book on the topic: [https://github.com/tuhdo/os01/blob/master/Operating_Systems_From_0_to_1.pdf Operating Systems From 0 to 1]. This book covers transistors, logic circuits, Assembly and C language, ELF format and debugging, etc.

=== Articles ===

* [[Books]]

[[Category:OS theory]]
````

<a id="w003074"></a>

## W003074 — Required Knowlege

Bron-ID: W003074
Namespace: Main (0)
Revisie: 12444 | Datum: 2012-01-26T06:03:15Z
Bron: https://wiki.osdev.org/Required_Knowlege
Revisie-URL: https://wiki.osdev.org/index.php?title=Required_Knowlege&oldid=12444
Doorverwijzing: Required Knowledge

````text
#REDIRECT [[Required Knowledge]]
````

<a id="w003077"></a>

## W003077 — User:Bellezzasolo/IDT problems

Bron-ID: W003077
Namespace: User (2)
Revisie: 12582 | Datum: 2012-02-09T18:14:54Z
Bron: https://wiki.osdev.org/User:Bellezzasolo/IDT_problems
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ABellezzasolo%2FIDT_problems&oldid=12582

````text
== Problems with IDTs ==
Many of us while OS dev'ing will encounter a problem with IDT's. I won't pretend to be an IDT agony aunt - in fact I've been in trouble myself.
That is why I created this page - a wiki page you can easily access  that's in a nice format. Introduction aside, here are the solved problems.

This is for solved problems. The unsolved ones can be found here on the 
[http://forum.osdev.org/viewtopic.php?f=1&t=24805 Forum]

==Problems==
{{stub}}
Please post '''''Completed''''' problems here.

First of all check your GDT. Then check padding issues.

== Related links ==
*[[IDT]]

*[[Visual Studio]]

*[[I_Cant_Get_Interrupts_Working|Interrupt problems]]

[[Category:X86 CPU]]
[[Category:Interrupts]]
[[Category:Troubleshooting]]
[[Category:Stubs]]
````

<a id="w003078"></a>

## W003078 — User:Bellezzasolo

Bron-ID: W003078
Namespace: User (2)
Revisie: 18938 | Datum: 2016-02-12T10:54:43Z
Bron: https://wiki.osdev.org/User:Bellezzasolo
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ABellezzasolo&oldid=18938

````text
== Me ==

Welcome to my home page. For that reason please edit the talk area, not this part.
Here are the pages I've created:

*[[IDT_problems| IDT problems]]
*[[SSE2| SSE2]]
*[[User:Bellezzasolo/CFS|CFS]]
*[[User:Bellezzasolo/Memory Management|Memory Management]]

=== Talk to me ===
You can talk to me at my [[User talk:bellezzasolo|talk]] page. Any contribution greatly appreciated.

===My experience===
Accolades:
*No computing-related official accolades. (I'm too young yet)
*However, I do have a working OS. That has to count for something! :)

However I do have over a year's experience of OS deving in holidays and at weekends.

I have been programming for almost 3 years. I know that makes me probably the most inexperienced on this community, but allow me to continue.
Order of languages:
*HTML
*JavaScript -a month or so down the line
*PHP(never really got going because of server side) -similar time
*Java(again never really got going) -a few months down the line
*[[C++]] - loved it, but never had a brilliant idea. -about 6 months in
Started OS programming here -about 1 1/2 years in. I found working on someone else's black box unworkable. I had no brilliant ideas and the API was difficult to learn, whereas creating my own? Easy.
*[[Assembly]] - x86
*[[C]] - know the basics from C++ and brief experience. My OS is totally C++, with many Object Orientated elements.

I learnt a large amount of basic C++ through my OS. I used the brokenthorn OS as my OS for a while, and at it's height I was working on loading programs.

I decided to restart and do my own coding. I now have a white CLI on a light blue background in PMode and CLI functionality, with PCI probing and a simple VFS (along with a disk management system I call the VDS)(Both implemented as classes) I also have a simple VGA graphics screen. I now probably can be called a C++ guru as I know how to manipulate pointers and references, as well as classes. I still find asm a bit cluttered if the algorithm is complex, but if I'm doing my kernel in C++ I only need to provide basic asm routines.

==My Setup==
===Overview===
I have a OS that is going to support x86 and AMD64 (with an actual 64 bit version). For testing purposes I am currently using the [http://www.brokenthorn.com/Resources/OSDevIndex.html BrokenThorn] bootloader. I am adabting it for 64 bit purposes, but my target setup is my own bootloader on a HDD (MBR currently working).

===Assembler===
I use [http://www.nasm.us NASM] as my assembler, in conjunction with the [http://www.notepad-plus-plus.org Notepad++] editor.

===Compiler/Linker===
I use the unusual, but productive and familiar, environment provided by Visual C++ 2010 Express (SP1). I installed the windows SDK (update for SP1) for the 64 bit compilers. Because Visual C++ doesn't support 64 bit inline asm or naked functions I use this type of setup:
<source lang="cpp">
//Asmlayer.h - 32 bit and 64 bit
#ifdef __cplusplus
extern "C" {
#endif
 void disable();
 //other function declarations go here
#ifdef __cplusplus
}
#endif
</source>
And in my asm code:
<source lang="asm">
;Asmlayer.asm - 32 bit version
BITS 32
global @disable@0 ;all will be revealed
;other declarations go here

@disable@0:
cli
ret

;Asmlayer64.asm - 64 bit version
BITS 64
global disable
;other declarations go here

disable:
cli
ret
</source>
Note the fastcall convention - 64 bit VC++ only supports fastcall.
I use the integrated editor for C/C++, and Notepad++ for asm (syntax highlighting)

===Controversial issues===
I use gotos. Sometimes I come across an algorithm I've just written and there are to options: rewrite the algorithm or use the goto. For lack of time to rewrite the algorithm, I use a goto. Don't get me wrong, I'm a fan of neat code. However, there are times when I use a goto and the odd goto doesn't mess up neatness. Admittedly, a algorithm full of gotos would be hard to follow around (like asm), but the odd goto is like using the odd break statement. That is my opinion.
===Emulator===
I use several emulators, but for testing purposes it has to be bochs.

===Development/Test PC===
For development I use an HP Pavilion g6 (6GB RAM, quad-core 1.5 GHz AMD A8 3500M, 1TB HDD), with Windows 7 64 bit home edition.

For testing I will use emulators, then once fairly trusted I will place on a HP Pavillion 6405 (64MB RAM, 6GB HDD, 400Mhz Celeron), which currently has Win98 SE dual-booted with Linux Mandrake 7. Once I have tested HDD's completely, I will place it on a small partition of my development PC (64 bit testing).

==My OS==
My OS is an 32/64 bit x86 OS. It currently has a CLI implemented in a grpahics mode, and virtually no drivers (basic chip drivers only). It '''WILL''' be extended to HDD's and use a custom file system, [[CFS]]. <br />
<!--For more information, see [[User:Bellezzasolo/MyOS|My OS]]-->

==See also==
===Me===
*[[User talk:Bellezzasolo]]
*[[User:Bellezzasolo/Old talk]]

===My Likes===
*[[User:Lionel/What kind of kernel should I make?]]

===Related articles===
*None yet
````

<a id="w003079"></a>

## W003079 — User talk:Bellezzasolo

Bron-ID: W003079
Namespace: User talk (3)
Revisie: 29496 | Datum: 2025-04-27T12:00:49Z
Bron: https://wiki.osdev.org/User_talk:Bellezzasolo
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3ABellezzasolo&oldid=29496

````text

== Talk ==
Welcome to my talk page. My home page is here:
[[User:bellezzasolo]]
Any comments on my style are greatly appreciated, both positive and negative.<br />
If you wish to see my old discussions, go here: [[User:Bellezzasolo/Old_talk]]

== Recent activity ==

Hi there, and sorry for the "accidential" rollback from me just now.

I don't quite know what to make of your recent flurry of activity. You did lots of categorizing, I see, but also a great many edits that I find to be... arguable. (For example, your adding of Visual Studio to the list of "frequently asnwered things" in [[Required Knowledge]]. We generally and strongly suggest to use a GCC cross-compiler setup, and Visual Studio could be considered a second-class citizen in that regard.) The sheer amount of edits from you makes it somewhat difficult to track what you are actually ''doing''.

I won't tell you not to do this, and I certainly welcome any quality edits to the Wiki, so let me just say that I feel uneasy when I see hundreds of edits within a few weeks done by someone with a two-digit post count to the forum. ;-)

Anyway, welcome to OSDev.org. -- [[User:Solar|Solar]] 07:40, 20 February 2012 (CST)

:Sorry about the difficulties in analyzing my edits. This problem arises as most of the edits I've made have been correcting little mistakes on the wiki, or improving the source highlighting on certain pages, apart from the categorizing. - [[User:Bellezzasolo|Bellezzasolo]] (Please sign your messages)



I've just rolled back the categorizing of files. A category is meant to link to pages relevant to the subject, not administrative material. The same goes for the templates where I was kindof glad you found another obstacle early (there is a fix for that) for the sake of my own effort. If people are looking for those things, there is the [[Special:AllPages]] listing to go to. 

On another note, I also plan on merging the [[:Category:SSE|SSE pages]] because there's little to gain by keeping the stubs away from the main page on the subject, and they all look alike. Usually, you'd want someone to enter the search term and land directly at the page with all the relevant info - the difference between versions of SSE matters in that regard. Try to think about making people see what they '''need''' to see, and not for indulging some strange idea of perfectionism. (Knowing the difference is probably related to that two-digit post count Solar mentioned earlier - it needs practice)

So far today's tips. One '''request''' though is that you use <tt>~~<b></b>~~</tt> to sign your messages on talkpages so people can immediately see who's on the other end. 

- [[User:Combuster|Combuster]] 13:55, 22 February 2012 (CST)

== Quality and appropriateness of code ==

Apparently, you haven't really understood the point of my criticism over at [[Printing to Screen]]. Putting it in a separate page doesn't help. I am sorry for being so blunt, but the quality of your "print" source simply does not satisfy as tutorial / example code. 

It's undercommented. It has lots of unwieldly constructs (<tt>char null = '\0'</tt>???), functions named ''almost'' like standard ones that aren't (<tt>Puts()</tt> and the lack of a newline), it is calling undefined functions (<tt>disable()</tt> / <tt>enable()</tt>), it's using global externally visible variables - and '''goto?''' I mean, really? I'd probably find more if I cared to look further. That's lots of red ink for 100-something lines of code, and certainly too much for this to reside in our Wiki for others to copy & paste, IMNSHO.

Plus, the overall gist of this Wiki (and the forum) is to '''not''' provide ready-made solutions to copy & paste, but to give the information necessary to do it ''yourself''. For example, the information that 0xb8000 is the beginning of video memory is eligible. The information that the first byte is the ASCII code and the second byte is the color is eligible. The information which value in the color byte corresponds to which color is eligible. Links to existing implementations are eligible. Posting code for <tt>putc()</tt>, <tt>puts()</tt> and <tt>printf()</tt> is ''not'' eligible. -- [[User:Solar|Solar]] 07:02, 23 February 2012 (CST)

== AML ==

Hi, please could you clarify your request for more information on [[AML]] on the [[Wish List]] talk page.  Thanks.  [[User:Jnc100|John]] 10:27, 5 July 2012 (CDT)

== GOTO ==

Regarding your comments about the use of goto.  I am a kernel and hypervisor developer by profession (after doing a hoby OS for longer than I care to admit), and there are many cases where goto is simply the correct solution to a problem.  A classic example is for functions which take a spinlock, from which you might otherwise wish to return early. [[User:Andyhhp|Andyhhp]] 16:51, 7 August 2012 (CDT)

I agree entirely. One example is my putc() function. I have scrolling code, and before that I write the character to video memory. I use a goto in vertical tabs (and others) to avoid writing the character.--[[User:Bellezzasolo|Bellezzasolo]] 14:41, 10 August 2012 (CDT)

I can think of correct, readable solutions for both scenarios so I don't think they are good examples. In fact, I find the latter to be a very bad one. The use of <tt>goto</tt> is not bad as long as it doesn't hinder readability, or the code that uses it is produced automatically and not meant to be read by humans (e.g., the output of parser generators). The use of <tt>goto</tt> is ''recommended'' in cases where using anything else would decrease readability (e.g., jumping out of a nested loop, error handling in the absence of exception handling, etc.). --[[User:Love4boobies|Love4boobies]] 10:21, 11 August 2012 (CDT)

==See also==
===Me===
*[[User:Bellezzasolo]]
*[[User:Bellezzasolo/Old talk]]
===Related articles===
*[[SSE]]

== Recent reversion to linker script changes ==

Unless the BLOCK() statements are more straightforward in some way, they are only used for compatibility purposes, as explained by the GNU Linker Manual, p.90 (https://sourceware.org/binutils/docs-2.37/ld.pdf). The BLOCK() symbol is also unknown the LLD linker, which should be considered, especially for users interested in using the LLVM toolchain. Using sparser symbols is clearer as well.

As the linker script is written, the BLOCK() statement is used to align the section with the next available byte-aligned address boundary (given by the location counter). In this case, that address is a multiple of 4K. The second argument in the ".text <arg1> : <arg2>" targets the internal alignment of the statements inside the section block. Why shouldn't the first argument be more appropriate for an ALIGN() instead of a BLOCK(), given the reasons I outlined? - ''Unsigned comment by'' [[User:Ffexl]]

: Hi [[User:Ffxel|Ffxel]]. Firstly, it would be helpful if you signed your messages with <tt>~~<b></b>~~</tt>. As for the issue at hand, I think discussion of the format and whether compatibility with old linkers is a priority, or whether it should work with LLVM out of the box, belongs at [[Talk:Bare Bones]]. Personally, I don't have strong feelings either way, I'd hope that it's fairly straightforward to figure out the issue for users of LLVM. What I didn't like wasn't that you changed BLOCK to the equivalent ALIGN, but that in the article, '''there were already ALIGN statements'''.

:So you changed <pre>.text BLOCK(4K) : ALIGN(4K)</pre> to <pre>.text ALIGN(4K) : ALIGN(4K)</pre>, which is I think objectively worse.

:Thanks, [[User:Bellezzasolo|Bellezzasolo]] ([[User talk:Bellezzasolo|talk]]) 12:00, 27 April 2025 (UTC)
````

<a id="w003080"></a>

## W003080 — Template:Troubleshooting

Bron-ID: W003080
Namespace: Template (10)
Revisie: 15665 | Datum: 2014-02-26T22:39:00Z
Bron: https://wiki.osdev.org/Template:Troubleshooting
Revisie-URL: https://wiki.osdev.org/index.php?title=Template%3ATroubleshooting&oldid=15665

````text
*[[Bran%27s_Known_Bugs|Bran's known bugs]]
*[[James Molloy's Known Bugs]]
*[[I_Cant_Get_Interrupts_Working|I Cant Get Interrupts Working]]
*[[IDT_problems|IDT problems]]
*[[Testing]]
*[[Troubleshooting]]
*[[Unit_Testing|Unit Testing]]
<noinclude>[[Category:Main Page Templates]]</noinclude>
````

<a id="w003081"></a>

## W003081 — Windows Virtual PC

Bron-ID: W003081
Namespace: Main (0)
Revisie: 12551 | Datum: 2012-02-06T11:42:20Z
Bron: https://wiki.osdev.org/Windows_Virtual_PC
Revisie-URL: https://wiki.osdev.org/index.php?title=Windows_Virtual_PC&oldid=12551
Doorverwijzing: Microsoft Virtual PC

````text
#REDIRECT [[Microsoft Virtual PC]]
````

<a id="w003082"></a>

## W003082 — Talk:Windows Virtual PC

Bron-ID: W003082
Namespace: Talk (1)
Revisie: 12550 | Datum: 2012-02-06T07:55:29Z
Bron: https://wiki.osdev.org/Talk:Windows_Virtual_PC
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AWindows_Virtual_PC&oldid=12550

````text
Please could you add a navigation box

I'd suggest to append this page to the [[Microsoft Virtual PC]] one, instead of creating a brand new one, for a so similar emulator. --[[User:Alfaomega08|Alfaomega08]] 06:17, 5 February 2012 (CST)

Agreed. I think this page should redirect to the Microsoft Virtual PC page, since the two are essentially the same product (only difference being a rename for the new version). [[User:Jackscott|JackScott]] 01:55, 6 February 2012 (CST)
````

<a id="w003083"></a>

## W003083 — User talk:Bellezzasolo/IDT problems

Bron-ID: W003083
Namespace: User talk (3)
Revisie: 12586 | Datum: 2012-02-09T18:37:12Z
Bron: https://wiki.osdev.org/User_talk:Bellezzasolo/IDT_problems
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3ABellezzasolo%2FIDT_problems&oldid=12586

````text
It would be good to have an IDT problems page. But as by now, it's rather ''selfish''. You're just asking for a solution to your problem. [http://forum.osdev.org] is more appropriate for that (your problem might have been discussed times and times, try with the search button). Once you got the answer, write a page on the wiki for that in a generic, NPOV, adaptable way. - [[User:Alfaomega08|Alfaomega08]] (please sign your comments!)

Actually, there is an existing page on the subject at [[I Cant Get Interrupts Working]], which sofar does not discuss ''crashes'' caused by broken setups because they are usually obvious enough for a fix. There's still some room for that though. A FAQ entry about help my kernel crashes could hold that part of the content. I propose a merge when the author fixed his own problems - [[User:Combuster|Combuster]] 12:37, 9 February 2012 (CST)
````

<a id="w003084"></a>

## W003084 — Category:Level 4 Tutorials

Bron-ID: W003084
Namespace: Category (14)
Revisie: 12564 | Datum: 2012-02-06T18:09:17Z
Bron: https://wiki.osdev.org/Category:Level_4_Tutorials
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3ALevel_4_Tutorials&oldid=12564

````text
A list of the ''Master'' level tutorials on this wiki.

[[Category:Tutorials]]
````

<a id="w003085"></a>

## W003085 — Category:IA-64

Bron-ID: W003085
Namespace: Category (14)
Revisie: 12624 | Datum: 2012-02-17T23:24:57Z
Bron: https://wiki.osdev.org/Category:IA-64
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3AIA-64&oldid=12624

````text
These pages are about the the Itanium 64 architecture
[[Category:Platforms]]
````

<a id="w003087"></a>

## W003087 — IDT problems

Bron-ID: W003087
Namespace: Main (0)
Revisie: 19308 | Datum: 2016-06-02T09:49:35Z
Bron: https://wiki.osdev.org/IDT_problems
Revisie-URL: https://wiki.osdev.org/index.php?title=IDT_problems&oldid=19308
Doorverwijzing: I Can't Get Interrupts Working

````text
#REDIRECT [[I_Can't_Get_Interrupts_Working#Problems_with_IDTs]]
````

<a id="w003088"></a>

## W003088 — Talk:IDT problems

Bron-ID: W003088
Namespace: Talk (1)
Revisie: 12585 | Datum: 2012-02-09T18:14:54Z
Bron: https://wiki.osdev.org/Talk:IDT_problems
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AIDT_problems&oldid=12585
Doorverwijzing: User talk:Bellezzasolo/IDT problems

````text
#REDIRECT [[User talk:Bellezzasolo/IDT problems]]
````

<a id="w003089"></a>

## W003089 — CFE Bare Bones

Bron-ID: W003089
Namespace: Main (0)
Revisie: 30248 | Datum: 2026-03-16T15:49:22Z
Bron: https://wiki.osdev.org/CFE_Bare_Bones
Revisie-URL: https://wiki.osdev.org/index.php?title=CFE_Bare_Bones&oldid=30248

````text
This example shows how to boot a simple "Hello world!" kernel using Broadcom's Common Firmware Environment (CFE). I have tested it on a [http://hardware.wikinet.org/wiki/ET9000 Clarke-Tech ET9000] DVB-S receiver, which is based on a [http://hardware.wikinet.org/wiki/BCM7405 BCM7405] [[MIPS]] CPU. To compile this example, you need a GCC / Binutils cross toolchain for a mipsel-elf target - and a basic knowledge of the MIPS architecture.

== <tt>entry.S</tt> ==
The entry point of the kernel is written in assembler language. It sets up a small stack (4 kB), calls the C entry point and puts the CPU in an endless loop.

<syntaxhighlight lang="asm">
.global start
.extern main

.set noreorder

.set STACKSIZE, 0x1000

.section .text

start:
	la $sp, stack
	addiu $sp, STACKSIZE - 32
	jal main
	nop
	b .
	nop

.section .bss
stack:
	.space STACKSIZE
</syntaxhighlight>

Assemble this code using:
<syntaxhighlight lang="bash">mipsel-elf-as -o Entry.o Entry.S</syntaxhighlight>

== <tt>main.c</tt> ==
The C part of the kernel contains a simple putchar function that outputs a character to the serial console, a printk function for printing a string, and the main function. Note that putchar directly accesses some hardware registers, which may be at a different address on other CPUs. This example prints the output to UART0 (16550A compatible) of the BCM7405, which is connected to the serial port of the ET9000.

<syntaxhighlight lang="c">
void putchar(char c)
{
	volatile int* lsr = (volatile int*)0xb0400b14; // Line status register.
	volatile int* thr = (volatile int*)0xb0400b00; // Transmitter holding register.

	while(((*lsr) & 0x20) == 0) ; // Wait until THR is empty.

	*thr = c;
}

void printk(const char* s)
{
	while(*s)
	{
		putchar(*s);
		s++;
	}
}

int main(void)
{
	printk("Hello world!\n");
	return 0;
}
</syntaxhighlight>

Compile this code using:
<syntaxhighlight lang="bash">
mipsel-elf-gcc -o Main.o -c Main.c -Wall -Wextra -Werror -nostdlib -fno-builtin -nostartfiles -nodefaultlibs -O2
</syntaxhighlight>

== Linker script ==
Finally, we need to link our kernel. In this case we link the kernel to virtual address 0x80001000, which is the start of available RAM on the ET9000, accessed through the cached kseg0 window of the MIPS architecture.

<pre>
OUTPUT_FORMAT(elf32-littlemips)
OUTPUT_ARCH(mips:isa32)
ENTRY(start)

SECTIONS
{
	.text (0x80001000) :
	{
		*(.text)
		*(.text.*)
		*(.stub)
		*(.gnu.linkonce.t.*)
	}

	.rodata ALIGN(4K) :
	{
		*(.rodata*)
		*(.gnu.linkonce.r.*)
	}

	.data ALIGN(4K) :
	{
		*(.data*)
		*(.gnu.linkonce.d.*)
	}

	.bss ALIGN(4K) :
	{
		*(.common)
		*(.bss*)
		*(.gnu.linkonce.b.*)
	}

	/DISCARD/ :
	{
		*(.gcc_except_table)
		*(.eh_frame)
		*(.note)
		*(.comment)
		*(.rel.*)
		*(.rela.*)
	}
}
</pre>

Finally, link the kernel:
<syntaxhighlight lang="bash">mipsel-elf-ld -T ldscript -o Kernel.elf Entry.o Main.o</syntaxhighlight>

== Booting the kernel ==
These instructions are again hardware dependent. I have tested them on an ET9000 DVB-S receiver, but booting other devices may be very different.

* Switch off the ET9000.
* Put the kernel file Kernel.elf on a FAT32 formatted USB stick and plug it into the ET9000.
* Connect the serial port of the ET9000 to your computer.
* Open a serial console program.
* Switch on the ET9000.
* Press Ctrl + C to prevent an automatic startup and boot into the CFE console.
* Enter the command "show devices" at the CFE prompt to see whether the USB stick has been found.
* Enter "dir usbdisk0" (or whatever name has been assigned to the USB stick by CFE) to see whether your kernel is in place.
* Enter "boot -elf usbdisk0:Kernel.elf" to boot the kernel.

If you see something like this, your kernel works:

<pre>
CFE> boot -elf usbdisk0:Kernel.elf
Loader:elf Filesys:fat Dev:usbdisk0 File:Kernel.elf Options:(null)
Loading: 0x80001000/4112 0x80003000/4096 Entry address is 0x80001000
TP1 Entry Address at 0x80000ffc = 80001000
Starting program at 0x80001000

Hello world!
</pre>

[[Category:Bare bones tutorials]]
[[Category:MIPS]]
````

<a id="w003090"></a>

## W003090 — Talk:CFE Bare Bones

Bron-ID: W003090
Namespace: Talk (1)
Revisie: 12589 | Datum: 2012-02-10T22:44:51Z
Bron: https://wiki.osdev.org/Talk:CFE_Bare_Bones
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ACFE_Bare_Bones&oldid=12589

````text
Suggestions:

* Add a somewhat longer into as to what CFE actually '''is'''.
* Make the article resemble [Bare Bones] as closely as possible, so as to make it easier to spot differences.
* Don't call it <tt>printk()</tt>. With very little work you could turn that into a <tt>puts()</tt>, or a <tt>kputs()</tt> if you will, but don't call it <tt>printk()</tt>. ;-)

Good work, anyway. -- [[User:Solar|Solar]] 16:44, 10 February 2012 (CST)
````

<a id="w003091"></a>

## W003091 — Windows Loopback Alternative

Bron-ID: W003091
Namespace: Main (0)
Revisie: 28215 | Datum: 2023-07-10T19:05:00Z
Bron: https://wiki.osdev.org/Windows_Loopback_Alternative
Revisie-URL: https://wiki.osdev.org/index.php?title=Windows_Loopback_Alternative&oldid=28215

````text
{{Rating|1}}

It is a well known fact that Windows doesn't support [[Loopback Device|loopback devices]] but there is an alternative available for Windows 7 users.
Windows 7 has a support for so called Virtual Hard Disks which are just plain bin files with data.
Windows 7 also includes the interface for creation and management of those VHD files.


== Creating a VHD ==

To create a VHD you must first open the Computer Management window, which is most easily accessed by right clicking My Computer and selecting Manage.
<br/>
[[File:Windows-Computer-Management.png]]

<br/>
Then go to Storage - Disk Management. Right click Disk Management and select Create VHD. It will guide you through the creation of a VHD file.
<br/>
[[File:Windows-Create-VHD.png]]

== Attaching a VHD ==

By right clicking Disk Management, and selecting Attach VHD, you can attach any VHD ( Possibly any binary file) and mount it to a specific drive.

== Use ==

You can setup your IDE ( I have used Visual Studio) to automatically detach a VHD after compilation and run the OS in a emulator, such as QEMU.
Here is how you can achieve such behavior.

Windows contains a command line program called diskpart which is used for mounting of the VHDs, but you need to supply a script for it in order to work.
<br/>
c:\os\harddrive.vhd shows the location of the VHD file used.

Script for attaching (Saved as VHDScriptAttach.txt) :

 select vdisk file=c:\os\harddrive.vhd
 attach vdisk

Script for detaching (Saved as VHDScriptDetach.txt) :

 select vdisk file=c:\os\harddrive.vhd
 detach vdisk

After that you need to setup your IDE/Compiler to run this batch script after compilation/on debug.

 diskpart -s VHDScriptDetach.txt
 qemu.exe -hda C:\OS\Harddrive.vhd
 diskpart -s VHDScriptAttach.txt

[[Category:Disk Image Utilities]]
[[Category:Windows]]
````

<a id="w003092"></a>

## W003092 — VGA Fonts

Bron-ID: W003092
Namespace: Main (0)
Revisie: 30306 | Datum: 2026-03-17T18:50:19Z
Bron: https://wiki.osdev.org/VGA_Fonts
Revisie-URL: https://wiki.osdev.org/index.php?title=VGA_Fonts&oldid=30306

````text
{{TutorialTone}}
So you know how to display characters in text mode, and now you want to do it in graphics mode. It's not complicated, but definitely more complex than writing an ASCII code at a specific offset in memory. You'll have to do it pixel by pixel.

But how do you know what to draw? It's stored in data matrix called bitmap fonts.

== Decoding of bitmap fonts ==
How is a character stored in memory? It's quite simple, 0 encodes background, 1 encodes foreground color. VGA fonts are always 8 bits wide so that each byte contains exactly one row.
For letter 'A' in the typical 8x16 font it would be (in binary):
<pre>
00000000b  byte  0
00000000b  byte  1
00000000b  byte  2
00010000b  byte  3
00111000b  byte  4
01101100b  byte  5
11000110b  byte  6
11000110b  byte  7
11111110b  byte  8
11000110b  byte  9
11000110b  byte 10
11000110b  byte 11
11000110b  byte 12
00000000b  byte 13
00000000b  byte 14
00000000b  byte 15
</pre>
The full bitmap contains bitmaps for every character, thus it's 256*16 bytes, 4096 bytes long. If you want to get the bitmap for a specific character, you have to multiply the ASCII code by 16 (number of rows in a character), add the offset of your bitmap and you're ready to go.

A very simple file format to store these is [[PC Screen Font]], used by the Linux Console. It stores fonts the way described above with a small header. Another solution is the [[Scalable Screen Font]] format which comes with an extremely small, free rendering ANSI C library.

By reading bits you can display a symbol on the screen:<syntaxhighlight lang="c">
#include <gfx.h>

// Video mode information (width, height, etc...)
extern video_mode_t GFX_VIDEO_MODE;

/**
 * @note gfx_draw_pixel(x, y, r, g, b) - Procedure for drawing one pixel
 * @warning Bits in glyphs must be in the MSB format!
 * @param x X of the point on the screen where we will display the symbol
 * @param y Y of the point on the screen where we will display the symbol
 * @param glyph_data Glyph (array of bytes/words/...)
 * @param width_bits Glyph width in bits
 * @param height_bits Glyph height in bits
 * @param frg_r Red glyph color component
 * @param frg_g Green glyph color component
 * @param frg_b Blue glyph color component
 * @param target_width Target width of the glyph on the screen (the glyph can be stretched/compressed)
 * @param target_height Target height of the glyph on the screen
 * @param bkg_r Red background color component
 * @param bkg_g Green background color component
 * @param bkg_b Blue background color component
 * @param fill_bkg Determines whether the background under the glyph will be painted over
 */
void gfx_draw_glyph(
	int x, int y,
	const void* glyph_data,
	size_t width_bits, size_t height_bits,
	uint8_t frg_r, uint8_t frg_g, uint8_t frg_b,
	size_t target_width, size_t target_height,
	uint8_t bkg_r, uint8_t bkg_g, uint8_t bkg_b,
	bool fill_bkg
) {
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	if (target_width == 0 || target_height == 0) return;

	// src_x = floor(dst_x * src_w / target_width)
	// src_y = floor(dst_y * src_h / target_height)

	size_t stride = (width_bits + 7) / 8;
	if (fill_bkg) {
		for (size_t dy = 0; dy < target_height; ++dy) {
			size_t src_y = (dy * height_bits) / target_height;
			const uint8_t* row = glyph_data + src_y * stride;
			for (size_t dx = 0; dx < target_width; ++dx) {
				size_t src_x = (dx * width_bits) / target_width;
				size_t byte_index = src_x >> 3;
				uint8_t mask = 0x80 >> (src_x & 7);				// MSB(!)
				if (row[byte_index] & mask) {
					int px = x + dx;
					int py = y + dy;
					if ((size_t)px < vm->width && (size_t)py < vm->height) gfx_draw_pixel(px, py, frg_r, frg_g, frg_b);
				}
				else {
					int px = x + dx;
					int py = y + dy;
					if ((size_t)px < vm->width && (size_t)py < vm->height) gfx_draw_pixel(px, py, bkg_r, bkg_g, bkg_b);
				}
			}
		}
	}
	else {
		for (size_t dy = 0; dy < target_height; ++dy) {
			size_t src_y = (dy * height_bits) / target_height;
			const uint8_t* row = glyph_data + src_y * stride;
			for (size_t dx = 0; dx < target_width; ++dx) {
				size_t src_x = (dx * width_bits) / target_width;
				size_t byte_index = src_x >> 3;
				uint8_t mask = 0x80 >> (src_x & 7);				// MSB(!)
				if (row[byte_index] & mask) {
					int px = x + dx;
					int py = y + dy;
					if ((size_t)px < vm->width && (size_t)py < vm->height) gfx_draw_pixel(px, py, frg_r, frg_g, frg_b);
				}
			}
		}
	}
}
</syntaxhighlight>'''Note:''' this procedure will display a glyph whose bits are written in MSB format. If your glyph(s) are written in LSB format, then you need to replace <code>0x80 >> (src_x & 7)</code> with <code>1 << (src_x & 7)</code>

Now we can define a function for each glyph resolution, for example:<syntaxhighlight lang="c">
#include <gfx.h>

typedef struct _glyph8x8_t {
	int				index;          // character code
	uint8_t			data[8];        // glyph(8x8) lines
} glyph8x8_t;

extern const glyph8x8_t GFX_GLYPHS8X8[];
extern const size_t GFX_NUM_GLYPHS8X8;

const glyph8x8_t GLYPH_UNKNOWN8X8 = { .index = 0, .data = {
	0b00111100,
	0b11001110,
	0b11000111,
	0b00000111,
	0b00001110,
	0b00000000,
	0b00111000,
	0b00111000
}};

void gfx_draw_glyph8x8(
	int c,
	int x, int y, 
	uint8_t frg_r, uint8_t frg_g, uint8_t frg_b,
	size_t target_width, size_t target_height,
	uint8_t bkg_r, uint8_t bkg_g, uint8_t bkg_b,
	bool fill_bkg
) {
	const glyph8x8_t* glyph = 0;
	for (size_t i = 0; i < GFX_NUM_GLYPHS8X8; i++) {
		if (GFX_GLYPHS8X8[i].index == c) {
			glyph = (const glyph8x8_t*)&GFX_GLYPHS8X8[i];
			break;
		}
	}
	
	if (!glyph) glyph = &GLYPH_UNKNOWN8X8;
	gfx_draw_glyph(
	    x, y,
	    &glyph->data,
	    8,              // glyph width in bits
	    8,              // glyph height in bits
	    frg_r, frg_g, frg_b,
	    target_width, target_height,
	    bkg_r, bkg_g, bkg_b,
	    fill_bkg
	);
}
</syntaxhighlight>

==How to get fonts?==
There're several ways. You can have it in a file on your filesystem. You can hardcode it in an array. But sometimes 4k is so much that you cannot afford, and reading a file is not an option (like in a boot loader), in which case you'll have to read the one used by the card (to display text mode characters) from VGA RAM.
===Store it in an array===
Easiest way, but increases your code by 4k. There are several sources that provide the entire font in binary or source format so you do not need to manually write it out.
Example:<syntaxhighlight lang="c">
#include <stdint.h>

typedef struct _glyph8x8_t {
	int				index;          // character code
	uint8_t			data[8];        // glyph(8x8) lines
} glyph8x8_t;

glyph8x8_t GFX_GLYPHS8X8[] = {
	{ 0, {
		0b01111110,
		0b10000001,
		0b10011101,
		0b10100001,
		0b10100001,
		0b10011101,
		0b10000001,
		0b01111110,
	}},
	/*
	    ...
	*/
	{ 'A', {
		0b00111000,
		0b01101100,
		0b11000110,
		0b11111110,
		0b11000110,
		0b11000110,
		0b11000110,
		0b00000000,
	}},
	{ 'B', {
		0b11111100,
		0b01100110,
		0b01100110,
		0b01111100,
		0b01100110,
		0b01100110,
		0b11111100,
		0b00000000,
	}},
	{ 'C', {
		0b00111100,
		0b01100110,
		0b11000000,
		0b11000000,
		0b11000000,
		0b01100110,
		0b00111100,
		0b00000000,
	}},
	/*
	    ...
	*/
};

const size_t GFX_NUM_GLYPHS8X8 = sizeof(GFX_GLYPHS8X8) / sizeof(GFX_GLYPHS8X8[0]);
</syntaxhighlight>

===Store it in a file===
Most modular way. You can use different fonts if you like. Downside you'll need a working filesystem implementation. As for the file format, I'd suggest the aforementioned [[PC Screen Font]] (.psf/.psfu) or [[Scalable Screen Font]] (.sfn).

===Get the copy stored in the VGA BIOS===
It's a standard BIOS call (no need to check it's persistence). If you're still in real mode, it's quite easy to use.
<syntaxhighlight lang="asm">
		;in: es:di=4k buffer
		;out: buffer filled with font
		push			ds
		push			es
		;ask BIOS to return VGA bitmap fonts
		mov			ax, 1130h
		mov			bh, 6
		int			10h
		;copy charmap
		push			es
		pop			ds
		pop			es
		mov			si, bp
		mov			cx, 256*16/4
		rep			movsd
		pop			ds
</syntaxhighlight>

===Get from VGA RAM directly===
Maybe you're already in protected mode, so cannot access BIOS functions. In this case you can still get the bitmap by programming VGA registers. Be careful that the VGA always reserves space for 8x32 fonts so you will need to trim off the bottom 16 bytes of each character during the copy:
<syntaxhighlight lang="asm">
		;in: edi=4k buffer
		;out: buffer filled with font
		;clear even/odd mode
		mov			dx, 03ceh
		mov			ax, 5
		out			dx, ax
		;map VGA memory to 0A0000h
		mov			ax, 0406h
		out			dx, ax
		;set bitplane 2
		mov			dx, 03c4h
		mov			ax, 0402h
		out			dx, ax
		;clear even/odd mode (the other way, don't ask why)
		mov			ax, 0604h
		out			dx, ax
		;copy charmap
		mov			esi, 0A0000h
		mov			ecx, 256
		;copy 16 bytes to bitmap
@@:		movsd
		movsd
		movsd
		movsd
		;skip another 16 bytes
		add			esi, 16
		loop			@b
		;restore VGA state to normal operation
		mov			ax, 0302h
		out			dx, ax
		mov			ax, 0204h
		out			dx, ax
		mov			dx, 03ceh
		mov			ax, 1005h
		out			dx, ax
		mov			ax, 0E06h
		out			dx, ax
</syntaxhighlight>
It worth mentioning that it has to be done '''before''' you switch to VBE graphics mode, because VGA registers are usually not accessible afterwards. This means you won't be able to map the VGA card's font memory to screen memory, and you will read only garbage.

==Set VGA fonts==
If you're still in text mode and want the VGA card to draw different glyphs, you can set the VGA font. It's worthless in graphics mode (because characters are displayed by your code there, not by the card), I only wrote this section for completeness. Modifying the font bitmaps in VGA RAM isn't hard if you read carefully what's written so far. I'll left it to you as a homework.

===Set fonts via BIOS===
Hint: check Ralph Brown Interrupt list Int 10/AX=1110h.

===Set fonts directly===
Hint: use the same code as above, but swap source and destination for "movsd".

==Displaying a character==
And finally we came to the point where we can display a character. I'll assume you have a putpixel procedure ready.
We have to draw 8x16 pixels, one for every bit in the bitmap.
<syntaxhighlight lang="c">
//this is the bitmap font you've loaded
unsigned char *font;

void drawchar(unsigned char c, int x, int y, int fgcolor, int bgcolor)
{
	int cx,cy;
	int mask[8]={1,2,4,8,16,32,64,128};
	unsigned char *glyph=font+(int)c*16;

	for(cy=0;cy<16;cy++){
		for(cx=0;cx<8;cx++){
			putpixel(glyph[cy]&mask[cx]?fgcolor:bgcolor,x+cx,y+cy-12);
		}
	}
}
</syntaxhighlight>
The arguments are straightforward. You may wonder why to subtract 12 from y. It's for the baseline: you specify y coordinate as the bottom of the character, not counting the "piggy tail" in a glyph that goes down (like in "p","g","q" etc.). I other words it's the most bottom row of letter "A" that has a bit set.

Although it's mostly useful to erase the screen under the glyph, in some cases it could be bad (eg.: writing on a shiny gradiented button). So here's a slightly modificated version, that uses a transparent background.
<syntaxhighlight lang="c">
//this is the bitmap font you've loaded
unsigned char *font;

void drawchar_transparent(unsigned char c, int x, int y, int fgcolor)
{
	int cx,cy;
	int mask[8]={1,2,4,8,16,32,64,128};
	unsigned char *glyph=font+(int)c*16;

	for(cy=0;cy<16;cy++){
		for(cx=0;cx<8;cx++){
			if(glyph[cy]&mask[cx]) putpixel(fgcolor,x+cx,y+cy-12);
		}
	}
}
</syntaxhighlight>
As you can see, we have only foreground color this time, and the putpixel call has a condition: only invoked if the according bit in the bitmap is set.

Of course the code above will be excruciatingly slow (mostly due to doing one pixel at a time, and repeatedly recalculating the address for each pixel within the "putpixel()" function). For much better performance, the code above can be optimised to use boolean operations and a "mask lookup table" instead. For example (for an 8-bpp mode):

<syntaxhighlight lang="c">
//this is the bitmap font you've loaded
unsigned char *font;

void drawchar_8BPP(unsigned char c, int x, int y, int fgcolor, int bgcolor)
{
	void *dest;
	uint32_t *dest32;
	unsigned char *src;
	int row;
	uint32_t fgcolor32;
	uint32_t bgcolor32;

	fgcolor32 = fgcolor | (fgcolor << 8) | (fgcolor << 16) | (fgcolor << 24);
	bgcolor32 = bgcolor | (bgcolor << 8) | (bgcolor << 16) | (bgcolor << 24);
	src = font + c * 16;
	dest = videoBuffer + y * bytes_per_line + x;
	for(row = 0; row < 16; row++) {
		if(*src != 0) {
			mask_low = mask_table[*src][0];
			mask_high = mask_table[*src][1];
			dest32 = dest;
			dest32[0] = (bgcolor32 & ~mask_low) | (fgcolor32 & mask_low);
			dest32[1] = (bgcolor32 & ~mask_high) | (fgcolor32 & mask_high);
		}
		src++;
		dest += bytes_per_line;
	}
}


void drawchar_transparent_8BPP(unsigned char c, int x, int y, int fgcolor)
{
	void *dest;
	uint32_t *dest32;
	unsigned char *src;
	int row;
	uint32_t fgcolor32;

	fgcolor32 = fgcolor | (fgcolor << 8) | (fgcolor << 16) | (fgcolor << 24);
	src = font + c * 16;
	dest = videoBuffer + y * bytes_per_line + x;
	for(row = 0; row < 16; row++) {
		if(*src != 0) {
			mask_low = mask_table[*src][0];
			mask_high = mask_table[*src][1];
			dest32 = dest;
			dest32[0] = (dest[0] & ~mask_low) | (fgcolor32 & mask_low);
			dest32[1] = (dest[1] & ~mask_high) | (fgcolor32 & mask_high);
		}
		src++;
		dest += bytes_per_line;
	}
}
</syntaxhighlight>

In this case the address in display memory is only calculated once (rather than up to 128 times) and 8 pixels are done in parallel (which removes the inner loop completely).

The main downside for this approach is that you need a different function for each "bits per pixel", except that 15-bpp and 16-bpp can use the same code. For worst case (32-bpp) the lookup table costs 8 KiB. The lookup table for 32-bpp can be re-used for 24-bpp, and for 4-bpp no lookup table is needed at all. To support all standard bit depths that VBE is capable of; this gives a total of 5 versions of each "draw character" function (4-bpp, 8-bpp, 15-bpp and 16-bpp, 24-bpp, 32-bpp) and 3 lookup tables (8-bpp, 15-bpp and 16-bpp, 24-bpp and 32-bpp) which cost a combined total of 14 KiB of data if you use static tables (rather than dynamically generating the desired lookup table if/when needed).

Example of pixel drawing procedures for modes with different color depths:

*Indexed RGB (8bpp, mode #13h 320x200, color palette)
*RGB 555 (15bpp)
*RGB 565 (16 bpp)
*RGB 888 (24 bpp)
*ARGB 8888 (32 bpp, <code>A</code> - reserved)
<syntaxhighlight lang="c">
#include <gfx.h>

extern video_mode_t GFX_VIDEO_MODE;
extern uint8_t* GFX_BUFFER;                 // framebuffer
const color_t GFX_PALETTE_I8[256];          // color palette

typedef struct _color_t {
	uint8_t			r;
	uint8_t			g;
	uint8_t			b;
} color_t;

static inline uint32_t color_scale_component(uint8_t color_component, uint8_t bits) {
	if (bits == 8) return color_component;
	return (color_component * 255 + ((1 << bits) - 1) / 2) / ((1 << bits) - 1);
}

uint32_t color_scale_rgb(
	uint8_t r,
	uint8_t g,
	uint8_t b,
	uint8_t bits_red,
	uint8_t shift_red,
	uint8_t bits_green,
	uint8_t shift_green,
	uint8_t bits_blue,
	uint8_t shift_blue
) {
	uint32_t scaled_r = color_scale_component(r, bits_red) << shift_red;
	uint32_t scaled_g = color_scale_component(g, bits_green) << shift_green;
	uint32_t scaled_b = color_scale_component(b, bits_blue) << shift_blue;
	return scaled_r | scaled_g | scaled_b;
}

size_t color_find_nearset_indexed(
	uint8_t r, uint8_t g, uint8_t b,
	const color_t* palette,
	size_t num_colors_in_palette
) {
	size_t best_distance2 = (size_t)-1;
	size_t best_color_index = 0;
	for (size_t i = 0; i < num_colors_in_palette; i++) {
		int r_distance = r - palette[i].r;
		int g_distance = g - palette[i].g;
		int b_distance = b - palette[i].b;
		size_t distance2 = r_distance * r_distance + g_distance * g_distance + b_distance * b_distance;

		if (distance2 <= best_distance2) {
			best_distance2 = distance2;
			best_color_index = i;
		}
	}

	return best_color_index;
}

/**
 * Only for indexed video mode with 8 bits per pixel
 */
void gfx_draw_pixel_i8(int x, int y, uint8_t r, uint8_t g, uint8_t b) {
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	if (x < 0 || y < 0 || x >= (int)vm->width || y >= (int)vm->height) return;

	const size_t offset = y * vm->pitch + x;
	GFX_BUFFER[offset] = (uint8_t)color_find_nearset_indexed(
		r, g, b,
		GFX_PALETTE_I8,
		256
	);
}

/**
 * Only for non-index video mode with 15 or 16 bits per pixel (RGB)
 */
void gfx_draw_pixel555_565(int x, int y, uint8_t r, uint8_t g, uint8_t b) {
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	if (x < 0 || y < 0 || x >= (int)vm->width || y >= (int)vm->height) return;

	uint32_t pixel = color_scale_rgb(
		r, g, b,
		vm->bits_red, vm->shift_red,
		vm->bits_green, vm->shift_green,
		vm->bits_blue, vm->shift_blue
	);

	const size_t offset = y * (vm->pitch >> 1) + x;
	((uint16_t*)GFX_BUFFER)[offset] = (uint16_t)pixel;
}

/**
 * Only for non-index video mode with 24 bits per pixel (RGB)
 */
void gfx_draw_pixel888(int x, int y, uint8_t r, uint8_t g, uint8_t b) {
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	if (x < 0 || y < 0 || x >= (int)vm->width || y >= (int)vm->height) return;

	uint32_t pixel = color_scale_rgb(
		r, g, b,
		vm->bits_red, vm->shift_red,
		vm->bits_green, vm->shift_green,
		vm->bits_blue, vm->shift_blue
	);

	const size_t offset = y * vm->pitch + (x << 1) + x;
	GFX_BUFFER[offset] = pixel & 0xff;
	GFX_BUFFER[offset + 1] = (pixel >> 8) & 0xff;
	GFX_BUFFER[offset + 2] = (pixel >> 16) & 0xff;
}

/**
 * Only for non-index video mode with 32 bits per pixel (ARGB, A - reserved)
 */
void gfx_draw_pixel8888(int x, int y, uint8_t r, uint8_t g, uint8_t b) {
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	if (x < 0 || y < 0 || x >= (int)vm->width || y >= (int)vm->height) return;

	const size_t offset = y * vm->pitch + (x << 2);
	GFX_BUFFER[offset] = b;
	GFX_BUFFER[offset + 1] = g;
	GFX_BUFFER[offset + 2] = r;
	GFX_BUFFER[offset + 3] = 0;
}

// mode #13h color palette
const color_t GFX_PALETTE_I8[256] = {
	{0, 0, 0},{0, 0, 141},{0, 141, 0},{0, 141, 141},
	{141, 0, 0},{141, 0, 141},{141, 70, 0},{141, 141, 141},
	{70, 70, 70},{70, 70, 211},{70, 211, 70},{70, 211, 211},
	{211, 70, 70},{211, 70, 211},{211, 211, 70},{211, 211, 211},

	{0, 0, 0},{13, 13, 13},{26, 26, 26},{44, 44, 44},
	{57, 57, 57},{70, 70, 70},{84, 84, 84},{97, 97, 97},
	{114, 114, 114},{127, 127, 127},{141, 141, 141},{154, 154, 154},
	{167, 167, 167},{185, 185, 185},{198, 198, 198},{211, 211, 211},
	{0, 0, 211},{54, 0, 211},{108, 0, 211},{157, 0, 211},
	{211, 0, 211},{211, 0, 157},{211, 0, 108},{211, 0, 54},
	{211, 0, 0},{211, 54, 0},{211, 108, 0},{211, 157, 0},
	{211, 211, 0},{157, 211, 0},{108, 211, 0},{54, 211, 0},
	{0, 211, 0},{0, 211, 54},{0, 211, 108},{0, 211, 157},
	{0, 211, 211},{0, 157, 211},{0, 108, 211},{0, 54, 211},

	{108, 108, 211},{131, 108, 211},{157, 108, 211},{185, 108, 211},
	{211, 108, 211},{211, 108, 185},{211, 108, 157},{211, 108, 131},
	{211, 108, 108},{211, 131, 108},{211, 157, 108},{211, 185, 108},
	{211, 211, 108},{185, 211, 108},{157, 211, 108},{131, 211, 108},
	{108, 211, 108},{108, 211, 131},{108, 211, 157},{108, 211, 185},
	{108, 211, 211},{108, 185, 211},{108, 157, 211},{108, 131, 211},
	{154, 154, 211},{167, 154, 211},{185, 154, 211},{198, 154, 211},
	{211, 154, 211},{211, 154, 198},{211, 154, 185},{211, 154, 167},
	{211, 154, 154},{211, 167, 154},{211, 185, 154},{211, 198, 154},
	{211, 211, 154},{198, 211, 154},{185, 211, 154},{167, 211, 154},
	{154, 211, 154},{154, 211, 167},{154, 211, 185},{154, 211, 198},
	{154, 211, 211},{154, 198, 211},{154, 185, 211},{154, 167, 211},

	{0, 0, 94},{23, 0, 94},{47, 0, 94},{70, 0, 94},{94, 0, 94},{94, 0, 70},{94, 0, 47},{94, 0, 23},
	{94, 0, 0},{94, 23, 0},{94, 47, 0},{94, 70, 0},{94, 94, 0},{70, 94, 0},{47, 94, 0},{23, 94, 0},
	{0, 94, 0},{0, 94, 23},{0, 94, 47},{0, 94, 70},{0, 94, 94},{0, 70, 94},{0, 47, 94},{0, 23, 94},

	{47, 47, 94},{57, 47, 94},{70, 47, 94},{80, 47, 94},{94, 47, 94},{94, 47, 80},{94, 47, 70},{94, 47, 57},
	{94, 47, 47},{94, 57, 47},{94, 70, 47},{94, 80, 47},{94, 94, 47},{80, 94, 47},{70, 94, 47},{57, 94, 47},
	{47, 94, 47},{47, 94, 57},{47, 94, 70},{47, 94, 80},{47, 94, 94},{47, 80, 94},{47, 70, 94},{47, 57, 94},
	{67, 67, 94},{74, 67, 94},{80, 67, 94},{87, 67, 94},{94, 67, 94},{94, 67, 87},{94, 67, 80},{94, 67, 74},
	{94, 67, 67},{94, 74, 67},{94, 80, 67},{94, 87, 67},{94, 94, 67},{87, 94, 67},{80, 94, 67},{74, 94, 67},
	{67, 94, 67},{67, 94, 74},{67, 94, 80},{67, 94, 87},{67, 94, 94},{67, 87, 94},{67, 80, 94},{67, 74, 94},

	{0, 0, 54},{13, 0, 54},{26, 0, 54},{41, 0, 54},{54, 0, 54},{54, 0, 41},{54, 0, 26},{54, 0, 13},
	{54, 0, 0},{54, 13, 0},{54, 26, 0},{54, 41, 0},{54, 54, 0},{41, 54, 0},{26, 54, 0},{13, 54, 0},
	{0, 54, 0},{0, 54, 13},{0, 54, 26},{0, 54, 41},{0, 54, 54},{0, 41, 54},{0, 26, 54},{0, 13, 54},

	{26, 26, 54},{33, 26, 54},{41, 26, 54},{47, 26, 54},{54, 26, 54},{54, 26, 47},{54, 26, 41},{54, 26, 33},
	{54, 26, 26},{54, 33, 26},{54, 41, 26},{54, 47, 26},{54, 54, 26},{47, 54, 26},{41, 54, 26},{33, 54, 26},
	{26, 54, 26},{26, 54, 33},{26, 54, 41},{26, 54, 47},{26, 54, 54},{26, 47, 54},{26, 41, 54},{26, 33, 54},
	{37, 37, 54},{41, 37, 54},{44, 37, 54},{50, 37, 54},{54, 37, 54},{54, 37, 50},{54, 37, 44},{54, 37, 41},
	{54, 37, 37},{54, 41, 37},{54, 44, 37},{54, 50, 37},{54, 54, 37},{50, 54, 37},{44, 54, 37},{41, 54, 37},
	{37, 54, 37},{37, 54, 41},{37, 54, 44},{37, 54, 50},{37, 54, 54},{37, 50, 54},{37, 44, 54},{37, 41, 54},
	
	{0, 0, 0},{0, 0, 0},{0, 0, 0},{0, 0, 0},{0, 0, 0},{0, 0, 0},{0, 0, 0},{0, 0, 0},
};
</syntaxhighlight>Now you can implement functions for reading and copying pixels.

Like that:<syntaxhighlight lang="c">
#include <gfx.h>

extern video_mode_t GFX_VIDEO_MODE;
extern uint8_t* GFX_BUFFER;

void gfx_copy_rectangle555_565(int src_x, int src_y, int dst_x, int dst_y, size_t width, size_t height) {
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	if (src_x < 0) {
		width += src_x;
		src_x = 0;
	}

	if (src_y < 0) {
		height += src_y;
		src_y = 0;
	}

	if (dst_x < 0) {
		width += dst_x;
		src_x -= dst_x;
		dst_x = 0;
	}

	if (dst_y < 0) {
		height += dst_y;
		src_y -= dst_y;
		dst_y = 0;
	}

	if (src_x + width > vm->width) width = vm->width - src_x;
	if (dst_x + width > vm->width) width = vm->width - dst_x;
	if (src_y + height > vm->height) height = vm->height - src_y;
	if (dst_y + height > vm->height) height = vm->height - dst_y;

	if (!width || !height) return;

	int row_start, row_end, row_step;
	if (dst_y > src_y) {
		row_start = height - 1;
		row_end = -1;
		row_step = -1;
	} else {
		row_start = 0;
		row_end = height;
		row_step = 1;
	}

	for (int row = row_start; row != row_end; row += row_step) {
		uint16_t* src_line = (uint16_t*)(GFX_BUFFER + (src_y + row) * vm->pitch) + src_x;
		uint16_t* dst_line = (uint16_t*)(GFX_BUFFER + (dst_y + row) * vm->pitch) + dst_x;
		for (size_t col = 0; col < width; ++col) dst_line[col] = src_line[col];
	}
}

// ...

/**
 * Only for non-index video mode with 24 bits per pixel (RGB)
 */
void gfx_read_pixel888(int x, int y, uint8_t* r, uint8_t* g, uint8_t* b) {
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	uint8_t cr;
	uint8_t cg;
	uint8_t cb;
	if (x < 0 || y < 0 || x >= (int)vm->width || y >= (int)vm->height) cr = cg = cb = 0;
	else {
		const size_t offset = y * vm->pitch + (x << 1) + x;
		cb = GFX_BUFFER[offset];
		cg = GFX_BUFFER[offset + 1];
		cr = GFX_BUFFER[offset + 2];
	}

	if (r) *r = cr;
	if (g) *g = cg;
	if (b) *b = cb;
}

// ...
</syntaxhighlight>Then, in order not to suffer with so many functions, when initializing the screen/graphics driver, you can define the desired function as a pointer, for example:<syntaxhighlight lang="c">
#include <gfx.h>

video_mode_t GFX_VIDEO_MODE;
uint8_t* GFX_BUFFER;

extern void gfx_draw_pixel_i8(int x, int y, uint8_t r, uint8_t g, uint8_t b);
extern void gfx_draw_pixel555_565(int x, int y, uint8_t r, uint8_t g, uint8_t b);
extern void gfx_draw_pixel888(int x, int y, uint8_t r, uint8_t g, uint8_t b);
extern void gfx_draw_pixel8888(int x, int y, uint8_t r, uint8_t g, uint8_t b);
extern void gfx_draw_pixel_stub(int x, int y, uint8_t r, uint8_t g, uint8_t b);

extern void gfx_read_pixel_i8(int x, int y, uint8_t* r, uint8_t* g, uint8_t* b);
extern void gfx_read_pixel555_565(int x, int y, uint8_t* r, uint8_t* g, uint8_t* b);
extern void gfx_read_pixel888(int x, int y, uint8_t* r, uint8_t* g, uint8_t* b);
extern void gfx_read_pixel8888(int x, int y, uint8_t* r, uint8_t* g, uint8_t* b);
extern void gfx_read_pixel_stub(int x, int y, uint8_t* r, uint8_t* g, uint8_t* b);

extern void gfx_copy_rectangle_i8(int src_x, int src_y, int dst_x, int dst_y, size_t width, size_t height);
extern void gfx_copy_rectangle555_565(int src_x, int src_y, int dst_x, int dst_y, size_t width, size_t height);
extern void gfx_copy_rectangle888(int src_x, int src_y, int dst_x, int dst_y, size_t width, size_t height);
extern void gfx_copy_rectangle8888(int src_x, int src_y, int dst_x, int dst_y, size_t width, size_t height);
extern void gfx_copy_rectangle_stub(int src_x, int src_y, int dst_x, int dst_y, size_t width, size_t height);

typedef void (*pgfx_draw_pixel)(int x, int y, uint8_t r, uint8_t g, uint8_t b);
typedef void (*pgfx_read_pixel)(int x, int y, uint8_t* r, uint8_t* g, uint8_t* b);
typedef void (*pgfx_copy_rectangle)(int src_x, int src_y, int dst_x, int dst_y, size_t width, size_t height);

pgfx_draw_pixel gfx_draw_pixel = NULL;
pgfx_read_pixel gfx_read_pixel = NULL;
pgfx_copy_rectangle gfx_copy_rectangle = NULL;

void gfx_init(video_mode_t* video_mode) {
	GFX_VIDEO_MODE = *video_mode;
	GFX_BUFFER = (uint8_t*)GFX_VIDEO_MODE.framebuffer;
	
	const video_mode_t* vm = &GFX_VIDEO_MODE;
	if (vm->depth == 8) {
		gfx_draw_pixel = gfx_draw_pixel_i8;
		gfx_read_pixel = gfx_read_pixel_i8;
		gfx_copy_rectangle = gfx_copy_rectangle_i8;
	}
	else if (vm->depth == 15 || vm->depth == 16) {
		gfx_draw_pixel = gfx_draw_pixel555_565;
		gfx_read_pixel = gfx_read_pixel555_565;
		gfx_copy_rectangle = gfx_copy_rectangle555_565;
	}
	else if (vm->depth == 24) {
		gfx_draw_pixel = gfx_draw_pixel888;
		gfx_read_pixel = gfx_read_pixel888;
		gfx_copy_rectangle = gfx_copy_rectangle888;
	}
	else if (vm->depth == 32) {
		gfx_draw_pixel = gfx_draw_pixel8888;
		gfx_read_pixel = gfx_read_pixel8888;
		gfx_copy_rectangle = gfx_copy_rectangle8888;
	}
	else {
		/*
			*_stub functions do nothing, they are needed
			as placeholders if we have not defined a known video mode
		*/
		
		gfx_draw_pixel = gfx_draw_pixel_stub;
		gfx_read_pixel = gfx_read_pixel_stub;
		gfx_copy_rectangle = gfx_copy_rectangle_stub;
	}
}
</syntaxhighlight>Now you can simply use the gfx_draw_pixel pointer as a function (same for gfx_read_pixel, gfx_copy_rectangle)

==See Also==
*[[VGA Hardware]] - if you want to do it on your own
*[[PC Screen Font]] - wiki has a tutorial on how to display them
*[[Scalable Screen Font]] - comes with a small, free ANSI C rendering library
*[[TrueType Fonts]] - a very complex vector font format, partially proprietary

==External Links==
*[http://www.inp.nsk.su./~bolkhov/files/fonts/univga/ UNI-VGA] - A free Unicode VGA font (.bdf)
*[[squeak:projects/bdf2c/|bdf2c]] - .bdf font to C source converter.
*[https://github.com/K1tsun1x/LzPsfEditor.git LzPsfEditor] - "lazy" psf font editor (font can be saved as PSF1/PSF2(?), C array with/without character indexes)
*[https://github.com/K1tsun1x/LzPsfEditor/tree/master/LzPsfEditor/FontExamples LzPsfEditor/FontExamples] - .psf fonts from /usr/share/consolefonts (PSF1)

[[Category:VGA]]
[[Category:Video]]
[[Category:Fonts]]
````

<a id="w003093"></a>

## W003093 — Template:Video warning

Bron-ID: W003093
Namespace: Template (10)
Revisie: 12610 | Datum: 2012-02-16T13:37:18Z
Bron: https://wiki.osdev.org/Template:Video_warning
Revisie-URL: https://wiki.osdev.org/index.php?title=Template%3AVideo_warning&oldid=12610

````text
<center>
{|style="border: 1px solid #bfcfcf; padding: .0em .25em .0em; background-color: #fff0f0; text-align: center;"
|
<font color="black">'''WARNING: Improperly changing CRTC or hardware settings can be harmful to the video card and attached monitor.''' Configuring graphics hardware may be a rewarding process, and many have achieved their goals with success and have even tampered with them well beyond their original specifications. Fact remains that there are ''several'' known instances of monitors - CRT and LCD alike - burning out after being fed poor data. Similarly, the video card might lack similar safeguards against accidental misconfiguration. 

'''DISCLAIMER: The information provided might not be accurate, and using it is to be done entirely at your own risk'''. There have not been any reported mishaps in the entire history of OSDev.org, but in the odd chance you break something, we are [[OSDev_Wiki:Copyrights|not responsible]].</font>
|
|}
</center>
````

<a id="w003095"></a>

## W003095 — SSE2

Bron-ID: W003095
Namespace: Main (0)
Revisie: 12804 | Datum: 2012-02-22T20:27:03Z
Bron: https://wiki.osdev.org/SSE2
Revisie-URL: https://wiki.osdev.org/index.php?title=SSE2&oldid=12804
Doorverwijzing: SSE

````text
#REDIRECT [[SSE#SSE2]]
````

<a id="w003096"></a>

## W003096 — Template:Floats

Bron-ID: W003096
Namespace: Template (10)
Revisie: 20106 | Datum: 2017-01-06T15:48:45Z
Bron: https://wiki.osdev.org/Template:Floats
Revisie-URL: https://wiki.osdev.org/index.php?title=Template%3AFloats&oldid=20106

````text
{{SmallNavBox
| width:200px;
|Name=Real numbers, coprocessors and vector units
|Group0=Technical
|List0=<div>
[[Floating Point Number]]
</div>

|Group1=X86 implementations
|List1=<div>
[[FPU|X87 FPU]]<br>
[[MMX]]<br>
[[SSE]]<br>
[[AVX]]<br>
</div>}}
````

<a id="w003097"></a>

## W003097 — Floating Point Number

Bron-ID: W003097
Namespace: Main (0)
Revisie: 30995 | Datum: 2026-09-30T17:10:30Z
Bron: https://wiki.osdev.org/Floating_Point_Number
Revisie-URL: https://wiki.osdev.org/index.php?title=Floating_Point_Number&oldid=30995

````text
'''This page is about standard implementations and the concept. For platform information, please see the relevant page'''
{{Floats}}
==Introduction==

Floating point numbers are a way to represent [https://en.wikipedia.org/wiki/Real_number ''real numbers''] inside computer memory which (usually) operates with binary digits. As opposed to fixed point numbers which have a fixed number of digits before and after the [https://en.wikipedia.org/wiki/Decimal_mark decimal mark], floating point numbers ''can be considered'' to have a certain amount of [https://en.wikipedia.org/wiki/Significant_figures significant digits] or 'accurate leading numbers' that we consider to carry an accurate approximation to some value. ''Floating point numbers are inherently not a precise storage medium precisely because they store an approximation to a value and not the precise value itself'' This requires care when writing code both in low or high-level languages to avoid running into precision errors which may break programs.

Because floating point numbers have a different representation than integers, they can not be treated as ordinary integers with ordinary instructions. Luckily, modern processors come with a dedicated on-chip [[FPU]] (Floating Point Unit) co-processor that quickly performs floating point calculations in hardware. On x86 the FPU and it's instructions are named 'x87' because of historical reasons. Embedded devices may or may not come with an FPU, depending on the complexity and price range of these devices. Check the spec! (Before FPUs became an affordable upgrade for desktop computers, floating point emulation libraries would be either present or installable on computers. Sometimes these libraries even required manual installation by the end user!)

This article will explain the IEEE 754 standard for floating point number representation. This standard is extremely common, not x86-specific and has multiple 'precisions' or representation sizes which are all similar in how they work except for the number of bits used.

==Representation==
All floating point numbers are a variation on the theme of x = m * b^e, that is, they all save some kind of mantissa that is value limited to be between 1 and the base, and an exponent, and the whole number is formed by raising a constant base b to the exponent and then multiplying in the mantissa.

In most implementations, the base will be 2 or 10. But the latter is called "decimal float", and is a bit of an outlier. There are a lot of software implementations for it, but on hardware it was only implemented on the IBM POWER6 and newer, the IBM System z9 and newer, as well as the Fujitsu Sparc 64. However, most of these also maintain compatibility to "binary float" (that is what base 2 floating point is called), and almost all hardware with FP support will support binary float, including PCs.

Therefore the rest of this page will focus on IEEE 754 binary floating point.

===IEE 754===
This standard standardized the format of binary floating point numbers: All FP numbers are bit structures, with one sign bit in the highest place, then a collection exponent bits, and then the rest of the number being the mantissa. Since bits can only form unsigned integers, interpretation is necessary.

If all exponent bits are set, then this value is special. If the mantissa is zero, then this means the value is infinite, else the value is not-a-number (NaN). On platforms where this is important, the highest mantissa bit selects between quiet NaN and signaling NaN. Use of the latter results in an exception, but the PC hardware does not support this behavior.

Otherwise the exponent is saved as a biased integer. That is, we define a number, called the bias, which is all bits set, and one bit shorter than the exponent, and the exponent saved in the FP number is the actual exponent plus this bias. This allows saving negative values without two's complement or anything.

Since in binary float, the mantissa has to be between 1 and 2, the "1." leading the mantissa is implicit. The rest of the mantissa is the first bits behind the decimal point. Therefore, if the number is interpreted as integer, it has to be divided by 2 raised to the bit width of the mantissa. Then add 1. Only special case is, if the exponent is all 0 then the implicit integer part is 0 instead of 1. Such numbers are not in normal form, and are therefore called "subnormal".

====Original (1985)====
{| {{wikitable}}
|-
!level
!width
!range
!precision
!exponent width
!mantissa width
|-
|single precison
|32 bits
|±1.18x10^-38 to ±3.4x10^38
|approx 7 digits
|8 bits
|23 bits
|-
|double precison
|64 bits
|±2.23x10^-308 to ±1.8x10^308
|approx 15 digits
|11 bits
|52 bits
|-
|double extended precision
|79 bits
|±3.26x10^-4932 to ±1.19x10^4932
|approx 19 digits
|15 bits
|63 bits
|}

Note that the values for double extended precision are minimums. x87 implements this type as 80 bit data type, and adds an explicit integer bit as highest bit of the mantissa.
====2008====
{| {{wikitable}}
|-
!level
!width
!range
!precision
|-
|half precison
|16 bits
|±4.8x10^-4 to ±3.24x10^4
|approx 7 digits
|-
|quad precision
|128 bits
|±3.36x10^-4932 to ±1.19x10^4932
|approx 34 digits
|}
== Conversions ==
The code examples in the following sections will be valid C99, but not necessarily valid C++. C++ might require the use of <tt>memcpy()</tt>. It also assumes that FPU endianess equals CPU endianess. The examples use hexadecimal floating-point constants, which are features of C99 and C++17.
=== Integer conversion ===
It is occasionally necessary to convert integers to floating point numbers and back again. Some architectures have no hardware support for that. While soft-float methods could be used to directly create the floating-point representation of an integer, it is simpler, shorter, and faster to create the floating-point representation of some number that is connected to the input and calculate the correct output from there.

In the case of the conversion of an unsigned 32-bit integer into a double-precision number, we can see that the output format has a 52-bit significand. If x is the input, then the number 2^52 + x has as its representation x in the low word, and the high word of all bits zero and a fixed exponent part of 0x433 (which represents $2^52$). And from that we can calculate the correct output just be subtracting the offset. So in C, the idea can be expressed as:
<source lang="c">double utof(uint32_t x) {
  union {uint64_t i; double d;} u;
  u.i = x | ((uint64_t)0x433 << 52);
  return u.d - 0x1p52;
}</source>

For a signed 32-bit number, the input may be negative, but if the input is offset by 2^31, it will be nonnegative. Then after the conversion, that same offset has to be removed from the output number as well. The adding can in this case be expressed as an XOR instruction, since it only affects a single bit.
<source lang="c">double itof(int32_t x) {
  union {uint64_t i; double d;} u;
  u.i = (((uint32_t)x) ^ 0x80000000) | ((uint64_t)0x433 << 52);
  return u.d - 0x1.000008p52;
}</source>

In an unsigned 64-bit number, the same conversion can be done on the upper and lower half separately, the upper half getting an exponent of 84, which is 32 more than 52. Then the numbers can be added and their combined offsets removed. If the order of operations is correct, then no digits of the final number will be shifted out.
<source lang="c">double ulltof(uint64_t x) {
  union {uint64_t i; double d;} hi, lo;
  hi.i = (x >> 32) | ((uint64_t)0x453 << 52);
  lo.i = (x & 0xFFFFFFFF) | ((uint64_t)0x433 << 52);
  return hi.d - 0x1.00000001p84 + lo.d;
}</source>

Finally, for a signed 64-bit number, both ideas presented before combine. A signed 64-bit number can be sign as a multi-word number, comprised of two 32-bit numbers of which the upper word is signed, and the lower word unsigned. So it can be converted into a double-precision number like this:
<source lang="c">double lltof(int64_t x) {
  union {uint64_t i; double d;} hi, lo;
  hi.i = ((((uint64_t)x) >> 32) ^ 0x80000000) | ((uint64_t)0x453 << 52);
  lo.i = (x & 0xFFFFFFFF) | ((uint64_t)0x433 << 52);
  return hi.d - 0x1.00000801p84 + lo.d;
}</source>

== See Also ==

=== Articles ===
* [[FPU|x87 FPU]]
* [[MMX]]
* [[SSE]]

=== Threads ===
* [http://forum.osdev.org/viewtopic.php?f=13&p=239270 Float to String Idea] - also contains some good general information about floating-point numbers

[[Category:Stubs]]
[[Category:X86]]

=== External Links ===
* [http://www.h-schmidt.net/FloatConverter/IEEE754.html Handy online javascript applet to see how single precision IEEE 754 floats work]
* [https://standards.ieee.org/ieee/754/6210/ IEEE 754 spec]
````

<a id="w003098"></a>

## W003098 — SSE3

Bron-ID: W003098
Namespace: Main (0)
Revisie: 12805 | Datum: 2012-02-22T20:27:44Z
Bron: https://wiki.osdev.org/SSE3
Revisie-URL: https://wiki.osdev.org/index.php?title=SSE3&oldid=12805
Doorverwijzing: SSE

````text
#REDIRECT [[SSE#SSE3]]
````

<a id="w003099"></a>

## W003099 — SSE4

Bron-ID: W003099
Namespace: Main (0)
Revisie: 12806 | Datum: 2012-02-22T20:28:40Z
Bron: https://wiki.osdev.org/SSE4
Revisie-URL: https://wiki.osdev.org/index.php?title=SSE4&oldid=12806
Doorverwijzing: SSE

````text
#REDIRECT [[SSE#SSE4]]
````

<a id="w003100"></a>

## W003100 — MMX

Bron-ID: W003100
Namespace: Main (0)
Revisie: 29873 | Datum: 2026-01-12T03:39:52Z
Bron: https://wiki.osdev.org/MMX
Revisie-URL: https://wiki.osdev.org/index.php?title=MMX&oldid=29873

````text
{{Floats}}
{{stub}}
=Overview=
MMX is a SIMD technology (single instruction, multiple data) introduced by Intel on January 8, 1997 with their P5 "Pentium" processor line named "Pentium with MMX Technology". It has been superseded by [[SSE]] and now [[AVX]].

==Technical Details==

MMX is accessed using 8 CPU registers (MM0 to MM7). Each register is 64 bits wide and can be used to hold 64-bit integers or multiple smaller integers packed. One instruction can be applied to two 32-bit integers, four 16-bit integers, or 8 8-bit integers at once.

==Detection==

The bit for MMX can be found on CPUID page 1, in EDX bit 23.

= Current status =
MMX has been long made obsolete by the [[SSE]] and [[AVX]] SIMD extensions, however for compatibility modern x86 CPUs still support this instruction set.
````

<a id="w003101"></a>

## W003101 — VESA BIOS Extension/Accelerator Functions

Bron-ID: W003101
Namespace: Main (0)
Revisie: 28042 | Datum: 2023-07-09T18:59:21Z
Bron: https://wiki.osdev.org/VESA_BIOS_Extension/Accelerator_Functions
Revisie-URL: https://wiki.osdev.org/index.php?title=VESA_BIOS_Extension%2FAccelerator_Functions&oldid=28042

````text
{{Stub}}


VBE/AF or VESA BIOS Extension/Accelerator Functions is a standard defined  by Video Electronic Standard Association in 1996 to allow software to access the accelerator features present in most graphics hardware. Unfortunately, unlike VBE/Core, VBE/AF has never seen many implementations. Furthermore, most of those implementations were software-based (via DOS TSR programs). However, one might still be able to find some old video cards supporting VBE/AF.  The [https://shawnhargreaves.com/freebe/ FreeBE/AF] project provided free VBE/AF drivers for certain cards.

[[Category:Video]]
[[Category:Standards]]
````

<a id="w003102"></a>

## W003102 — Category talk:SSE

Bron-ID: W003102
Namespace: Category talk (15)
Revisie: 12668 | Datum: 2012-02-19T07:35:48Z
Bron: https://wiki.osdev.org/Category_talk:SSE
Revisie-URL: https://wiki.osdev.org/index.php?title=Category_talk%3ASSE&oldid=12668

````text
I propose merging the two articles in this category an the one on MMX into a single article called SIMD (x86). --[[User:Love4boobies|Love4boobies]] 01:35, 19 February 2012 (CST)
````

<a id="w003103"></a>

## W003103 — Category:Time

Bron-ID: W003103
Namespace: Category (14)
Revisie: 12672 | Datum: 2012-02-19T18:50:37Z
Bron: https://wiki.osdev.org/Category:Time
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3ATime&oldid=12672

````text
Time is an essential concept in your OS. How you represnet it is upt to you, but take a look at some ideas.
[[Category:OS theory]]
````

<a id="w003104"></a>

## W003104 — Category:Text UI

Bron-ID: W003104
Namespace: Category (14)
Revisie: 22821 | Datum: 2018-09-10T05:40:18Z
Bron: https://wiki.osdev.org/Category:Text_UI
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3AText_UI&oldid=22821

````text
This category is about text UI's (a.k.a Command Line Interface)
[[Category:OS theory]]
[[Category:UI]]
````

<a id="w003105"></a>

## W003105 — User talk:Turdus

Bron-ID: W003105
Namespace: User talk (3)
Revisie: 13214 | Datum: 2012-03-30T20:15:39Z
Bron: https://wiki.osdev.org/User_talk:Turdus
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3ATurdus&oldid=13214

````text
== 2 stage bootloader ==

Please, when you create a page that should so obviously be in the bootloaders category, place it in that category. A nice piece though. -- comment by [[User:Bellezzasolo|Bellezzasolo]] 19:19, 19 February 2012‎

:The sentiment was that this might belong on a project page of itself. The sentiment was ''not'' that you should flip the finger like that. I'd like to see a link to that bootloader popping up here in a couple of days. -- [[User:Solar|Solar]] 08:50, 30 March 2012 (CDT)
````

<a id="w003106"></a>

## W003106 — Category:Object Files

Bron-ID: W003106
Namespace: Category (14)
Revisie: 12690 | Datum: 2012-02-19T19:25:54Z
Bron: https://wiki.osdev.org/Category:Object_Files
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3AObject_Files&oldid=12690

````text
This is a category about object files

[[Category:Executable Formats]]
````

<a id="w003107"></a>

## W003107 — Category:ACPI

Bron-ID: W003107
Namespace: Category (14)
Revisie: 12696 | Datum: 2012-02-19T19:32:15Z
Bron: https://wiki.osdev.org/Category:ACPI
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3AACPI&oldid=12696

````text
ACPI is the current power management standard
[[Category:Power management]]
````

<a id="w003108"></a>

## W003108 — SSDT

Bron-ID: W003108
Namespace: Main (0)
Revisie: 28197 | Datum: 2023-07-10T17:51:46Z
Bron: https://wiki.osdev.org/SSDT
Revisie-URL: https://wiki.osdev.org/index.php?title=SSDT&oldid=28197

````text
{{ACPI}}

''This page is about the ACPI SSDT (Secondary System Descriptor Table)''
It contains additional AML to interact with devices.
==SSDT==
===Introduction===
{{stub}}
The SSDT is an ACPI decriptor table. It is encoded in AML in exactly the same way as the [[DSDT]]. It acts as a supplement to the DSDT.
==See Also==
===Articles===
*[[DSDT]]
*[[RSDT]]

[[Category:ACPI]]
[[Category:Stubs]]
````

<a id="w003110"></a>

## W003110 — Talk:Required Knowledge

Bron-ID: W003110
Namespace: Talk (1)
Revisie: 12756 | Datum: 2012-02-20T15:31:24Z
Bron: https://wiki.osdev.org/Talk:Required_Knowledge
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ARequired_Knowledge&oldid=12756

````text
Isn't the "RTFM" statement obscene? -- (by Ammubhave)

:[http://en.wikipedia.org/wiki/RTFM So what?] Besides, you might want to note that the exact definition of the "F" has been deliberately left out, so you might interpret it as an [http://en.wikipedia.org/wiki/RTFM#List_of_expurgated_expansions expurgated] version. -- [[User:Solar|Solar]] 09:31, 20 February 2012 (CST)
````

<a id="w003111"></a>

## W003111 — DSDT

Bron-ID: W003111
Namespace: Main (0)
Revisie: 30291 | Datum: 2026-03-16T19:00:48Z
Bron: https://wiki.osdev.org/DSDT
Revisie-URL: https://wiki.osdev.org/index.php?title=DSDT&oldid=30291

````text
{{ACPI}}

''This page is about the ACPI DSDT (Differentiated System Description Table)''
It describes devices (I/O Ports, IRQs, Memory Mappings, etc.).
==DSDT==
===Introduction===
{{stub}}
DSDT stands for ''Differentiated System Description Table''. It Is a major [[ACPI]] table and is used to describe what peripherals the machine has. Also holds information on PCI IRQ mappings and power management. For example when powering down by the OS, it should find the _S5 object which describes how to do that. It is pointed to by the [[FADT]].
<br />
<br />
As every ACPI table, it has header section and '''should''' be validated ([https://wiki.osdev.org/RSDT#Validating_the_RSDT ACPI table validation]).
===How hardware manufacturers generate it===
You can use an ASL (ACPI Source Language) compiler to generate DSDT AML (ACPI Machine Language) bytecode from a C-like language. To get an idea, take a glimpse on Bochs source:
* bios/acpi-dsdt.dsl for human readable source
* bios/acpi-dsdt.hex for hex dump of the bytecode output
For example here's the description of the [[RTC|Real Time Clock]]:
<syntaxhighlight lang="c">
	/* PIIX3 ISA bridge */
        Device (ISA) {
            Name (_ADR, 0x00010000)

            /* PIIX PCI to ISA irq remapping */
            OperationRegion (P40C, PCI_Config, 0x60, 0x04)

            /* Real-time clock */
            Device (RTC)
            {
                Name (_HID, EisaId ("PNP0B00"))
                Name (_CRS, ResourceTemplate ()
                {
                    IO (Decode16, 0x0070, 0x0070, 0x10, 0x02)
                    IRQNoFlags () {8}
                    IO (Decode16, 0x0072, 0x0072, 0x02, 0x06)
                })
            }
</syntaxhighlight>
and what's it became after compilation:
<pre>
    0x00,0xA4,0x00,0x5B,0x82,0x42,0x23,0x49,  /* 00000270    "...[.B#I" */
    0x53,0x41,0x5F,0x08,0x5F,0x41,0x44,0x52,  /* 00000278    "SA_._ADR" */
    0x0C,0x00,0x00,0x01,0x00,0x5B,0x80,0x50,  /* 00000280    ".....[.P" */
    0x34,0x30,0x43,0x02,0x0A,0x60,0x0A,0x04,  /* 00000288    "40C..`.." */
    0x5B,0x82,0x2D,0x52,0x54,0x43,0x5F,0x08,  /* 00000290    "[.-RTC_." */
    0x5F,0x48,0x49,0x44,0x0C,0x41,0xD0,0x0B,  /* 00000298    "_HID.A.." */
    0x00,0x08,0x5F,0x43,0x52,0x53,0x11,0x18,  /* 000002A0    ".._CRS.." */
    0x0A,0x15,0x47,0x01,0x70,0x00,0x70,0x00,  /* 000002A8    "..G.p.p." */
    0x10,0x02,0x22,0x00,0x01,0x47,0x01,0x72,  /* 000002B0    ".."..G.r" */
    0x00,0x72,0x00,0x02,0x06,0x79,0x00,0x5B,  /* 000002B8    ".r...y.[" */
    0x82,0x44,0x04,0x4B,0x42,0x44,0x5F,0x08,  /* 000002C0    ".D.KBD_." */
</pre>
Most likely you will never generate such a binary. But it helps if you know it's source form when you came to decode.

===Purpose of DSDT===
When your OS boots, it should parse the memory for [[ACPI]] tables. Then locate DSDT (and other tables as well, like [[SSDT]]), and decode it to get the list of installed devices. If you have that list, it's rather easy to load [[Device_Driver_Interfaces|device driver]] for each.

Also note that there are buggy tables, so you should always keep the possibility to load DSDT data from a user provided file instead. This file could be located in your [[initrd|initial ramdisk]], loaded with your kernel along on boot. That would solve the chicken-egg problem of loading the DSDT file from a device that's IO addresses are defined in the DSDT.

==See Also==
===Articles===
*[[FADT]]
*[[ACPI]]
*[[Shutdown]]
*[[AML]]

===External Links===
*[http://www.acpica.org/documentation/ ACPICA documentation] offical documentation
*[http://www.acpica.org/downloads/ ACPI tools] like iasl compiler and acpixtract, source also available
 
[[Category:Stubs]]
[[Category:ACPI]]
````

<a id="w003112"></a>

## W003112 — File talk:Difficulty 2.png

Bron-ID: W003112
Namespace: File talk (7)
Revisie: 12798 | Datum: 2012-02-22T19:35:19Z
Bron: https://wiki.osdev.org/File_talk:Difficulty_2.png
Revisie-URL: https://wiki.osdev.org/index.php?title=File_talk%3ADifficulty_2.png&oldid=12798

````text
I prefer the previous version - [[User:Bellezzasolo|Bellezzasolo]] (Please sign your messages with ~ ~ ~ ~)

I don't. There's nothing prohibitive in green. - [[User:Combuster|Combuster]] 13:35, 22 February 2012 (CST)
````

<a id="w003114"></a>

## W003114 — Floats

Bron-ID: W003114
Namespace: Main (0)
Revisie: 12808 | Datum: 2012-02-22T20:30:24Z
Bron: https://wiki.osdev.org/Floats
Revisie-URL: https://wiki.osdev.org/index.php?title=Floats&oldid=12808
Doorverwijzing: Floating Point Number

````text
#REDIRECT [[Floating Point Number]]
````

<a id="w003115"></a>

## W003115 — Talk:Print Functions

Bron-ID: W003115
Namespace: Talk (1)
Revisie: 12814 | Datum: 2012-02-23T09:16:48Z
Bron: https://wiki.osdev.org/Talk:Print_Functions
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3APrint_Functions&oldid=12814

````text
== Bad Style... ==

Apparently, you haven't really understood the point of my criticism over at [[Printing to Screen]]. Putting it in a separate page doesn't help. I am sorry for being so blunt, but the quality of your source simply does not satisfy as tutorial / example code. It's undercommented. It has lots of unwieldly constructs (<tt>char null = '\0'</tt>???). Functions named ''almost'' like standard ones that aren't (<tt>Puts()</tt> and the lack of a newline). Global, externally visible variables and '''goto?''' I mean, really? Calling undefined functions (<tt>disable()</tt> / <tt>enable()</tt>). I'd probably find more if I cared to look further. That's lots of red ink for 100-something lines of code, and certainly too much for this to reside in our Wiki for others to copy & paste, IMNSHO. -- [[User:Solar|Solar]] 02:54, 23 February 2012 (CST)

:Plus, the overall gist of this Wiki (and the forum) is to '''not''' provide blocks of code to copy & paste, but to give the information necessary to do it ''yourself''. For example, the information that 0xb8000 is the beginning of video memory is eligible. The information that the first byte is the ASCII code and the second byte is the color is eligible. The information which value in the color byte corresponds to which color is eligible. Links to existing implementations are eligible. Posting code for <tt>putc()</tt>, <tt>puts()</tt> and <tt>printf()</tt> is ''not'' eligible. -- [[User:Solar|Solar]] 03:16, 23 February 2012 (CST)
````

<a id="w003116"></a>

## W003116 — Talk:Floating Point Number

Bron-ID: W003116
Namespace: Talk (1)
Revisie: 27469 | Datum: 2022-10-21T22:56:22Z
Bron: https://wiki.osdev.org/Talk:Floating_Point_Number
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AFloating_Point_Number&oldid=27469

````text
Erm... what's the point of this article, really? We have [[FPU]] as well as [[SSE]], and I would label knowledge about [http://en.wikipedia.org/wiki/IEEE_754-2008 IEEE-754] as [[Required Knowledge]]...? -- [[User:Solar|Solar]] 09:17, 23 February 2012 (CST)

The point is that it provides platform independent information on the subject. It is more a techincal resoruce than an implementation.
It also provides a base page for the floats template
--[[User:Bellezzasolo|Bellezzasolo]] 07:11, 27 February 2012 (CST)

== Floating point is OKAY to use in kernel ==

I don't know why people say it is not okay to use floating point in kernel, it is totally fine as long as you setup the floating point units correctly; article should make it succintly clear -[[User:Wxwisiasdf|Wxwisiasdf]] 17:56, 21 October 2022 (CDT)
````

<a id="w003117"></a>

## W003117 — Talk:MMX

Bron-ID: W003117
Namespace: Talk (1)
Revisie: 12821 | Datum: 2012-02-23T15:33:57Z
Bron: https://wiki.osdev.org/Talk:MMX
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3AMMX&oldid=12821

````text
== Factuality. ==

MMX predates 3DNow!. Since discontinuation of 3DNow! has been announced, I am not certain we should mention it at all... -- [[User:Solar|Solar]] 09:33, 23 February 2012 (CST)
````

<a id="w003118"></a>

## W003118 — ATA PIO

Bron-ID: W003118
Namespace: Main (0)
Revisie: 12829 | Datum: 2012-02-25T08:05:22Z
Bron: https://wiki.osdev.org/ATA_PIO
Revisie-URL: https://wiki.osdev.org/index.php?title=ATA_PIO&oldid=12829
Doorverwijzing: ATA PIO Mode

````text
#REDIRECT [[ATA PIO Mode]]
````

<a id="w003120"></a>

## W003120 — Definitions

Bron-ID: W003120
Namespace: Main (0)
Revisie: 12849 | Datum: 2012-02-28T10:35:01Z
Bron: https://wiki.osdev.org/Definitions
Revisie-URL: https://wiki.osdev.org/index.php?title=Definitions&oldid=12849
Doorverwijzing: Chip Numbers, Acronyms and Things

````text
#REDIRECT [[Chip_Numbers,_Acronyms_and_Things]]
````

<a id="w003121"></a>

## W003121 — Open Watcom

Bron-ID: W003121
Namespace: Main (0)
Revisie: 12868 | Datum: 2012-03-01T15:00:36Z
Bron: https://wiki.osdev.org/Open_Watcom
Revisie-URL: https://wiki.osdev.org/index.php?title=Open_Watcom&oldid=12868
Doorverwijzing: Watcom

````text
#REDIRECT [[Watcom]]
````

<a id="w003122"></a>

## W003122 — Volume Boot Record

Bron-ID: W003122
Namespace: Main (0)
Revisie: 18540 | Datum: 2015-11-13T12:17:44Z
Bron: https://wiki.osdev.org/Volume_Boot_Record
Revisie-URL: https://wiki.osdev.org/index.php?title=Volume_Boot_Record&oldid=18540

````text
==VBR==
===Introduction===
A '''Volume Boot Record''' ('''VBR''') is the first sector of a partition (unlike [[MBR]] which is the first sector of a hard disk). A VBR (just like a MBR) also contains some code and data, but it's far less standard. Instead of a [[Partition Table]] it usually holds some file system information, like the [[FAT#BPB_.28BIOS_Parameter_Block.29 | BIOS Parameter Block]] (although it's not needed nowadays, many OS's have kept it for compatibility). The code is always OS specific, but in common all versions function the same: locate the kernel on the partition, load and execute it. A really good example of a VBR is the original ''DOS bootsector'', which knew [[FAT]] and loaded IO.SYS and MSDOS.SYS from the root directory.

===Implementations===
This is file system specific, but the usual is a JMP followed by FS info.

==See also==
===Booting===
*[[MBR]]
* [[Boot Sequence]]

[[Category:Bootloaders]]
[[de:Bootsektor]]
````

<a id="w003124"></a>

## W003124 — User:Bellezzasolo/Old talk

Bron-ID: W003124
Namespace: User (2)
Revisie: 12899 | Datum: 2012-03-05T13:13:13Z
Bron: https://wiki.osdev.org/User:Bellezzasolo/Old_talk
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ABellezzasolo%2FOld_talk&oldid=12899

````text
==Talk==
If you want to talk to me, go here: [[User talk:Bellezzasolo]]

==My Old discussions==
Here are old discussions relegated from my talk page
===IDT problems===
As I wrote on the IDT Problems talk page, I don't think this is the right place to discuss "personal" problems, and you'd better post your questions on the forum. Anyway. I think your code has two problems. First, I can't see any setvect call. You wrote the function but is it actually called somewhere? Second you put #pragma pack and pop around the IDT_register and IDT variable instantiations, while you have to put it around the class definitions like:
<source lang="cpp">
 #pragma pack(push, 1)
 class IDT_entry
 {
     // blah blah blah
 };
 #pragma pack(pop)
</source>

You put size asserts in the installIDT function "if(sizeof(IDT_reg) != 6) ......" but even if it actually does Puts("Bad IDT reg\n"); you wont actually see that, as you system will reboot before your eyes are able to catch it. I suggest you to write the asserts like this:
<source lang="cpp">
 if(sizeof(IDT_reg) != 6)
 {
     Puts("Bad IDT reg\n");
     Halt();
 }
</source>

Where Halt is an infinite loop or a "cli; hlt" so that you can actually see the message being put.



Thankyou for your help. I shall place open problems on the forum and solved problems on the wiki page, where people may find it of benefit, with a link to the forum. As for your questions:
<source lang="cpp">
setvect(0, &handlerDefault); //through to 0x13
</source>
This is in HAL.cpp.

Anyway, thankyou for your time. I shal put this into practice ASAP

--[[User:Bellezzasolo|Bellezzasolo]] 07:12, 6 February 2012 (CST)

Update: I am still having trouble. The same error message.

Update: I aligned my GDT like this and it worked. I now have an IRQ driven OS

==See also==
===Me===
*[[User:Bellezzasolo]]
*[[User talk:Bellezzasolo]]
===Related articles===
*[[IDT problems]]
````

<a id="w003126"></a>

## W003126 — GPT

Bron-ID: W003126
Namespace: Main (0)
Revisie: 27892 | Datum: 2023-07-09T04:40:45Z
Bron: https://wiki.osdev.org/GPT
Revisie-URL: https://wiki.osdev.org/index.php?title=GPT&oldid=27892

````text
GPT stands for GUID Partition Table. It is made to replace [[Partition Table|MBR partitioning]].
== Layout ==

A GPT partitioned media looks like this:

{| {{wikitable}}
|LBA 0||Protective Master Boot Record (PMBR). Holds a partition pointing to GPT to avoid accidental overwrite by old programs.
|-
|LBA 1||partition header, can be identified by 8 bytes magic "EFI PART" (45h 46h 49h 20h 50h 41h 52h 54h)
|-
|LBA 2..33||partition table entries
|-
| colspan="2" | ...data on disk...
|-
|LBA -33..-2||mirror of partition table
|-
|LBA -1||mirror of partition header on last addressable sector
|}

=== LBA 0: Protective Master Boot Record ===

This is kept untouched for backward compatibility. The UEFI specification requires that the PMBR partition table contain one partition record, with the other three partition records set to zero. The partition record should be defined as follows:

{| {{wikitable}}
|'''Offset'''||'''Length (bytes)'''||'''Description'''||'''Value'''
|-
|0x0||1||Boot Indicator||Set to 0x00 to indicate a non-bootable partition.
|-
|0x1||3||Starting CHS||Set to 0x000200, corresponding to the Starting LBA field.
|-
|0x4||1||OS Type||Set to 0xEE (GPT Protective)
|-
|0x5||3||Ending CHS||Set to the CHS address of the last logical block on the disk. Set to 0xFFFFFF if the value cannot be represented in this field.
|-
|0x8||4||Starting LBA||Set to 0x00000001 (LBA of GPT Partition Header)
|-
|0xC||4||Ending LBA||Set to the size in logical blocks of the disk, minus one. Set to 0xFFFFFFFF if the size of the disk is too large to be represented in this field.
|}

The PMBR will always exist if the drive contains a GPT, as it is required in order to maintain compatibility with tools expecting an MBR partition table. It's also worth noting that UEFI firmware implementations are also required to parse legacy MBR partition tables in the event that the drive does not contain a GPT.

=== LBA 1: Partition Table Header ===

Right after the first sector, there's a special sector to identify GPT. This sector is repeated in the last sector of the media (pointed by the field at 0x20).

{| {{wikitable}}
|'''Offset'''||'''Length (bytes)'''||'''Description'''
|-
|0x0||8||Signature, can be identified by 8 bytes magic "EFI PART" (45h 46h 49h 20h 50h 41h 52h 54h)
|-
|0x8||4||GPT Revision
|-
|0xC||4||Header size
|-
|0x10||4||CRC32 checksum of the GPT header (0x0 to 0x5c)
|-
|0x14||4||Reserved
|-
|0x18||8||The LBA containing this header
|-
|0x20||8||The LBA of the alternate GPT header
|-
|0x28||8||The first usable block that can be contained in a GPT entry
|-
|0x30||8||The last usable block that can be contained in a GPT entry
|-
|0x38||16||GUID of the disk
|-
|0x48||8||Starting LBA of the GUID Partition Entry array
|-
|0x50||4||Number of Partition Entries
|-
|0x54||4||Size (in bytes) of each entry in the Partition Entry array - must be a value of 128×2ⁿ where n ≥ 0 (in the past, multiples of 8 were acceptable)
|-
|0x58||4||CRC32 of the Partition Entry array.
|-
|0x5C||'''blocksize'''-0x5C||Reserved (should be zeroed)
|}
The Partition Entry array can contain unused entries -- that is, the GUID value is set to zero. For the purposes of the GPT header, these should be counted when considering the Number of Partition Entries field, and should also be taken into account when calculating the CRC32 of the entire array. There should be no more entries in the array, unused or otherwise, than are indicated by this field.

For the checksums in the header, the CCITT32 ANSI CRC method is used, the one with the polynomial 0x04c11db7 (same as in gzip, and different to the Castagnoli CRC32 that hardware accelerated CRC instructions calculate). The header checksum field at 0x10 is zeroed during calculation and the reserved data are not included.

=== LBA 2: Partition Entries ===

Usually after the EFI header sector, comes the table itself, however this could be defined in a GPT header field at 0x48 otherwise. For compatibility it is recommended to use LBA 2. The table is repeated at the end of the media before the alternate GPT header sector.

Each entry in the table looks like this:
{| {{wikitable}}
|'''Offset'''||'''Length (bytes)'''||'''Description'''
|-
|0x0||16||Partition Type GUID (zero means unused entry)
|-
|0x10||16||Unique Partition GUID
|-
|0x20||8||Starting LBA
|-
|0x28||8||Ending LBA
|-
|0x30||8||Attributes
|-
|0x38||72||Partition Name
|}

Partition type has no central registry, but with 16 bytes it is unlikely that there'll ever be a collision. You can find types for OSes on their corresponding corporation's website (for MacOSX see Apple; for Windows see Microsoft etc.)

Attributes is a bit set. Bit 0 (attrib & 1) means that the partition is required by the firmware and should not be touched. [[EFI System Partition]] would be a good example, however that's always explicitly assumed to have this bit set. Bit 2 (attrib & 2) means that the partition contains necessary files to boot an operating system (defined as EFI_PART_USED_BY_OS). This is somewhat similar to 0x80 boot flag for MBR partitions, but not entirely.

Name is UNICODE16-LE encoded, meaning it can only store the UNICODE Bilingual Plane (code points 32 to 65535), and each character consumes 2 bytes. However the EFI spec defines name length as 72 bytes (36 characters), you should never hard-code this into your application. Always use (Partition Entry Size in header at 0x54) - 0x38 instead.

== Utilities ==
The following utilities can handle GPT:
* [http://www.gnu.org/software/parted/manual/parted.html parted], [http://linux.die.net/man/8/gparted gparted], [http://www.rodsbooks.com/gdisk/ gdisk] on Linux
* [https://www.unix.com/man-page/OSX/8/diskutil/ diskutil] on MacOSX
* [http://technet.microsoft.com/en-us/library/bb490893.aspx diskpart] on Windows (Vista and upwards)
* [http://www.freebsd.org/cgi/man.cgi?query=gpt&manpath=FreeBSD+7.1-RELEASE gpt] on MacOSX and BSDs.

== Boot loaders ==
[[UEFI|EFI]] firmware is capable of booting from a specific GPT partition, [[EFI System Partition]] which is basically a FAT32 partition. It should contain a slightly modified [[EFI#Binary_Format|PE-executable]], like [http://elilo.sourceforge.net ELILO].  On old machines with legacy BIOS only you can use [[GRUB]], or you can write a custom [[Rolling_Your_Own_Bootloader|boot code]].

[[Limine]] fully supports GPT both when using UEFI and when using BIOS. Furthermore, unlike GRUB, when using BIOS, it supports embedding itself into the GPT structures as to make an additional reserved partition unnecessary (but an can be optionally configured to use one anyways).

[[BOOTBOOT]] by default boots your kernel from [[EFI System Partition]]. On UEFI machines it does that natively, and on legacy BIOS systems and other platforms (ARM for example) it interprets GPT and ESP on its own.

== See Also ==
=== Articles ===
* [[UEFI]]
* [[EFI System Partition]]

=== External Links ===
* [http://www.intel.com/technology/efi/|Intel EFI specifications et al.]
* [http://msdn.microsoft.com/en-us/windows/hardware/gg463524.aspx GPT on MSDN]
* [http://developer.apple.com/library/mac/#technotes/tn2166/_index.html GPT on Apple Developer]
* [http://www.ibm.com/developerworks/linux/library/l-gpt/ GPT on IBM developerWorks]
* [[wikipedia:GUID_Partition_Table|Wikipedia: GUID Partition Table]]
* [[wikipedia:BIOS_Boot_partition|Wikipedia: BIOS Boot partition]]

[[Category:Disks]]
[[Category:UEFI]]
[[Category:Firmware]]
````

<a id="w003127"></a>

## W003127 — APIC Timer

Bron-ID: W003127
Namespace: Main (0)
Revisie: 28146 | Datum: 2023-07-10T14:11:19Z
Bron: https://wiki.osdev.org/APIC_Timer
Revisie-URL: https://wiki.osdev.org/index.php?title=APIC_Timer&oldid=28146

````text
The great benefit of the Local [[APIC]] timer is that it is hardwired to each CPU core, unlike the [[PIT|Programmable Interval Timer]] which is a separate circuit. Because of this, there is no need for any resource management, which makes things easier. The downside is that it's oscillating at (one of) the CPU's frequencies, which varies from machine to machine, while the PIT uses a standard frequency (1,193,182 Hz). To make use of it, you have to know how many interrupts/sec it's capable of.

== APIC Timer Modes ==

The timer has 2 or 3 modes. The first 2 modes (periodic and one-shot) are supported by all local APICs. The third mode (TSC-Deadline mode) is an extension that is only supported on recent CPUs.

=== Periodic Mode ===

For periodic mode, software sets a "initial count" and the local APIC uses it for a "current count". The local APIC decrements the current count until it reaches zero, then generates a timer IRQ and resets the current count to the initial count and begins decrementing the current count again. In this way the local APIC generates IRQs at a fixed rate depending on the initial count. The current count is decremented at a rate that depends on the CPU's external frequency ("bus frequency") divided by the value in the local APIC's "Divide Configuration Register".

For example, for a 2.4 GHz CPU with an external/bus frequency of 800 MHz, if the Divide Configuration Register is set to "divide by 4" and the initial count is set to 123456; then the local APIC timer would decrement the count at a rate of 200 MHz and generate a timer IRQ every 617.28 us, giving a rate of IRQs of 1620.01 Hz.

=== One-Shot Mode ===

For one-shot mode, the local APIC decrements the current count (and generates a timer IRQ when the count reaches zero) in the same way as in periodic mode; however it doesn't reset the current count to the initial count when the current count reaches zero. Instead, software has to set a new count each time if it wants more timer IRQs.

The advantage of this mode is that software can have precise control over when timer IRQs occur. For example, during task switches an OS could set the count to a value that depends on the new task's priority (so that some tasks run for a small amount of time and other tasks run for a larger amount of time), and there wouldn't be any unwanted IRQs. Some OSs use this approach to implement a generic high precision timer service, where the local APIC count is set to a value that depends on which event will happen soonest. For example, if the currently running task switch should be pre-empted in 1234 nanoseconds, a sleeping task needs to wake up in 333 nanoseconds and alarm signal has to be sent in 44444 nanoseconds, then the timer's count would be set to 333 nanoseconds (the earliest delay needed) and when the the timer IRQ occurs the OS knows that there's 901 nanoseconds remaining before the current task should be pre-empted and 441111 nanoseconds until the alarm signal needs to be sent (and would set the count to 901 nanoseconds for the next timer IRQ).

The disadvantages are that it's harder to track real-time with one-shot mode and special care needs to be taken to avoid race conditions; especially if a new count is set before the old count expires.

=== TSC-Deadline mode ===

TSC-Deadline mode is very different to the other 2 modes. Instead of using the CPU's external/bus frequency to decrement a count, software sets a "deadline" and the local APIC generates a timer IRQ when the value of the CPU's time stamp counter is greater than or equal to the deadline.

Despite these differences, software would/could use it in the same way that one-shot mode would be used. The advantages (compared to one-shot mode) are that you get higher precision (because the CPU's time stamp counter runs at the CPU's (nominal) internal frequency rather than the CPU's external/bus frequency), and it's easier to avoid/handle race conditions.

== Enabling APIC Timer ==

Before enabling the local APIC timer, you should setup the rest of the local APIC. This includes:

* Determine the local APIC's physical address (via. ACPI tables or MultiProcessor Specification tables)
* Specify a spurious interrupt and software enable the APIC
* Make sure the TPR (Task Priority Register) is set (so it won't block/postpone lower priority IRQs)

Once that's done:

* Set the local APIC timer's divide configuration register
* Configure the local APIC timer's interrupt vector and unmask the timer's IRQ
* Set the local APIC timer's initial count

Note: It's recommended to follow the order given above (especially setting the local APIC timer's initial count last). Doing things in a different order (e.g. setting the initial count, then enabling the timer) can lead to problems on some (real or virtual) machines (e.g. everything seems right and counter is decreasing, but IRQ is never sent).

== Initializing ==
''Please note that this is the recommended way of determining the frequency of the APIC timer.''

'''NOTE:''' According to Intel's documentation for IA-32 (x86) and Intel 64 (x86_64), APIC timer's frequency is equal to the bus' frequency '''OR''' the core crystal's frequency divided by the chosen frequency divider. The bus' and the core crystal's frequency can be found in the [[CPUID|CPUID]] functions [https://sandpile.org/x86/cpuid.htm#level_0000_0015h 0x15] and [https://sandpile.org/x86/cpuid.htm#level_0000_0016h 0x16], respectively. Through CPUID.0x15 can also be determined the TSC frequency. The frequency of the APIC timer depends on whether the system is using local APIC or ''discrete'' APIC ([https://en.wikipedia.org/wiki/Advanced_Programmable_Interrupt_Controller 82489DX]). When the local APIC is built in core's crystal, the APIC timer is using core's frequency. Otherwise, it is using the bus frequency.


There are several ways to do this, but all of them use a different, CPU bus frequency independent clock source to do that. Examples: [[RTC|Real Time Clock]], [[TSC|TimeStamp Counter]], PIT or even polling [[CMOS#Getting_Current_Date_and_Time_from_RTC|CMOS registers]]. In this tutorial we will use the good old PIT, as it's the easiest. Steps that need to be done:
* Reset APIC to a well known state
* Enable APIC timer
* Reset APIC timer counter
* Wait a specific amount of time measured by a different clock
* Get number of ticks from APIC timer counter
* Adjust it to a second
* Divide it by the quantum of your choice (results X)
* Make the APIC timer fire an interrupt at every X ticks

The APIC timer can be set to make a tick (decrease counter) at a given frequency, which is called "divide value". This means you have to multiply APIC timer counter ticks by this divide value to get the true CPU bus frequency. You could use a value of 1 (ticks on every bus cycle) up to 128 (ticks on every 128th cycle). See Intel manual vol3A Chapter 9.5.4 for details. Note that according to my tests, Bochs seems not to handle divide value of 1 properly, so I will use 16.

=== Prerequisites ===
Before we start, let's define some constant and functions.
<source lang="asm">
apic		= the linear address where you have mapped the APIC registers

APIC_APICID	= 20h
APIC_APICVER	= 30h
APIC_TASKPRIOR	= 80h
APIC_EOI	= 0B0h
APIC_LDR	= 0D0h
APIC_DFR	= 0E0h
APIC_SPURIOUS	= 0F0h
APIC_ESR	= 280h
APIC_ICRL	= 300h
APIC_ICRH	= 310h
APIC_LVT_TMR	= 320h
APIC_LVT_PERF	= 340h
APIC_LVT_LINT0	= 350h
APIC_LVT_LINT1	= 360h
APIC_LVT_ERR	= 370h
APIC_TMRINITCNT	= 380h
APIC_TMRCURRCNT	= 390h
APIC_TMRDIV	= 3E0h
APIC_LAST	= 38Fh
APIC_DISABLE	= 10000h
APIC_SW_ENABLE	= 100h
APIC_CPUFOCUS	= 200h
APIC_NMI	= (4<<8)
TMR_PERIODIC	= 20000h
TMR_BASEDIV	= (1<<20)

		;Interrupt Service Routines
isr_dummytmr:	mov			dword [apic+APIC_EOI], 0
		iret
isr_spurious:	iret
		;function to set a specific interrupt gate in IDT
		;al=interrupt
		;ebx=isr entry point
writegate:	...
		ret
</source>
I will also assume that you have a working [[IDT]], and you have a function to write a gate for a specific interrupt: writegate(intnumber,israddress).
Furthermore, to make things simple, I'll assume that you did not change the default interrupt mapping found in almost every tutorial:
* interrupt 0-31: exceptions
* interrupt 32: timer, IRQ0
* interrupt 39: spurious irq, IRQ7
If you've already changed this, modify accordingly.


=== Example code in ASM ===
Here's a possible way to initialize APIC timer in fasm syntax assembly:
<source lang="asm">
		;you should read MSR, get APIC base and map to "apic"
		;you should have used lidt properly

		;set up isrs
		mov			al, 32
		mov			ebx, isr_dummytmr
		call			writegate
		mov			al, 39
		mov			ebx, isr_spurious
		call			writegate

		;initialize LAPIC to a well known state
		mov			dword [apic+APIC_DFR], 0FFFFFFFFh
		mov			eax, dword [apic+APIC_LDR]
		and			eax, 00FFFFFFh
		or			al, 1
		mov			dword [apic+APIC_LDR], eax
		mov			dword [apic+APIC_LVT_TMR], APIC_DISABLE
		mov			dword [apic+APIC_LVT_PERF], APIC_NMI
		mov			dword [apic+APIC_LVT_LINT0], APIC_DISABLE
		mov			dword [apic+APIC_LVT_LINT1], APIC_DISABLE
		mov			dword [apic+APIC_TASKPRIOR], 0
		;okay, now we can enable APIC
		;global enable
		mov			ecx, 1bh
		rdmsr
		bts			eax, 11
		wrmsr
		;software enable, map spurious interrupt to dummy isr
		mov			dword [apic+APIC_SPURIOUS], 39+APIC_SW_ENABLE
		;map APIC timer to an interrupt, and by that enable it in one-shot mode
		mov			dword [apic+APIC_LVT_TMR], 32
		;set up divide value to 16
		mov			dword [apic+APIC_TMRDIV], 03h

		;ebx=0xFFFFFFFF;
		xor			ebx, ebx
		dec			ebx

		;initialize PIT Ch 2 in one-shot mode
		;waiting 1 sec could slow down boot time considerably,
		;so we'll wait 1/100 sec, and multiply the counted ticks
		mov			dx, 61h
		in			al, dx
		and			al, 0fdh
		or			al, 1
		out			dx, al
		mov			al, 10110010b
		out			43h, al
		;1193180/100 Hz = 11931 = 2e9bh
		mov			al, 9bh		;LSB
		out			42h, al
		in			al, 60h		;short delay
		mov			al, 2eh		;MSB
		out			42h, al
		;reset PIT one-shot counter (start counting)
		in			al, dx
		and			al, 0feh
		out			dx, al		;gate low
		or			al, 1
		out			dx, al		;gate high
		;reset APIC timer (set counter to -1)
		mov			dword [apic+APIC_TMRINITCNT], ebx
		;now wait until PIT counter reaches zero
@@:		in			al, dx
		and			al, 20h
		jz			@b
		;stop APIC timer
		mov			dword [apic+APIC_LVT_TMR], APIC_DISABLE
		;now do the math...
		xor			eax, eax
		xor			ebx, ebx
		dec			eax
		;get current counter value
		mov			ebx, dword [apic+APIC_TMRCURRCNT]
		;it is counted down from -1, make it positive
		sub			eax, ebx
		inc			eax
		;we used divide value different than 1, so now we have to multiply the result by 16
		shl			eax, 4		;*16
		xor			edx, edx
		;moreover, PIT did not wait a whole sec, only a fraction, so multiply by that too
		mov			ebx, 100	;*PITHz
		mul			ebx
	;-----edx:eax now holds the CPU bus frequency-----
		;now calculate timer counter value of your choice
		;this means that tasks will be preempted 1000 times in a second. 100 is popular too.
		mov			ebx, 1000
		xor			edx, edx
		div			ebx
		;again, we did not use divide value of 1
		shr			eax, 4		;/16
		;sanity check, min 16
		cmp			eax, 010h
		jae			@f
		mov			eax, 010h
		;now eax holds appropriate number of ticks, use it as APIC timer counter initializer
@@:		mov			dword [apic+APIC_TMRINITCNT], eax
		;finally re-enable timer in periodic mode
		mov			dword [apic+APIC_LVT_TMR], 32 or TMR_PERIODIC
		;setting divide value register again not needed by the manuals
		;although I have found buggy hardware that required it
		mov			dword [apic+APIC_TMRDIV], 03h
</source>

=== Example code in C ===
This code is an example of how to initialize the APIC timer so that it ticks every 10 milliseconds. This is done by letting the APIC timer run, waiting for 10ms using the PIT and then getting the number of ticks that were done from the APIC timer. It assumes that you have functions to "write"/"read" the APIC's registers and "pit_prepare_sleep"/"pit_perform_sleep" to perform an as accurate as possible measurement of the timer's frequency.
<source lang="c">
void apic_start_timer() {
        // Tell APIC timer to use divider 16
        write(APIC_REGISTER_TIMER_DIV, 0x3);
 
        // Prepare the PIT to sleep for 10ms (10000µs)
        pit_prepare_sleep(10000);
 
        // Set APIC init counter to -1
        write(APIC_REGISTER_TIMER_INITCNT, 0xFFFFFFFF);
 
        // Perform PIT-supported sleep
        pit_perform_sleep();
 
        // Stop the APIC timer
        write(APIC_REGISTER_LVT_TIMER, APIC_LVT_INT_MASKED);
 
        // Now we know how often the APIC timer has ticked in 10ms
        uint32_t ticksIn10ms = 0xFFFFFFFF - read(APIC_REGISTER_TIMER_CURRCNT);
 
        // Start timer as periodic on IRQ 0, divider 16, with the number of ticks we counted
        write(APIC_REGISTER_LVT_TIMER, 32 | APIC_LVT_TIMER_MODE_PERIODIC);
        write(APIC_REGISTER_TIMER_DIV, 0x3);
        write(APIC_REGISTER_TIMER_INITCNT, ticksIn10ms);
}
</source>

== See also ==
=== Articles ===
* [[APIC]]
=== Threads ===
* [http://www.osdev.org/phpBB2/viewtopic.php?t=10686 APIC timer]

=== External Links ===
* [http://www.intel.com/products/processor/manuals/ Volume 3A:System Programming Guide, Part 1,manuals has a chapter on the APIC]
* [http://www.osdever.net/tutorials/view/advanced-programming-interrupt-controller Advanced Programmable Interrupt Controller by Mike Rieker]

[[Category:Interrupts]]
[[Category:Timers]]
````

<a id="w003128"></a>

## W003128 — Category:Level 0 Tutorials

Bron-ID: W003128
Namespace: Category (14)
Revisie: 12925 | Datum: 2012-03-07T13:10:13Z
Bron: https://wiki.osdev.org/Category:Level_0_Tutorials
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3ALevel_0_Tutorials&oldid=12925

````text
These are unrated tutorials. They are therefore called level 0
[[Category:Tutorials]]
````

<a id="w003129"></a>

## W003129 — Category:Level 1 Tutorials

Bron-ID: W003129
Namespace: Category (14)
Revisie: 12926 | Datum: 2012-03-07T13:11:55Z
Bron: https://wiki.osdev.org/Category:Level_1_Tutorials
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3ALevel_1_Tutorials&oldid=12926

````text
These are level 1, or easy tutorials.
[[Category:Tutorials]]
````

<a id="w003130"></a>

## W003130 — Category:Level 2 Tutorials

Bron-ID: W003130
Namespace: Category (14)
Revisie: 12927 | Datum: 2012-03-07T13:12:39Z
Bron: https://wiki.osdev.org/Category:Level_2_Tutorials
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3ALevel_2_Tutorials&oldid=12927

````text
These are level 2, or medium tutorials.
[[Category:Tutorials]]
````

<a id="w003131"></a>

## W003131 — Category:Level 3 Tutorials

Bron-ID: W003131
Namespace: Category (14)
Revisie: 12928 | Datum: 2012-03-07T13:13:04Z
Bron: https://wiki.osdev.org/Category:Level_3_Tutorials
Revisie-URL: https://wiki.osdev.org/index.php?title=Category%3ALevel_3_Tutorials&oldid=12928

````text
These are level 3, or hard tutorials.
[[Category:Tutorials]]
````

<a id="w003132"></a>

## W003132 — I/O Ports

Bron-ID: W003132
Namespace: Main (0)
Revisie: 29787 | Datum: 2025-12-12T20:06:08Z
Bron: https://wiki.osdev.org/I/O_Ports
Revisie-URL: https://wiki.osdev.org/index.php?title=I%2FO_Ports&oldid=29787

````text
An '''I/O port''' is usually used as a technical term for a specific address on the x86's IO bus. This bus provides communication with devices in a fixed order and size, and was used as an alternative to memory access. On many other architectures, there is no predefined bus for such communication and all communication with hardware is done via memory-mapped IO. This also increasingly happens on modern x86 hardware.


== Looking for a list of ports ==
As an operating system developer, '''you should not be looking for this'''. "Standardized" I/O ports are only used in some situations, such as hardware that was present on pre-PCI (AT and compatible, etc.) PC hardware. Examples of devices using "standardized" I/O ports are the [[Floppy Disk Controller|floppy drive]], [[Serial Ports|serial]] and [[Parallel port|parallel]] ports,  However, most ports are claimed by plugin cards{{which}} you might not have and some{{which}} are even assigned via PNP which means that any port could be used for the device in question. If you want access to a device, you will need to look up the details for the device in question, and if some fixed port is involved, it will tell you. It is not technically feasible to have a complete mapping of ports to devices as you won't get access to it.

== Port abuse ==
The original IBM PC decoded only the bottom 10 address bits for I/O ports, both on the motherboard and on IBM's expansion cards. That means that there are up to 64 port addresses mapping to the same port on the same device. Similarly, later devices (by IBM and others) chose to avoid conflict with the original PC devices by using a sparse register file. The bottom bits would be defined as constant, and the ''top bits'' would instead be used for the index. You would get ports number <tt>0x82E8</tt>, <tt>0x86E8</tt>, <tt>0x8AE8</tt> and so on. Such ISA devices are typically prone to interfering with [[PCI]] assigned IO addresses due to their spread.

Modern implementations of old devices (typically IDE and VGA controllers) have an implementation that is mentioned to be plug-and-play with moving registers, but they are still able to listen to legacy ports and respond accordingly.

== The list ==
If you have found a port number and you are still wondering what it's meant to do, here's a list of the most common ports:
{| {{Wikitable}}
|-
!Port range
!Summary

|-
|0x0000-0x001F
|The first legacy [[ISA DMA|DMA controller]], often used for transfers to floppies.

|-
|0x0020-0x0021
|The first [[PIC|Programmable Interrupt Controller]]

|-
|0x0022-0x0023
|Access to the Model-Specific Registers of Cyrix processors.

|-
|0x0040-0x0047
|The [[PIT]] (Programmable Interval Timer)

|-
|0x0060-0x0064
|The [["8042" PS/2 Controller]] or its predecessors, dealing with keyboards and mice.

|-
|0x0070-0x0071
|The [[CMOS]] and [[RTC]] registers

|-
|0x0080-0x008F
|The [[DMA]] (Page registers)

|-
|0x0092
|The location of the fast [[A20]] gate register

|-
|0x00A0-0x00A1
|The second [[PIC]]

|-
|0x00C0-0x00DF
|The second [[DMA]] controller, often used for soundblasters

|-
|0x00E9
|Home of the [[Bochs|Port E9 Hack]]. Used on some emulators to directly send text to the hosts' console.

|-
|0x0170-0x0177
|The secondary [[ATA]] harddisk controller.

|-
|0x01F0-0x01F7
|The primary [[ATA]] harddisk controller.

|-
|0x0278-0x027A
|Parallel port

|-
|0x02F8-0x02FF
|Second [[Serial Ports|serial port]]

|- 
|0x03B0-0x03DF
|The range used for the [[VGA Hardware|IBM VGA]], its direct predecessors, as well as any modern video card in legacy mode.

|- 
|0x03F0-0x03F7
|[[FDC|Floppy disk controller]]

|-
|0x03F8-0x03FF
|First [[Serial Ports|serial port]]

|-
|0x0CF8
|Register CONFIG_ADDRESS of [[PCI]] Configuration Space Mechanism #1

|-
|0x0CFC
|Register CONFIG_ADDRESS of [[PCI]] Configuration Space Mechanism #1

|}

== See Also ==

=== Articles ===
* [[Port IO]]

=== External Links ===
* [http://bochs.sourceforge.net/techspec/PORTS.LST Bochs' map of I/O ports to functions]

[[Category:X86]]
````

<a id="w003133"></a>

## W003133 — Talk:Device Management

Bron-ID: W003133
Namespace: Talk (1)
Revisie: 15224 | Datum: 2013-10-02T22:07:49Z
Bron: https://wiki.osdev.org/Talk:Device_Management
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ADevice_Management&oldid=15224

````text
I'd love to see more information here for how to start. Like probing the PCI space? How to correctly abstract and structure access to other things, like user I/O - instead of directly accessing 0xb8000 and keyboard ports? Possibly an explanation based on COM port interface instead of actual monitor/keyboard to help visualize how this fits in the picture.

Just some general information on kernel interfaces for different types of devices, I guess I'm a bit confused as it's easy enough to add drivers in infinity - but you need some kind of wrapper interface for each type or it will be impossible for applications to find the functions they need.

== Renaming this page ==

I'm wondering if this page would be more useful if it was renamed to Device Management. That way, it could focus on all the aspects of device management, not just the driver interfaces.
````

<a id="w003134"></a>

## W003134 — Can I have a list of IO Ports

Bron-ID: W003134
Namespace: Main (0)
Revisie: 12937 | Datum: 2012-03-07T18:36:43Z
Bron: https://wiki.osdev.org/Can_I_have_a_list_of_IO_Ports
Revisie-URL: https://wiki.osdev.org/index.php?title=Can_I_have_a_list_of_IO_Ports&oldid=12937
Doorverwijzing: I/O Ports

````text
#REDIRECT [[I/O Ports]]
[[Category:FAQ]]
````

<a id="w003135"></a>

## W003135 — I/O ports

Bron-ID: W003135
Namespace: Main (0)
Revisie: 12939 | Datum: 2012-03-07T18:37:17Z
Bron: https://wiki.osdev.org/I/O_ports
Revisie-URL: https://wiki.osdev.org/index.php?title=I%2FO_ports&oldid=12939
Doorverwijzing: I/O Ports

````text
#REDIRECT [[I/O Ports]]
````

<a id="w003136"></a>

## W003136 — Talk:Page Fault

Bron-ID: W003136
Namespace: Talk (1)
Revisie: 19313 | Datum: 2016-06-02T17:47:55Z
Bron: https://wiki.osdev.org/Talk:Page_Fault
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3APage_Fault&oldid=19313

````text
_WHERE_ is this error code set? <small><span class="autosigned">Preceding [[Wikipedia:Signatures|unsigned]] comment added by [[User:Forge]] ([[User talk:Forge|talk]] • [[Special:Contributions/Forge|contribs]]) 20:16, 8 March 2012</span></small>

:Intel Manuals, Volume 3, chapter 4.7 "Page-Fault Exceptions", and chapter 6.13 "Error Code" handle this in detail. -- [[User:Solar|Solar]] 00:54, 9 March 2012 (CST)
````

<a id="w003137"></a>

## W003137 — Binary Notation

Bron-ID: W003137
Namespace: Main (0)
Revisie: 16269 | Datum: 2014-04-24T05:32:44Z
Bron: https://wiki.osdev.org/Binary_Notation
Revisie-URL: https://wiki.osdev.org/index.php?title=Binary_Notation&oldid=16269

````text
==Introduction==
'''Binary notation''' is another base to represent numbers, like [[Hexadecimal Notation]].
==Representation==
Binary only has two digits, 0 and 1. Each position is a power of two.
101101 =
1*1 +
0*2 +
1*4 +
1*8 +
0*16 +
1*32 =
45 in base 10

It is also the base computers use because of the fact that it can be represented as on or off - Digitally. However, it is difficult for humans to decode long strings of 1's and 0's, so it is often represented in Hexadeciaml (or Hex for short) as this is a lot shorter and is easy to convert between binary and hex. You just take each nibble and convert it indvidually. With practice you can be very quick doing this:
===Conversion===
{| {{wikitable}}
|-
! Binary
! Hex
! Base 10
|-
! 0000
! 0
! 0
|-
! 0001
! 1
! 1
|-
! 0010
! 2
! 2
|-
! 0011
! 3
! 3
|-
! 0100
! 4
! 4
|-
! 0101
! 5
! 5
|-
! 0110
! 6
! 6
|-

! 0111
! 7
! 7
|-
! 1000
! 8
! 8
|-
! 1001
! 9
! 9
|-
! 1010
! A
! 10
|-
! 1011
! B
! 11
|-
! 1100
! C
! 12
|-
! 1101
! D
! 13
|-
! 1110
! E
! 14
|-
! 1111
! F
! 15
|}

==See Also==
===Articles===
*[[Hexadecimal Notation]]
[[Category:Theory]]
````

<a id="w003138"></a>

## W003138 — Talk:Binary Notation

Bron-ID: W003138
Namespace: Talk (1)
Revisie: 12957 | Datum: 2012-03-09T13:56:18Z
Bron: https://wiki.osdev.org/Talk:Binary_Notation
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ABinary_Notation&oldid=12957

````text
== Necessary? ==

At first I thought about merging [[Hexadecimal Notation]] and [[Binary Notation]] into a single article. While thinking about an appropriate title for the page, another thought occured to me: Do we need this ''at all''? I would expect anyone to make it beyond [[Required Knowledge]] to be intimately familiar with either. Next thing we'll be explaining "for" loops or something...?!? -- [[User:Solar|Solar]] 07:56, 9 March 2012 (CST)
````

<a id="w003139"></a>

## W003139 — Message Passing Tutorial

Bron-ID: W003139
Namespace: Main (0)
Revisie: 24893 | Datum: 2020-06-22T13:56:22Z
Bron: https://wiki.osdev.org/Message_Passing_Tutorial
Revisie-URL: https://wiki.osdev.org/index.php?title=Message_Passing_Tutorial&oldid=24893

````text
It's always a problem to decide if you use asynchronous or synchronous message passing. In this article I'll show you how to have both. I'll use a pseudo-code to describe the algorithm, so you can implement it to your language environment. Note that I refer sender and receiver as processes, it can be easily adopted to threads.
== Definitions ==
You should have a structure to be sent to another process. I'll refer to this as the message, and I will assume you have these fields:
<source lang="c">
struct message {
  src //the source process that sends the message
  dst //the destination process that receives
  body //the body of the message (usually holds type and arguments, it's up to you)
}
</source>
Sending and receiving must be atomic. This means you must prevent task switches until it's finished. I have two different timers in my OS, one for the wallclock, and another for preemption. So for me this means masking the latter, and reenabling it at the end. You could also use a [[mutex]] or [[semaphore]] to accomplish mutual exclusion.

Blocking and non blocking: the sender can be blocked upon sending a message, but this does not necessarily have to be so. The receiver must block if there's no message waiting. Blocking means the OS will remove the process from ready queue, and won't allocate CPU resources for it until the blockade is cancelled. When it happens, it simply puts the process back into the ready queue (most likely to the top). Processes on the blocked queue will not use any CPU time. This prevents a [[busy loop]].

You should maintain a queue for every process to record blocked waiting processes. This queue must not be a circular buffer, you can implement it as a simple chained list. I assume you have written the following functions already (they will be required by the tutorial):
<source lang="c">
 block(processid)               //function to block a process
 awake(processid)               //function to unblock a process
 isblocked(processid)           //returns true if process is blocked
 pushwaitqueue(recvpid,sendpid) //put sendpid on recvpid process' sender waiting queue
 topwaitqueue()                 //get the last pid in queue
 popwaitqueue()                 //get the last pid in queue and remove it from queue
</source>

Now a few words on synchronization: if it's asynchronous, it means the sender is not interested whether the receiver accepts the message or not. It will send the message and move on (won't block). This also means the message could be lost, hence messaging is unreliable. On the other hand, a synchronous sender will wait (block) until the message is delivered, this creates a rendezvous point (so the sender process and the receiver process will run synchronized after the message is accepted). Also because the sender knows when and if the message has arrived, it's a reliable messaging system.

Finally, [[circular buffer]]. It's a FIFO (First In, First Out) buffer. It's implemented by pointers (or indeces) head and tail. If you push something in a FIFO, it will be stored at the memory pointed to by head, and head will be adjusted. On pop, the item will be read from the memory pointed to by tail, and tail will be adjusted. If head or tail reaches the end of the buffer, they will wrap around.
<source lang="c">
struct circbuff {
  int head;  //index to queue start within buffer
  int tail;  //index to queue end within buffer
  int count; //number of elements in buff
  message buffer[MAXITEMS]; //buffer to hold messages
}
</source>
You could calculate the number of items in the buffer using the head and tail variables, but as being circular, there's a special case which cannot be handled without a count variable: head will be equal to tail if the buffer is empty, and also when it's full.

== Asynchronous ==
===Sending===
Now let's start with sending a message, and not care about. This could lead to losing a message, which we can't afford, so we'll do a trick here. Despite of being asynchronous, we will block if receiver buffer is full, and we'll continue only after there's space for our message.
<source lang="c">
void async_send(msg)
{
  disable_task_switch();
  msg.src=current_process; //we must not rely on it's set
  tmpbuff=map_buffer(msg.dst); //temporarily map destination's buffer into sender process' address space
  if (tmpbuff.count==MAXITEMS) { //if receiver buffer is full, block
    pushwaitqueue(msg.dst,current_process); //record this process in dst's sender queue
    block(current_process);
  }
  push(tmpbuff,msg);
  if(isblocked(msg.dst)) awake(msg.dst);  //if destination process is blocked for receiving, awake it
  unmap_buffer();
  enable_task_switch();
}
</source>
===Receiving===
Doesn't matter whether it's synchronized or not, receiver must block if it's message queue is empty, and there's nothing to process.
<source lang="c">
circbuff buff;
message async_recv()
{
  message tmp=NULL;
  disable_task_switch();
  if (buff.count==0) block(current_process); //if there's nothing to get, block
  tmp=pop(buff);
  while(topwaitqueue()!=NULL) awake(popwaitqueue()); //awake blocked processes waiting to send
  enable_task_switch();
  return (tmp);
}
</source>
It's possible that under very rare circumstances you want a non-blocking receive that returns NULL if there's no message waiting. I highly discourage, because it leads to a polling busy loop, but just in case, here you are:
<source lang="c">
message async_recvpoll()
{
  message tmp=NULL;
  disable_task_switch();
  if (buff.count!=0) {
    tmp=pop(buff);
    while(topwaitqueue()!=NULL) awake(popwaitqueue());
  }
  enable_task_switch();
  return (tmp);
}
</source>
Note that we count on recv being blocking to implement synchronous transfer. If you use the non-blocking code above, you'll have to take care of that on your own.

== Synchronous ==
=== Sending ===
Okay, now that we have primitives for asynchronous sending and receiving, it's rather easy to implement synchronous transfer on top of them.
<source lang="c">
message sync_send(msg)
{
  async_send(msg); //we send the message
  return(async_recv()); //and we block waiting for the response
}
</source>
=== Receiving ===
Likewise,
<source lang="c">
message consume(message); //function to do something with the message
void sync_recv()
{
  message tmp;
  tmp=async_recv();  //wait for a message to arrive
  tmp=consume(tmp);  //process the message and return a response message
  async_send(tmp);   //send it back to the caller
}
</source>
==What is this good for?==
Synchronous messaging is often used to implement [[RPC|Remote Procedure Calls]]. You send the function code and it's arguments first, then consume() calls the appropriate function and creates a message with the results.

Most OS use some primitive messaging to implement more sophisticated IPC like [[Unix Pipes|pipe]]s or [[socket]]s. Reading and writing from [[file]]s is also worked out by sending messages between the vfs process and the disk driver.

==Pitfalls==
This may seem to be easy, but don't forget it's only a tutorial. In the real world, you'll have to work a lot before your messaging code can became useful. Some suggestions:
* check the receiver actually wants to receive from the sender.
* always check for loops: process A waiting for B to send, C waiting for A. Now it would be a disaster if B also waits for C.
* you should implement an alarm for sending. If delivering fails within a timeout, you should check the reason(s), and maybe resend.
* you should have an unique id in every message to detect retransmission.
* normally userspace applications never have to receive messages without sending an acknowledge. So it's a good idea to tie asynchronous messaging to a capability flag or something similar.
* you should have a matrix of process ids recording who is allowed to send messages to who. An application should never send messages to a driver process directly (only through a library or system call).

==See Also==

=== Articles ===
* [[Remote_Procedure_Call|Remote Procedure Call (RPC)]]
* [[Message Passing]]

=== Threads ===
*[[Topic:10116|passing messages through registers]]
*[[Topic:10922|RPC message size, handling oversized messages]]

===External Links===
*[[Wikipedia:Message Passing | Message Passing]] on Wikipedia
*[http://stackoverflow.com/questions/827691/how-do-you-implement-a-circular-buffer-in-c How do I implement curcular buffer in C]?
*This is how [http://git.minix3.org/?p=minix.git;a=blob;f=kernel/proc.c;h=4595f08c2182c1ea9783b9b9cec3f499df0b5b2e;hb=HEAD#l799 Minix] does message passing (see functions mini_send, mini_receive well documented).

[[Category:IPC]]
````

<a id="w003140"></a>

## W003140 — User:Bellezzasolo/CFS

Bron-ID: W003140
Namespace: User (2)
Revisie: 20985 | Datum: 2017-07-08T00:46:50Z
Bron: https://wiki.osdev.org/User:Bellezzasolo/CFS
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3ABellezzasolo%2FCFS&oldid=20985

````text
{{Filesystems}}
'''Chai File System (CFS)'''
=CFS64=
==Introduction==
CFS64 is my file system ([[User:Bellezzasolo|Bellezzasolo]]'s). It uses 64 bit addressing, which is the ''64''. It currently has a (slightly buggy) Win32 formatter and a grub module.<br />
It is currently at version 1.01 <br />
'''I intend to create CFS64 2.0. As a result, these fields will be changing. I intend to improve the data structures used for access performance. Furthermore, Journaling is planned. I am also considering multiple-disk volumes.'''<br />
<small>'''Note: all fields are little-endian'''</small>

Github repository: [https://github.com/solocle/CFS64 CFS64] <br />
[[File:CFS64.jpg|640px]]
===Features===
*User security
*Flags
*Inode style tables
*Runtime-variable size
*Tree-based

===Limitations===
There are few limitations. Here are the only ones:
*One is the 64 bit addressing, which will (one day) be changed in CFS128; but for now it's plenty
<!---*There ''have'' to be 10 times the number of files possible as directories possible. This is because there isn't room in the master table for this data, but can be calculated by the space between the DTable pointer and the FTable pointer.-->
*File and Directory Name lengths.
<small>''If you spot any more, add them here''</small>

===Structure===
CFS64 is structured in the follwing way:
*MASTER Table - logical sector 0 of the partition. Bootloader and essential data
*Cluster Availability Table - a bit representing every cluster on the partition, in logical order
*FS Table - CAT for fs entries. i.e. cluster is partially used, not wholly.
*Entries - unordered entries, which point to respective parts. Will need defragmenting from time to time. No dedicated zone for file data, so no limits.

For error checking multiple copies of the tables can be kept

==Detail==
===MASTER Table===
{| {{wikitable}}
|-
! Name
! Offset (from the start of the MASTER Table)
! Length (in bytes)
! Meaning
|-
| Jump
| 0
| 2
| A jump to the bootloader if bootable, 0 otherwise. Normally disassembles to JMP SHORT (0x)3F
|-
| Creation Date
| 2
| 8
| The creation time and date, encoded in TeraTime. TeraTime is Unix time, except the epoch is 1st Jan 2011
|-
| Creator ID
| 10
| 4
| The creator's ID. This is normally 0, but could be set to a range of values for future use
|-
| Disk Size (Clusters)
| 14
| 8
| The number of clusters on the partition. Need I say any more?
|-
| Bytes per Cluster
| 22
| 2
| The number of bytes in a cluster. Could be the same as the disk, but then again might not be :)
|-
| Number of Tables
| 24
| 1
| The number of '''''Copies''''' of the tables. 1 if no backup, another number for backups. 0 is invalid
|-
| Major Version
| 25
| 2
| The major FS version. Can be any 2 byte value
|-
| Minor Version
| 27
| 1
| The minor FS version. Is the .''xy'' after the major version. Can only be between 0 and 99 inclusive
|-
| FS Table Pointer
| 28
| 8
| The first cluster of the FS Table. This is a Cluster Availability Table for FS entries.
|-
| Root Table Pointer
| 36
| 8
| The cluster where the root directory's file entry resides. It will be at offset 0
|-
| FS ID
| 44
| 8
| The FS string. Only ''"CFS64   "'' is acceptable
|-
| Volume Label
| 52
| 11
| The volume label. 11 characters only (ASCII)
|-
| Disks in Volume
| 63
| 2
| The number of partitions making up this logical volume. Add one to this value. TFS64 2.0+
|-
| Disk index
| 65
| 2
| The unique identifier of this disk within the volume. TFS64 2.0+
|-
| Bootloader
| 67 (or 0x43)
| 443
| The bootloader. Duh! :)
|-
| Boot Signature
| 510
| 2
| The old 0xAA55
|}
===Cluster Availability Table (CAT)===
This is just an array of bits. Each bit represents a cluster on the partition. If it's set to 1, the custer is used. Otherwise it's free. The bit's offset from the start of the CAT is the cluster at that offset from the start of the partition. FS data is included (even itself!). <br />
{| {{wikitable}}
|-
!Offset (bytes)
!Clusters
|-
|0
|0-7
|-
|1
|8-15
|-
|
|
|-
|10000
|80000-80007
|-
|10001
|80008-80015
|}
And in each byte:
{| {{wikitable}}
|-
|<big>'''Byte ''n'''''</big>
|-
|'''Bit'''
|7
|6
|5
|4
|3
|2
|1
|0
|-
|'''Cluster'''
|n*8 + 7
|n*8 + 6
|n*8 + 5
|n*8 + 4
|n*8 + 3
|n*8 + 2
|n*8 + 1
|n*8 + 0
|}
===FS Pointer===
A FSPointer is a structure that addresses filesystem objects.
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Cluster
| 0
| 8
| The cluster on the disk of this object
|-
| Byte
| 8
| 2
| The byte offset within the cluster of the object
|}

===FSPointerEx===
A FSPointer is a structure that addresses filesystem objects. The Ex version is designed to handle multiple disks.
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Disk
| 0
| 2
| The disk identifier for the disk on which described FS object resides.
|-
| Cluster
| 2
| 8
| The cluster on the disk of this object
|-
| Byte
| 10
| 2
| The byte offset within the cluster of the object
|}

===File Entry===
A file entry describes a filesystem object such as a directory or a file.
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| The type of entry this is. 0xD1 - Directory, 0xF1 - file
|-
| Checksum
| 1
| 1
| A CRC32 checksum of the file entry
|-
| File Name
| 2
| 482
| The UTF-16 filename of the object. 241 characters.
|-
| Size
| 484
| 8
| The size of the object - bytes for a file, entries for a directory.
|-
| Attributes
| 492
| 10
| An FSPointer to attributes inode
|-
| Entries
| 502
| 10
| An FSPointer to respective inode (file or directory)
|}
===Directory Inode===
The directory inodes are pointed to by a directory entry. They are similar to Ext inodes in function. The structure is as follows:
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| A type field. 0xD0 = Directory inode
|-
| Checksum
| 1
| 1
| A CRC32 checksum of the inode.
|-
| Entries
| 2
| 490
| Array of 49 FSPointers, point to file entries of directory contents
|-
| Backlink
| 492
| 10
| FSPointer back to previous element (either inode or entry)
|-
| Next Inode
| 502
| 10
| FSPointer to next inode if needed (cluster is zero if unused)
|}

===DirectoryEx Inode===
The Ex version supports CFS64 2.0 features. The structure is as follows:
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| A type field. 0xD2 = DirectoryEx inode
|-
| Checksum
| 1
| 1
| A CRC32 checksum of the inode.
|-
| Entries
| 2
| 480
| Array of 40 FSPointerExs, point to file entries of directory contents
|-
| Reference Count
| 4
| 482
| Reference count for this inode - traditional hard links
|-
| Reserved
| 2
| 486
| Reserved for future use. Set to 0
|-
| Backlink
| 488
| 12
| FSPointerEx back to previous element (either inode or entry)
|-
| Next Inode
| 500
| 12
| FSPointerEx to next inode if needed (cluster is zero if unused)
|}

===File Inode===
The file entry is pointeed to by the file table like an Ext inode. The structure is as follows:
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| 0xF0 = File Inode
|-
| Checksum
| 1
| 1
| A CRC32 checksum of the inode
|-
| Clusters
| 2
| 488
| An array of 61 cluster addresses.
|-
| Backlink
| 490
| 10
| An FSPointer to the previous inode in this chain (or the file entry if the first inode)
|-
| Next
| 500
| 10
| An FSPointer to the next inode. CLuster is 0 if this is the last inode.
|-
| Reserved
| 510
| 2
| Reserved, must be 0
|}

===Atttributes Inode===
This contains file metadata, including timestamps and security.
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| 0xA0 for an attributes inode
|-
| Checksum
| 1
| 2
| A CRC32 checksum of the inode
|-
| Owner
| 2
| 16
| The UUID of the owner.
|-
| Created
| 18
| 8
| Teratime creation timestamp
|-
| Modified
| 26
| 8
| Teratime last modification timestamp
|-
| Accessed
| 34
| 8
| Teratime last accessed timestamp
|-
| Flags
| 42
| 1
| File flags - see later for description
|-
| Security Entries
| 43
| 432
| An array of 24 security entries - see next table
|-
| Security Inode
| 475
| 10
| An FSPointer to a security inode, if more entries are required.
|-
| Extended Attributes
| 485
| 10
| An FSPointer to the xattr inode, if present
|-
| Backlink
| 495
| 10
| Points back to file entry
|-
| Reference Count
| 505
| 4
| CFS64 2.0+ - used to keep track of hard links to a file.
|-
| Reserved
| 509
| 3
| Padding bytes, must be 0. May be used in future versions.
|}

===Security Entry===
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| UUID
| 0
| 16
| The UUID of the user or group this relates to
|-
| Group
| 16
| 1
| 1 if the UUID is a group, 0 if a user.
|-
| Permissions
| 17
| 1
| Bit 0: r, Bit 1: w, Bit 2: x. Unix-style permissions. other bits reserved.
|}
===Security Inode===
More security entries if required
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| 0x50 For Security inode
|-
| Checksum
| 1
| 1
| CRC32 checksum of inode
|-
| Entries
| 2
| 486
| 27 security entries
|-
| Backlink
| 488
| 10
| FSPointer to previous inode
|-
| Next
| 498
| 10
| FSPointer to next inode - cluster is 0 if this is the last.
|-
| Reserved
| 508
| 4
| Reserved, may be used in future. Must be 0 for now.
|}
===xattr Entry===
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| 0xA8 for xattr table
|-
| Checksum
| 1
| 2
| CRC32 Checksum of the inode
|-
| Name
| 2
| 256
| 256 chars for the name (UTF-8). Not UTF-16 as this is internal - the name of the attribute.
|-
| Data
| 258
| 224
| 224 Bytes of the xattr data - format is dependent on name.
|-
| Inode
| 482
| 10
| FSPointer to the next inode, if required for the xattr. Cluster is 0 if unused.
|-
| Backlink
| 492
| 10
| Backlink to previous xattr entry, or attributes inode.
|-
| Next Entry
| 502
| 10
| The next xattr: THIS IS A DIFFERENT ATTRIBUTE. The next inode is in the inode field.
|}

===xattr Inode===
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| 0xAF for xattr inode
|-
| Checksum
| 1
| 2
| CRC32 Checksum of the inode
|-
| Data
| 2
| 490
| 490 bytes of xattr data.
|-
| Backlink
| 492
| 10
| FSPointer to previous inode or entry
|-
| Next
| 502
| 10
| Points to next inode. Cluster is 0 if this is the last inode.
|}

=== CF64 v2.0 features===
====Overview====
CFS64 v2.0 adds support for some additional features. In particular, it supports journaling, virtual volumes spread across multiple partitions, and support for hard links and symbolic links. Data storage now supports extents and indexes. In particular, it does this in a manner compatible with CFS64 v1, by making use of the xattr mechanism regularly. A non-bootable CFS64 v1 partition can be mounted as v2 without any changes. If a CFS64 v2 partition doesn't use the new inode structures, it could be mounted as a read only v1 disk. Indeed, harder links will function correctly in CFS64 v1 read-only mode.
====Multiple Disk Metadata====
Metadata regarding multiple disk volumes is stored as xattr's on the root directory. Each disk will have its own root directory, merged into one under the virtual volume. As the root directory exists, the xattr list of disks "DiskVolumeSet" can be stored. This consists of a flat list of the disks, with length as described in the MASTER table.
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Disk Index
| 0
| 2
| The unique index for the disk within this volume
|-
| Disk ID
| 2
| 16
| The UUID of the disk
|}

==== Hard Links - detail ====
Hard links are implemented by pointing a directory entry to the file entry for the file/directory to be hard linked. This differs from traditional hard links, which point to the inode. Should the traditional mode be used, the extended inode must be used. The side effect of native hard links (harder links) is that, should the file have its name changed, this will be reflected in the original directory, and also the linked directories. Note that this means consistency checks should be made - the driver should check that there is not a name conflict in any directory. Although there is no limitation of the FS against files with the same name, this is dangerous territory.

==== Journaling ====
CFS64 stores a journal file as an xattr ("FileSystemJournal") of the root directory. The structure is as follows:
=====Header=====
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Mode & flags
| 0
| 1
| The journaling mode. 0 = disabled, 1 = metadata-only, 2 = complete
|-
| Checksum
| 1
| 1
| A CRC32 checksum of the header
|-
| Entries
| 2
| 8
| The number of transactions recorded in the journal.
|}
=====Entry=====
{| {{wikitable}}
|-
! Name
! Offset
! Size
! Meaning
|-
| Type
| 0
| 1
| The type of write. 0 = availability bitmap, 1 = file system structure, 2 = block write.
|-
| Checksum
| 1
| 1
| A CRC32 checksum of the entry - disregard if invalid. Transaction was not completed.
|-
| Address
| 2
| 8/10
| The address of the write. If type=0, this is the block represented. If type=1, this is FSPointer. If type=2, this is block address.
|-
| Data
| 10/12
| 1/512/4096
| The data to be written. Type=0, bit0=CAT value, bit1=FSTable value. Rest reserved. Type=1, this is file system data structure. Type=2, this is the block value.
|}

===C structures===
<source lang="c">
 typedef uint64_t teratime;
 typedef uint16_t wchar_t;
 typedef uint16_t char16_t;

//MASTER table
struct CFS64_Master {
	uint8_t bldrjmp[2];		//JMP +0x40 (0x42)
	teratime creation;
	uint32_t creator;
	uint64_t disksize;		//Clusters
	uint16_t bytespercluster;
	uint8_t tablecopies;
	uint16_t majorversion;
	uint8_t minorversion;
	uint64_t FStabpointer;
	uint64_t roottablepointer;
	char FSID[8];			//CFS64
	char16_t vollabel[11];
	uint8_t bootloader[436];
	uint16_t bootsig;		//0xAA55
}__attribute__ ((packed));

enum CreatorID {
	CREATOR_ID_CHAIOS,
	CREATOR_ID_WINFORMATTER,	//us
	CREATOR_ID_LINUX,
	CREATOR_ID_HANDCODED = 0xCAFEBABE,
	CREATOR_ID_THIRD_PARTY = 0xDEADBEEF,
	CREATOR_ID_INCOMPATIBLE = 0xFFFFFFFF
};

//File tables
struct FSPointer {
	uint64_t Cluster;
	uint16_t byte;
}__attribute__ ((packed));

struct CFS64_FileEntry {
	uint8_t type;		//0xF1 for file, 0xD1 for directory,... 0 for free
	uint8_t checksum;
	wchar_t fileName[241];
	uint64_t size;
	struct FSPointer attrbiutes;
	struct FSPointer entries;
}__attribute__ ((packed));

enum FileEntryType {
	SecurityInode = 0x50,
	DirectoryInode = 0xD0,
	DirectoryEntry = 0xD1,
	AttributeInode = 0xA0,
	ExtendedAttributeHeader = 0xA8,
	ExtendedAttributeInode = 0xAF,
	FileInode = 0xF0,
	FileEntry = 0xF1
};

struct CFS64_FileInode {
	uint8_t type;		//0xF1 for directory
	uint8_t checksum;
	uint64_t clusters[61];
	struct FSPointer backlink;
	struct FSPointer nextInode;
	uint16_t reserved;
}__attribute__ ((packed));

struct CFS64_DirInode {
	uint8_t type;		//0xD1 for directory
	uint8_t checksum;
	struct FSPointer entries[49];
	struct FSPointer backlink;
	struct FSPointer nextInode;
}__attribute__ ((packed));

//Now attributes

struct UUID {
    uint32_t Data1;
    uint16_t Data2;
    uint16_t Data3;
    uint8_t Data4[ 8 ];
}__attribute__ ((packed));

struct CFS64_SecurityEntry {
	struct UUID userID;
	uint8_t isgroup;
	struct {
		uint8_t canRead : 1;
		uint8_t canWrite : 1;
		uint8_t canExecute : 1;
	}permissions;
}__attribute__ ((packed));

struct CFS64_Flags {
	uint8_t DeleteOnly : 1;
	uint8_t Hidden : 1;
	uint8_t ContentsHidden : 1;
	uint8_t NonPrivelegedRead : 1;
	uint8_t ModifyOnly : 1;
	uint8_t NonPrivilegedWrite : 1;
	uint8_t NonPrivilegedExecute : 1;
	uint8_t SystemFile : 1;
}__attribute__ ((packed));

struct CFS64_Attributes {
	uint8_t type;
	uint8_t checksum;
	struct UUID ownerID;
	teratime created;
	teratime modified;
	teratime accessed;
	struct CFS64_Flags flags;
	struct CFS64_SecurityEntry securityentry[24];
	struct FSPointer securityInode;
	struct FSPointer xattr;
	struct FSPointer backlink;
	uint8_t reserved[7];
}__attribute__ ((packed));

struct CFS64_Security {
	uint8_t type;
	uint8_t checksum;
	struct CFS64_SecurityEntry entries[27];
	struct FSPointer backlink;
	struct FSPointer nextentry;
	uint32_t reserved;
}__attribute__ ((packed));

struct CFS64_xattr_entry {
	uint8_t type;
	uint8_t checksum;
	char name[256];		//type of attribute, so we don't need unicode
	uint8_t data[224];
	struct FSPointer inode;
	struct FSPointer backlink;
	struct FSPointer nextentry;
}__attribute__ ((packed));

struct CFS64_xattr_inode {
	uint8_t type;
	uint8_t checksum;
	uint8_t data[490];
	struct FSPointer backlink;
	struct FSPointer nextentry;
}__attribute__ ((packed));
</source>

===Inodes===
The "Inode entries" referenced to before are pointers to clusters. For directory inodes these reference both cluster and byte, and therefore are 10 bytes long (64bit cluster and 16 bit byte references). File inodes only need cluster references, and therefore the entries are 8 bytes long.
====Indirection====
Inodes point to other inodes as a doubly linked list, with backlinks and forward links. This means no size limits like ext2 - but seek times are greater. The structure is optimized for sequential reading.
====Unused Inodes====
Unused inodes are set to 0.

===Special Fields===
Here are decriptions of the bit-flags fields:
====Flags====
Flags are the general attributes, such as read-only, hidden and similar.
{| {{wikitable}}
|-
! 7
! 6
! 5
! 4
! 3
! 2
! 1
! 0
|-
| SF
| NX
| NW
| MO
| NR
| CH
| HI 
| DO
|}
Meanings:
*DO: Delete Only (Read only field modify protect)
*HI: Hidden
*CH: Contents Hidden (dir-only)
*NR: Non-Privileged Read - read ability for people without permissions
*MO: Modify Only (Read-only deletion protect)
*NW: Non-Privileged Write - write version of NR
*NX: Non-Privileged Execute - execute version of NW
*SF: System File - ultimate protection.  Cannot be changed under ChaiOS (my, [[User:Bellezzasolo|Bellezzasolo]]'s OS). Drivers should be installed to a special directory.

=====Flags that apply to all users=====
*DO
*HI
*CH
*MO
*SF
=====Other flag's behaviour=====
The NR,NW and NX flags only apply to non-privileged users, i.e those who don't have their permissions bit set.

==Project Status==
Implemented for grub, however in active development. Here are the components required and their status:
*Formatter - Buggy (Win32)
*Grub module - Slightly buggy
*Driver - Not Started. Waiting for HDD and formatter
````

<a id="w003141"></a>

## W003141 — User talk:Bellezzasolo/CFS

Bron-ID: W003141
Namespace: User talk (3)
Revisie: 18855 | Datum: 2016-01-17T12:29:26Z
Bron: https://wiki.osdev.org/User_talk:Bellezzasolo/CFS
Revisie-URL: https://wiki.osdev.org/index.php?title=User_talk%3ABellezzasolo%2FCFS&oldid=18855

````text
==Move to main namespace==
Hello, and if you are here thankyou for taking your time to review my filesystem. I've been wondering wether I should move this to the main namespace. Thanking you for any contribution in advance, --[[User:Bellezzasolo|Bellezzasolo]] 13:41, 14 March 2012 (CDT)
:I don't think it should be in the main namespace, simply because "it currently hasn't been implemented". I was doubtful if it should even be in your user namespace; until you have implemented it and could make some claims as to comparitive merits (i.e., why people should actually be interested in implementing it), it's your very personal project, and should reside on your personal project homepage. Frequent updates, as are likely for a format under development, are also cluttering the [[Special:RecentChanges | Recent Changes]] page... -- [[User:Solar|Solar]] 05:54, 15 March 2012 (CDT)

Tankyou for your thoughts. As you can see, I've acted on them -- [[User:Bellezzasolo|Bellezzasolo]] 08:07, 15 March 2012 (CDT)

P.S. I don't have a homepage elswhere, so I have to leave it here. Thankyou for the time used to tell me what you think. -- [[User:Bellezzasolo|Bellezzasolo]] 08:13, 15 March 2012 (CDT)

:Well, this isn't really the place to document your project efforts. There are several sites offering free project hosting, like SourceForge or GitHub, which would be more appropriate. (See my remarks about RecentChanges cluttering. This one page isn't so bad, but if we set a precedent here, maintaining the Wiki would become a nightmare.) -- [[User:Solar|Solar]] 08:22, 15 March 2012 (CDT)

Thankyou for your comments. Please feel free to delete or keep as you see fit (I have a copy)<br />
P.S. Sorry for the large delay. I had a lot of work to do.<br/>
--[[User:Bellezzasolo|Bellezzasolo]] 08:36, 22 March 2012 (CDT)

It is now implemented, so it has a right to be here. I'm putting the grub module onto GitHub.--[[User:Bellezzasolo|Bellezzasolo]] 06:29, 17 January 2016 (CST)
````

<a id="w003144"></a>

## W003144 — CFS

Bron-ID: W003144
Namespace: Main (0)
Revisie: 19209 | Datum: 2016-05-11T12:57:32Z
Bron: https://wiki.osdev.org/CFS
Revisie-URL: https://wiki.osdev.org/index.php?title=CFS&oldid=19209
Doorverwijzing: User:Bellezzasolo/CFS

````text
#REDIRECT [[User:Bellezzasolo/CFS]]
````

<a id="w003145"></a>

## W003145 — Talk:CFS

Bron-ID: W003145
Namespace: Talk (1)
Revisie: 20694 | Datum: 2017-04-10T17:47:05Z
Bron: https://wiki.osdev.org/Talk:CFS
Revisie-URL: https://wiki.osdev.org/index.php?title=Talk%3ACFS&oldid=20694
Doorverwijzing: User talk:Bellezzasolo/CFS

````text
#REDIRECT [[User talk:Bellezzasolo/CFS]]
````

<a id="w003148"></a>

## W003148 — User:Essial

Bron-ID: W003148
Namespace: User (2)
Revisie: 13021 | Datum: 2012-03-18T01:00:59Z
Bron: https://wiki.osdev.org/User:Essial
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3AEssial&oldid=13021

````text
= About Me =

== Employment ==
I am a Software Engineer with the US Department of Energy -- specifically, the Savannah River Site. Before that, I have held several jobs dealing with Software Engineering and Computer and System Management.

== Family ==
I have a wife and two boys -- ages 2 and 4. They keep me busy the few hours a day I'm actually allowed to be home.

== For Fun ==
I like playing on my consoles (PS3, all the way through to Atari and NES), as well as strategic grand strategy games on my PC. I also like reading up on specifications and standards -- as well as, of course, OS development topics.
````

<a id="w003149"></a>

## W003149 — User:Pancakes

Bron-ID: W003149
Namespace: User (2)
Revisie: 15830 | Datum: 2014-03-30T17:19:05Z
Bron: https://wiki.osdev.org/User:Pancakes
Revisie-URL: https://wiki.osdev.org/index.php?title=User%3APancakes&oldid=15830

````text
== About Me ==
I like pancakes, bacon, butter, and syrup.

I like X86/X64 but they can be really complex, and a lot of their stuff is pages and pages deep and you know something fresh and new is always great. So I spend most of my time messing with stuff like ARM, MIPS (even if it is possibly dieing), or anything else. I recommend the book ''See Mips Run'' by ''Dominic Sweetman''. Its a very good book about MIPS or really any RISC processor.

Some people may think (or would think if they knew, LOL) - "Why does he spend all this time throwing away information instead of stuffing it into some book and selling it to people". Well, I used to be just like a lot of you. Not all, because some of you are better than me. But, a many of you are just like I was almost 10 years ago. And, some legendary people who's names are to be forever etched into history gave me the knowledge through tutorials, documentation, and examples to write or even attempt to write system level software. Of, course I did not say their names would be remembered only etched into history. For you see no one may ever remember your contributions to the world, but they can never remove them no matter how hard they try. Because, with out them the time of present just would not be but instead something entirely different. I guess what I am trying to say is:

: ''There are things in life you will do in order to help others even though you understand you may never be repaid for. A sacrifice if you will to others in return for the sacrifice someone made to you. --''

: ''"The greatest tyrannies are always perpetrated in the name of the noblest causes." -- Thomas Paine''

: ''"In the beginning of a change the patriot is a scarce man, and brave, and hated and scorned. When his cause succeeds, the timid join him, for then it costs nothing to be a patriot." -- Mark Twain''

<pre>
 ba45bc7b0f89aa3cb066fa8f3f4418ed
 19a33e4c4e76fb9a6feb164b430e421e
 626bfb3ff730aad32c329e0cbf90a14d
 7dfc957b5e001d216c1e23b9f1960c43
 68eca342c5d4beae1093962e6f115404
 34f872fcf7e34d303e020d639f8502ca
 21b1175165faec502ffca0cfa37ca8b2
 6bd05e4815a826eb78af229cdf3d51eb
</pre>

== Pages Under My Namespace ==
[http://wiki.osdev.org/index.php?title=Special%3APrefixIndex&prefix=pancakes&namespace=2 Pages]

== Printf Debugging Tool ==
Instead of banging your head trying to get it figured out. You can instead spend more time on figuring other things out. You need a implementation of ''putc'' for characters and ''puts'' for strings. Also just do the ''#include <stdarg.h>'' if you get compiler complaints about ''vararg'' structures.
<pre>
/*
    Leonard Kevin McGuire Jr (www.kmcg3413.net) (kmcg3413@gmail.com)

    This code is so simple that there is NO reason to add some legal
    wording for copying. Just copy and paste it all you like.
*/

const char *itoh_map = "0123456789ABCDEF";

char* itoh(int i, char *buf)
{
	int		n;
	int		b;
	int		z;
	int		s;
	
	if (sizeof(void*) == 4)
		s = 8;
	if (sizeof(void*) == 8)
		s = 16;
	
	for (z = 0, n = (s - 1); n > -1; --n)
	{
		b = (i >> (n * 4)) & 0xf;
		buf[z] = itoh_map[b];
		++z;
	}
	buf[z] = 0;
	return buf;
}


void kprintf(const char *fmt, ...)
{
	const char 	*p;
	va_list 	argp;
	int 		i;
	char 		*s;
	char 		fmtbuf[256];

	va_start(argp, fmt);

	for(p = fmt; *p != '\0'; p++)
	{
		//kputc('w');
		if(*p != '%')
		{
			kputc(*p);
			continue;
		}

		switch(*++p)
			{
			case 'c':
				i = va_arg(argp, int);
				kputc(i);
				break;
			case 's':
				s = va_arg(argp, char *);
				kputs(s);
				break;
			case 'x':
				i = va_arg(argp, int);
				s = itoh(i, fmtbuf);
				kputs(s);
				break;
			case '%':
				kputc('%');
				break;
		}
	}
	va_end(argp);
}
</pre>
````

<a id="w003150"></a>

## W003150 — ARM Integrator-CP PL110 Dirty

Bron-ID: W003150
Namespace: Main (0)
Revisie: 28052 | Datum: 2023-07-09T19:14:19Z
Bron: https://wiki.osdev.org/ARM_Integrator-CP_PL110_Dirty
Revisie-URL: https://wiki.osdev.org/index.php?title=ARM_Integrator-CP_PL110_Dirty&oldid=28052

````text
{{FirstPerson}}
=== Integrator-CP QEMU PL110 16-Bit Color Example ===
This is quick and dirty really. I just want to get you on your feet with something that will make you enjoy doing this. Although, many people would consider going straight to working on the GUI not the correct way to do it is however very fun for many people. So here you go.

== Prerequisites ==
{| class="wikitable"
|-
! Software
! Why
|-
| QEMU || We are going to use it. We do not properly initialize the hardware. We almost do it correctly, but not quite enough for the real thing. Thats okay.
|-
| C compiler or assembler || You need either a compiler or an assembler. I will show you code for doing it both ways. I will handwrite the assembly so it should be easier to read and work with.
|-
| objcopy || You need something like objcopy on most Linux distributions. What we are going to have to do is copy out the .text section. Like I said this is just really quick and dirty example. We will make a flat binary.
|}

== Memory ==
You will notice I am producing a flat binary output. This output contains no headers and the entry functions begins at the first byte of the image produced. The image is loaded by QEMU to the memory address 0x10000. QEMU supports loading an ELF format image and should
correctly place each image section at the specified address. When you write software for real embedded devices they are generally not going to support this as you will write the image directly to their ROM. A many devices have a secondary ROM area that actually provides support when placed in a special mode to allow you to flash your BOOT image which goes in the lower part of the ROM or somewhere different. This essentially consists of two ROMs in essence where the primary boot code allows you to easily flash the device over USB when a special button is held. If not it jumps to your BOOT code. If it can handle non flat binary formats then this special initial ROM code will support this functionality and you can find it in your boards documentation.

But, for the most part you are going to be uploading a flat binary file.

== C Code ==
<source lang="c">
typedef int(*PFN)(void);

void start(void);


void __attribute__((naked)) entry()
{
	__asm__("mov	sp, #0x60 << 8");
	__asm__("bl	start");
}

#define PL110_CR_EN		0x001
#define PL110_CR_PWR		0x800
#define PL110_IOBASE		0xc0000000
#define PL110_PALBASE		(PL110_IOBASE + 0x200)

typedef unsigned int		uint32;
typedef unsigned char		uint8;
typedef unsigned short		uint16;

typedef struct _PL110MMIO 
{
	uint32		volatile tim0;		//0
	uint32		volatile tim1;		//4
	uint32		volatile tim2;		//8
	uint32		volatile d;		//c
	uint32		volatile upbase;	//10
	uint32		volatile f;		//14
	uint32		volatile g;		//18
	uint32		volatile control;	//1c
} PL110MMIO;

void start(void)
{
	PFN		fn;
	PL110MMIO	*plio;
	int		x;
	uint16		volatile *fb;
	
	plio = (PL110MMIO*)PL110_IOBASE;
	
	/* 640x480 pixels */
	plio->tim0 = 0x3f1f3f9c;
	plio->tim1 = 0x080b61df;
	plio->upbase = 0x200000;
	/* 16-bit color */
	plio->control = 0x1829;
	fb = (uint16*)0x200000;
	for (x = 0; x < (640 * 480) - 10; ++x)
		fb[x] = 0x1f << (5 + 6) | 0xf << 5;
	
	/* uncomment this and the function pointer should crash QEMU if you set it for 8MB of ram or less */
	for(;;);
	fn = (PFN)0x800f20;
	fn();
	return;
}
</source>

A naked function implementation so we can setup the stack, which then calls the actual C function start. Then we initialize the card and draw a light blue color across the screen.

To compile it and produce the binary file to use with QEMU first copy the code above into
a file named ''test.c''. Then execute the following. Your actual binaries will likely differ.
Make sure your using a cross-toolchain for ARM and not your host system unless your host
system is ARM.
<pre>
    ./gcc-arm test.c -nostdlib -o test.o
    ./objcopy-arm -j .text -O binary test.o test.bin
     qemu-system-arm -m 8 -kernel test.bin
</pre>

If all goes well QEMU will display a light blue screen.


== Assembly ==
<source lang="asm">
main:
	eor	r0, r0, r0
	mov	r0, #0xc0 << 24
		
	mov	r1, #0x3f << 24
	add	r1, r1, #0x1f << 16
	add	r1, r1, #0x3f << 8
	add	r1, r1, #0x9c
	str	r1, [r0, #0]
	
	mov	r1, #0x08 << 24
	add	r1, r1, #0x0b << 16
	add	r1, r1, #0x61 << 8
	add	r1, r1, #0xdf
	str	r1, [r0, #4]
	
	mov	r1, #0x20 << 16
	str	r1, [r0, #0x10]
	
	mov	r1, #0x18 << 8
	add	r1, r1, #0x29
	str	r1, [r0, #0x1c]
	
	mov	r2, #0x4b << 12
	mov	r1, #0x20 << 16
	mov	r3, #0x1f
clearscreen:
	strh	r3, [r1], #2
	subs	r2, r2, #1
	bne	clearscreen
	#b	0x800000
lockme:
	b	lockme
</source>

We initialize the card then we draw bright red to the screen.

To assemble it and produce the binary file to use with QEMU first copy the code above into
a file named ''test.asm''. Then execute the following. Your actual binaries will likely differ.
Make sure your using a cross-toolchain for ARM and not your host system unless your host
system is ARM.
<pre>
     ./as-arm test.asm -o test.o
     ./objcopy-arm -j .text -O binary test.o test.bin
     qemu-system-arm -m 8 -kernel test.bin
</pre>

If all goes well QEMU will display a bright red screen.

== More Flexible Compile/Link ==
The 0x10000 is the area in memory this image is going to start at.

=== link.ld ===
<pre>
ENTRY (entry)

SECTIONS
{
    . = 0x10000;
    .text : { *(.text*) *(.rodata*) *(.data*) *(.bss*) *(COMMON) }
     _EOI = .;
}
</pre>

=== script ===
You can notice now we are supporting the compile of multiple sources, and a seperate linking step which uses our linker
script (above). This build scheme supports properly referencing global variables in your code, but still produces a flat
binary file with no header or sections. It also directs any output written to the serial port to stdout.
<pre>
#!/bin/sh
arm-linux-gnueabi-gcc -Wall -Wextra -Werror -nostdlib -nostartfiles -ffreestanding -std=gnu99 -c *.c
arm-linux-gnueabi-ld -T link.ld -o _armos.bin *.o
arm-linux-gnueabi-objcopy -j .text -O binary _armos.bin armos.bin
qemu-system-arm -m 8 -kernel armos.bin -serial stdio
</pre>

See [[ARM_Integrator-CP_Bare_Bones|ARM_Integrator-CP_Bare_Bones]] for writing to the serial port.

== Explanation ==
Essentially, what we did was set just enough to make it work with ''QEMU PC emulator version 0.12.5 (Debian 0.12.5+dfsg-3squeeze1), Copyright (c) 2003-2008 Fabrice Bellard''. If it does not work and you have a different version of QEMU then that could be the problem, but then again make sure you used the correct toolchain.

Now, the real hardware. Well its going to want you to set more values then just that. Also, the pixels are 16-bit in the memory buffer at 0x200000 and they are in 565 format BGR. So blue bits occupy the most significant bits and there is 5 of them. B:5 G:6 R:5 - green has 6 bits. This is a common format and used with DXT1 compression format most graphics cards support.

After we initialize the card we just set the same value in a loop. Now, you will notice that in both the C and the assembly code that I have a loop and a commented out branch instruction or in the C code I have a function pointer which will crash the emulator. Its not going to hard crash it, but it will make the emulator stop and display the registers. This is highly useful as a debugging aid. Since you place it somewhere in your program and it will tell you what all the registers contain so you can debug difficult pieces of code. It can also tell you if the code has deadlocked. How else do you know if the code has completed properly or has deadlocked? You do not know unless you make it do something to tell you. 

Since you have the ability to plot colored pixels on the screen you have another way to debug your operating system that you are going to build a interesting GUI on top on while completely forgetting about the real interesting stuff like processes, threads, timers, priority, disk I/O, devices, memory management, heaps...

''But, having fun is important too it just requires forgetting about all that! So have fun because thats why I made this page.''

[[Category:ARM]]
````
