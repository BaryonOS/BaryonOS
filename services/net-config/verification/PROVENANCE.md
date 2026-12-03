# PROVENANCE — sanitised copy of `services/net-config/verification`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the route of K's sanitisation plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845) and B's
pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671), applied to this group,
and the guard's sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain in the
repository history at `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## Classification

- Hash-bound. The binders and their changed entries are `address-lifecycle/SHA256SUMS` (14), `coordinator/SHA256SUMS` (36), `decline/SHA256SUMS` (25), `initial-configuration-red.json` (1), `shared-control/SHA256SUMS` (22). No binder lists itself, and no other
  file in the group records the SHA-256 of a changed file.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain.
- References outside the group: a search of `main` at the base commit for the full original SHA-256 and the
  git blob id of every changed file, including every `SHA256SUMS` file, found none.
- Regeneration was not used. The runs are bound to the recorded sources `2c0e37af` (`address-lifecycle/`),
  `f16062b9` and `03277a74` (`coordinator/`), `d7e7e434` (`decline/`) and `f6d9f1f7` (`shared-control/`), and
  the root records to `f16062b9`, `f6d9f1f7` and `d7e7e434`, all recorded in October 2026. A rerun would
  produce new measurements in a new environment: new evidence, not a replacement. No criterion depends on a
  rerun verdict.
- Files without a home path are unchanged, including `README.md`.

## What changed

- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user name inside
  a local directory name became `<user>` where a further path segment follows it.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file
  was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless
  every binder entry holds the final hash and no earlier hash remains. No other byte changed.
- Not changed, by decision: the public GitHub user name alone, in the historical branch name and as the last
  segment of the recorded worktree directory name. Under the project-owner decision of 2 December 2026
  (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346119685) the public handle on its own is not a finding; no home path, account name or host name
  remains beside it.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the
unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`: the tool
reviewed on #699 (`docs/verification/gui-idle-20261102/sanitise_paths.py` on that pull request), kept as one
copy at `docs/verification/full-release-ipc-drop-system/sanitise_paths.py` (added by pull request #714). It works
recursively on its own directory, so a byte-identical copy was placed in this group root for its single run
and removed afterwards. It refuses to run when `provenance.json` exists. `provenance.json` is the
machine-readable form of this record, including every binder entry with its old and new value.

## Files (103)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `address-lifecycle/SHA256SUMS` | re-hashed binder | `8ac89b957ca7e91aee6ccb173af991e764a41f77fd49560813313b751d441126` | `0a1c82585da7034dbd36f9395b4e9359d4b696dd4ab31a53b236d77d05baa25b` |
| `address-lifecycle/configuration-fixed-host.txt` | paths | `7acc694d7dc998d45c68338d13cafda54389ed82559d89d5c5ad58be87f29b04` | `7bcf77f33dff4dcd44fc5e712811164b2fc6d6172869035b5c75916304bbe7ac` |
| `address-lifecycle/gates.json` | paths | `5ce7b62626d107080e71f07e542bca7ad0a1a34ed3ce7411bb1c54206e2829d2` | `590d9aeeab2300637e99fbbb440ba0dbff465ab268812a89ebe63430034d32b7` |
| `address-lifecycle/net-protocol-clippy.json` | paths | `5f48a4c741bb7b453b0f42a743ff14987ae020c6942f30a479c985f4816997d2` | `62c177a8f727ef25c651d20cf1be51d0082c2f83c6885f8eae94b78253e7f1e5` |
| `address-lifecycle/net-protocol-clippy.stderr.txt` | paths | `bac9bc61c833286e0b67c621ea6c0fa8715e050e290cb2b5b7593d6cb39fe547` | `d9c710bcd0b6d80917caf34bc072f26a6e3e33ec1e071ea69e47292959cb49ec` |
| `address-lifecycle/net-protocol-fmt.json` | paths | `c4d2069b28e30212aa3cab2501e4362ebf97df2a11325705b7b297762bbc1ad7` | `7a0bb58ad1ae1e91ff6463833e64a239f83c7ba262f1ab19f716a327be0fc9dc` |
| `address-lifecycle/net-protocol-test.json` | paths | `e281cf1c6dbcda2179785d24b0a6705c25f33dfe9b82257ba7e5be5b81dba273` | `5e890d055879a2d3b617a0835aa39e39a717822ff4f908f5a1ac806b8c3a7a65` |
| `address-lifecycle/net-protocol-test.stderr.txt` | paths | `81d31736467897004a0d0e21f2a00c0cc7c7167bb9469627c891cf5ba32c021e` | `56289a2e902af45ecc69290833a90d92cc1b410212682288d59700f4d3e215e2` |
| `address-lifecycle/net-stack-clippy.json` | paths | `0bc3b32ff2ed6237e322ac21d066e87c1a5b0a7efaa765fe4ff6d44a7aada6f3` | `e21932962a6f1549ce5229e46ffe46c6b3ea0caebc37bfa773e5225104350587` |
| `address-lifecycle/net-stack-clippy.stderr.txt` | paths | `c42463b14fd4a2d6676390c94a0d02ccb9b6654a672cad579042713b38bb3a6d` | `ac9a7f1dc33388e2851db1da08f82093ddd4d3db10e15aca5f898ff433cf0413` |
| `address-lifecycle/net-stack-fmt.json` | paths | `30e7ee9a87a5d727428e506091663f89610b6064b04b52b5ea8910a7ccdfe0dd` | `ba9210aa32de873023300c3be7263306c1244e5e29b8770f024af050e1923bba` |
| `address-lifecycle/net-stack-none.json` | paths | `ce937b454d29bc4b73ebe8529eedd26f7fb981fed63ae28b85e1879dc743c61f` | `d1876d34270882cb181e1f2e95e35ae3334599c29ebc12145854a6f6327618b6` |
| `address-lifecycle/net-stack-none.stderr.txt` | paths | `5e21e321eafa0903dc6e472a37c75666702afdbaa96060a797e1e9c467a76eee` | `1f9b874ce9496b7cc59698e1a78aead50ca02539b8eeb5e053ed6f7b17c053e2` |
| `address-lifecycle/net-stack-test.json` | paths | `66879ad9a1b90d622c14c6685453d46e14776d96a7a67bb8303fc687f1196cb7` | `ca7f611a89d92d1ea2db4fa54548aa133b9042edabada1a1973b6ea5c930f544` |
| `address-lifecycle/reapply-rst-red.txt` | paths | `14b1024935532252263116515e97bd5385304beffec2d7b850dfbeb892d4fc68` | `bca7c1cbaf71af5228483a37886ea5d0ce7053fb62134a054f27e0b3ae7c2219` |
| `coordinator/SHA256SUMS` | re-hashed binder | `cf3fc491a7431e8ec9099a8d2672c00f37a24e9717e2bb87f8c8b47ffe60ef82` | `8cf8db1ae5e7200d3ff21bd8355865fc10258d13ab00dd3793e7553890ba4057` |
| `coordinator/frozen-net-config-clippy.json` | paths | `66a2b1713f12e536d0aa70830738278184be9917f34cd428861b685502111b9f` | `c204f10d51ff2afa3c2b199363b080d09e1dad15fa859eb1f64c2922e96f740c` |
| `coordinator/frozen-net-config-clippy.stderr.txt` | paths | `1e736af0df5c49fe6ce15be61fcd83e9974cfe3a141ce7366a1ff2ea0297100e` | `b874292c8b233f41fdf701f042b143fd50445d973c71368ff2fe30d085c075b5` |
| `coordinator/frozen-net-config-fmt.json` | paths | `9b506c188193a2ec3464e180adf66310009994b4df9afba4fcd794efaafee820` | `f93465036867df4f1ae74c5e96b25f0dce74e857305137f9081d516d6a18006f` |
| `coordinator/frozen-net-config-none.json` | paths | `f01f26ea7162e4c7bab5239b3505f93b7a11b14aa9cf7cae4effd05495246c08` | `efe83226d1c79f375231b878c73791c3f4ee3b7293e1112975f6d9b0c8ae5e26` |
| `coordinator/frozen-net-config-none.stderr.txt` | paths | `acdf898f9b39c6866e7bf1fa9001285c44d43e8e045a844ec216c56227bb8b47` | `ffa7f04edcd5c4fb81645f3279fb94454b5bc0f7f4b328ccfff2f5720ce3d78e` |
| `coordinator/frozen-net-config-test.json` | paths | `bc9d57e0f56d792ade209a154d864b817f3679aa4bd8f7e30190bb2b309240a9` | `07d7823979e6aaf474d8f0a3f13c9209da2e9409fb4f61075c34631aabcba457` |
| `coordinator/frozen-net-config-test.stderr.txt` | paths | `645782ce12aa173b4e33fc54dc450e326f83bd65cc090a81b69667da71081bca` | `ed90f3573f88a79b3036805cb770c0041c5852f6511534f5231485f9f8049cef` |
| `coordinator/frozen-net-protocol-clippy.json` | paths | `81efd4cad13fe5bc4735cac2b668adcbaedf9ab80c414081d2ef0dffc1c5bfb2` | `24de2f11ee782ed942fe5faa5fd988eedd4c54d3467e86f899b7c86d6bf3796f` |
| `coordinator/frozen-net-protocol-fmt.json` | paths | `b645a6dd5b40ed1d84a7c2ffe72e31f3854a44125b02f4fc0d8019541c5c02b5` | `830653d0c53380bceaa2ee8550444db5d44595c0a78bc1e001035bfd01ddb20e` |
| `coordinator/frozen-net-protocol-test.json` | paths | `9dd71f0d1c4bac4ce53f9eea72ab14e88bad7f44039e2dd44f62cc61b4f6ffed` | `22f6fb3ccb6610b0f04a259828138cadc28be6ad853b254acc129c307cd3850f` |
| `coordinator/frozen-net-stack-clippy.json` | paths | `46b30865134d56532a0b523549cd13a65c5cde1f3108296226671de5b9f66547` | `fa2125ce99798042da86d2efbf36a67f0fdb0eb878114ae3b39b737b68d8fe11` |
| `coordinator/frozen-net-stack-clippy.stderr.txt` | paths | `3f6aa5d2988f130593c10704d74f4cbf23df34637db320bdf8b3476c73dfb9fd` | `0100280bd18ae9d1bc3f78473d0743c5edd8c2667c09348d9b7fc6bfec0dad2a` |
| `coordinator/frozen-net-stack-fmt.json` | paths | `b4b8547799dc5a7d9e4df3043406ed1f91afacc63643badfa96232638aff343c` | `ce7236be2e88a9c5c2051b9ae57049ba77b9898fa6080e9055f2ff371f1577ea` |
| `coordinator/frozen-net-stack-test.json` | paths | `c6e49ac50cf254109c23c4d0e7104bf3065c89120b723c35520a787db6998f3a` | `b9136bc7f2733e6790e901211bf7385093698d3edcc3e3372e71fc3b8a0afced` |
| `coordinator/frozen-net-stack-test.stderr.txt` | paths | `57522bd435e5ccff9361fa8dc8e93f45fd6431484975b36313442c3d05624d1c` | `1634def933c746ab00d94329444672265c5cefbb0c5b943251cd5ebedfa2d336` |
| `coordinator/gates.json` | paths | `7914d7b2bdbe63147b383e87c3c47f21efebdf90130ce0e0eaa727d1914c49ef` | `cd8f5fbe6a8769133055ee8b744dc7b7afe451b55999e2d52b12bea41f5f1dd3` |
| `coordinator/late-renewal-red.json` | paths | `b41b429efedd0a41331202970f068cb6f52e2a466de3cf0c7a84c501a3fbbac3` | `cd19900f23d938363deb7fae1ed0f206616e79d1526806a7dc1dff8f2bd66663` |
| `coordinator/late-renewal-red.stderr.txt` | paths | `493e203aa969af5b653778bb52448c6d4e36da7d71010f57c4519ab110e572e1` | `ea0616458d7e90b27726339252b628d7af4e64eda567bf991fb27072dbba0fad` |
| `coordinator/peer-probe-red.json` | paths | `46d778d37106a3b243adea4974bef106b09fd3ee658485a07431f541db6d51a5` | `cc1c6e4951cd1ea1a85900580a4ae9a8c4c7af618c3471aacddf81f5bf47859b` |
| `coordinator/peer-probe-red.stderr.txt` | paths | `047ab42310f33b9e509f3b58320e5396e4ac87d0948b45f2f668d928ff271777` | `752501d0f2072315a5dcc39bc14dc1b788c2d908ce96aed93659b745646c3b03` |
| `coordinator/review-fixed-gates.json` | paths | `3aec962f4ff98149edf77d11f8febc1dbe5cac4b4df587aa996e4e206b380512` | `92cb9d3efc1c002aa808b64cf86c08824965fcdf42b6ca302a6c3a6f01616c58` |
| `coordinator/review-fixed-net-config-clippy.json` | paths | `aa711d951d00c56e1bd98c77c4ef7456260e12b2212e0ac3419399ea0459831b` | `a6bbf9800864bd51ea718fbb0d2cd76315118103661bcc40afd4290aadb37dac` |
| `coordinator/review-fixed-net-config-clippy.stderr.txt` | paths | `54cc468356169e888f3ffccb13598d025b25beeaf444290d0bd8b63d601335e9` | `14671476c17a076658bc7531e3a55574b13c5ccb4b2b9d781de18f25eda48577` |
| `coordinator/review-fixed-net-config-fmt.json` | paths | `d72f8c09cfeb19a8d2d2063ed07c67474fa61ddb71d79eadd2aedeba39358f80` | `8c755b68597728e48fea43e73024d509334606a372224c563c36f4a10e345109` |
| `coordinator/review-fixed-net-config-none.json` | paths | `699b8cb6059303fbc118a29557b7854bbffd7d5d3aa0baf87a91eef6e3454f2c` | `a4aafe2d64975134b27e57df5778015ca8a0ccd1b15ab1e6eeb87ccf9c57946c` |
| `coordinator/review-fixed-net-config-none.stderr.txt` | paths | `291f5d8b8588a2e275d2b8176e8926bfe8cc6268512533767d1456be2fd717cb` | `bd3f35148ab5c6e439898231777abd972c1bd892e2a42b21aa0af3b94367fec7` |
| `coordinator/review-fixed-net-config-test.json` | paths | `db6f125486a2cf23587155ce84a6b445dfe042b53197332b53f75c48f748924f` | `3a3a1ca1702f5bc05decf5f4352df8dd064b713bac73284ebfb13e9fb6c57ca0` |
| `coordinator/review-fixed-net-config-test.stderr.txt` | paths | `dedec5544be095a09c03f03530a0a0ecb1f26d10d0e7dbb03afd406386a1fee2` | `2c657fad96b7f2c07b9d18d9405a57a80a8bdbf1c921d9e5405fedb1475e3d31` |
| `coordinator/review-fixed-net-protocol-clippy.json` | paths | `ca88617b0606e6d4ec81c2a7037449516f39b92a633e55185605e9650dedf8ca` | `0643ed3fd5b51fe5785c8792132ca2ecc4e75f4e5a851e880d6081aac648eba4` |
| `coordinator/review-fixed-net-protocol-fmt.json` | paths | `346d1bec70239ad81b7000b33944dd0c5dd7f16c021dd55e9ec70cdb1d544a0c` | `7bef86f8dac43e0cecc8afd2a2743c78192ddf588d2fba57b5cef305778d65ad` |
| `coordinator/review-fixed-net-protocol-test.json` | paths | `55581cbd29b9da8e3d172505b7bfa4597256e894c00ebb13fd3f58fba6838a36` | `48038c58dcc6247df4228e07210b5d4ec15cf2d6b029669589c49d159d40e456` |
| `coordinator/review-fixed-net-stack-clippy.json` | paths | `36bd9bbfd467d268ba19f992a654e93a1f5d65ebe8b6cabd46d963caa0e3871a` | `f60651ba0e7a934d2a49ed279a8617a3fc4c83963e6b78a7c051a9a39069961a` |
| `coordinator/review-fixed-net-stack-fmt.json` | paths | `243757e3a16ac90f643eb1c0bfa8be78c334ea7ca71b6dc240888a1941fff8cf` | `2dd8e82b81a10041c1a0966b5b4bf32ea1739e75c223f12e91a39c76e44210a9` |
| `coordinator/review-fixed-net-stack-test.json` | paths | `af2272fa2ef417b0c0f2ef47d0799310b02ae4d9791040938a0747a784aa1173` | `8ff0c2b06fc08b5bb06a577821059fbf0a0b833768b5c8e98427b46529ecdf5d` |
| `coordinator/selecting-secs-red.json` | paths | `26f33dcd47d8a79ed13b9c5671328f64dcaf238a660c9aa6bc2cf86667513dfd` | `5ddc7570d74c37f24b7a995f747a4c831327ce02378e5b31c3b0b2fa86167d0a` |
| `coordinator/selecting-secs-red.stderr.txt` | paths | `1ce91e2f67803b9700d79ef8092855a8c03c30420cff9d843bc7b87c232d261c` | `aade849e2153937004561a29e5ede9e199828bcb0516eae18d6fa8a9e1fa4930` |
| `decline/SHA256SUMS` | re-hashed binder | `0a5ee7a1b86a524d7070c9c763fc18a91c3b8f01cbba5ef3932ec8f2867c654b` | `4cd00ad7103e71ef638e141d233b2f532cb03d238144e3e80f9bd1fa31578d8c` |
| `decline/ci190-net-protocol-build.json` | paths | `b4f191071d98a106e6f014204e475a952a74ff27cb7a6e9cd1c230e04a3ac32a` | `d0ea52a42b44eb3680fe324261a9e41262c5ba3090ebb6d64e19a40a7fbbdfc5` |
| `decline/ci190-net-protocol-build.stderr.txt` | paths | `a8dde2cedab7b7214cff02d6d9b9d3bc8d785f3aa239588cad1b114b818b2325` | `8f83775e866e3f65a758742195ee9c08670a0eb46a0aa77ec2d895e3efaa6a2f` |
| `decline/ci190-net-protocol-clippy.json` | paths | `a50a1f46244ba5e8ccdd0e9aee2760cee1677cf9d456ed49b703ae6dfc0ed151` | `130af6c5df6f8b2489e0164d54595423af6f19010447cfa580cc458ccabab645` |
| `decline/ci190-net-protocol-clippy.stderr.txt` | paths | `af96a02fa470218f91ed1ffe073a713e0071f290ff4331658cc0c410fc889ac8` | `9655b751c25c3ff10a11105711401c4e82711a81f43a007fc25283e1f11a3d88` |
| `decline/ci190-net-protocol-fmt.json` | paths | `297dd96adc7b8c493e3b813c2c16777bc1ada7025b24481f86728b9c40a32901` | `bc7e8671979521b252bcada8ed7fca9a904a3781cae733d373fcef6ba968a551` |
| `decline/ci190-net-protocol-test.json` | paths | `eeb06d220f74a8770e068c56197fc35487f5874a3cad448aec0c99f8e16f467a` | `41bd010f67a909b614969095a2e78d0b04c71c19970c1699cf9ff26a6114a74e` |
| `decline/ci190-net-protocol-test.stderr.txt` | paths | `a30a0ff19280c6613b30add8a490aac8d35920214d35e6eb15938e1424c3a6b3` | `8de5c9044832ff84e866c83ed2adfb2c1a3111dfba725a379016589d9bf66c78` |
| `decline/decline-api-red.json` | paths | `58d7bd957c338c34b5e2303497f5cdbf222a3be814202644d9b8c1e35cf110b3` | `a2781bab35615338cd331257054775d9a6ed8a0f0aa1f3c184731f4540ca0d9b` |
| `decline/decline-api-red.stderr.txt` | paths | `2453d4d88d64dad2a77499064307c75b0e1c773c9c9f32a70eeffe92aa5045c4` | `7972af4b63d2428ddf5c1eca3c1f2ea738a1660b2934280570cd5013093e1c54` |
| `decline/final-net-config-clippy.json` | paths | `4f1911be45cd7d889182cffb4f484a6daf6b53a0fb98c152432b68073ab64e71` | `a647d5042cd355f287decdb571a32ecec0fb76781bb778b2695574ca1c2bd15b` |
| `decline/final-net-config-clippy.stderr.txt` | paths | `fbd178796f35f82b6c02ba40fadcb3991617bd08d8a5a75281f03e064cd08102` | `abc2aba10cadb256cee5849eb60a122ee29408666ccccde2082d8883d87d80a6` |
| `decline/final-net-config-fmt.json` | paths | `96a357330c8b66a381c6e0eb7928ec9456844c23822e9e2fbe26f339e10afe27` | `89fc3d3ebcbe44011b6a1cd2d916aef280fa409a6e3e741730b16f37b742ce70` |
| `decline/final-net-config-none.json` | paths | `155747a2630888d4ffdcee23b40d7f6078157f6107b3576a5650d8d6cab0f926` | `81aa8c0407072ca87b454fbde67aaa1a9a2b3c52c34430d428cb6383256c317b` |
| `decline/final-net-config-none.stderr.txt` | paths | `2c90fa586e2101b21063060aad7383efaef856e8e30a17a6a37f09b47b7977ad` | `d6dbff25d36d91feb66f25a43c7da925585bc3c73cd9c5bfa507a97fa2b56a9f` |
| `decline/final-net-config-test.json` | paths | `38b5e0d0bbd4cf9c0bb2befe9994bfd519e953c7fd904580cffc3db9cbd22b00` | `8baafce9eb02bb4841784a0fdc024230b65b27f911cd491722a1c2eef467bab3` |
| `decline/final-net-config-test.stderr.txt` | paths | `d364081e8af1ab02dfbd8f78bbc02ccd96d7505271a9204bf39c16fa4209778e` | `8a91c0b29fce42961212e9147f5adc696fd170f571e5e713a2f4c27c632520b0` |
| `decline/final-net-protocol-clippy.json` | paths | `e88404e5df1f504de991e322423a73692db717149c0a8b3393cc39d90c52b206` | `1305425f8aa90681b149ffeaf9cf618deb99f24b99728a54ab6b48a3c18997fe` |
| `decline/final-net-protocol-clippy.stderr.txt` | paths | `7f88e34b9c676f6d8aed600d2c607d8001862a044c62c6277390b238a6afc3d1` | `d047b06a499cbd22ef622612c56e04fc5348dae998612e97f962db15ab91f87a` |
| `decline/final-net-protocol-fmt.json` | paths | `d1cf90c472f3ca9506babee1f8e486ff371712a0b9057378552ba69d622ab316` | `da8bb1fff84d3b24c9cd525771387af8029b0ce41d01da576b4e22cbdea26767` |
| `decline/final-net-protocol-test.json` | paths | `af65cdfa9949b2b8ab32a10240b27b340fd29150d33a139cf1b02789bdd34d67` | `0350b59e94cf8199b88803edf7d9a18afd75ce73ddd17f4d2bbed43b09a7d8e7` |
| `decline/final-net-protocol-test.stderr.txt` | paths | `2e3a17e7f9398da804790973dc852977a9ff1c8eef9a7e6d2bc6249eaf03d2d5` | `0c2618d024cac509671de5e97b253e955b29fe868c8db25fd6355048bacc8df2` |
| `decline/final-net-stack-clippy.json` | paths | `39f1aa45df4d932571e64c0789f827a8fd5ed1dbce6c6a20ef967db694dbee9b` | `d4b504aeca8f8e4baee17cbf8334bb05a4ece4799e474477c31a81da65f2fa9e` |
| `decline/final-net-stack-fmt.json` | paths | `c4af85d67d3e03eadd8e8f2318e03953e06e1f4f16f12d998b9801fa84415c9d` | `91be530c0eb8a3eeeaf11725ec45c3f86774ca94a0969ebe6b805b305e0b0d11` |
| `decline/final-net-stack-test.json` | paths | `193575f37acc608dc9bf9f0c81ad19816ccda85704c8ca6efe2285f9c0626cef` | `f513998d977ea3d8b1a80e6bb44e59bd85e8aa12a17cddaf20175f0c6abb8523` |
| `decline/gates.json` | paths | `d2382d2a21d66808ae29d3bb00aa57a348e2cb1c3205de0d4c4e7cd4f982982b` | `532f096f3f690bffe7c9261943c24bcf2f1cd40cea5bbf302720ca35e288e6dc` |
| `initial-configuration-red.json` | re-hashed binder | `e8f9caecd39a46dbce1fdb86cf8bf4b94c5cc5666327bc672d0815850f9d5067` | `66a9e246b4db9a7636e50d46f0f2b3c648e2be9dea11bf799fd80db7008a7121` |
| `initial-configuration-red.txt` | paths | `8ec009728d38a7beec3d1342f525b1a5b34b40085ab30bce90572753bf915eb7` | `564e6c737b2831f5c697e9abca885a99012c05996f974cd8b9337cd145ccc039` |
| `shared-control/SHA256SUMS` | re-hashed binder | `a88febe444f8373d07791e9d65d6e00cd725dd64376ea1e8f4a2987b24e68854` | `62fbd63ab574b834c2e728806b76194f72bee287bb627b8c545cb2c9f9a6227b` |
| `shared-control/checkpoint-net-config-clippy.json` | paths | `37b0696cf08c77d225dd323ba6012f7c32a6668995c40e8754c41b549ed28bb7` | `f61f2f529603d21e68c5ca6e22697e9e6ee3051622b985d6d231364f54fdc9ea` |
| `shared-control/checkpoint-net-config-clippy.stderr.txt` | paths | `6e078a31be27372f26daa000f1c395cac4e8ab84dd125bf847b7a3c52d9319cd` | `6c9cb48085d6a21c2822ca5dbd30ab8cd810e3e1533509fb506433e814e4eed4` |
| `shared-control/checkpoint-net-config-none.json` | paths | `85dde942bdcc5ddef3765e7033f78a5478811c369d354932205acbb5d24e4820` | `6e3c45c0a2eabf35d5773e1057cbc90be37efab6225d6763de9895d5d26350fc` |
| `shared-control/checkpoint-net-config-none.stderr.txt` | paths | `790e9e8fbd6de2a2deac533fc6b46585cc823d048fc094172481aeceb47fb81d` | `72999ae7d32de050a8c4b166922edc0dba7b775ab46a320ee04ce800d82ef991` |
| `shared-control/final-net-config-clippy.json` | paths | `4c7e32465be954b279fd4eb06432ee910e80548223f5eabd751ed150ffce5351` | `275f8e94d832f45b29b3772181d2d027870a286671486e89fffc6030611eacdf` |
| `shared-control/final-net-config-clippy.stderr.txt` | paths | `4574f6e6638686bda9a34799dbba605cdc278b1ff82175d35eb7a9e94ff57ab3` | `2e510d258611bf1a47f4c3cea03b9658cd37b3b59947678c924f4bd64990885e` |
| `shared-control/final-net-config-fmt.json` | paths | `07b2fc6138709d733495205a3c592f5114f32705c40b018a342ce943cb4f2370` | `0e832d71d16b7fa3230c4032473e9a8c586a5373c4ae1590a24f6d9935b1e967` |
| `shared-control/final-net-config-none.json` | paths | `cf997ff789bce825ebd629792d5495c62930ae3b09d09c768db16e5a965812de` | `cb70fa393ccd6e7382435ccd72938dd7639ea3b9095684e99698a1c8c88aeb30` |
| `shared-control/final-net-config-none.stderr.txt` | paths | `307eba33070323b43c656d910c119952edd4cf5fca53149dec82dea5e2fac5e9` | `bb15b0929eab615a1f76f00c93199b7737a600b4161e0ab611015353d4b62afe` |
| `shared-control/final-net-config-test.json` | paths | `cfa82b94c8978ac6b34650fe05968f7b6ebab0cb0282714c8a0871cab482f983` | `55ac4c79dd7a4c7e56a0a9b928b0976d4e72a85f4c649cc14c8e4fe932d70577` |
| `shared-control/final-net-config-test.stderr.txt` | paths | `59dfbf094b86162d3478f9c0ddc180a002e320350361723b894c41c66be84434` | `711bc8abc4e58e66c0756ad46f0b0bfee7ca0367843723d589522a254ca31d53` |
| `shared-control/final-net-protocol-clippy.json` | paths | `3ad133f1e3c94f6468bf024e00e9c77a48202cc0cbac3380cee2a610d40b8672` | `e3556a8416c7a1da7751407b3d661cdd11ca040c0bf4c2ae00feb7052423739d` |
| `shared-control/final-net-protocol-clippy.stderr.txt` | paths | `f3d30c4d199c76d34ac8d62622b9de0480f22777f4c654a1cdac8358b45a7b5c` | `2f00b489b2a1fbbe6c05812fa2912271b0aba98be10328a47e6c03f2457d333c` |
| `shared-control/final-net-protocol-fmt.json` | paths | `65745ebe6fc202666d1fa3712002516f2c5e7c35512c54c8584242f91aea78ed` | `83a808d9e8bbe536ea74f4bf8f550900a9ad79d1fcfc492ce61ba51ecb31198d` |
| `shared-control/final-net-protocol-test.json` | paths | `f6976f4def0ffb766b62ea9857f5898f9dbed3e2196de54a41bd5df9416116bd` | `05675f9c4ef943c641b4f0807a1330d9cd2b569f194ac510e820904fb092de55` |
| `shared-control/final-net-protocol-test.stderr.txt` | paths | `bee743d4d8e6c8fe1b10758011649355035156b7c7a1170ec1db010f5d0bb9fb` | `f1ff7b3e6acb11b4de189d1e729efacc8025c684701fe5e7563561323e801b79` |
| `shared-control/final-net-stack-clippy.json` | paths | `d6c1186a5eb115968e04bdebbc85a1a247dd367d23155dca52a2e6d65d1e9250` | `8102d4cd3119e83818a05f3b2b851e9571471add4bd88bf4a8d0bc7467c8c13f` |
| `shared-control/final-net-stack-clippy.stderr.txt` | paths | `52c98d63da335b692447b5c9bb7e90e5ff1522062a541cd64588a56e67523884` | `cb2f4e1881f658e8825c3ddbc6cafba608845ae840b8fa65df67bed71a27966f` |
| `shared-control/final-net-stack-fmt.json` | paths | `e609519d36a6363597e490ff7963243f309e5665cd8a23ec643313e5146b067c` | `46aa2db3a15e182aa2c8cdf79c97ca25e5033f0be0cbd6386d2d733a631a52fd` |
| `shared-control/final-net-stack-test.json` | paths | `e7279628ac950e73708aa80a756ca03bf44a33595da1f14b986a1c8710d481c0` | `d7d9ea9981b064a365d26135fe500db8115beeaf4cbcd13c07a43eead51a381e` |
| `shared-control/final-net-stack-test.stderr.txt` | paths | `071b1cdc6944be9d4498ed857d4ee7d06b38a844294b07ce656b4b1cd3d128ea` | `17ac5ddcedc8f5210390cc86029673c9498205cc8f91e62e239ae8d0bd3a9761` |
| `shared-control/gates.json` | paths | `30c208b2b0182ea7518de44a8024fd745c47f25d8bb4b298dca71881b7419f0f` | `3c788d4116661e16db632807ee6bdaa3539dc4ecab6aecd3a35279521ce94b3e` |
