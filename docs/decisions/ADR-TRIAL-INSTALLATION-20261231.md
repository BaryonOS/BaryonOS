# ADR-TRIAL-INSTALLATION-20261231 — Sign-in on a physical TPM, and a first trial installation

**Status:** Proposed, 31 December 2026, by the Builder role. Items 1 to 4 are decisions of that role
after an independent reading. **Item 5 is an exception to a hardware security condition. The project
owner approved it on 31 December 2026, for this one trial only.** Nothing here is built. The stop
`NOT_A_VIRTUAL_MACHINE` in the kernel and the hold on physical disks stay.

## Context

The sign-in runs only in a virtual machine. [`TPM2-CRB.md`](../contracts/TPM2-CRB.md) and
ADR-O2-RECOVERY-20261210 list what must hold before it uses a physical TPM. The
[inventory of 31 December](https://github.com/BaryonOS/BaryonOS/issues/1741#issuecomment-8250578522)
leaves some points to the Builder role. The first use is a trial installation on one test computer
without data that anybody needs.

**Decision:**

**1. C2: no separate `MARK_VERIFY` for now.** The only decision that needs a verified mark today is
the renewal of a forgotten password. `Renew` verifies the stored mark in the kernel before it signs.
A separate operation comes with the full check after a changed PCR 7 (ADR-O2-RECOVERY-20261210,
item 3), in the same change. Until then a changed PCR 7, for example after a firmware update or a
change of the Secure Boot setting, closes the account and nothing in the system repairs that. This is
acceptable for a trial. It must be solved before a release.

**2. C6: `NV_UndefineSpace` for one purpose.** C6 excludes the command except inside `DefineEpoch`:

- the kernel composes it, with the empty owner password, for one of the eight epoch indices;
- only the AUTH process with the enrolment right can start it, and never in a recovery start;
- no operation removes an index without defining it again.

A removed counter cannot bring back an old approval as long as the TPM starts a new counter no lower
than an earlier one. That was seen with the software TPM and has to be measured on a physical one.
What stays possible is that a compromised AUTH makes an account unusable. The removal itself tells it
nothing. AUTH receives the password at each sign-in, so a compromised AUTH can read it there, with or
without this right.

**3. C7: the enrolment right ends at the first sign-in.** An ordinary start gives AUTH the right,
because the kernel does not know whether an account exists. The kernel takes it back for the rest of
the start at the first successful `Unseal`. An AUTH process that starts again does not get it back.
The creation of an account does such an `Unseal` last in the TPM, and then writes to the disk. When
that write fails, a second try needs a restart, and the page has to say so. A creation that fails
before its `Unseal` keeps the right. A change of the
password or a second account needs its own bounded right, in the change that builds it. Before the
first sign-in of a start the limit of item 2 remains. This is built and tested before the stop in the
kernel may go.

**4. Owner, endorsement and lockout passwords of the TPM.**

- *Owner and endorsement password.* The system sets neither. A TPM that has one, or whose owner
  hierarchy is off, is refused before the disk is changed. The loader of the installation medium does
  this today (`Refusal::TpmRefuses` and `TpmKey`). The system never tries to guess, replace or clear
  one. Only a TPM clear in the firmware removes it, and that needs the person who owns the computer.
- *Lockout password.* One that is set is no reason to refuse: then nobody without that password can reset
  the count of wrong attempts. A system that was on the computer before may still know it.
- *Limits on wrong attempts.* The loader of the medium reads them and changes nothing. It refuses a
  TPM that is locked out now, that allows no attempt or more than 32, or that forgets an attempt in
  less than 600 seconds or has 0 there: with 0 the protection is off. The time until the lockout
  password works again is no reason to refuse; 0 there means only after a restart. These are the values of the design for the provisioning test.
  The ordinary loader repeats the check at each start in which the sign-in is offered.
- *For a release* an empty lockout password is not enough, because every program that can send
  commands to the TPM can then reset the count. The proposal is that the registration sets the limits
  and then a random lockout password that nobody keeps. Undoing it takes a TPM clear. This changes a
  physical TPM for good, so it is a separate decision with the approval of the project owner. The
  trial does not do it.

**5. A trial without Secure Boot (approved by the project owner on 31 December 2026).** Item 8 of
ADR-O2-RECOVERY-20261210 requires that Secure Boot is enforced on every device and in every profile,
and item 3 there allows no approval while it is off. This is a temporary exception to those two
sentences, only within all of these limits. The project owner approved one trial computer, a
throwaway password, no own documents, no network, the word "trial" always on the screen, and erasing
and installing again afterwards. The other limits below are stricter and come from the Builder role.
The approval covers nothing else: erasing the disk, a TPM clear, a change in the firmware and lifting
the hold on that disk each need an approval of their own.

1. **One computer.** The image is built locally with the name of the endorsement key of that TPM.
   Loader and installer compare it, after the TPM has proved the key, and refuse every other
   computer. That name and the image are not published.
2. **A trial that says so.** It is a build profile of its own. No ordinary or release profile can
   contain it, and no setting turns it on. Installer, sign-in page and desktop say all the time that
   this is a trial, that it does not protect data, and that no own documents belong on it.
3. **No real secrets.** The password and the recovery key are used nowhere else. No own documents, no
   accounts of others, no network connection.
4. **No release and no way to one.** The image is not distributed. A release refuses the registration
   and the account of a trial. Going on means ending the trial (see below) and installing on an empty disk.
   Erasing the disk alone is not enough: the firmware and the TPM keep the finished registration, and the
   installer refuses.
5. **Everything else stays.** Memory protection for devices, the checks of the images, the recovery
   slots, the encrypted TPM sessions of [#2380](https://github.com/BaryonOS/BaryonOS/issues/2380),
   items 1 to 4 above and the conditions for the disk are not part of the exception.
6. **It ends** when the first image with a real signature exists, or earlier when the project owner
   says so. The profile is then removed.

*How a trial ends.* Only the installation medium of that trial offers it, on the computer that its image
names, after the TPM has proved its key, on a page of its own with a key that a person presses. It removes a
closed list: the counters of the accounts, the four update indices, the version floor and the registration.
It never clears the TPM and never erases the disk. Anything that is not of this trial, and an owner password
on the TPM, is a refusal without a change. Afterwards the password of the trial opens nothing again.
The recovery key does not depend on the TPM, so it may still open what is on the disk until the disk is
erased. This is
an exception to "a finished registration is never cleared" (ADR-B03-PRODUCT-TPM-20261217) for this profile
only. Using it on a physical TPM needs its own approval of the project owner. When it fails, a TPM clear and
erasing the firmware variables remain, where the firmware offers both.

*What protection is missing in the trial:*

- Someone who can touch the computer can start another program or replace the loader. Without Secure
  Boot the TPM sees no difference between two unsigned loaders. A replaced loader can record the
  password at the next sign-in, and the recovery key when it is typed or shown.
- Such a program can bring the TPM into the state in which it accepts attempts at the password. When
  the lockout password is empty, it can also reset the count, so nothing limits the guesses.
- The private halves of the test keys are public. The signature of an image therefore finds damage,
  not an attacker.
- Documents are not encrypted on the disk yet, with or without Secure Boot.
- A change in the firmware can make the account unusable for good (item 1).

So a sign-in in the trial shows that the function works on a physical TPM. It is no evidence of
protection, and no criterion that needs Secure Boot may use it.

**Alternative for item 5: own keys in the firmware.** The firmware can enrol a certificate of the
project, with the private key kept offline on the side of the project owner. Then Secure Boot is
enforced and the first two gaps mostly close. It changes the keys in the firmware, and some computers
do not start any more when the factory keys are gone. It is the next step, with a tested way back
(step B-R3 of [PHYSICAL-TEST-PACKAGE.md](../implementation/PHYSICAL-TEST-PACKAGE.md)), and not the first one.

## Order

1. A read-only start reads the place and form of the TPM, P-384, the limits of item 4 and whether
   passwords are set. It writes nothing to the TPM and creates no key. The name of the endorsement key
   needs a temporary key inside the TPM and is therefore a second, separate step.
2. The repairs from the comparison with the profile of the TCG (#2384), encrypted sessions (#2380),
   and items 3 and 4. Another place of the TPM (step 2 of #2325) only when the read-out shows that the
   trial computer needs it.
3. A measurement without an account: how long the commands take, whether a cancelled command ends in
   time, whether PCR 7 is the same at each start, and whether an orderly stop prevents a counted
   attempt. `native-tpm-measure` does this ([TPM2-CRB.md](../contracts/TPM2-CRB.md)); it writes to the TPM
   and removes that again, so a physical TPM needs its own approval of the project owner.
4. The trial installation. Each of these needs its own approval of the project owner for that
   computer: erasing the disk and lifting its hold, a TPM clear, a change in the firmware.

The time that the lockout page shows (#1675) may still be wrong in the trial. It must be right before
a release.

## Limits

- Made by reading. No physical TPM was used and no test was run for it.
- Someone who records the traffic to a separate TPM chip and later breaks P-384 can guess the
  password when they also have the disk. For the trial this has no weight, because the password is
  used nowhere else. For a release the project owner still has to accept that risk.

**Rollback:** revert this file and its paragraph in ADR-O2-RECOVERY-20261210. The sign-in then stays
limited to virtual machines.
