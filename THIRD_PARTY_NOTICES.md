# Third-party notices

gray itself is MIT (see `LICENSE`). Cargo dependencies are covered by
`Cargo.lock`, not listed here.

`reference/` is gitignored (0 tracked files): study input only, never
shipped. The rows below cover what gray's sources admit to deriving
from an upstream ("ported from" headers, protocol notes). Anything
else is design parity in gray's own words per
`docs/reference-study-protocol.md`.

## Apache-2.0 — openai/codex

Upstream: https://github.com/openai/codex (Apache-2.0).

Copyright (c) OpenAI. Original portions (c) their authors under
Apache-2.0; gray's changes are gray's own under MIT (see `LICENSE`).
The Apache-2.0 license text is included below; the Windows release zip
also carries this file next to `LICENSE`.

| gray | upstream file / area | relationship |
|---|---|---|
| `crates/gray-core/src/compact.rs` + `agent_compact.rs` (via `crates/gray/src/compact/`; old `compact_v2.rs` port deleted) | `codex-rs/core/src/compact_remote*.rs` @ `1fb5158b` (constants `RETAINED_MESSAGE_TOKEN_BUDGET`, `MAX_RETAINED_AGENT_MESSAGE_TOKENS` mirrored verbatim) + `@howaboua/pi-codex-conversion` guidance shape (MIT, (c) 2026 Igor Warzocha) | port-turned-parity: pipeline rewritten in gray's own shape, constants + guidance kept |
| `crates/gray/src/term_keys.rs` | `codex-rs/tui/src/tui/keyboard_modes.rs` | port: Kitty enhancement flags + Ghostty/iTerm/tmux degrade rules, own wording |
| `crates/gray/src/composer/text_area.rs`, `crates/gray-core/src/event.rs`, `crates/gray-core/src/agent.rs`, `crates/gray-core/src/agent_loop.rs`, `crates/gray-provider/src/openai.rs`, `crates/gray/src/repl/format.rs`, `crates/gray/src/print.rs` | codex TUI / core | design parity: studied, rewritten in gray's own shape |

## Apache-2.0 — google/model-viewer

Upstream: https://github.com/google/model-viewer (Apache-2.0), 4.4.0.

Copyright 2019 Google LLC. The desktop app ships `model-viewer-umd.min.js`
unchanged, gzipped, as `crates/gray-gui/assets/model-viewer.js.gz`, to show
3D models. It contains three.js (MIT, Copyright (c) 2010-2026 three.js
authors) and Lit (BSD-3-Clause, Copyright (c) 2017 Google LLC).

## SIL Open Font License 1.1 — fonts in the desktop app

- Inter: Copyright 2020 The Inter Project Authors
  (https://github.com/rsms/inter).
- Commit Mono: Copyright 2023 The Commit Mono Project Authors
  (https://github.com/eigilnikolajsen/commit-mono).
- Gray Sans, Gray Serif and Gray Mono are drawn for Gray and take accents and
  rare characters from Inter, Commit Mono, Piazzolla (Copyright 2018 The
  Piazzolla Project Authors, https://github.com/huertatipografica/piazzolla)
  and Source Serif 4 (Copyright 2014 - 2021 Adobe Systems Incorporated
  (http://www.adobe.com/), with Reserved Font Name 'Source'). They are not
  made or endorsed by those authors.

The license text is in the appendix.

## MIT — LobeHub

The Fireworks icon comes from [Lobe Icons](https://github.com/lobehub/lobe-icons).

MIT License

Copyright (c) 2023 LobeHub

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

## MIT — Ari

Copyright (c) 2026 Ari contributors.

| gray | upstream file / area | relationship |
|---|---|---|
| `crates/gray-gui/src/{system/awake,chat/paste,code/setup,chat/mermaid}.rs`, message recall in `chat/recall.rs` | `apps/desktop/src`: keep-awake, paste-as-file, worktree setup, Mermaid and prompt history | behaviour parity: rewritten in Rust, limits and rules kept |

## MIT — NousResearch/hermes-agent

Upstream: https://github.com/NousResearch/hermes-agent (MIT,
Copyright (c) 2025 Nous Research). Permission notice preserved by
this row; no verbatim upstream text ships in gray.

| gray | upstream area | relationship |
|---|---|---|
| `crates/gray/src/gateway/` (`mod.rs` daemon shape, `pid.rs` claim doctrine) | hermes gateway craft (pid claim, control socket, supervisor, cron tick) | port of the doctrine (O_EXCL claim, /proc starttime, socket-is-liveness), own code |
| `crates/gray-plugin/src/capabilities.rs` | `plugin_capabilities.py` (one id per enforcing surface) | port of the capability-id scheme, own consent/audit layer |
| `crates/gray/src/gateway/progress.rs` (removed; was: turn-progress rows) | hermes gateway progress craft | was a port; file deleted, row kept for history |

## MIT — NousResearch/hermes-agent, VS Code themes

| gray | upstream area | relationship |
|---|---|---|
| `crates/gray-gui/src/look/vscode.rs` | `apps/desktop/src/themes/vscode.ts`, `install.ts` (Copyright (c) 2025 Nous Research) | port to Rust of the color key order, comment stripping and light and dark pairing; the code colors are new |
| `crates/gray-gui/src/look/openvsx.rs` | `apps/desktop/electron/vscode-marketplace.ts` (Copyright (c) 2025 Nous Research) | port to Rust of the in-memory .vsix reader and its limits; Open VSX replaces Microsoft's marketplace |
| `crates/gray-gui/src/look/studio/shop.rs` | https://github.com/pingdotgg/t3code `apps/web/src/components/settings/ThemeSearchSection.tsx` (Copyright (c) 2026 T3 Tools Inc.) | port of the search and preview steps, own code |

## MIT — badlogic/pi-mono, prime-agent, OnlyTerp/toolrush, sst/opencode

| gray | upstream | license | relationship |
|---|---|---|---|
| `crates/gray/src/compact/`, `crates/gray/src/composer/input/` (paste-collapse rule) | https://github.com/badlogic/pi-mono (MIT, Copyright (c) 2025 Mario Zechner) and `reference/prime-agent` (MIT, Copyright (c) 2025 Mario Zechner, (c) 2026 Prime Intellect) | MIT | parity: collapse rule (>10 lines or >1000 chars), own code |
| `crates/gray-core/src/parallel.rs` (parallel batch lane; `MAX_BATCH`/`MAX_WORKERS` constants parity, no verbatim code) | https://github.com/OnlyTerp/toolrush (MIT, Copyright (c) 2026 OnlyTerp) | MIT | constants parity only |
| `crates/gray/src/repl/attachments.rs`, `crates/gray/src/repl/format.rs`, skills-dir interop | https://github.com/sst/opencode (MIT, Copyright (c) 2025 opencode) | MIT | parity targets, own code |
| `crates/gray-tools/src/fs/` (read, edit, write, grep, glob tools) | https://github.com/earendil-works/pi 1.5.2 (MIT, Copyright (c) 2025 Mario Zechner) and https://github.com/anomalyco/opencode 2.2.7 (MIT, Copyright (c) 2025 opencode) | MIT | port: tool semantics and edge cases rewritten in Rust |

## MIT — yocontra/pulsar

| gray | upstream | license | relationship |
|---|---|---|---|
| `crates/gray/src/session_send.rs` and gateway `src/session/send.rs` | https://github.com/yocontra/pulsar `docs/delivery.md`, `src/mcp/messaging.ts`, `src/push-frame.ts` (Copyright (c) 2026 Contra) | MIT | port of the receipt states, reply rules and model wording to plain files |

## MIT — theme editor in the desktop app

| gray | upstream | license | relationship |
|---|---|---|---|
| `crates/gray-gui/src/look/studio.rs` (hue, saturation and darkness sliders) | https://github.com/hardbeat920/monocode `crates/monocode-gpui/src/project_theme.rs` (MIT, Copyright (c) 2026 Nick) | MIT | port of the slider layout and drag math, rewritten for Gray's colors |
| `crates/gray-gui/src/look/studio.rs` (two colors first, grouped advanced colors with a filter) | https://github.com/pingdotgg/t3code `apps/web/src/components/settings/ThemeEditorPanel.tsx` (MIT, Copyright (c) 2026 T3 Tools Inc.) | MIT | port of the editor's structure, own code |

The MIT License, which covers these files and every row marked MIT above:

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

---

## Appendix: Apache License 2.0

```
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
      Use, offer to sell, sell, import, and otherwise transfer the Work,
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
```

## Appendix: SIL Open Font License 1.1

-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
