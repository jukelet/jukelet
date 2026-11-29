# 0025. Platform support tiers

- Status: proposed
- Date: 2026-11-29
- Requirements: NF-PLAT-1 to NF-PLAT-5, OSS-4, OSS-7, NF-TEST-1; decisions Q-04, C-14, C-18; risk "cost of
  maintaining many platforms"

## Context and problem statement

Version 1.0 names Linux on two architectures, Windows, macOS, Docker and a Raspberry Pi image (section 6 of the
requirements). The team is one person with AI agents (Q-04), and the requirements themselves list the cost of
many platforms as a risk and ask what is "supported" and what is "community".

Facts checked on 2026-11-29: Docker Desktop on macOS and Windows has no direct USB passthrough (USB/IP is the
documented route) and its host networking works at layer 4 only, so multicast discovery is not available; on
Linux, a container gets devices at creation, and hot-plug needs a device cgroup rule plus a device node created
afterwards.

## Decision drivers

- A promise of support must be backed by a machine that runs the tests.
- Users must be able to tell in advance what works on their platform.

## Decision outcome

Three tiers. A platform's tier is stated in the documentation and in the hardware compatibility list (OSS-7).

| Tier | Meaning | Platforms at 1.0 |
|---|---|---|
| 1 – supported | Built, tested in CI on every change, with real-hardware tests in the hardware pipeline; release blockers | Linux ARM64 (Raspberry Pi 4 and 5; the Raspberry Pi image), Linux x86_64 |
| 2 – supported, software only | Built and tested in CI with simulators; hardware paths tested before a release, not on every change; bugs are fixed but do not block a release | macOS (Apple silicon), Docker on a Linux host (ARM64, x86_64) |
| 3 – community | Built in CI; tests may be reduced; fixes come from the community; listed with known limits | Windows x86_64; Raspberry Pi Zero 2 W (the Lite reference, measured in CI by emulation or a hardware runner); Docker Desktop on macOS and Windows (demo mode only) |

- The **portability check** for the Embedded targets (ADR 0003) is a tier 1 check from the first commit, although
  no Embedded product exists before 1.0.
- **Hardware** has the levels of OSS-7: supported (the project owns the device and tests it), reported by the
  community, does not work. At 1.0 "supported" means: Stream Deck models the project owns, one Sonos or Symfonisk
  model, the Raspberry Pi's audio outputs, and the card readers chosen in the risk analysis.
- A platform moves up a tier when a maintainer commits to it and a runner exists; it moves down when its tests
  have been red for a release cycle with no owner.

### Docker (C-18)

The image is tier 2 on Linux hosts with host networking and device rules documented and tested, including
hot-plug. On Docker Desktop the image runs the demo mode; USB devices and speaker discovery are documented as not
available there.

### Releases (NF-PLAT-5)

Stable, beta and nightly channels come from the same pipeline. Tier 1 and 2 artefacts are signed and carry a
software bill of materials (OSS-3). Self-update with rollback is implemented for the Raspberry Pi image and the
Linux package first; other platforms update through their package manager.

### Consequences

- 1.0 keeps the platform list of the requirements, with honest labels.
- Windows users get a working build without a promise; that is weaker than NF-PLAT-1 reads, and is recorded in
  the roadmap as a proposed re-tagging for the owner's decision (Q-04).
- The hardware pipeline needs a small rack of devices and a self-hosted runner.

### Rejected options

- **All platforms equal**: not maintainable by the assumed team.
- **Linux only until after 1.0**: contributors on macOS could not run the project, against NF-DEV-1.

## Reversibility

Tiers are documentation and CI configuration; changing them is cheap in both directions.
