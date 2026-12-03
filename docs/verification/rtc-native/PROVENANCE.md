# PROVENANCE — sanitised copy of `docs/verification/rtc-native`

**Sanitised copy, not the original.** On 3 December 2026 this evidence group was sanitised in place under
the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and the
in-place exception of ADR-SANITISATION-PROCEDURE-20261202, following K's batch 2a plan
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7354051356), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7375355275)
and the guard's sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain
in the repository history at base commit `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`; the group is byte-identical on `main`
from that commit through `05c282d3baf6cc6c59963bfcfa1f668ba5283e79`, the commit this branch was cut from.

## Classification

- Hash-bound. The one binder is `SHA256SUMS` (31 changed entries); its paths are relative to the repository root, so check it from there: `sha256sum -c docs/verification/rtc-native/SHA256SUMS`.
  No other file in the group records the SHA-256 of a changed file.
- Pre-existing entry, left unchanged (B's answer Q3): the `SHA256SUMS` entry for `README.md` does not match
  the README at the base commit. It is a dated binding to an earlier README version and fails identically
  at the base commit. Verification route: `git show c057d864:docs/verification/rtc-native/README.md | sha256sum` equals
  the listed value `ac1eff95f8e879e94145d1e85ead505de3620d0a0907ed1a0c0f646103405fe0` (so does the version of #63, `ad2b981f`). Recomputing it would
  claim that the binder covered bytes it never covered. `README.md` itself is not changed.
- References outside the group: a search of `main` for the full SHA-256 and the git blob ID (40 and 12
  characters) of every changed file found none. No file under `tools/`, `tests/` or `.github/` reads
  `SHA256SUMS`; `native-rtc.yml` names only build and target directories.
- No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- Not signed. Regeneration was not used: the group is bound to its historical sources and run environment, so a rerun on current `main` would be new evidence, not a replacement.

## What changed

- Local account paths: the Linux home directory of the account became `<home>` (231); the GitHub user name inside a local directory segment became `<user>` where a further path segment follows it (229).
- Rule 4 (R′ only), local checkout directory below `<home>` named after the GitHub user, at the end of a
  path without a trailing separator → `<checkout>`: exactly 2 substitutions, one each in `preflight.json`
  and `logs/m2-host-tests.json`. The tail removed there holds a local environment label and a worktree
  name; R's `<user>` rule does not apply because no further path segment follows. `<checkout>` is the
  placeholder of ADR-SANITISATION-PROCEDURE-20261202.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless every binder entry holds the final hash and no earlier hash remains. No other byte changed.
- Not changed, by decision: the public GitHub user name on its own as a historical branch name in one `README.md` sentence and in GitHub URLs. Under the project-owner decision of 2 December 2026 (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346119685) and B's answer Q4 the bare public handle is not a finding; no home path, account name or host name remains beside it.

## Tool

R′ is R (`docs/verification/gui-idle-20261102/sanitise_paths.py` on `main`, git blob `1ea611420602895d76519dddaba3f90485a579c8`, reviewed on #699) plus rule 4, its docstring line and
`<checkout>` in the `changed_bytes` text. This directory holds the committed copy of the tool,
`sanitise_paths.py` (R′, git blob `416cbf71cfd226075469d400729fb92a73beffe1`), which was run once here. `provenance.json` records
the tool under the key `tool` (path, blob ID, base tool blob, difference); that key was added after the run
by a recorded, value-free step that changed nothing else in the record. The difference to R was checked
by running R and R′ on separate copies of the base group: the outputs differ only in the two rule-4 lines
and in the two `SHA256SUMS` entries of those files.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I -B sanitise_paths.py <base-commit>`, run once on
the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. The tool refuses to run when `provenance.json` exists, so a rerun cannot replace this record.

## Files (32)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `4662544b9b71ccca63cb70e43d7b0107b1972eb862fa4ccd1da50b6e167bd02a` | `8b7f47e792d24a1c55c60b8c6afa5aeebd5b9ed12135f70c5507f6236acab597` |
| `century-rejected-report.json` | paths | `21e7cf7db1849f142e51ae7cad484ba64cecbed0a446ab30b023eb2eb4b2cd2e` | `9893aa4f4479c1552a8c25b1332568f3efa3c79faa473cb5a3e043b9b44b3101` |
| `epoch-rejected-report.json` | paths | `1236fa5455ed4815c73fba9ba67ccd1dd3af944eb841e9c91e314928f4dc8df6` | `d638ec0c501b4ff71db232a4b36164f41d35b6acd773a4b7028b1ce8f355cd87` |
| `logs/century-firmware-rejected.txt` | paths | `a81618b4084b29f035a4bbb56ba971796a51f885434add7ef7eb07b0e582b52a` | `45815d519ddc79e4679d93ff0cadeb96acf2ed149b90314d97e0c7d96cf45567` |
| `logs/epoch-firmware-rejected.txt` | paths | `481d872633726b8bb68e3f7b618f54e99b92f8177f86d8babac5996919eaee6e` | `25b558d06c20417331f484bf427c70c1e22500339973851dd372559342182372` |
| `logs/exclusivity-negative.txt` | paths | `74850c99b0797bfb6260b66808ffd2b9f90ec484032c39ece134461a397f6202` | `427fc620fd26edd061bc3e1a8e3db5a677e9911cd81545cb356d26ea1346a555` |
| `logs/kernel-clippy.txt` | paths | `9029b1b90adb48dd1739c37d34d784c6d0030e30401845877f34c8ab92aa7797` | `4305b9614aef609fb24e89c40d5e581cd912d64ff9425b38854f5882d5f3b9f1` |
| `logs/m2-host-tests.json` | paths | `4eca264d55170be88f28af186beb87305d3f9974011c592085ad8af3e6e84c6b` | `04b4de3328cf00f68a96b2d3cdb8dd687ee708122caa482f92d76718c71c0ba2` |
| `logs/m2-host-tests.stderr.txt` | paths | `cb784c4d11f8d0a7fcf761d5bd3c33f21f2cb84fd34fbe355f6ec027d15913fa` | `603cde6e340ad4aada754fb2f99513ea4d17a4640b8df39c31a8a23ef490a5b5` |
| `logs/m2-verifier.txt` | paths | `b16e5f82f8f1ff1b9bdd5c7af158cc18e8a5ccc8d3a4e202c661d102ddb53cd9` | `939fdf9cdb7af4bb7d621d703f9cfbd8a84d15997f88c5371b46e5d6b486f98a` |
| `logs/m6c-build.txt` | paths | `fe6ebe5c747f0ef204dc6ec2be1ed502556249af8b4df1e1e312444a94cc0547` | `d0cc266fcdf56e8e504aec4ebd19b9b10316eea4d3c2d796930d0ceaab0c7f3d` |
| `logs/m6c-native.txt` | paths | `ac000ad8a36d43a101174c511cc75412238650ed8e5b618015a98d9b630fc4ca` | `cca999fa1d4180443cddc93175f39cf64b0311fca5e087e752a608043e314dae` |
| `logs/rtc-native-final.txt` | paths | `6c2812285c16b2c040b5ae81a8c9038f9f5539ed63a21b08a5232843a89154e3` | `fb9ce63bada8f3de9a4f5e1361554a51a0bbad1802971a6fb8465e69c318c52f` |
| `logs/tests-host-final.txt` | paths | `74106ffc71405568597d17b285eedb79c567aef77302da8a5b2add6a3a604084` | `004016d48fb03bdfa9df3cfa180e1e480b6f78ac7a6b81054d45a4c31c815472` |
| `m2-regression.json` | paths | `11953766359715cabb0a57c2f06476d836f3f1d69456234eb153f6ab3b61f263` | `e1cd0c5bf9960182c9b94fc74fbec40830378a832ff611d28c38a46b1782da76` |
| `m2-runs/kernel-fault-stops-controlled/result.json` | paths | `f6673891ecd323f7210b530b810fd8df4f9a3a3d4eebb7c5b212d3b618f3e64b` | `a58b055ecf524392793e994a2eee5656689be35fb7dcd102f8cb166dbc6fd67a` |
| `m2-runs/m1-regression/result.json` | paths | `3507ad40460c41e4d859af7243fdd248cd535feffed090fe0794cc3cb61b03c1` | `1bd3c129bb4ebc893a949ee436964d38422ae479fdd525f8cc01007b8b0ac354` |
| `m2-runs/own-cr3-frame-ownership-wx/result.json` | paths | `6145b32cd78682cee9f46aacacb53bf0489e54335d87ac8897309d275bdf25a4` | `0a848d5b2b92661278c77bda7316b19ff0413e10e9370ab684868e2b266dd177` |
| `m2-runs/test-m2-absent/result.json` | paths | `476e299d708406cf9f9c7c855496a22e2ecddf2e8198f3d8341741da4d390a58` | `58985ba3ba320bcc4925860c5d49d7ce94af43825ec44d6bf5baec7763382430` |
| `m2-runs/test-m2-nx/result.json` | paths | `50c9423a299765eb8d4ae9bbf836d41c52e50cae0b9541f167c45e40396f89eb` | `8c08fc97f6bb2e0e2d8f9125a29103ba51a1eac5571f4356059fb0993536c20f` |
| `m2-runs/test-m2-ro/result.json` | paths | `7e00d129e26ccc9f9a8c518ff1695f88afe8d9c4addc4936dd7ef3d3b1990718` | `1264f8a1b849a44d165d252440044afde541a1533de83bc6f03e852c80be672c` |
| `m2-runs/unusable-main-stack-double-fault-ist/result.json` | paths | `961207e1b2dc7a5417556bce124208cb01fa2d5930a1a3df9c9f579ebb4b7785` | `3af194d1dd5105cf80516cd420490022cab03d69556b6a686ba911db1379aa22` |
| `m6c-run/result.json` | paths | `36e6ec61f50844391e48982fa10b70eb884dc47e18bdf63d6badbd5d465b6410` | `3f886d661529e95c52b0e2f064adeccfcd7da20fc1dea16486d4e1030895f312` |
| `preflight.json` | paths | `3c34e6daf006ff2b75b1910195e30724a65d758a6d94a4729a08b77b36a750f2` | `5eba16d03b9a5cbca61ea49887f938289c562b17cd41193d67d070a297b2052f` |
| `rtc-report.json` | paths | `f90350bbc5a4ea346ef4885b9afa71bfc002a55530829fea68414ad3fa1d6062` | `65d1dd4edfbe31d0d86ed2d3e1f654eab487a65c3f7e0f23e02798b3ed009390` |
| `rtc-runs/century-rejected/result.json` | paths | `8e79f254964280b0996df903830c8b878cbde0169811af5d5d126ee10fefda9b` | `a9f32743a1794cfedb350e4d1d3f39c52859ece9017bf762ae204abdb0ed35dd` |
| `rtc-runs/current/result.json` | paths | `a2684aadc085a441fc717b94e0e91f24f5d845e8daf2ffc1da1c9a35ebd9423f` | `03019d4dcc125b32df199168105f6300759cf1192b7efa77ccdd770d40d7ab6a` |
| `rtc-runs/epoch-rejected/result.json` | paths | `d711bae55d6f980911904f0e2b5cf11f3be0352034ebabc1f6627005e0c54862` | `33c324633edb72ef64cadfebc66a44f4d6539006a27e906015a3e1dfa378919e` |
| `rtc-runs/future/result.json` | paths | `b33cba4942b00e11ef8c87f6c5169ce56abf04c901e4a6891f20a686c02e4d63` | `bf729cda04bde1d1c06640a25fcf56a4564330b039a5ca9220a03e65f0f777eb` |
| `rtc-runs/leap/result.json` | paths | `cd0a9c6e990cfabfa64ee8615d150724eb589c14c9c23d7e83846a089f714ac9` | `40467051eafc53941ea2bac9709ea1a82c2ab11d17da340835495814cfc9a9b8` |
| `rtc-runs/millennium/result.json` | paths | `dd4f964a3a52b5419273faf50cfd8245944e330da17f73462582f7c0d598ff3c` | `b45c26a9eb08860951b4feaf13bec4befb9b4cc890b567d41a25fe433b01a713` |
| `rtc-runs/y2038/result.json` | paths | `afa831f8ea62e1858537f036c9cabab5d70655caae33777c615348d7daf25468` | `2db16a35a8821a011b4c66f30f5d3089b2c015127c14082f8212975116725107` |
