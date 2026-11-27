//! Read-only root configuration comparison before firmware exit.
use crate::{
    abi::{acpi, pci_probe::Record, AcpiSnapshot, Framebuffer},
    pci_resource,
    uefi::{self, BootServices},
};
#[path = "../../../shared/pci_config_access.rs"]
mod access;
#[path = "../../../shared/acpi_tables.rs"]
mod tables;

unsafe fn root_ecam(snapshot: AcpiSnapshot) -> Option<u64> {
    let (start, _) = snapshot.bounds().ok()??;
    let bytes = core::slice::from_raw_parts(start as *const u8, snapshot.length as usize);
    let snapshot = acpi::Snapshot::parse(bytes).ok()?;
    mcfg_root(snapshot.table(b"MCFG\0\0\0\0")?.bytes)
}

fn mcfg_root(bytes: &[u8]) -> Option<u64> {
    let mcfg = tables::Mcfg::parse(bytes).ok()?;
    let address = mcfg
        .regions()
        .find(|region| region.segment == 0 && region.first_bus == 0)
        .and_then(|region| region.address(0, 0, 0, 0).ok());
    address
}

/// # Safety
/// The owned ACPI snapshot remains live; firmware boot services have not exited.
pub unsafe fn capture(
    services: *mut BootServices,
    snapshot: AcpiSnapshot,
    framebuffer: &Framebuffer,
) -> Record {
    let ecam = root_ecam(snapshot).unwrap_or(0);
    let mut record = Record::new(ecam);
    let _ = pci_resource::capture_root(services, &mut record);
    if ecam == 0 || framebuffer.overlaps(ecam, ecam + 4096) {
        return record;
    }
    let _verified = match crate::uc_probe::verify(services, ecam) {
        Ok(guard) => guard,
        Err(status) => {
            record.capture(1, |_, _| Err(status as u64));
            return record;
        }
    };
    let base = ecam as usize;
    let identity = access::read32(base, 4096, 0);
    if identity.is_none_or(|id| matches!(id as u16, 0 | 0xffff))
        || access::read32(base, 4096, 8).is_none_or(|class| class >> 8 != 0x060000)
    {
        record.capture(1, |_, _| Err(uefi::LOAD_ERROR as u64));
        return record;
    }
    record.capture(1, |offset, width| {
        match width {
            1 => access::read8(base, 4096, offset).map(u32::from),
            2 => access::read16(base, 4096, offset).map(u32::from),
            4 => access::read32(base, 4096, offset),
            _ => None,
        }
        .ok_or(uefi::LOAD_ERROR as u64)
    });
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    fn checksum(bytes: &mut [u8]) {
        bytes[9] = 0;
        bytes[9] = 0u8.wrapping_sub(bytes.iter().copied().fold(0u8, u8::wrapping_add));
    }
    fn mcfg(duplicate: bool) -> Vec<u8> {
        let mut bytes = vec![0; if duplicate { 76 } else { 60 }];
        bytes[..4].copy_from_slice(b"MCFG");
        let length = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&length.to_le_bytes());
        bytes[8] = 1;
        bytes[44..52].copy_from_slice(&0xe0000000u64.to_le_bytes());
        bytes[55] = 0xff;
        if duplicate {
            bytes[60..68].copy_from_slice(&0xd0000000u64.to_le_bytes());
            bytes[71] = 0xff;
        }
        checksum(&mut bytes);
        bytes
    }
    #[test]
    fn root_ecam_requires_unique_valid_segment_zero_bus_zero_coverage() {
        let mut bytes = mcfg(false);
        assert_eq!(mcfg_root(&bytes), Some(0xe0000000));
        for scenario in 0..4 {
            bytes = mcfg(false);
            match scenario {
                0 => bytes[52] = 1,
                1 => bytes[54] = 1,
                2 => bytes[44] = 1,
                _ => bytes[56] = 1,
            }
            checksum(&mut bytes);
            assert_eq!(mcfg_root(&bytes), None);
        }
        assert_eq!(mcfg_root(&mcfg(true)), None);
        bytes = mcfg(false);
        bytes[9] ^= 1;
        assert_eq!(mcfg_root(&bytes), None);
        for end in 0..bytes.len() {
            assert_eq!(mcfg_root(&bytes[..end]), None);
        }
    }
}
