//! Read-only verification of a firmware identity mapping before PCI MMIO reads.
#![allow(dead_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error;

/// `read` must reject page-table frames outside readable firmware RAM.
/// No translation or cache state is changed; unsupported configurations fail closed.
#[allow(clippy::too_many_arguments)]
pub fn identity_uc(
    physical: u64,
    cr3: u64,
    cr4: u64,
    pat: u64,
    physical_bits: u32,
    nx_enabled: bool,
    one_gib_pages: bool,
    mut read: impl FnMut(u64) -> Option<u64>,
) -> Result<(), Error> {
    if !(32..=52).contains(&physical_bits)
        || cr4 & (1 << 12) != 0
        || physical == 0
        || physical & 4095 != 0
        || physical.checked_add(4096).is_none_or(|end| end > 1 << 47)
    {
        return Err(Error);
    }
    let address_mask = ((1u64 << physical_bits) - 1) & !4095;
    let cr3_low = if cr4 & (1 << 17) != 0 { 4095 } else { 0x18 };
    if cr3 & !(address_mask | cr3_low) != 0 || physical & !address_mask != 0 {
        return Err(Error);
    }
    let mut table = cr3 & address_mask;
    let mut user = true;
    for (level, shift) in [39, 30, 21, 12].into_iter().enumerate() {
        if table == 0 {
            return Err(Error);
        }
        let at = table
            .checked_add(((physical >> shift) & 511) * 8)
            .ok_or(Error)?;
        let entry = read(at).ok_or(Error)?;
        // Conservatively reject upper software/protection-key encodings too.
        if entry & 1 == 0
            || entry & !(address_mask | 4095 | if nx_enabled { 1 << 63 } else { 0 }) != 0
        {
            return Err(Error);
        }
        user &= entry & 4 != 0;
        let huge = entry & (1 << 7) != 0;
        if level == 0 && huge || level == 1 && huge && !one_gib_pages {
            return Err(Error);
        }
        if level == 3 || huge {
            let low = (1u64 << shift) - 1;
            let pat_bit = if level == 3 { 7 } else { 12 };
            if level != 3 && entry & address_mask & low & !(1 << pat_bit) != 0 {
                return Err(Error);
            }
            let mapped = (entry & address_mask & !low) | (physical & low);
            let index = ((entry >> 3) & 3) | (((entry >> pat_bit) & 1) << 2);
            if mapped != physical || user || (pat >> (index * 8)) & 255 != 0 {
                return Err(Error);
            }
            return Ok(());
        }
        table = entry & address_mask;
    }
    Err(Error)
}
