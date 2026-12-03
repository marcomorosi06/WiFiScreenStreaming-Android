# Third-party notices of the WFSS protocol library

SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

The WFSS protocol library (this workspace) is Copyright (c) 2026 Marco Morosi
and is distributed under the MIT License (file `LICENSE`). It contains or
links the third-party components below. Each entry gives the version, where
it comes from, its license and the full license text. A new component enters
only with its entry here, its line in `tools/source_check.py`, `deny.toml`
and `supply-chain/`.

| Component | Version | License | Where | Used for |
| --- | --- | --- | --- | --- |
| WFAS v3 (core, primitive glue, and its third-party primitives HACL*, KaRaMeL headers, libcrux ML-KEM-768, fiat-crypto) | draft 8 of 24 November 2026, in `crates/wfas3-sys/wfas-v3/` (SHA-256 of every file in `crates/wfas3-sys/WFAS_V3_DRAFT8.sha256`) | MIT (WFAS v3, same author as WFSS); the third-party files under the licenses of its `NOTICE`, reproduced below (MIT, Apache-2.0, BSD-1-Clause) | published with this project, `crates/wfas3-sys/wfas-v3/` | pairs, keys, entry keys, primitives (crate `wfas3-sys`) |
| zeroize | 1.8.2, crates.io, `.crate` SHA-256 b97154e67e32c85465826e8bcc1c59429aaaf107c1e4a9e53c8d8ccd5eff88d0, no default features (no dependencies) | Apache-2.0 OR MIT; used under MIT | https://github.com/RustCrypto/utils | erasing secrets from memory, with volatile writes |
| Unicode Character Database 18.0.0, the file `extracted/DerivedGeneralCategory.txt` (data, no code) | `# DerivedGeneralCategory-18.0.0.txt`, dated 29 June 2026, kept byte for byte in `crates/wfss-wire/data/ucd-18.0.0/` with its SHA-256 (d6b151d2d40ee9b1876d26f417980f45ffae47b6055ccf7203cb31f07a030f94) in `UCD.sha256` next to it; taken on 29 November 2026 from the directory `unicodetools/data/ucd/18.0.0` of the repository of the Unicode Consortium, to be confirmed against the file published by unicode.org (section 33.7 of the specification) | Unicode-3.0 (Unicode License v3, reproduced below) | https://github.com/unicode-org/unicodetools | the General_Category of every code point, from which `tools/gen_unicode.py` writes the tables of `crates/wfss-wire/src/unicode.rs` (the classes of TEXT, section 33.7); the tables are derived data under the same license |

### Components of the fuzz targets only (`fuzz/`)

The fuzz targets (`fuzz/`) are a cargo workspace of their own, run by hand
or by `tools/check.sh`. Nothing of it is linked into the library
or into an application built on it, and nothing of it is distributed, so
the license texts of these crates are not reproduced here: each crate ships
its own (`LICENSE-MIT`, `LICENSE-APACHE`). They are listed so that every
dependency of the project is written down, with the same checks: the
closed list of `tools/source_check.py`, `fuzz/deny.toml` and
`fuzz/supply-chain/` (criterion `safe-to-run`, every crate fully audited
by the imported audits, no exemption, no trust entry of this project).

| Component | Version, `.crate` SHA-256 | License | Where | Audits (cargo-vet, imported) | Used for |
| --- | --- | --- | --- | --- | --- |
| libfuzzer-sys | 0.4.7, a96cfd5557eb82f2b83fed4955246c988d331975a002961b07c81584d107e7f7 | declared "MIT/Apache-2.0/NCSA"; its README says the files of its `libfuzzer` directory are NCSA, while 57 of its 61 files carry the header "SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception" (the other 4 are build files and a README, without a header), the license of LLVM since 2019 (checked by hand on 28 November 2026) | https://github.com/rust-fuzz/libfuzzer | Google, safe-to-run (0.4.4, delta to 0.4.7) | the libFuzzer runtime and the `fuzz_target!` macro |
| arbitrary | 1.4.2, c3d036a3c4ab069c7b410a2ce876bd74808d2d0888a82667669f8e783a898bf1 | MIT OR Apache-2.0 | https://github.com/rust-fuzz/arbitrary | Bytecode Alliance, safe-to-deploy (wildcard audit of its publisher) | dependency of libfuzzer-sys |
| cc | 1.0.83, f1174fb0b6ec23863f8b971027804a42614e347eafb0a95bf0b12cdae21fc4d0 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs | Bytecode Alliance and Mozilla, safe-to-deploy | build script of libfuzzer-sys (compiles libFuzzer) |
| jobserver | 0.1.26, 936cfd212a0155903bcbc060e316fb6cc7cbf2e1907329391ebadc1fe0ce77c2 | MIT/Apache-2.0 | https://github.com/alexcrichton/jobserver-rs | Google, safe-to-run | dependency of cc |
| libc | 0.2.176, 58f929b4d672ea937a23a1ab494143d968337a5f47e56d0815df1e0890ddf174 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc | Google, Bytecode Alliance and Mozilla, safe-to-run | dependency of cc and jobserver |
| once_cell | 1.21.4, 9f7c3e4beb33f85d45ae3e3a1792185706c8e16d043238c593331cc7cd313b50 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell | Google, ISRG and Mozilla, safe-to-run | dependency of libfuzzer-sys |
| zeroize | 1.8.2, as above | Apache-2.0 OR MIT | as above | as above | through wfss-wire and wfss-core |

The targets `handshake`, `chain`, `records`, `archive`, `control`, `media`
and `video` link only `wfss-wire`. The targets `ingress`, `pair`, `session`,
`media_r`, `media_t`, `grant` and `writer` also link the crates
`wfss-core` and `wfas3-sys` of this project, and so the C code of WFAS v3
(the first table, with its license texts below): no third-party crate
besides the ones above.

These are the newest versions that the imported audits cover; newer ones
(libfuzzer-sys 0.4.13 on 28 November 2026) enter only with their audits.

## WFAS v3: LICENSE

```
Copyright (c) 2026 Marco Morosi

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## WFAS v3: NOTICE (its third-party components and their license texts)

```
WFAS v3 - NOTICE

WFAS v3 (wfas.h, wfas.c, wfas_tp.h, wfas_tp.c, wfas_tp_mlkem.c, wfascli.c,
tests/, model/) is Copyright (c) 2026 Marco Morosi and is distributed under
the MIT License; see the file LICENSE.

It includes the third-party components listed below. Their files are in
third_party/, byte-identical to upstream; versions and SHA-256 are recorded in
third_party/MANIFEST.sha256. The licence of each component is reproduced in
full in this file.

--------------------------------------------------------------------------------
1. HACL* (hacl-packages)
   Source:   https://github.com/cryspen/hacl-packages
             commit 05c3d8fb321ed65e3db3a6a8b853019e86fb40a2
             generated from HACL* ae5d839c2e1fa95055b618cda60aeb1c486c720c
   Files:    third_party/hacl/src/*.c, third_party/hacl/include/**
   Provides: X25519, ChaCha20-Poly1305, SHA-256, SHA-512, HMAC, HKDF, HMAC-DRBG
   Licence:  MIT License (file headers: Copyright (c) 2016-2022 INRIA, CMU and
             Microsoft Corporation; Copyright (c) 2022-2023 HACL* Contributors),
             distributed by Cryspen under MIT or Apache-2.0.

2. KaRaMeL support headers
   Source:   bundled with hacl-packages at the commit above
             (KaRaMeL a7be2a7c43eca637ceb57fe8f3ffd16fc6627ebd)
   Files:    third_party/hacl/karamel/**
   Licence:  Apache License 2.0
             (Copyright (c) INRIA and Microsoft Corporation. All rights reserved.)

3. libcrux ML-KEM-768 (single header generated by OpenSSH mlkem768.sh)
   Source:   https://github.com/openssh/openssh-portable tag V_10_2_P1
             (commit d01efaa1c9ed84fd9011201dbc3c7cb0a82bcee3),
             file libcrux_mlkem768_sha3.h, extracted from libcrux revision
             84c5d87b3092c59294345aa269ceefe0eb97cc35
   Files:    third_party/libcrux/libcrux_mlkem768_sha3.h
   Provides: ML-KEM-768 (FIPS 203)
   Licence:  MIT License, Copyright (c) 2024 Cryspen. Parts from Eurydice:
             Copyright 2024 Eurydice Contributors and Cryspen Sarl, MIT or
             Apache-2.0.

4. fiat-crypto, field arithmetic for Curve25519 (32-bit limbs)
   Source:   https://github.com/mit-plv/fiat-crypto
             commit 3d2880ef2803faa9385589a81a835d5828eb3d38
   Files:    third_party/fiat/curve25519_32.c (generated code), with the
             licence and author files of the repository root:
             third_party/fiat/COPYRIGHT, AUTHORS, LICENSE-MIT,
             LICENSE-APACHE, LICENSE-BSD-1
   Provides: arithmetic in GF(2^255 - 19), the base of the Elligator 2 map
             of CPace (the map itself is in wfas.c)
   Licence:  MIT OR Apache-2.0 OR BSD-1-Clause, at the recipient's option.
             WFAS v3 uses it under the MIT License, reproduced below.
             Copyright (c) 2015-2020 the fiat-crypto authors: Andres Erbsen,
             Google Inc., Jade Philipoom, Massachusetts Institute of
             Technology, Zoe Paraskevopoulou (file AUTHORS).

Test data from IETF and IRTF documents (in tests/ only, not in any built
object of the library)
   tests/gen_vectors.py and the generated tests/vectors.h contain test data
   copied from:
   - RFC 9380, "Hashing to Elliptic Curves", appendix J.4 (Elligator 2 for
     curve25519). Copyright (c) 2023 IETF Trust and the persons identified
     as the document authors. All rights reserved.
   - draft-irtf-cfrg-cpace-21, "CPace, a balanced composable PAKE", appendix
     B.1 (CPace with X25519 and SHA-512). Copyright (c) 2026 IETF Trust and
     the persons identified as the document authors. All rights reserved.
   Both are subject to BCP 78 and the IETF Trust's Legal Provisions Relating
   to IETF Documents (https://trustee.ietf.org/license-info). To the extent
   that this data is a Code Component of those documents, it is licensed
   under the Revised BSD License reproduced below.

Test-only dependencies (not distributed with WFAS v3)
   The test programs in tests/ import these Python packages, which must be
   installed separately. None of their code is part of WFAS v3 or of any
   built object.
   - cryptography 50.0.1, https://github.com/pyca/cryptography,
     licence Apache-2.0 OR BSD-3-Clause (X25519, ChaCha20-Poly1305).
   - kyber-py 1.2.0, https://github.com/GiacomoPope/kyber-py,
     licence MIT OR Apache-2.0 (ML-KEM-768 reference).

================================================================================
MIT License (HACL* file headers)
================================================================================

Copyright (c) 2016-2022 INRIA, CMU and Microsoft Corporation
Copyright (c) 2022-2023 HACL* Contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

================================================================================
MIT License (hacl-packages, as distributed by Cryspen)
================================================================================

MIT License

Copyright (c) 2022 Cryspen Sarl

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

================================================================================
MIT License (libcrux, as stated in libcrux_mlkem768_sha3.h)
================================================================================

MIT License

Copyright (c) 2024 Cryspen

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
/

================================================================================
Apache License 2.0 (KaRaMeL headers; alternative licence of hacl-packages)
================================================================================

                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

   TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

   1. Definitions.

      "License" shall mean the terms and conditions for use, reproduction,
      and distribution as defined by Sections 1 through 9 of this document.

      "Licensor" shall mean the copyright owner or entity authorized by
      the copyright owner that is granting the License.

      "Legal Entity" shall mean the union of the acting entity and all
      other entities that control, are controlled by, or are under common
      control with that entity. For the purposes of this definition,
      "control" means (i) the power, direct or indirect, to cause the
      direction or management of such entity, whether by contract or
      otherwise, or (ii) ownership of fifty percent (50%) or more of the
      outstanding shares, or (iii) beneficial ownership of such entity.

      "You" (or "Your") shall mean an individual or Legal Entity
      exercising permissions granted by this License.

      "Source" form shall mean the preferred form for making modifications,
      including but not limited to software source code, documentation
      source, and configuration files.

      "Object" form shall mean any form resulting from mechanical
      transformation or translation of a Source form, including but
      not limited to compiled object code, generated documentation,
      and conversions to other media types.

      "Work" shall mean the work of authorship, whether in Source or
      Object form, made available under the License, as indicated by a
      copyright notice that is included in or attached to the work
      (an example is provided in the Appendix below).

      "Derivative Works" shall mean any work, whether in Source or Object
      form, that is based on (or derived from) the Work and for which the
      editorial revisions, annotations, elaborations, or other modifications
      represent, as a whole, an original work of authorship. For the purposes
      of this License, Derivative Works shall not include works that remain
      separable from, or merely link (or bind by name) to the interfaces of,
      the Work and Derivative Works thereof.

      "Contribution" shall mean any work of authorship, including
      the original version of the Work and any modifications or additions
      to that Work or Derivative Works thereof, that is intentionally
      submitted to Licensor for inclusion in the Work by the copyright owner
      or by an individual or Legal Entity authorized to submit on behalf of
      the copyright owner. For the purposes of this definition, "submitted"
      means any form of electronic, verbal, or written communication sent
      to the Licensor or its representatives, including but not limited to
      communication on electronic mailing lists, source code control systems,
      and issue tracking systems that are managed by, or on behalf of, the
      Licensor for the purpose of discussing and improving the Work, but
      excluding communication that is conspicuously marked or otherwise
      designated in writing by the copyright owner as "Not a Contribution."

      "Contributor" shall mean Licensor and any individual or Legal Entity
      on behalf of whom a Contribution has been received by Licensor and
      subsequently incorporated within the Work.

   2. Grant of Copyright License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      copyright license to reproduce, prepare Derivative Works of,
      publicly display, publicly perform, sublicense, and distribute the
      Work and such Derivative Works in Source or Object form.

   3. Grant of Patent License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      (except as stated in this section) patent license to make, have made,
      use, offer to sell, sell, import, and otherwise transfer the Work,
      where such license applies only to those patent claims licensable
      by such Contributor that are necessarily infringed by their
      Contribution(s) alone or by combination of their Contribution(s)
      with the Work to which such Contribution(s) was submitted. If You
      institute patent litigation against any entity (including a
      cross-claim or counterclaim in a lawsuit) alleging that the Work
      or a Contribution incorporated within the Work constitutes direct
      or contributory patent infringement, then any patent licenses
      granted to You under this License for that Work shall terminate
      as of the date such litigation is filed.

   4. Redistribution. You may reproduce and distribute copies of the
      Work or Derivative Works thereof in any medium, with or without
      modifications, and in Source or Object form, provided that You
      meet the following conditions:

      (a) You must give any other recipients of the Work or
          Derivative Works a copy of this License; and

      (b) You must cause any modified files to carry prominent notices
          stating that You changed the files; and

      (c) You must retain, in the Source form of any Derivative Works
          that You distribute, all copyright, patent, trademark, and
          attribution notices from the Source form of the Work,
          excluding those notices that do not pertain to any part of
          the Derivative Works; and

      (d) If the Work includes a "NOTICE" text file as part of its
          distribution, then any Derivative Works that You distribute must
          include a readable copy of the attribution notices contained
          within such NOTICE file, excluding those notices that do not
          pertain to any part of the Derivative Works, in at least one
          of the following places: within a NOTICE text file distributed
          as part of the Derivative Works; within the Source form or
          documentation, if provided along with the Derivative Works; or,
          within a display generated by the Derivative Works, if and
          wherever such third-party notices normally appear. The contents
          of the NOTICE file are for informational purposes only and
          do not modify the License. You may add Your own attribution
          notices within Derivative Works that You distribute, alongside
          or as an addendum to the NOTICE text from the Work, provided
          that such additional attribution notices cannot be construed
          as modifying the License.

      You may add Your own copyright statement to Your modifications and
      may provide additional or different license terms and conditions
      for use, reproduction, or distribution of Your modifications, or
      for any such Derivative Works as a whole, provided Your use,
      reproduction, and distribution of the Work otherwise complies with
      the conditions stated in this License.

   5. Submission of Contributions. Unless You explicitly state otherwise,
      any Contribution intentionally submitted for inclusion in the Work
      by You to the Licensor shall be under the terms and conditions of
      this License, without any additional terms or conditions.
      Notwithstanding the above, nothing herein shall supersede or modify
      the terms of any separate license agreement you may have executed
      with Licensor regarding such Contributions.

   6. Trademarks. This License does not grant permission to use the trade
      names, trademarks, service marks, or product names of the Licensor,
      except as required for reasonable and customary use in describing the
      origin of the Work and reproducing the content of the NOTICE file.

   7. Disclaimer of Warranty. Unless required by applicable law or
      agreed to in writing, Licensor provides the Work (and each
      Contributor provides its Contributions) on an "AS IS" BASIS,
      WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
      implied, including, without limitation, any warranties or conditions
      of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
      PARTICULAR PURPOSE. You are solely responsible for determining the
      appropriateness of using or redistributing the Work and assume any
      risks associated with Your exercise of permissions under this License.

   8. Limitation of Liability. In no event and under no legal theory,
      whether in tort (including negligence), contract, or otherwise,
      unless required by applicable law (such as deliberate and grossly
      negligent acts) or agreed to in writing, shall any Contributor be
      liable to You for damages, including any direct, indirect, special,
      incidental, or consequential damages of any character arising as a
      result of this License or out of the use or inability to use the
      Work (including but not limited to damages for loss of goodwill,
      work stoppage, computer failure or malfunction, or any and all
      other commercial damages or losses), even if such Contributor
      has been advised of the possibility of such damages.

   9. Accepting Warranty or Additional Liability. While redistributing
      the Work or Derivative Works thereof, You may choose to offer,
      and charge a fee for, acceptance of support, warranty, indemnity,
      or other liability obligations and/or rights consistent with this
      License. However, in accepting such obligations, You may act only
      on Your own behalf and on Your sole responsibility, not on behalf
      of any other Contributor, and only if You agree to indemnify,
      defend, and hold each Contributor harmless for any liability
      incurred by, or claims asserted against, such Contributor by reason
      of your accepting any such warranty or additional liability.

   END OF TERMS AND CONDITIONS

   APPENDIX: How to apply the Apache License to your work.

      To apply the Apache License to your work, attach the following
      boilerplate notice, with the fields enclosed by brackets "[]"
      replaced with your own identifying information. (Don't include
      the brackets!)  The text should be enclosed in the appropriate
      comment syntax for the file format. We also recommend that a
      file or class name and description of purpose be included on the
      same "printed page" as the copyright notice for easier
      identification within third-party archives.

   Copyright [yyyy] [name of copyright owner]

   Licensed under the Apache License, Version 2.0 (the "License");
   you may not use this file except in compliance with the License.
   You may obtain a copy of the License at

       http://www.apache.org/licenses/LICENSE-2.0

   Unless required by applicable law or agreed to in writing, software
   distributed under the License is distributed on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
   See the License for the specific language governing permissions and
   limitations under the License.

================================================================================
MIT License (fiat-crypto, third_party/fiat/LICENSE-MIT)
================================================================================

The MIT License (MIT)

Copyright (c) 2015-2020 the fiat-crypto authors (see the AUTHORS file).

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

================================================================================
Revised BSD License (Code Components of IETF documents, test data only)
================================================================================

Copyright (c) 2023 IETF Trust and the persons identified as authors of
RFC 9380. Copyright (c) 2026 IETF Trust and the persons identified as authors
of draft-irtf-cfrg-cpace-21. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

- Redistributions of source code must retain the above copyright notice, this
  list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.

- Neither the name of Internet Society, IETF or IETF Trust, nor the names of
  specific contributors, may be used to endorse or promote products derived
  from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Unicode Character Database: Unicode License v3

The data file in `crates/wfss-wire/data/ucd-18.0.0/` and the tables derived
from it in `crates/wfss-wire/src/unicode.rs` carry this notice. The data
file says "(c) 2026 Unicode(R), Inc." (the copyright and registered signs
are written here in ASCII); the text below is the `LICENSE` of the
repository `unicode-org/unicodetools`, SHA-256
fe5c62b543e287981db198f2acfa0ca732d12591a1024536dc8fd85dacd77104 (whose
own copyright line reads 2001-2024), with the same change of the sign.

```
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright (c) 2001-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0
```

The table of the key codes (`crates/wfss-wire/src/hid.rs`, section 33.4 of
the specification) is written from the names of the usages of the
USB HID Usage Tables and the evdev codes of Linux; it was compared, once and
by hand, with the table `hid_keyboard` of
`drivers/hid/hid-input.c` (GPL-2.0-or-later) and with
`include/uapi/linux/input-event-codes.h` (GPL-2.0-only WITH
Linux-syscall-note) of the Linux kernel: no code or file of the kernel is in
the project, only the 106 pairs of numbers, and the five codes of the
buttons (`BTN_LEFT` to `BTN_EXTRA`), which are the interface of
evdev.

## zeroize: LICENSE-MIT

```
MIT License

Copyright (c) 2018-2021 The RustCrypto Project Developers

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
