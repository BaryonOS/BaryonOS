# ADR-ENTROPY-SOURCES-20261230 — Random bytes on a physical computer come from the processor and the TPM together

**Status:** Design accepted by Builder on 30 December 2026 ([decision](https://github.com/BaryonOS/BaryonOS/issues/2288#issuecomment-8232661678), an AI in the Builder role). Amends [ADR-043](../DECISIONS.md#adr-043--entropy-as-a-capability-and-a-ring-3-key-service-with-maintained-crypto-crates-b01) and the command list of [TPM2-CRB](../contracts/TPM2-CRB.md). TEST profiles, QEMU and swtpm only.

**Problem:** The only source of random bytes was virtio-rng, a device of a virtual machine. A physical computer has none, so every key was refused there: no account, no installation.

**Decision:**

1. **Which sources count.** Under a hypervisor that offers virtio-rng, that device stays the only source and nothing changes. In every other case the processor (RDSEED) and the TPM (`TPM2_GetRandom`) are both required. A device that calls itself virtio-rng does not count on a computer, because anyone can plug one in. The processor names the hypervisor (CPUID).
2. **One is never enough.** If a source is absent, fails, gives too little or repeats itself, there is no seed and so no key. There is no fallback to the other source, to a clock or to a stored value.
3. **The kernel only hands on.** The broker gives each source by itself, labelled, to a holder of the existing `Entropy` right. It mixes and stores nothing and has no cryptography, as ADR-043 requires. A source outside the required set is refused, also when it works, and so is a holder that names none on a computer.
4. **The service combines.** It tests each share by itself, puts them one after the other with fixed lengths, and uses them as the input of the existing HKDF-SHA-256 step of the existing generator. Joining the outputs of independent sources is the construction of NIST SP 800-90C (2025), section 2.3. Neither source is validated under SP 800-90B, so this is no claim of conformance.
5. **`TPM2_GetRandom` is a typed request.** At most 32 bytes in one command and eight commands for one request. The program chooses the number of bytes and nothing else of the command. Update confirmation and sign-in go first; a request that waits ends in a refusal after 128 ticks. A TPM may give fewer bytes than asked or ask for the same command again (`TPM_RC_RETRY`, `TPM_RC_TESTING`, `TPM_RC_YIELDED`); both use up one of the eight. Every other error ends the request. Buffers are erased after each command.
6. **RDSEED in its 64-bit form only.** AMD-SB-7055 describes processors whose 16-bit and 32-bit forms can return zero and report success. A word that is zero, all ones or equal to the one before is a fault of the source.
7. **Identifiers.** A number that only has to differ, such as the name of a disk, may come from the processor alone, through a call that is named for it. It never goes into a key, a nonce or a token. Numbers that protect a connection come from a generator in the network service with one seed from both sources: DNS IDs and ports, DHCP numbers, and the seed of the TCP stack.
8. **The loader follows the same rule.** It makes the token of an installation and the secrets of its TPM sessions. Under a hypervisor with `EFI_RNG_PROTOCOL` it uses that, as before. In every other case both sources are required; what `EFI_RNG_PROTOCOL` gives there is mixed in and never counts. Each kind of secret has a seed of its own and a label of its own. Both sources are tried before the first lasting write, so a refusal of an installation changes nothing.
9. **Visible.** The log names the sources that are in use and the one that failed, never a value. First use tells the person that the computer cannot make safe keys.
10. **A new seed keeps the old state.** A reseed mixes the state of the generator with the new bytes, so a source that gets worse later takes nothing away.

**Limits:**

- In a virtual machine the loader still trusts `EFI_RNG_PROTOCOL` alone, as before. Its firmware may take that from the processor only, while the kernel then asks for both sources.
- A TPM that answers too late is asked again for about four seconds. After that the key service refuses every key until the next start. A physical TPM may be slower than the software TPM of these trials.
- The health tests find a source that is stuck. They say nothing about the quality of its bytes.
- The answer of a TPM travels over a bus. Someone with the computer open can read or change it. That is one reason why it never counts alone.
- A processor that is made to deceive can also lie about the hypervisor. Nothing in software can rule that out.
- The generator of the Key Service reads the TPM at its start only. Later reseeds take new bytes from the processor and carry the earlier state on.
- The network service no longer asks for each number, so its later numbers rest on the seed of its start.
- The TCP stack (smoltcp) makes its sequence numbers from that seed with a generator that is not cryptographic, and its source ports count up. Someone who sees several of them may predict the next. The product has no program that opens a TCP connection yet; this must change before it does ([#2304](https://github.com/BaryonOS/BaryonOS/issues/2304)).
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
