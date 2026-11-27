//! Verify firmware's active mapping before any direct pre-exit ECAM access.
use crate::{acpi, uefi};
#[path = "../../../shared/pci_config_mapping.rs"]
mod mapping;

/// Keep map ownership alive so no FreePool call intervenes before direct reads.
pub struct Verified {
    _map: acpi::Map,
}

unsafe fn msr(register: u32) -> u64 {
    let (low, high): (u32, u32);
    core::arch::asm!("rdmsr", in("ecx") register, out("eax") low, out("edx") high,
        options(nomem, nostack));
    (high as u64) << 32 | low as u64
}

/// # Safety
/// UEFI boot services and their identity-mapped RAM remain live; bootstrap CPU only.
pub unsafe fn verify(
    services: *mut uefi::BootServices,
    physical: u64,
) -> Result<Verified, uefi::Status> {
    let basic = core::arch::x86_64::__cpuid(1);
    let max = core::arch::x86_64::__cpuid(0x8000_0000).eax;
    if basic.edx & (1 << 16) == 0 || max < 0x8000_0008 {
        return Err(uefi::UNSUPPORTED);
    }
    let bits = core::arch::x86_64::__cpuid(0x8000_0008).eax & 255;
    let extended = core::arch::x86_64::__cpuid(0x8000_0001).edx;
    let map = acpi::memory_map(services)?;
    map.mmio_page(physical)?;
    let (cr3, cr4): (u64, u64);
    core::arch::asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack));
    core::arch::asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
    let pat = msr(0x277);
    let nx = extended & (1 << 20) != 0 && msr(0xc000_0080) & (1 << 11) != 0;
    mapping::identity_uc(
        physical,
        cr3,
        cr4,
        pat,
        bits,
        nx,
        extended & (1 << 26) != 0,
        |at| {
            let page = map.read(at & !4095, 4096).ok()?;
            Some(u64::from_le_bytes(
                page.get((at & 4095) as usize..(at & 4095) as usize + 8)?
                    .try_into()
                    .ok()?,
            ))
        },
    )
    .map_err(|_| uefi::UNSUPPORTED)?;
    Ok(Verified { _map: map })
}
