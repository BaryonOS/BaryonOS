# Updates, startup and recovery

Consider a system that loses power while applying an update. A signature can establish that a candidate comes from an authorised source. It cannot establish that the candidate starts correctly or that a user can recover the previous work.

## Four checks for one update

1. **Before installation.** Verify the candidate and the version policy. The [signed update contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/B03-SIGNED-UPDATES.md) and [B03 acceptance report](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/B03-ACCEPTANCE.md) identify the test profile and failure cases.
2. **During startup.** Establish the path from firmware to loader. The [Secure Boot test chain](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/B04-SECURE-BOOT-TEST-CHAIN.md) uses disposable virtual machines and test keys. It supplies evidence for a specific link.
3. **During a trial boot.** The [trial-boot design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/B03-REL05-TRIAL-BOOT-TPM.md) asks when a candidate can become the confirmed version. The [TPM decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-B03-PRODUCT-TPM-20261217.md) selects the update trust anchor as the first product consumer. Detecting a [TPM interface](https://github.com/BaryonOS/BaryonOS/blob/main/docs/contracts/TPM2-CRB.md) alone cannot demonstrate that policy.
4. **After recovery.** Check the running version, reopen data and test a separate restore. The [patch and upgrade tasks](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-RELEASE-ACCEPTANCE-20261220.md) also require tracing a reported problem to the actual running fix.

## A locked session

Locking raises a different question. What happens to outstanding operations and old authority? The [keyring lock contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/B01-KEYRING-LOCK.md), [SDK client](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/KEYRING-SDK-CLIENT.md) and [protected records](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/B02-SECURE-RECORDS.md) describe the relevant interfaces. A result about key management does not automatically cover all storage, account switching or recovery paths.

## Reporting and review

Use the [security policy](https://github.com/BaryonOS/BaryonOS/blob/main/SECURITY.md) for confidential reporting. Keep sensitive details out of public issues and logs. The [review scope](https://github.com/BaryonOS/BaryonOS/blob/main/docs/security-review/B05-REVIEW-SCOPE.md) and [review decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-SECURITY-REVIEW-PHASES-20261219.md) distinguish automated checks, technical review and independent human assessment. The [release record](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) identifies the evidence still needed.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
