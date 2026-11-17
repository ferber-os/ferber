# Physical device takeover requires a platform contract

Ferber has a selected-controller xHCI handoff diagnostic and an AMD-Vi engine.
It does not yet have a production physical takeover orchestrator or a concrete
`Requester` implementation. The opaque Raphael host register is one evidence gap,
not the sole USB blocker.

## Discovery is evidence, not ownership

Validate the selected controller's identity, BAR aperture, requester ID, aliases,
unit coverage and bridge ancestry. Existing discovery and handoff checks supply
these observations. Structural ancestry and unique aliases do not prove ACS,
peer-to-peer containment or the absence of bypass routes. Unsupported producers,
ambiguous coverage and unresolved routing must reject takeover.

The Raphael root function returns its device ID at `0x100` through both Linux
and Ferber's corrected accumulator-register accesses. The captured extended block
contains no other nonzero DWORD. This is not a mirrored conventional block and
its register meaning remains unresolved. A host bridge's readable configuration
extent does not establish PCIe capability format. An opaque observation cannot
establish that translation controls are absent.

## Every covered producer needs a stop protocol

Before activating a unit, establish exclusive ownership and a supported stop/reset
protocol for every relevant requester, not only the selected USB controller.
Bus-master masking prevents new requests; it does not prove that earlier posted
writes have drained. The current helper explicitly has that limitation.

Firmware DMA and interrupt activity, runtime firmware access, interrupt routing
and alternate DMA paths need a documented transition protocol with observable
acceptance evidence. Transactions Pending clear and IOMMU invalidation completion
are not general proofs that earlier bypass DMA has drained. No concrete physical
implementation currently discharges these constructor preconditions.

## Static preflight must match activation policy

The report uses the same predicates as the engine for CONTROL/STATUS rejection,
Invalidate-All support and production SMI filter capability. `active-units 0`
only describes selected activity bits; it is not activation eligibility.

AMD 48882 revision 3.10, page 212, identifies CONTROL bit 41 as `BlkStopMrkEn`
and bit 45 as `EPHEn`. The former drops PPR stop markers and defaults to enabled
when supported (§2.6.4.5, page 183). The latter enables enhanced peripheral page
request handling. Their support flags are EFR bits 44 and 50 respectively. These
configuration bits alone do not establish that translation or PPR processing is
running.

The MSI snapshot CONTROL `0x220000000400`, STATUS `0`, EFR
`0x246577efa2254afa` advertises both features. The engine accepts these two bits
only with their respective support flags and preserves their initial values in
its activation write. It does not turn on an initially clear feature. PPR
processing, logging and interrupts remain disabled; no PRI/ATS/PASID support is
introduced. Readback must retain the requested bits or activation is poisoned
with backing retained. All other entry restrictions remain in force.

The older CONTROL `0x220000000440` additionally sets bit 6, part of the
invalidation timeout field. That snapshot still fails entry policy with rejected
mask `0x40`; this patch does not establish a timeout-field transition policy.
The read-only diagnostic never clears or normalizes either snapshot. Passing
these static predicates does not resolve opaque host configuration or authorize
physical takeover.

IASup and SMI filter presence do not prove enforcement. Activation must perform
its existing filter writes and readback checks; firmware-locked valid entries are
reported separately. Even a snapshot with no observed register rejection leaves
ownership, draining and containment unproved. Register read failure rejects the
observation; a successful read is only a snapshot, not a lock against firmware.

## Activation and teardown retain reachable memory

Only after the platform requirements are established may a concrete kernel-owned
`Requester` and production `AmdVi::new` caller be introduced. Install retained,
deny-default tables before enabling protected device traffic. Keep PCI config,
interrupt controls and IOMMU registers outside userspace driver mappings.

Existing device leases and AMD-Vi table retention supply the lifetime mechanism.
Uncertain activation, invalidation or shutdown must contain the requester and
retain all potentially reachable backing until reboot. A stop protocol must not
claim successful draining merely to release allocations.

## USB and interrupts follow protected assignment

After protected assignment, integrate IRQ source masking, notification, exact
acknowledgement/rearm and cancellation with the scheduler and device lifecycle.
Then implement xHCI command/event rings, enumeration and HID keyboard input.
The current xHCI implementation provides handoff/reset diagnostics, not a complete
userspace USB driver.

Shared kernel contracts cover authority, VMO backing, mapping ownership and
failure retention. Platform backends establish those contracts through their own
firmware, IOMMU and interrupt mechanisms. AMD-Vi on another AMD machine still
requires platform validation. Intel VT-d, AArch64 SMMU and RISC-V platform backends
are separate work; no support is implied by the existence of the AMD engine.

## Reference boundaries

AMD's IOMMU register and activation rules are specified in
[48882](https://docs.amd.com/v/u/en-US/48882_3.11_IOMMU_PUB).
The CONTROL definitions above were checked against the AMD-authored
[revision 3.10, February 2025](https://kib.kiev.ua/x86docs/AMD/IOMMU/48882-3.10.pdf),
pages 183, 212–214 and 219–220. Linux also conditionally enables `EPHEn` when
`EPHSup` is advertised in its
[AMD IOMMU initialization](https://github.com/torvalds/linux/blob/master/drivers/iommu/amd/init.c).
Configuration extent must be distinguished from capability format:
[Linux size discovery](https://github.com/torvalds/linux/blob/master/drivers/pci/probe.c),
[pciutils capability display](https://github.com/pciutils/pciutils/blob/master/ls-caps.c)
and [FreeBSD extended-capability lookup](https://github.com/freebsd/freebsd-src/blob/main/sys/dev/pci/pci.c)
use different eligibility rules. None defines Raphael's opaque register.
