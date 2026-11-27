# Configuration comparisons preserve width, path and boot-stage evidence

The opt-in root configuration probe compares `0000:00:00.0` through firmware PCI
I/O, direct pre-exit ECAM, and kernel ECAM. It does not assign devices, write PCI
registers or activate an IOMMU. It does not require an AMD device identity.

Build `bash scripts/build-pci-config-probe.sh qemu` for QEMU debug output or
`bash scripts/build-pci-config-probe.sh msi` for the physical framebuffer image.
Both loader and kernel must come from the same build. BootInfo v6 carries an
inline, independently versioned observation record; older boot handoffs reject.

Each path performs two sweeps of eight DWORD locations: `0x000`, `0x008`, `0x00c`,
`0x02c`, `0x100`, `0x108`, `0x10c` and `0x200`. Each value is read as four bytes,
two words and one DWORD using native access widths. Direct PCI configuration
loads use AL, AX and EAX MOVs. These are sequential observations, not atomic
snapshots of firmware activity.

Pre-exit direct reads require validated MCFG bounds, a covering firmware MMIO
descriptor, no RAM/framebuffer overlap, and an active supervisor identity mapping
with an explicitly UC PAT entry. The verifier supports four-level paging and
4 KiB/2 MiB/1 GiB leaves. It does not change page tables or cache configuration.
Unsupported or unverified mappings remain unavailable. Firmware RAM identity
mapping is a trusted UEFI execution precondition for reading its page tables.
The memory-map allocation stays alive until direct capture finishes, so cleanup
does not insert a firmware call between verification and reads.

The kernel prints all paths together on a fresh screen. Dashes represent missing
samples, with the first failure status for each path. The boot record retains
each failure's status and constituent read. Independent flags indicate incomplete
capture, width differences, pre-exit path differences, boot-stage differences and
changes between sweeps. A complete capture may legitimately contain differences.
An incomplete capture never reports PASS. Both outcomes leave readiness BLOCKED.

On the tested QEMU/OVMF profile, firmware PCI I/O rejects extended reads on the
host function and the strict pre-exit UC check is unavailable. Kernel ECAM reads
remain available. This is an explicit INCOMPLETE observation, not evidence that
the physical machine behaves the same way.

Raphael's `0x14d81022` at `0x100` remains unexplained. Consistent reads across
paths would narrow the investigation; they would not identify the register or
authorize physical takeover. See [physical takeover requirements](physical-takeover.md).
