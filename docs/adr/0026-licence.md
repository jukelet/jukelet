# 0026. Licence

- Status: accepted (2026-11-29, by the project owner)
- Date: 2026-11-29
- Requirements: OSS-1, OSS-2, F-PLG-1, NF-PLAT-4; decision Q-10

## Context and problem statement

OSS-1 requires a licence before the repository becomes public, and the roadmap's milestone M0 waits for it.
Until now the working rule of Q-10 applied: linked dependencies compatible with both MIT and Apache-2.0,
file-level copyleft tolerated, GPL components only as separate processes. The project owner is the only author
so far, so every option is open.

## Decision drivers

1. Plugins in linked mode are compiled into the host (ADR 0004); their authors should not have to work out whether
   their code inherits the project's licence.
2. The Embedded variant is one statically linked firmware image (NF-PLAT-4).
3. Low friction for contributors and integrators; the conventions of the Rust ecosystem.
4. Protection of users and contributors against patent claims.
5. Whether closed commercial products built from the code are acceptable.

## Considered options

1. MIT only.
2. Apache-2.0 only.
3. MIT or Apache-2.0, at the recipient's option.
4. MPL-2.0 for the core, permissive licences for the plugin API.
5. AGPL-3.0.

## Decision outcome

**Option 3 for code, CC BY 4.0 for documentation.**

- **Code** – everything that is compiled or executed, including the plugin API crates, the WebUI, build scripts
  and examples – is licensed under MIT or Apache-2.0, at the recipient's option. The SPDX expression is
  `MIT OR Apache-2.0`; the texts are `LICENSE-MIT` and `LICENSE-APACHE` at the repository root.
- **Documentation** in `docs/` is licensed under CC BY 4.0 (`docs/LICENSE.md`); code examples inside it follow the
  code licence.
- **Content packs and plugins** carry their own licence in their manifest. First-party plugins and packs use the
  project's licences unless a dependency requires otherwise, which the manifest then states.
- **Contributions** are accepted under the same terms as the project ("inbound = outbound") with a Developer
  Certificate of Origin sign-off (`Signed-off-by`), not a contributor licence agreement. The rule is written into
  CONTRIBUTING with the other OSS-2 files at M0.
- **Dependencies** – the rule of Q-10 becomes permanent: linked dependencies must be compatible with both
  licences; MPL-2.0 dependencies are allowed and listed; GPL and AGPL components run only as separate, optional
  programs that the user installs (ADR 0021 for speech engines). `cargo-deny` enforces the list (ADR 0003).
- The copyright line is "The Jukelet Authors"; the authors are the people in the version history.

### Consequences

- A recipient who wants an explicit patent licence takes Apache-2.0; one who combines the code with GPLv2 software
  or wants the shortest terms takes MIT. Contributions arrive under both, so they carry the patent licence too.
- Anyone may build a closed, commercial product from the code without publishing changes. The owner accepts this.
- Plugins may have any licence, including proprietary ones.
- Changed files that are redistributed under Apache-2.0 must carry a notice of the change; there is no `NOTICE`
  file, and one is added only if a dependency requires it.
- The licences do not grant rights to the name "Jukelet" or a logo; a trademark policy is a separate matter and
  does not exist yet.

### Rejected options

- **MIT only**: no patent licence.
- **Apache-2.0 only**: incompatible with GPLv2, and nothing is gained over offering both.
- **MPL-2.0 for the core**: would require publishing changes to existing files, which the owner does not need;
  less familiar to contributors.
- **AGPL-3.0**: linked plugins would have to be AGPL-compatible, and a part of the potential contributors and
  integrators avoids such projects.

## Reversibility

While the owner is the only author, the licence can change in any direction. After the first outside
contribution, moving to a stricter licence needs the consent of every contributor or applies to new code only;
released versions stay under the licence they were released with.
