//! Opt-in observations only. Never assigns a device or activates translation.
use super::{Discovery, MmioMapper};
use crate::boot_info::{
    pci_probe::{Record, OFFSETS, STAGES, SWEEPS, UNAVAILABLE, WIDTHS},
    BootInfo,
};
use super::live_pci::config_access as access;

unsafe fn capture(info: &BootInfo, record: &mut Record) -> Result<(), &'static str> {
    let discovery = Discovery::from_boot_info(info).map_err(|_| "ACPI snapshot")?;
    let mcfg = discovery.mcfg().map_err(|_| "MCFG")?;
    let mut roots = mcfg
        .regions()
        .filter(|e| e.segment == 0 && e.first_bus == 0);
    let root = roots.next().ok_or("root ECAM absent")?;
    if roots.next().is_some() {
        return Err("duplicate root ECAM");
    }
    let physical = root.address(0, 0, 0, 0).map_err(|_| "root ECAM address")?;
    if record.ecam != 0 && record.ecam != physical {
        return Err("ECAM address changed");
    }
    if !record.present() {
        *record = Record::new(physical);
    }
    let mut mapper = MmioMapper::new(info).map_err(|_| "MMIO ownership")?;
    let registers = mapper.map(physical, 4096).map_err(|_| "root UC mapping")?;
    let base = registers.virtual_base();
    let id = access::read32(base, 4096, 0).ok_or("root identity read")?;
    let class = access::read32(base, 4096, 8).ok_or("root class read")?;
    if matches!(id as u16, 0 | 0xffff) || class >> 16 != 0x0600 {
        return Err("root identity/class");
    }
    record.capture(2, |offset, width| {
        match width {
            1 => access::read8(base, 4096, offset).map(u32::from),
            2 => access::read16(base, 4096, offset).map(u32::from),
            4 => access::read32(base, 4096, offset),
            _ => None,
        }
        .ok_or(UNAVAILABLE)
    });
    Ok(())
}
pub unsafe fn run(info: &BootInfo) -> ! {
    let mut record = info.pci_probe;
    let result = capture(info, &mut record);
    super::super::console::begin_readiness_summary();
    crate::kprintln!(
        "[rootcfg] 0000:00:00.0 ECAM {:#x}; no register writes",
        record.ecam
    );
    for stage in 0..STAGES {
        crate::kprintln!(
            "[rootcfg] {}  sweep A: byte word dword | sweep B: byte word dword",
            ["UEFI-PCI", "UEFI-ECAM", "KERNEL-ECAM"][stage]
        );
        for (at, offset) in OFFSETS.iter().enumerate() {
            crate::kprint!("{:03x} ", offset);
            for sweep in 0..SWEEPS {
                for width in 0..WIDTHS.len() {
                    let s = record.samples[Record::index(stage, sweep, at, width)];
                    if s.valid == 1 {
                        crate::kprint!("{:08x} ", s.value);
                    } else {
                        crate::kprint!("-------- ");
                    }
                }
            }
            crate::kprintln!();
        }
        if let Some(s) = record.samples
            [Record::index(stage, 0, 0, 0)..Record::index(stage + 1, 0, 0, 0)]
            .iter()
            .find(|s| s.valid == 0)
        {
            crate::kprintln!(
                "[rootcfg] first unavailable status={:#x} part={}",
                s.status,
                s.failed_part
            );
        }
    }
    let (incomplete, width, path, stage, unstable) = record.differences();
    crate::kprintln!(
        "[rootcfg] incomplete={} width={} path={} stage={} unstable={}",
        incomplete,
        width,
        path,
        stage,
        unstable
    );
    match result {
        Err(error) => crate::kprintln!("[FERBER_TEST] rootcfg_capture: INCOMPLETE ({})", error),
        Ok(()) if incomplete => crate::kprintln!("[FERBER_TEST] rootcfg_capture: INCOMPLETE"),
        Ok(()) => crate::kprintln!("[FERBER_TEST] rootcfg_capture: PASS"),
    }
    crate::kprintln!("[FERBER_TEST] iommu_readiness: BLOCKED");
    loop {
        core::arch::asm!("cli; hlt", options(nomem, nostack));
    }
}
