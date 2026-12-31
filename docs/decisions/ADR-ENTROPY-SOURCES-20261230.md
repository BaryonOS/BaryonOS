# ADR-ENTROPY-SOURCES-20261230 — Random bytes on a physical computer come from the processor and the TPM together

**Status:** Design accepted by Builder on 30 December 2026 ([decision](https://github.com/BaryonOS/BaryonOS/issues/2288#issuecomment-8232661678), an AI in the Builder role). Amends [ADR-043](../DECISIONS.md#adr-043--entropy-as-a-capability-and-a-ring-3-key-service-with-maintained-crypto-crates-b01) and the command list of [TPM2-CRB](../contracts/TPM2-CRB.md). TEST profiles, QEMU and swtpm only.

**Problem:** The only source of random bytes was virtio-rng, a device of a virtual machine. A physical computer has none, so every key was refused there: no account, no installation.

**Decision:**

1. **Which sources count.** Under a hypervisor that offers virtio-rng, that device stays the only source and nothing changes. In every other case the processor (RDSEED) and the TPM (`TPM2_GetRandom`) are both required. A device that calls itself virtio-rng does not count on a computer, because anyone can plug one in. The processor names the hypervisor (CPUID).
2. **One is never enough.** If a source is absent, fails, gives too little or repeats itself, there is no seed and so no key. There is no fallback to the other source, to a clock or to a stored value.
3. **The kernel only hands on.** The broker gives each source by itself, labelled, to a holder of the existing `Entropy` right. It mixes and stores nothing and has no cryptography, as ADR-043 requires. A source outside the required set is refused, also when it works, and so is a holder that names none on a computer.
4. **The service combines.** It tests each share by itself, puts them one after the other with fixed lengths, and uses them as the input of the existing HKDF-SHA-256 step of the existing generator. Joining the outputs of independent sources is the construction of NIST SP 800-90C (2025), section 2.3. Neither source is validated under SP 800-90B, so this is no claim of conformance.
5. **`TPM2_GetRandom` is a typed request.** At most 32 bytes in one command and eight commands for one request. The program chooses the number of bytes and nothing else of the command. Update confirmation and sign-in go first; a request that waits ends in a refusal after 448 ticks (amended 31 December 2026, [#2372](https://github.com/BaryonOS/BaryonOS/issues/2372): 128 before; the PC Client profile lets a TPM take 2 s for each of the two commands of a seed). Those ticks cover the two commands and nothing else: behind another slow command, such as the orderly stop, or with a TPM that also takes its full time to go through Idle after each command, a request can still be refused, which its caller handles like any other failed request. A TPM may give fewer bytes than asked, which uses up one of the eight. It may also ask for the same command again (`TPM_RC_RETRY`, `TPM_RC_TESTING`, `TPM_RC_YIELDED`): the kernel then waits 10 ticks before it asks, within the same 448 ticks. Every other error ends the request. Buffers are erased after each command.
6. **RDSEED in its 64-bit form only.** AMD-SB-7055 describes processors whose 16-bit and 32-bit forms can return zero and report success. A word that is zero, all ones or equal to the one before is a fault of the source.
7. **Identifiers.** A number that only has to differ, such as the name of a disk, may come from the processor alone, through a call that is named for it. It never goes into a key, a nonce or a token. Numbers that protect a connection come from a generator in the network service with one seed from both sources: DNS IDs and ports, DHCP numbers, and the seed of the TCP stack.
8. **The loader follows the same rule.** It makes the token of an installation and the secrets of its TPM sessions. Under a hypervisor with `EFI_RNG_PROTOCOL` it uses that, as before. In every other case both sources are required; what `EFI_RNG_PROTOCOL` gives there is mixed in and never counts. Each kind of secret has a seed of its own and a label of its own. Both sources are tried before the first lasting write, so a refusal of an installation changes nothing.
9. **Visible.** The log names the sources that are in use and the one that failed, never a value. First use tells the person that the computer cannot make safe keys.
10. **A new seed keeps the old state.** A reseed mixes the state of the generator with the new bytes, so a source that gets worse later takes nothing away.
11. **Late is not broken** (amended 31 December 2026, [#2327](https://github.com/BaryonOS/BaryonOS/issues/2327)). A source of a computer can be busy or answer too late. The Key Service and the network service then make at most ten new attempts, after 2, 4, 8, 16 and 32 seconds and then after 60 seconds each time. Every attempt starts with new bytes from both sources and new health tests; nothing of the last one is kept. Between two attempts the TPM is free for sign-in and an update. A source that repeats itself, is stuck, is absent or returns an error is a fault, not a delay, and these attempts do not cover it. The kernel remembers a processor that repeats a word, and a TPM whose answer to one request of 16 bytes or more repeats itself; it refuses that source to everyone until the next start. It does not compare separate or shorter answers of a TPM. Meanwhile no key is made: a request is refused, or waits in its queue behind sign-in, and Files says that protected files are unavailable; it lists them again on a refresh once the keys are there. After the last attempt the refusal stays until the next start.

**Limits:**

- In a virtual machine the loader still trusts `EFI_RNG_PROTOCOL` alone, as before. Its firmware may take that from the processor only, while the kernel then asks for both sources.
- A TPM that takes a command and then neither answers nor obeys the cancel is closed until the next start, for random bytes and for sign-in. The new attempts of point 11 cannot help there.
- Init starts a network service that ended again, at most three times, and each start has its own attempts. So a TPM that fails in another way than by repeating within one answer can be asked again there. The Key Service is not started again.
- The Key Service gives init the same answer for a late source as for a fault. So after a fault init also asks every two seconds, for at most ten minutes; no key exists then.
- While the Key Service makes an attempt it answers nobody, so init can wait some seconds for it.
- Sign-in in an update trial still asks for its seed once a second, as before; point 11 is not about it.
- The health tests find a source that is stuck. They say nothing about the quality of its bytes.
- The answer of a TPM travels over a bus. Someone with the computer open can read or change it. That is one reason why it never counts alone.
- A processor that is made to deceive can also lie about the hypervisor. Nothing in software can rule that out.
- The generator of the Key Service reads the TPM at its start only. Later reseeds take new bytes from the processor and carry the earlier state on.
- The network service no longer asks for each number, so its later numbers rest on the seed of its start.
- Each write of an update index takes a new policy nonce. A source that fails between two of them stops the loader halfway, as any failure of the TPM does.
- The product kernel with sign-in still stops on a machine that names no hypervisor ([#667](https://github.com/BaryonOS/BaryonOS/issues/667)). The trials take virtio-rng away but keep the hypervisor bit; the rule without that bit has a host test only.
- Everything here was run on an emulated processor and a software TPM. No physical processor, TPM or firmware was tested.

**Rejected:**

- *The processor alone, or the TPM alone.* A single fault or a single dishonest maker would then decide every key.
- *Mixing in the kernel.* That puts cryptography in the kernel, against ADR-043.
- *Timing of interrupts or devices as a source.* It needs an entropy estimate for each computer that this project cannot support.
- *`EFI_RNG_PROTOCOL` as a counted source.* Its origin is unknown and often the same processor instruction. Not every firmware has it: OVMF 2024.02 offers none without virtio-rng.
- *A seed kept on the disk.* A copied or restored disk would repeat it.

**Falsified if:** on a computer a key, token or session secret is made with one source; a failure of one source leads to a key; a computer uses virtio-rng; a random value appears in a log; or a virtual machine with virtio-rng behaves differently.

**Rollback:** Revert the change. A virtual machine keeps its source; a computer refuses every key again. No stored format changes.
